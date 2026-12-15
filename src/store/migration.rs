use super::{Storage, markdown, private, schema, sqlite};
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions, Permissions},
    io::ErrorKind,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::Builder;

const MARKER: &str = "storage";
const MARKER_LIMIT: u64 = 4096;
const SQLITE_MIGRATION_LIMIT: u64 = 256 * 1024 * 1024;
const PREFIX: &str = ".storage-migration-";

pub(super) enum Active {
    Uninitialized,
    LegacySqlite,
    Selected { kind: Storage, marker: Vec<u8> },
}

impl Active {
    fn kind(&self) -> Option<Storage> {
        match self {
            Self::Uninitialized => None,
            Self::LegacySqlite => Some(Storage::Sqlite),
            Self::Selected { kind, .. } => Some(*kind),
        }
    }

    fn marker(&self) -> Option<&[u8]> {
        match self {
            Self::Uninitialized | Self::LegacySqlite => None,
            Self::Selected { marker, .. } => Some(marker),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Selection {
    Active(Storage),
    Pending(Migration),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Migration {
    target: Storage,
    workspace: String,
    staged_digest: String,
    source_digest: Option<String>,
}

pub(crate) fn initialized(base: &Path) -> bool {
    private::directory(base).is_ok()
        && [MARKER, Storage::Sqlite.filename()]
            .into_iter()
            .any(|file| base.join(file).symlink_metadata().is_ok())
}

pub(crate) fn storage(base: &Path) -> Result<Storage> {
    match base.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Storage::Sqlite),
        Err(error) => return Err(error.into()),
        Ok(_) => private::directory(base)?,
    }
    match marker(base)? {
        Some((Selection::Active(kind), _)) => {
            verify_selection(base, kind)?;
            Ok(kind)
        }
        Some((Selection::Pending(migration), _)) => Ok(migration.target),
        None => Ok(discover(base)?.kind().unwrap_or(Storage::Sqlite)),
    }
}

pub(super) fn active_locked(base: &Path) -> Result<Active> {
    match marker(base)? {
        Some((Selection::Active(kind), marker)) => {
            verify_selection(base, kind)?;
            Ok(Active::Selected { kind, marker })
        }
        Some((Selection::Pending(migration), before)) => {
            let marker = migration.finish(base, &before)?;
            Ok(Active::Selected {
                kind: migration.target,
                marker,
            })
        }
        None => discover(base),
    }
}

pub(super) fn select_sqlite(base: &Path) -> Result<()> {
    save_marker(base, None, &Storage::Sqlite)?;
    Ok(())
}

pub(crate) fn set_storage(base: &Path, target: Storage) -> Result<Value> {
    private::state(base)?;
    let base = base.canonicalize()?;
    let _lock = private::lock(&base)?;
    if let Some((Selection::Pending(migration), before)) = marker(&base)?
        && migration.target == target
    {
        migration.finish(&base, &before)?;
        return Ok(report(target, migration.backup(&base)));
    }
    let active = active_locked(&base)?;
    if active.kind() == Some(target) {
        super::open_active(&base, active)?;
        return Ok(json!({"storage": target, "changed": false, "backup": null}));
    }
    migrate(&base, active, target)
}

fn migrate(base: &Path, active: Active, target: Storage) -> Result<Value> {
    require_no_sidecars(base)?;
    let workspace = Builder::new()
        .prefix(PREFIX)
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(base)?;
    private::directory(workspace.path())?;
    let target_path = workspace.path().join(target.filename());
    let snapshot = Snapshot::open(base, active.kind())?;
    stage(&snapshot.db, target, &target_path)?;
    let (source_guard, source_digest) = snapshot.reserve_source(base)?;
    private::sync_dir(workspace.path())?;
    private::sync_dir(base)?;
    let migration = Migration {
        target,
        workspace: workspace
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .context("Invalid storage migration workspace")?
            .to_owned(),
        staged_digest: private::seal(&target_path, limit(target))?,
        source_digest,
    };
    let backup = migration.backup(base);
    // Recovery depends on the staged file once the pending marker is published.
    let workspace = workspace.keep();
    let pending = save_marker(base, active.marker(), &migration)?;
    migration.finish(base, &pending)?;
    drop(source_guard);
    if backup.is_none() {
        let _ = fs::remove_dir(workspace);
    }
    Ok(report(target, backup))
}

impl Migration {
    fn backup(&self, base: &Path) -> Option<PathBuf> {
        self.source_digest.as_ref().map(|_| {
            base.join(&self.workspace)
                .join(self.target.other().filename())
        })
    }

    fn finish(&self, base: &Path, expected: &[u8]) -> Result<Vec<u8>> {
        ensure!(
            self.workspace.strip_prefix(PREFIX).is_some_and(|name| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|character| character.is_ascii_alphanumeric())
            }),
            "Invalid storage migration workspace"
        );
        let workspace = base.join(&self.workspace);
        private::directory(&workspace)?;
        require_no_sidecars(base)?;
        let staged = workspace.join(self.target.filename());
        let output = base.join(self.target.filename());
        let stage_exists = private::exists(&staged)?;
        ensure!(
            stage_exists != private::exists(&output)?,
            "The storage migration target is ambiguous"
        );
        verify_seal(
            self.target,
            if stage_exists { &staged } else { &output },
            &self.staged_digest,
        )?;
        self.back_up_source(base, &workspace, stage_exists)?;
        if stage_exists {
            private::move_file(&staged, &output)?;
        }
        save_marker(base, Some(expected), &self.target)
    }

