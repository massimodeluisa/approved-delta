use super::{
    Destination, Entries, Link, Prefer, describe, directory, document, eligible, link_key, remote,
};
use crate::{
    grok, memory, reports,
    store::{self, configure, setting, transaction},
};
use anyhow::{Context, Result, bail, ensure};
use document::Document;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct Pending {
    destination: Destination,
    before: Entries,
    sent: Entries,
}

fn merge(
    common: &Entries,
    local: &Entries,
    incoming: &Entries,
    prefer: Option<Prefer>,
) -> Result<Entries> {
    let topics: BTreeSet<_> = common
        .keys()
        .chain(local.keys())
        .chain(incoming.keys())
        .collect();
    let mut out = Entries::new();
    for k in topics {
        let (before, left, right) = (common.get(k), local.get(k), incoming.get(k));
        let next = if left == right || right == before {
            left
        } else if left == before {
            right
        } else {
            match prefer {
                Some(Prefer::Local) => left,
                Some(Prefer::Remote) => right,
                None => bail!(
                    "Both copies changed the same topic. Review the document and local list before using memory sync --prefer local or remote"
                ),
            }
        };
        if let Some(v) = next {
            out.insert(k.clone(), v.clone());
        }
    }
    Ok(out)
}

pub(super) fn lock(base: &Path, key: &str) -> Result<File> {
    let dir = base.join("connections");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dir)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && store::owned(&meta) && meta.mode() & 0o077 == 0,
        "Invalid private connection directory"
    );
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(dir.join(format!("{key}.lock")))?;
    let info = f.metadata()?;
    ensure!(
        info.is_file() && store::owned(&info) && info.nlink() == 1 && info.mode() & 0o077 == 0,
        "Invalid sync lock"
    );
    f.try_lock()
        .context("This project already has a sync in progress")?;
    Ok(f)
}

enum Source {
    Local { path: PathBuf, _lock: File },
    Hosted(Box<remote::Client>),
}

impl Source {
    fn open(base: &Path, destination: &Destination) -> Result<Self> {
        if let Destination::Directory { path, .. } = destination {
            document::directory_path(path, base)?;
        }
        if let Some(path) = destination.local_file() {
            ensure!(
                path == document::file_path(&path, base)?,
                "The document path moved"
            );
            // Lock the parent. An atomic replacement changes the file's inode.
            return Ok(Self::Local {
                _lock: document::guard(&path)?,
                path,
            });
        }
        Ok(Self::Hosted(Box::new(remote::Client::new(destination)?)))
    }

    fn fetch(&mut self, destination: &Destination) -> Result<Document> {
        match self {
            Self::Local { path, .. } => {
                let prior = document::read_file(path)?;
                let rev = if prior.is_some() { "present" } else { "absent" };
                let text = String::from_utf8(prior.unwrap_or_default())
                    .context("The project document is not UTF-8")?;
                Document::parse(destination, text, rev.to_owned())
            }
            Self::Hosted(client) => client.fetch(),
        }
    }

    fn publish(&mut self, previous: &Document, next: &str) -> Result<()> {
        match self {
            Self::Local { path, .. } => document::save_file(path, previous, next),
            Self::Hosted(client) => client.put(previous, next),
        }
    }
}

pub(super) fn reconcile(
    base: &Path,
    dir: &Path,
    key: &str,
    mut link: Link,
    prefer: Option<Prefer>,
    local: Entries,
) -> Result<Value> {
    let outbox = format!("publish:{key}");

    let mut source = Source::open(base, &link.destination)?;
    let document = source.fetch(&link.destination)?;
    ensure!(
        link.last_sync.is_none() || !document.empty,
        "The linked document disappeared or lost its section. Restore it or disconnect"
    );
    // Recover an interrupted write only when the destination still contains exactly what we sent.
    if let Some(pending) = setting::<Pending>(&store::open(base)?, &outbox)?
        && pending.destination == link.destination
        && !document.empty
        && document.entries == pending.sent
    {
        link.common = pending.before;
    }
    let combined = merge(&link.common, &local, &document.entries, prefer)?;
    let publish = document.empty || combined != document.entries;
    if publish {
        let next = document.with(&combined)?;
        transaction(base, |db| {
            ensure!(
                eligible(db, key, &link.destination)? == local,
                "Local entries changed during sync. Retry"
            );
            configure(
                db,
                &outbox,
                &Pending {
                    destination: link.destination.clone(),
                    before: local.clone(),
                    sent: combined.clone(),
                },
            )
        })?;

        source.publish(&document, &next)?;
    }
    store::transaction_with_files(base, |db, files| {
        ensure!(
            eligible(db, key, &link.destination)? == local,
            "Local entries changed during sync. Retry"
        );
        let mut receipts = Vec::new();
        for topic in local.keys().chain(combined.keys()).collect::<BTreeSet<_>>() {
            if local.get(topic) != combined.get(topic)
                && let Some(id) =
                    memory::from_document(db, key, topic, combined.get(topic).map(String::as_str))?
            {
                receipts.push(id);
            }
        }
        link.history_scan = if let Destination::Directory {
            path,
            read_history: true,
        } = &link.destination
        {
            Some(directory::import(db, key, path)?)
        } else {
            None
        };
        let imported = link.history_scan.as_ref().map_or(0, |report| report.added);
        if !receipts.is_empty() || imported > 0 {
            grok::sync(db, files, dir, false)?;
        }
        db.execute("DELETE FROM setting WHERE name=?", [&outbox])?;
        link.common = combined;
        link.last_sync = Some(reports::timestamp());
        link.last_attempt = store::now();
        link.error = None;
        configure(db, &link_key(key), &link)?;
        let mut status = describe(Some(&link), &link.common);
        status["history_added"] = json!(imported);
        status["written"] = json!(publish);
        status["receipts"] = json!(receipts);
        Ok(status)
    })
}
