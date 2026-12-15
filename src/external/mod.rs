mod directory;
mod document;
mod reconcile;
mod remote;

use crate::{
    config::{Host, hosts, target},
    memory,
    store::{self, configure, scope, setting, transaction},
};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use reconcile::{lock, reconcile};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

type Entries = BTreeMap<String, String>;

#[derive(Args)]
pub(crate) struct Options {
    /// Limit this connection to one project.
    #[arg(long, global = true, default_value = ".")]
    project: PathBuf,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Share project decisions in a dedicated private Markdown file.
    Markdown {
        #[arg(long)]
        file: PathBuf,
        /// Include eligible decisions already recorded in this project.
        #[arg(long)]
        share_existing: bool,
    },
    /// Give a file-based bot one managed project document in a private directory.
    Directory {
        #[arg(long)]
        path: PathBuf,
        /// Read user-attributed Markdown history in this directory, memory/ and history/.
        #[arg(long)]
        read_history: bool,
        #[arg(long)]
        share_existing: bool,
    },
    /// Link a dedicated Notion paragraph using APPROVED_DELTA_NOTION_TOKEN.
    Notion {
        #[arg(long)]
        block: String,
        #[arg(long)]
        share_existing: bool,
    },
    /// Link title and codename to a personal GBrain page using APPROVED_DELTA_GBRAIN_TOKEN.
    Gbrain {
        /// Confirm that the endpoint, source and token are personal.
        #[arg(long, required = true)]
        personal: bool,
        #[arg(long)]
        endpoint: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        slug: String,
        #[arg(long)]
        share_existing: bool,
    },
    /// Reconcile changed entries on both sides. Conflicts stop sync.
    Sync {
        /// Choose the winning side if a topic changed on both sides.
        #[arg(long, value_enum)]
        prefer: Option<Prefer>,
        #[arg(long, hide = true)]
        background: bool,
    },
    /// Show the destination and last sync result without contacting it.
    Status,
    /// Stop syncing. Keep the local ledger and external document.
    Disconnect,
}

#[derive(Clone, Copy, ValueEnum)]
enum Prefer {
    Local,
    Remote,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "provider", rename_all = "lowercase", deny_unknown_fields)]
enum Destination {
    Markdown {
        file: PathBuf,
    },
    Directory {
        path: PathBuf,
        read_history: bool,
    },
    Notion {
        block: String,
    },
    Gbrain {
        endpoint: String,
        source: String,
        slug: String,
        personal: bool,
    },
}

