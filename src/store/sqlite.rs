use super::{Storage, private, schema};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use std::{io::Read, path::Path, time::Duration};
use tempfile::NamedTempFile;

const SCHEMA: &str = include_str!("../schema.sql");

pub(super) fn memory() -> Result<Connection> {
    initialize(configure(Connection::open_in_memory()?)?)
}

pub(super) fn sidecars(base: &Path) -> Result<bool> {
    let mut present = false;
    for name in [
        "memory.sqlite3-journal",
        "memory.sqlite3-wal",
        "memory.sqlite3-shm",
    ] {
        present |= private::exists(&base.join(name))?;
    }
    Ok(present)
}

pub(super) fn open(path: &Path) -> Result<Connection> {
    let mut file = private::file(path)?.context("The selected SQLite ledger is missing")?;
    let mut header = [0; 16];
    file.read_exact(&mut header)
        .context("Invalid SQLite ledger header")?;
    ensure!(
        &header == b"SQLite format 3\0",
        "Invalid SQLite ledger header"
    );
    sidecars(path.parent().context("The database has no parent")?)?;
    let db = connection(path)?;
    schema::validate_tables(&db)?;
    Ok(db)
}

pub(super) fn new(path: &Path) -> Result<Connection> {
    initialize(connection(path)?)
}

pub(super) fn create_default(base: &Path) -> Result<Connection> {
    ensure!(!sidecars(base)?, "SQLite sidecars exist without a ledger");
    let temporary = NamedTempFile::new_in(base)?;
    new(temporary.path())?.close().map_err(|(_, error)| error)?;
    temporary.as_file().sync_all()?;
    temporary.persist_noclobber(base.join(Storage::Sqlite.filename()))?;
    private::sync_dir(base)?;
    open(&base.join(Storage::Sqlite.filename()))
}

fn connection(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .and_then(configure)
    .with_context(|| format!("Open SQLite ledger at {}", path.display()))
}

fn initialize(db: Connection) -> Result<Connection> {
    db.execute_batch(SCHEMA)
        .context("Initialize the ledger schema")?;
    Ok(db)
}

fn configure(db: Connection) -> rusqlite::Result<Connection> {
    db.busy_timeout(Duration::from_millis(2500))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;
         PRAGMA temp_store=MEMORY;",
    )?;
    Ok(db)
}
