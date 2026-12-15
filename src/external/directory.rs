use crate::{
    memory::{Source, observe},
    store::{GLOBAL, configure, fingerprint, now, owned, setting},
};
use anyhow::{Context, Result, ensure};
use jiff::{
    civil::{Date, Time},
    tz::TimeZone,
};
use rusqlite::Connection;
use rustix::{
    fd::OwnedFd,
    fs::{self, Dir, Mode, OFlags},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Component, Path},
};

const HOST: &str = "markdown-directory";
const SUBFOLDERS: [&str; 2] = ["memory", "history"];
const ENTRIES: usize = 1024;
const CANDIDATES: usize = 128;
const READS: usize = 16;
const FILE_BYTES: u64 = 96 * 1024;
const TOTAL_BYTES: u64 = 512 * 1024;
mod attribution;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Report {
    pub(super) added: usize,
    files_read: usize,
    unchanged: usize,
    deferred: usize,
    skipped: usize,
    files_truncated: usize,
    enumeration_limited: bool,
}

fn open_directory(parent: &OwnedFd, name: &std::ffi::OsStr) -> Result<OwnedFd> {
    Ok(fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

fn directory(path: &Path) -> Result<OwnedFd> {
    ensure!(
        path.is_absolute() && path.parent().is_some(),
        "Choose an absolute project memory directory"
    );
    let mut fd = fs::open(
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    for part in path.components().skip(1) {
        let Component::Normal(name) = part else {
            anyhow::bail!("Use a direct project memory directory path");
        };
        fd = open_directory(&fd, name).context("Use a directory path without symbolic links")?;
    }
    Ok(fd)
}

struct Candidate<'a> {
    parent: &'a OwnedFd,
    folder: &'a str,
    name: String,
    day: Option<Date>,
}

fn named_log(name: &str) -> Option<Option<Date>> {
    if name.eq_ignore_ascii_case("memory.md") {
        return Some(None);
    }
    let (stem, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("md") && !ext.eq_ignore_ascii_case("markdown") {
        return None;
    }
    let date = stem.get(..10)?;
    let suffix = stem.get(10..)?;
    if !suffix.is_empty()
        && (!suffix.starts_with(['T', '-', '_', '.'])
            || !suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:.+".contains(&b)))
    {
        return None;
    }
    date.parse::<Date>().ok().map(Some)
}

fn stamp(meta: &Metadata) -> Result<String> {
    fingerprint((
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    ))
}

fn read_candidate(
    candidate: &Candidate,
    file: File,
    meta: &Metadata,
) -> Result<Option<(String, f64)>> {
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    (&file).take(meta.len() + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() || stamp(meta)? != stamp(&file.metadata()?)? {
        return Ok(None);
    }
    let at = candidate
        .day
        .map(|day| TimeZone::UTC.to_timestamp(day.to_datetime(Time::MIN)))
        .transpose()?
        .map_or_else(|| meta.mtime() as f64, |stamp| stamp.as_second() as f64);
    Ok(String::from_utf8(bytes)
        .ok()
        .filter(|s| !s.contains('\0'))
        .map(|text| (text, at)))
}

pub(super) fn import(db: &Connection, scope: &str, path: &Path) -> Result<Report> {
    let mut report = Report::default();
    ensure!(
        !scope.is_empty() && scope != GLOBAL,
        "Choose one project for directory history"
    );
    let fd = directory(path)?;
    let metadata = File::from(fd.try_clone()?).metadata()?;
    ensure!(
        owned(&metadata) && metadata.mode() & 0o022 == 0,
        "Use a history directory owned and writable only by this account"
    );
    let folder = fingerprint((HOST, metadata.dev(), metadata.ino()))?;
    let mut directories = vec![("", fd)];
    for folder in SUBFOLDERS {
        if let Ok(child) = open_directory(&directories[0].1, folder.as_ref())
            && File::from(child.try_clone()?)
                .metadata()
                .is_ok_and(|meta| owned(&meta) && meta.mode() & 0o022 == 0)
        {
            directories.push((folder, child));
        }
    }
    let mut found = Vec::new();
    for (folder, parent) in &directories {
        let limit = ENTRIES / directories.len();
        for (index, result) in Dir::read_from(parent)?.take(limit + 1).enumerate() {
            if index == limit {
                report.enumeration_limited = true;
                break;
            }
            let entry = result?;
            if let Ok(name) = entry.file_name().to_str()
                && let Some(day) = named_log(name)
            {
                found.push(Candidate {
                    parent,
                    folder,
                    name: name.to_owned(),
                    day,
                });
            }
        }
    }
    found.sort_by(|left, right| match (left.day, right.day) {
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        _ => right
            .day
            .cmp(&left.day)
            .then(left.folder.cmp(right.folder))
            .then(left.name.cmp(&right.name)),
    });
    report.enumeration_limited |= found.len() > CANDIDATES;
    found.truncate(CANDIDATES);
    let checkpoint = format!("directory-history:{scope}:{folder}");
    let previous = setting::<BTreeMap<String, String>>(db, &checkpoint)?.unwrap_or_default();
    let mut checked = BTreeMap::new();
    let mut decisions = Vec::new();
    let mut total = 0;
    let latest = now();
    for candidate in found {
        let id = fingerprint((&folder, candidate.folder, &candidate.name))?;
        let Ok(fd) = fs::openat(
            candidate.parent,
            candidate.name.as_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        ) else {
            report.skipped += 1;
            continue;
        };
        let file = File::from(fd);
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || !owned(&meta)
            || meta.mode() & 0o022 != 0
            || meta.len() > FILE_BYTES
        {
            report.skipped += 1;
            continue;
        }
        let signature = stamp(&meta)?;
        if previous.get(&id) == Some(&signature) {
            report.unchanged += 1;
            checked.insert(id, signature);
            continue;
        }
        if report.files_read == READS || meta.len() > TOTAL_BYTES - total {
            report.deferred += 1;
            continue;
        }
        report.files_read += 1;
        total += meta.len();
        let Some((text, at)) = read_candidate(&candidate, file, &meta)? else {
            report.skipped += 1;
            continue;
        };
        if at <= 0.0 || at > latest {
            report.skipped += 1;
            continue;
        }
        let (turns, truncated) = attribution::parse(&text);
        report.files_truncated += usize::from(truncated);
        for (row, text, items) in turns {
            let event = fingerprint((HOST, &id, text))?;
            let when = (at + row as f64 / 1_000_000.0).min(latest);
            decisions.extend(
                items
                    .into_iter()
                    .map(|item| (when, id.clone(), event.clone(), item)),
            );
        }
        checked.insert(id, signature);
    }
    if decisions.is_empty() {
        if checked != previous {
            configure(db, &checkpoint, &checked)?;
        }
        return Ok(report);
    }
    let mut stmt = db.prepare(
        "SELECT topic FROM observation WHERE scope IN (?1,?2) AND (origin!='history' OR host!=?3)
         UNION SELECT topic FROM change WHERE scope IN (?1,?2)
           AND (reason LIKE 'undo %' OR basis='withdrawn' OR (evidence IS NULL AND basis IN ('explicit','inactive')))"
    )?;
    let protected = stmt
        .query_map((scope, GLOBAL, HOST), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<BTreeSet<_>>>()?;
    decisions.sort_by(|left, right| left.0.total_cmp(&right.0));
    for (at, session, event, item) in &decisions {
        if !protected.contains(&item.key) {
            let source = Source {
                scope,
                host: HOST,
                session,
                event,
                at: *at,
                origin: "history",
            };
            report.added += usize::from(observe(db, &source, item)?.inserted);
        }
    }
    if checked != previous {
        configure(db, &checkpoint, &checked)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