impl Destination {
    fn local_file(&self) -> Option<PathBuf> {
        match self {
            Self::Markdown { file } => Some(file.clone()),
            Self::Directory { path, .. } => Some(path.join("approved-delta.md")),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Link {
    destination: Destination,
    common: Entries,
    last_sync: Option<String>,
    #[serde(default)]
    last_attempt: f64,
    error: Option<String>,
    #[serde(default)]
    history_scan: Option<directory::Report>,
}

fn link_key(project: &str) -> String {
    format!("document:{project}")
}

fn load(db: &Connection, project: &str) -> Result<Option<Link>> {
    setting(db, &link_key(project))
}

fn describe(link: Option<&Link>, local: &Entries) -> Value {
    let Some(link) = link else {
        return json!({"connected": false});
    };
    json!({
        "connected": true,
        "destination": link.destination,
        "last_sync": link.last_sync,
        "error": link.error,
        "entries": link.common.len(),
        "pending_local_changes": local != &link.common,
        "history_scan": link.history_scan,
    })
}

// Undo can restore a private observation with the same text as a shared choice.
fn eligible(db: &Connection, key: &str, destination: &Destination) -> Result<Entries> {
    let mut rows = db.prepare(
        "SELECT r.topic,r.value,r.receipt FROM rule r
         WHERE r.scope=? AND r.basis='explicit' AND r.value IS NOT NULL",
    )?;
    let mut result = Entries::new();
    let mut values = rows.query([key])?;
    while let Some(row) = values.next()? {
        let (k, v, id) = (
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
        );
        if !document::allowed(destination, &k, &v) {
            continue;
        }
        if memory::origin_of(db, key, &k, id)? != memory::Origin::History {
            result.insert(k, v);
            crate::limit::bound(
                "Project memory",
                result.len(),
                document::MAX_ENTRIES,
                "entries",
            )?;
        }
    }
    Ok(result)
}

fn due(link: &Link, current: &Entries) -> bool {
    let age = store::now() - link.last_attempt;
    age >= 60.0 || age < 0.0 || (current != &link.common && (link.error.is_none() || age >= 10.0))
}

fn sync(base: &Path, dir: &Path, prefer: Option<Prefer>, background: bool) -> Result<Value> {
    let key = scope(dir)?;
    let _guard = lock(base, &key)?;
    let (mut link, local) = {
        let db = store::open(base)?;
        let link = load(&db, &key)?.context("No memory document is connected in this project")?;
        let local = eligible(&db, &key, &link.destination)?;
        if background && !due(&link, &local) {
            return Ok(json!({"skipped":true}));
        }
        (link, local)
    };
    let result = reconcile(base, dir, &key, link.clone(), prefer, local);
    if let Err(ref error) = result {
        // Status never stores remote payloads or diagnostic chains containing credentials.
        link.error = Some(error.to_string());
        link.last_attempt = store::now();
        transaction(base, |db| configure(db, &link_key(&key), &link))?;
    }
    result
}

fn connect(base: &Path, dir: &Path, destination: Destination, share: bool) -> Result<Value> {
    let key = scope(dir)?;
    let _guard = lock(base, &key)?;
    let authorized = {
        let db = store::open(base)?;
        ensure!(
            load(&db, &key)?.is_none(),
            "Disconnect the current memory before linking a new one"
        );
        let entries = eligible(&db, &key, &destination)?;
        ensure!(
            share || entries.is_empty(),
            "This project already has {} shareable decisions. Review them with list and use --share-existing to include them",
            entries.len()
        );
        entries
    };
    let link = Link {
        destination,
        common: Entries::new(),
        last_sync: None,
        last_attempt: 0.0,
        error: None,
        history_scan: None,
    };
    reconcile(base, dir, &key, link, None, authorized)
}

pub(crate) fn run(base: &Path, opts: Options) -> Result<Value> {
    let project = store::project(&opts.project)?;
    let dir = project.as_path();
    // Path checks need the canonical state directory even on the first connection.
    if !base.try_exists()? {
        drop(store::open(base)?);
    }
    match opts.action {
        Action::Status => {
            let key = scope(dir)?;
            let db = store::open(base)?;
            let link = load(&db, &key)?;
            let local = link
                .as_ref()
                .map(|link| eligible(&db, &key, &link.destination))
                .transpose()?
                .unwrap_or_default();
            Ok(describe(link.as_ref(), &local))
        }
        Action::Markdown {
            file,
            share_existing,
        } => connect(
            base,
            dir,
            Destination::Markdown {
                file: document::file_path(&file, base)?,
            },
            share_existing,
        ),
        Action::Directory {
            path,
            read_history,
            share_existing,
        } => {
            document::directory_path(&path, base)?;
            connect(
                base,
                dir,
                Destination::Directory {
                    path: path.canonicalize()?,
                    read_history,
                },
                share_existing,
            )
        }
        Action::Notion {
            block,
            share_existing,
        } => connect(base, dir, Destination::Notion { block }, share_existing),
        Action::Gbrain {
            endpoint,
            source,
            slug,
            personal,
            share_existing,
        } => connect(
            base,
            dir,
            Destination::Gbrain {
                endpoint,
                source,
                slug,
                personal,
            },
            share_existing,
        ),
        Action::Sync { prefer, background } => sync(base, dir, prefer, background),
        Action::Disconnect => {
            let key = scope(dir)?;
            let _guard = lock(base, &key)?;
            let done = transaction(base, |db| {
                db.execute(
                    "DELETE FROM setting WHERE name=?",
                    [format!("publish:{key}")],
                )?;
                Ok(db.execute("DELETE FROM setting WHERE name=?", [link_key(&key)])? > 0)
            })?;
            Ok(json!({"disconnected":done}))
        }
    }
}

fn active(base: &Path, dir: &Path, host: Option<Host>) -> Option<(Link, Entries)> {
    if !base.join("connections").is_dir() {
        return None;
    }
    let key = scope(dir).ok()?;
    if !base
        .join("connections")
        .join(format!("{key}.lock"))
        .is_file()
    {
        return None;
    }
    let db = store::open(base).ok()?;
    if let Some(h) = host {
        let (root, local) = target(&db).ok()?;
        if !hosts(&db).ok()?.contains(&h) || local && !dir.canonicalize().ok()?.starts_with(root) {
            return None;
        }
    }
    let link = load(&db, &key).ok()??;
    let local = eligible(&db, &key, &link.destination).ok()?;
    Some((link, local))
}

fn refresh(base: &Path, dir: &Path, host: Option<Host>) {
    if let Some((link, _)) = active(base, dir, host)
        && link.destination.local_file().is_some()
    {
        // A failed refresh is visible in memory status. Local recall stays available.
        let _ = sync(base, dir, None, false);
    }
}

pub(crate) fn refresh_file(base: &Path, dir: &Path) {
    refresh(base, dir, None);
}

pub(crate) fn before_prompt(base: &Path, dir: &Path, host: Host) {
    refresh(base, dir, Some(host));
}

pub(crate) fn after_edit(base: &Path, dir: &Path) -> Option<Value> {
    active(base, dir, None)?;
    Some(
        sync(base, dir, None, false)
            .unwrap_or_else(|e| json!({"synced":false,"error":e.to_string()})),
    )
}

pub(crate) fn after_prompt(base: &Path, dir: &Path, host: Host) {
    let Some((link, local)) = active(base, dir, Some(host)) else {
        return;
    };
    if link.destination.local_file().is_some() {
        if local != link.common {
            let _ = sync(base, dir, None, false);
        }
    } else if due(&link, &local)
        && let Ok(exe) = std::env::current_exe()
    {
        // A running sync owns this lock. Don't queue workers behind an offline service.
        let Ok(key) = scope(dir) else { return };
        let Ok(guard) = lock(base, &key) else { return };
        drop(guard);
        // Closing inherited pipes lets the host continue before the network call finishes.
        let _ = Command::new(exe)
            .arg("--home")
            .arg(base)
            .args(["memory", "sync", "--background", "--project"])
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
