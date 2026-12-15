use super::{Scan, seconds};
use crate::{config::env_dir, files::confined, store::owned};
use anyhow::{Result, ensure};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::{
    collections::HashSet,
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    time::{Duration, Instant},
};

const DB_BYTES: u64 = 1024 * 1024 * 1024;
const ROWS: i64 = 100_000;
const STEPS: i32 = 10_000;
const MAX_CALLBACKS: usize = 1000;

const CURRENT: &str = "
    SELECT s.directory, s.id, CAST(m.time_created AS REAL),
           json_extract(m.data, '$.text')
    FROM session_message m JOIN session_v2 s ON s.id = m.session_id
    WHERE m.type = 'user' AND s.parent_id IS NULL AND s.fork_session_id IS NULL
      AND length(s.directory) < 4096 AND length(s.id) <= 1024
      AND CASE WHEN length(m.data) < 65536 AND json_valid(m.data) THEN
          json_type(m.data, '$.text') = 'text'
          AND coalesce(json_extract(m.data, '$.synthetic'), 0) = 0
          AND coalesce(json_extract(m.data, '$.ignored'), 0) = 0
      END
    LIMIT ?1";

const LEGACY: &str = "
    SELECT s.directory, s.id, CAST(m.time_created AS REAL),
           json_extract(p.data, '$.text')
    FROM message m JOIN session s ON m.session_id = s.id
                   JOIN part p ON p.message_id = m.id
    WHERE s.parent_id IS NULL
      AND length(s.directory) < 4096 AND length(s.id) <= 1024
      AND CASE WHEN length(m.data) < 65536 AND json_valid(m.data) THEN
          json_extract(m.data, '$.role') = 'user'
      END
      AND CASE WHEN length(p.data) < 65536 AND json_valid(p.data) THEN
          json_extract(p.data, '$.type') = 'text' AND json_type(p.data, '$.text') = 'text'
          AND coalesce(json_extract(p.data, '$.synthetic'), 0) = 0
          AND coalesce(json_extract(p.data, '$.ignored'), 0) = 0
      END
      AND NOT EXISTS (
          SELECT 1 FROM part other WHERE other.message_id = m.id AND other.rowid != p.rowid
      )
    LIMIT ?1";

pub(super) fn scan(scan: &mut Scan<'_>) -> Result<()> {
    let base = env_dir("XDG_DATA_HOME", scan.root.join(".local/share"));
    let path = base.join("opencode/opencode.db");
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        !base.is_symlink()
            && confined(&base, &path)
            && owned(&metadata)
            && metadata.is_file()
            && metadata.nlink() == 1,
        "Unexpected OpenCode history location"
    );
    if metadata.len() > DB_BYTES {
        scan.count("oversize_files");
        scan.limited();
        return Ok(());
    }
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let start = Instant::now();
    let mut calls = 0;
    db.progress_handler(
        STEPS,
        Some(move || {
            calls += 1;
            calls >= MAX_CALLBACKS || start.elapsed() >= Duration::from_secs(2)
        }),
    )?;
    scan.count("files");
    if let Err(error) = read_rows(&db, scan) {
        if error.sqlite_error_code() == Some(ErrorCode::OperationInterrupted) {
            scan.limited();
        } else {
            return Err(error.into());
        }
    }
    Ok(())
}

fn read_rows(db: &Connection, scan: &mut Scan<'_>) -> rusqlite::Result<()> {
    let mut schema = db.prepare(
        "SELECT name FROM sqlite_schema WHERE type = 'table'
         AND name IN ('session_message', 'session_v2', 'session', 'message', 'part')",
    )?;
    let names = schema
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let all = |list: &[&str]| list.iter().all(|name| names.contains(*name));
    let sql = if all(&["session_message", "session_v2"]) {
        CURRENT
    } else if all(&["session", "message", "part"]) {
        LEGACY
    } else {
        scan.count("unsupported_schema");
        return Ok(());
    };
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([ROWS + 1])?;
    for _ in 0..ROWS {
        if scan.full() {
            scan.limited();
            return Ok(());
        }
        let Some(row) = rows.next()? else {
            return Ok(());
        };
        let value = |column| row.get_ref(column).ok()?.as_str().ok();
        let time = row.get::<_, Option<f64>>(2)?.unwrap_or_default();
        scan.accept(value(0), value(1), seconds(time), value(3));
    }
    if rows.next()?.is_some() {
        scan.limited();
    }
    Ok(())
}