    fn back_up_source(&self, base: &Path, workspace: &Path, stage_exists: bool) -> Result<()> {
        let source = self.target.other();
        let original = base.join(source.filename());
        let backup = workspace.join(source.filename());
        let original_exists = private::exists(&original)?;
        let backup_exists = private::exists(&backup)?;
        let Some(digest) = &self.source_digest else {
            ensure!(
                !original_exists && !backup_exists,
                "Unexpected ledger appeared during initialization"
            );
            return Ok(());
        };
        ensure!(
            original_exists != backup_exists && (stage_exists || !original_exists),
            "The storage migration source is ambiguous"
        );
        if original_exists {
            verify_seal(source, &original, digest)?;
            private::move_file(&original, &backup)?;
        } else {
            verify_seal(source, &backup, digest)?;
        }
        Ok(())
    }
}

enum Origin {
    Fresh,
    Markdown(String),
    Sqlite { seal: String, wal: bool },
}

struct Snapshot {
    db: Connection,
    origin: Origin,
}

impl Snapshot {
    fn open(base: &Path, source: Option<Storage>) -> Result<Self> {
        match source {
            None => Ok(Self {
                db: sqlite::memory()?,
                origin: Origin::Fresh,
            }),
            Some(Storage::Markdown) => {
                let (db, contents) = markdown::open(&base.join(Storage::Markdown.filename()))?;
                Ok(Self {
                    db,
                    origin: Origin::Markdown(crate::files::digest(&contents)),
                })
            }
            Some(Storage::Sqlite) => {
                let path = base.join(Storage::Sqlite.filename());
                let db = sqlite::open(&path)?;
                db.execute_batch("BEGIN IMMEDIATE;")
                    .context("Reserve the SQLite ledger for migration")?;
                let mode: String = db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
                let check: String = db.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
                ensure!(
                    check == "ok",
                    "The SQLite ledger failed its integrity check"
                );
                let seal = private::seal(&path, SQLITE_MIGRATION_LIMIT)?;
                Ok(Self {
                    db,
                    origin: Origin::Sqlite {
                        seal,
                        wal: mode == "wal",
                    },
                })
            }
        }
    }

    fn reserve_source(self, base: &Path) -> Result<(Option<Connection>, Option<String>)> {
        match self.origin {
            Origin::Fresh => Ok((None, None)),
            Origin::Markdown(seal) => Ok((None, Some(seal))),
            Origin::Sqlite { seal, wal: false } => Ok((Some(self.db), Some(seal))),
            Origin::Sqlite { seal, wal: true } => {
                // The final WAL handle releases the sidecars opened by the migration snapshot.
                self.db
                    .close()
                    .map_err(|(_, error)| error)
                    .context("Close the SQLite snapshot")?;
                require_no_sidecars(base)?;
                verify_seal(
                    Storage::Sqlite,
                    &base.join(Storage::Sqlite.filename()),
                    &seal,
                )?;
                Ok((None, Some(seal)))
            }
        }
    }
}

fn stage(source: &Connection, target: Storage, path: &Path) -> Result<()> {
    match target {
        Storage::Markdown => {
            private::replace(path, None, &markdown::render(source)?, markdown::LIMIT)?;
            markdown::open(path)?;
        }
        Storage::Sqlite => {
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            let mut db = sqlite::new(path)?;
            let tx = db.transaction()?;
            schema::copy(source, &tx)?;
            tx.commit()?;
            db.close().map_err(|(_, error)| error)?;
            file.sync_all()?;
        }
    }
    Ok(())
}

fn discover(base: &Path) -> Result<Active> {
    let sqlite = private::exists(&base.join(Storage::Sqlite.filename()))?;
    ensure!(
        !private::exists(&base.join(Storage::Markdown.filename()))?,
        "The Markdown ledger has no storage configuration"
    );
    Ok(if sqlite {
        Active::LegacySqlite
    } else {
        Active::Uninitialized
    })
}

fn verify_selection(base: &Path, kind: Storage) -> Result<()> {
    ensure!(
        private::exists(&base.join(kind.filename()))?,
        "The selected ledger is missing"
    );
    ensure!(
        !private::exists(&base.join(kind.other().filename()))?,
        "Both ledgers exist in the active state directory"
    );
    Ok(())
}

fn marker(base: &Path) -> Result<Option<(Selection, Vec<u8>)>> {
    let Some(bytes) = private::read(&base.join(MARKER), MARKER_LIMIT)? else {
        return Ok(None);
    };
    let selection = serde_json::from_slice(&bytes).context("Invalid storage configuration")?;
    Ok(Some((selection, bytes)))
}

fn save_marker(
    base: &Path,
    expected: Option<&[u8]>,
    selection: &impl Serialize,
) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(selection)?;
    bytes.push(b'\n');
    private::replace(&base.join(MARKER), expected, &bytes, MARKER_LIMIT)?;
    Ok(bytes)
}

fn limit(kind: Storage) -> u64 {
    match kind {
        Storage::Sqlite => SQLITE_MIGRATION_LIMIT,
        Storage::Markdown => markdown::LIMIT,
    }
}

fn verify_seal(kind: Storage, path: &Path, digest: &str) -> Result<()> {
    ensure!(
        private::seal(path, limit(kind))? == digest,
        "A storage migration file changed at {}",
        path.display()
    );
    Ok(())
}

fn require_no_sidecars(base: &Path) -> Result<()> {
    ensure!(
        !sqlite::sidecars(base)?,
        "The SQLite ledger still has sidecars"
    );
    Ok(())
}

fn report(target: Storage, backup: Option<PathBuf>) -> Value {
    json!({"storage": target, "changed": true, "backup": backup})
}
