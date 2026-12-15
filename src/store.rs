mod markdown;
mod migration;
mod private;
mod schema;
mod sqlite;

pub(crate) use migration::{initialized, set_storage, storage};

use crate::files::Changes;
use anyhow::{Context, Result, ensure};
use blake2::{Blake2s, Digest, digest::consts::U16};
use migration::Active;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const GLOBAL: &str = "*";
pub(crate) fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
pub(crate) fn user_home() -> Result<PathBuf> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .context("No home directory is set")?;
    ensure!(
        home.is_absolute() && home.is_dir(),
        "Invalid home directory"
    );
    Ok(home)
}
pub(crate) fn state_path(override_path: Option<PathBuf>) -> Result<PathBuf> {
    let path = match override_path.or_else(|| {
        env::var_os("APPROVED_DELTA_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    }) {
        Some(p) if p.starts_with("~") => user_home()?.join(p.strip_prefix("~")?),
        Some(p) => std::path::absolute(p)?,
        None => user_home()?.join(".local/state/approved-delta"),
    };
    ensure!(
        path.to_str()
            .is_some_and(|s| !s.chars().any(char::is_control)),
        "Unsupported state path"
    );
    Ok(path)
}
pub(crate) fn project(cwd: &Path) -> Result<PathBuf> {
    let path = cwd
        .canonicalize()
        .context("The project directory is missing")?;
    ensure!(path.is_dir(), "Choose a directory");
    Ok(path
        .ancestors()
        .find(|p| p.join(".git").exists())
        .unwrap_or(&path)
        .to_owned())
}
pub(crate) fn fingerprint(parts: impl Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(&parts)?;
    Ok(format!("{:x}", Blake2s::<U16>::digest(&bytes)))
}
pub(crate) fn scope(dir: &Path) -> Result<String> {
    fingerprint(("root", project(dir)?))
}
pub(crate) fn owned(meta: &fs::Metadata) -> bool {
    meta.uid() == rustix::process::getuid().as_raw()
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Storage {
    Sqlite,
    Markdown,
}

impl Storage {
    fn filename(self) -> &'static str {
        match self {
            Self::Sqlite => "memory.sqlite3",
            Self::Markdown => "memory.md",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Sqlite => Self::Markdown,
            Self::Markdown => Self::Sqlite,
        }
    }
}

pub(crate) fn ephemeral() -> Result<Connection> {
    sqlite::memory()
}

fn open_active(base: &Path, active: Active) -> Result<(Connection, Option<Vec<u8>>)> {
    match active {
        Active::Uninitialized => {
            let db = sqlite::create_default(base)?;
            migration::select_sqlite(base)?;
            Ok((db, None))
        }
        Active::LegacySqlite => {
            let db = sqlite::open(&base.join(Storage::Sqlite.filename()))?;
            migration::select_sqlite(base)?;
            Ok((db, None))
        }
        Active::Selected {
            kind: Storage::Sqlite,
            ..
        } => Ok((sqlite::open(&base.join(Storage::Sqlite.filename()))?, None)),
        Active::Selected {
            kind: Storage::Markdown,
            ..
        } => {
            ensure!(
                !sqlite::sidecars(base)?,
                "Unexpected SQLite sidecars in the state directory"
            );
            let (db, bytes) = markdown::open(&base.join(Storage::Markdown.filename()))?;
            Ok((db, Some(bytes)))
        }
    }
}

pub(crate) fn open(base: &Path) -> Result<Connection> {
    private::state(base)?;
    let base = base.canonicalize()?;
    let _lock = private::lock(&base)?;
    let (db, _) = open_active(&base, migration::active_locked(&base)?)?;
    db.execute_batch("PRAGMA query_only=ON; BEGIN; SELECT count(*) FROM sqlite_schema;")?;
    Ok(db)
}

pub(crate) fn transaction<T>(
    base: &Path,
    action: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    transaction_with_files(base, |db, _| action(db))
}

pub(crate) fn transaction_with_files<T>(
    base: &Path,
    action: impl FnOnce(&Connection, &mut Changes) -> Result<T>,
) -> Result<T> {
    private::state(base)?;
    let base = base.canonicalize()?;
    let _lock = private::lock(&base)?;
    let (mut db, original_markdown) = open_active(&base, migration::active_locked(&base)?)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changes = tx.total_changes();
    let mut files = Changes::default();
    let result = action(&tx, &mut files)?;
    tx.commit()?;
    let durability = if let Some(before) = original_markdown
        && db.total_changes() != changes
    {
        let bytes = markdown::render(&db)?;
        if private::persist(
            &base.join(Storage::Markdown.filename()),
            Some(&before),
            &bytes,
            markdown::LIMIT,
        )? {
            private::sync_dir(&base)
        } else {
            Ok(())
        }
    } else {
        Ok(())
    };
    // The ledger is visible after rename, even if syncing its directory failed.
    files.finish();
    durability?;
    Ok(result)
}

pub(crate) fn setting<T: DeserializeOwned>(db: &Connection, name: &str) -> Result<Option<T>> {
    let data: Option<String> = db
        .query_row("SELECT value FROM setting WHERE name=?1", [name], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(data.map(|s| serde_json::from_str(&s)).transpose()?)
}
pub(crate) fn configure(db: &Connection, name: &str, value: &impl Serialize) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO setting VALUES(?1,?2)",
        (name, serde_json::to_string(value)?),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Edit;

    #[test]
    fn ledger_conflict_restores_transaction_files_and_preserves_the_competing_edit() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().join("state");
        set_storage(&base, Storage::Markdown)?;
        let ledger = base.join(Storage::Markdown.filename());
        let rules = temp.path().join("rules.md");
        let original = b"Original rules";
        let edited = b"Concurrent ledger edit";
        fs::write(&rules, original)?;

        let result = transaction_with_files(&base, |db, files| {
            configure(db, "rule", &true)?;
            files.apply(Edit::new(
                rules.clone(),
                Some(original.to_vec()),
                Some(b"Proposed rules".to_vec()),
                None,
            )?)?;
            fs::write(&ledger, edited)?;
            Ok(())
        });

        assert!(result.is_err());
        assert_eq!(fs::read(&ledger)?, edited);
        assert_eq!(fs::read(&rules)?, original);
        Ok(())
    }
}
