use super::owned;
use anyhow::{Context, Result, bail, ensure};
use digest_io::IoWrapper;
use rustix::fs::OFlags;
use sha2::{Digest, Sha256};
use std::{
    fs::{DirBuilder, File, Metadata, OpenOptions, Permissions, TryLockError},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

pub(super) fn state(base: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(base)?;
    directory(base)
}

pub(super) fn directory(path: &Path) -> Result<()> {
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_dir() && owned(&metadata) && metadata.mode() & 0o077 == 0,
        "Use a private state directory owned by this account (0700)"
    );
    Ok(())
}

fn validate(metadata: &Metadata, path: &Path) -> Result<()> {
    ensure!(
        metadata.is_file()
            && owned(metadata)
            && metadata.nlink() == 1
            && metadata.mode() & 0o077 == 0,
        "Use a private file owned by this account (0600) at {}",
        path.display()
    );
    Ok(())
}

pub(super) fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(metadata) => {
            validate(&metadata, path)?;
            Ok(true)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .mode(0o600)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    options
}

pub(super) fn file(path: &Path) -> Result<Option<File>> {
    let file = match options().open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Open state file at {}", path.display()));
        }
    };
    validate(&file.metadata()?, path)?;
    Ok(Some(file))
}

pub(super) fn lock(base: &Path) -> Result<File> {
    let path = base.join("storage.lock");
    let file = options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    validate(&file.metadata()?, &path)?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_millis(2500) => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => bail!("The state directory is busy"),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    let current = path.symlink_metadata()?;
    let locked = file.metadata()?;
    validate(&current, &path)?;
    validate(&locked, &path)?;
    ensure!(
        current.ino() == locked.ino() && current.dev() == locked.dev(),
        "The storage lock was replaced"
    );
    Ok(file)
}

pub(super) fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let Some(file) = file(path)? else {
        return Ok(None);
    };
    ensure!(
        file.metadata()?.len() <= limit,
        "State file exceeds its size limit"
    );
    let mut bytes = Vec::new();
    let maximum = limit
        .checked_add(1)
        .context("Invalid state file size limit")?;
    file.take(maximum)
        .read_to_end(&mut bytes)
        .with_context(|| format!("Read state file at {}", path.display()))?;
    ensure!(
        bytes.len() as u64 <= limit,
        "State file exceeds its size limit"
    );
    Ok(Some(bytes))
}

pub(super) fn seal(path: &Path, limit: u64) -> Result<String> {
    let file = file(path)?.context("A migration file is missing")?;
    ensure!(
        file.metadata()?.len() <= limit,
        "State file exceeds its size limit"
    );
    let mut hash = IoWrapper(Sha256::new());
    let maximum = limit
        .checked_add(1)
        .context("Invalid migration file size limit")?;
    let length = io::copy(&mut file.take(maximum), &mut hash)
        .with_context(|| format!("Read migration file at {}", path.display()))?;
    ensure!(length <= limit, "State file exceeds its size limit");
    Ok(hex::encode(hash.0.finalize()))
}

pub(super) fn replace(
    path: &Path,
    expected: Option<&[u8]>,
    bytes: &[u8],
    limit: u64,
) -> Result<()> {
    if persist(path, expected, bytes, limit)? {
        sync_dir(path.parent().context("State file has no parent")?)?;
    }
    Ok(())
}

pub(super) fn persist(
    path: &Path,
    expected: Option<&[u8]>,
    bytes: &[u8],
    limit: u64,
) -> Result<bool> {
    ensure!(
        u64::try_from(bytes.len()).is_ok_and(|length| length <= limit),
        "State file exceeds its size limit"
    );
    if expected == Some(bytes) {
        return Ok(false);
    }
    let parent = path.parent().context("State file has no parent")?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary
        .as_file()
        .set_permissions(Permissions::from_mode(0o600))?;
    temporary
        .write_all(bytes)
        .with_context(|| format!("Stage state file at {}", path.display()))?;
    temporary
        .as_file()
        .sync_all()
        .with_context(|| format!("Sync staged state file at {}", path.display()))?;
    ensure!(
        read(path, limit)?.as_deref() == expected,
        "State file changed during the update at {}",
        path.display()
    );
    if expected.is_some() {
        temporary.persist(path)?;
    } else {
        temporary.persist_noclobber(path)?;
    }
    Ok(true)
}

pub(super) fn move_file(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "redox"))]
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        source,
        rustix::fs::CWD,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    #[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "redox")))]
    {
        ensure!(!exists(destination)?, "A migration file already exists");
        std::fs::rename(source, destination)?;
    }
    sync_dir(source.parent().context("State file has no parent")?)?;
    sync_dir(destination.parent().context("State file has no parent")?)
}

pub(super) fn sync_dir(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()?;
    Ok(())
}
