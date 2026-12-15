use crate::store::owned;
use anyhow::{Context, Result, ensure};
use rustix::fs::OFlags;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, DirBuilder, OpenOptions, Permissions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const RUNTIME_LIMIT: u64 = 128 * 1024 * 1024;
const DOCUMENT_LIMIT: u64 = 16 * 1024 * 1024;

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("Open {}", path.display())),
    };
    let meta = file.metadata()?;
    ensure!(
        owned(&meta) && meta.is_file() && meta.nlink() == 1,
        "Refusing a shared or unowned file at {}",
        path.display()
    );
    let limit = if path.file_name().is_some_and(|s| s == "approved-delta") {
        RUNTIME_LIMIT
    } else {
        DOCUMENT_LIMIT
    };
    ensure!(meta.len() <= limit, "File is too large to update");
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .with_context(|| format!("Read {}", path.display()))?;
    ensure!(
        u64::try_from(bytes.len())? <= limit,
        "File is too large to update"
    );
    Ok(Some(bytes))
}

fn replace(path: &Path, before: Option<&[u8]>, after: Option<&[u8]>, mode: u32) -> Result<()> {
    if before == after {
        return Ok(());
    }
    let parent = path.parent().context("Choose a file inside a directory")?;
    if let Some(data) = after {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(data)?;
        temp.as_file()
            .set_permissions(Permissions::from_mode(mode & 0o777))?;
        temp.as_file().sync_all()?;
        ensure!(
            read(path)?.as_deref() == before,
            "{} changed during the update",
            path.display()
        );
        if before.is_none() {
            temp.persist_noclobber(path)?;
        } else {
            temp.persist(path)?;
        }
    } else {
        ensure!(
            read(path)?.as_deref() == before,
            "{} changed during the update",
            path.display()
        );
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(crate) struct Edit {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
    before_mode: u32,
    after_mode: u32,
}
impl Edit {
    pub(crate) fn new(
        path: PathBuf,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
        force_mode: Option<u32>,
    ) -> Result<Self> {
        let before_mode = if before.is_some() {
            path.symlink_metadata()?.mode() & 0o777
        } else {
            0o600
        };
        Ok(Self {
            path,
            before,
            after,
            before_mode,
            after_mode: force_mode.unwrap_or(before_mode),
        })
    }
    pub(crate) fn changed(&self) -> bool {
        self.before != self.after
    }
}
#[derive(Default)]
pub(crate) struct Changes {
    applied: Vec<Edit>,
}
impl Changes {
    pub(crate) fn apply(&mut self, edit: Edit) -> Result<()> {
        if edit.changed() {
            replace(
                &edit.path,
                edit.before.as_deref(),
                edit.after.as_deref(),
                edit.after_mode,
            )?;
            self.applied.push(edit);
        }
        Ok(())
    }
    pub(crate) fn finish(mut self) {
        self.applied.clear();
    }
    pub(crate) fn absorb(&mut self, mut changes: Self) {
        self.applied.append(&mut changes.applied);
    }
}
impl Drop for Changes {
    fn drop(&mut self) {
        for edit in self.applied.iter().rev() {
            // A concurrent edit takes priority over restoring our snapshot.
            let _ = replace(
                &edit.path,
                edit.after.as_deref(),
                edit.before.as_deref(),
                edit.before_mode,
            );
        }
    }
}
pub(crate) fn confined(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    let mut p = root.to_owned();
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else {
            return false;
        };
        p.push(name);
        if p.is_symlink() {
            return false;
        }
    }
    true
}
