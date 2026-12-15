use super::{Destination, Entries};
use crate::{
    catalog,
    files::{Changes, Edit, read},
    limit,
};
use anyhow::{Context, Result, ensure};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const MAX_DOCUMENT_BYTES: u64 = 256 * 1024;
pub(super) const MAX_ENTRIES: u64 = 128;
pub(super) const BEGIN: &str = "## Approved Delta v1";
const END: &str = "## End Approved Delta";

pub(super) fn allowed(destination: &Destination, key: &str, value: &str) -> bool {
    let eligible = catalog::fact(key)
        || !matches!(destination, Destination::Gbrain { .. })
            && (catalog::TOPICS.contains(&key)
                || matches!(
                    key,
                    "language"
                        | "scripts"
                        | "commit-limit"
                        | "dashes"
                        | "emoji"
                        | "plain-prose"
                        | "concise"
                        | "commit-format"
                        | "commit-body"
                        | "semicolons"
                        | "code-comments"
                        | "comments-english"
                        | "commits-english"
                )
                || key.starts_with("term:"));
    eligible && catalog::display_text(key, value).is_ok()
}

pub(super) fn render(entries: &Entries) -> String {
    let mut text = format!("{BEGIN}\n\n");
    for (key, value) in entries {
        text.push_str(&format!("- {key} = {value}\n"));
    }
    text.push_str(&format!("\n{END}\n"));
    text
}

pub(super) struct Document {
    pub entries: Entries,
    pub empty: bool,
    pub original: String,
    pub revision: String,
    start: usize,
    end: usize,
}

impl Document {
    pub fn parse(destination: &Destination, text: String, revision: String) -> Result<Self> {
        limit::bytes("Memory document", text.len(), MAX_DOCUMENT_BYTES)?;
        let page = matches!(destination, Destination::Gbrain { .. });
        let empty = text.trim().is_empty();
        if empty && !page {
            return Ok(Self {
                entries: Entries::new(),
                empty: true,
                start: 0,
                end: text.len(),
                original: text,
                revision,
            });
        }
        let (prefix, rest) = text
            .split_once(BEGIN)
            .context("This document has no Approved Delta section")?;
        let (section, suffix) = rest.split_once(END).context("Incomplete memory section")?;
        ensure!(
            text.matches(BEGIN).count() == 1
                && text.matches(END).count() == 1
                && (prefix.is_empty() || prefix.ends_with('\n'))
                && section.starts_with(['\r', '\n'])
                && section.ends_with('\n')
                && (suffix.is_empty() || suffix.starts_with(['\r', '\n'])),
            "Expected exactly one delimited memory section"
        );
        ensure!(
            page || (prefix.trim().is_empty() && suffix.trim().is_empty()),
            "Choose a dedicated memory document"
        );
        let mut entries = Entries::new();
        for row in section.lines().filter(|line| !line.trim().is_empty()) {
            let (key, value) = row
                .strip_prefix("- ")
                .and_then(|s| s.split_once(" = "))
                .context("Invalid memory row")?;
            ensure!(
                allowed(destination, key, value)
                    && !value.chars().any(char::is_control)
                    && !key.chars().any(char::is_control)
                    && entries.insert(key.to_owned(), value.to_owned()).is_none(),
                "Unsupported or duplicate memory entry"
            );
        }
        limit::bound("Memory document", entries.len(), MAX_ENTRIES, "entries")?;
        Ok(Self {
            entries,
            empty,
            start: prefix.len(),
            end: text.len() - suffix.len(),
            original: text,
            revision,
        })
    }

    pub fn same_notes(&self, other: &Self) -> bool {
        fn body(text: &str) -> &str {
            let trimmed = text.trim();
            let Some(front) = trimmed.strip_prefix("---\n") else {
                return trimmed;
            };
            front
                .split_once("\n---\n")
                .map_or(trimmed, |(_, rest)| rest.trim())
        }
        body(&self.original[..self.start]) == body(&other.original[..other.start])
            && self.original[self.end..].trim() == other.original[other.end..].trim()
    }

    pub fn with(&self, values: &Entries) -> Result<String> {
        limit::bound("Memory document", values.len(), MAX_ENTRIES, "entries")?;
        let part = render(values);
        let mut text = self.original.clone();
        text.replace_range(self.start..self.end, part.trim_end());
        if !text.ends_with('\n') {
            text.push('\n');
        }
        limit::bytes("Memory document", text.len(), MAX_DOCUMENT_BYTES)?;
        Ok(text)
    }
}

pub(super) fn file_path(file: &Path, base: &Path) -> Result<PathBuf> {
    ensure!(
        file.is_absolute() && file.extension().is_some_and(|ext| ext == "md"),
        "Choose an absolute path ending in .md"
    );
    let parent = file
        .parent()
        .context("Choose a file in an existing directory")?
        .canonicalize()?;
    let p = parent.join(file.file_name().context("Missing document name")?);
    ensure!(
        !p.starts_with(base.canonicalize()?),
        "Keep the shared document outside the private state directory"
    );
    Ok(p)
}

pub(super) fn read_file(file: &Path) -> Result<Option<Vec<u8>>> {
    ensure!(
        file.parent()
            .is_some_and(|dir| dir.canonicalize().as_deref().is_ok_and(|p| p == dir)),
        "The document directory moved"
    );
    if let Ok(meta) = file.symlink_metadata() {
        limit::bytes(
            "Memory document",
            usize::try_from(meta.len())?,
            MAX_DOCUMENT_BYTES,
        )?;
    }
    let data = read(file)?;
    if data.is_some() {
        ensure!(
            file.symlink_metadata()?.mode() & 0o077 == 0,
            "The memory document must be private (0600)"
        );
    }
    Ok(data)
}

pub(super) fn save_file(path: &Path, previous: &Document, data: &str) -> Result<()> {
    let bytes = read_file(path)?;
    ensure!(
        bytes.as_deref()
            == if previous.revision == "absent" {
                None
            } else {
                Some(previous.original.as_bytes())
            },
        "The memory document changed during sync"
    );
    let mut edits = Changes::default();
    edits.apply(Edit::new(
        path.to_owned(),
        bytes,
        Some(data.as_bytes().to_vec()),
        Some(0o600),
    )?)?;
    std::fs::File::open(path.parent().context("Missing document folder")?)?.sync_all()?;
    edits.finish();
    Ok(())
}

pub(super) fn guard(file: &Path) -> Result<std::fs::File> {
    use std::{
        fs::OpenOptions,
        fs::TryLockError,
        os::unix::fs::OpenOptionsExt,
        time::{Duration, Instant},
    };
    let parent = file.parent().context("Expected a document folder")?;
    let lock = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::DIRECTORY).bits() as i32)
        .open(parent)?;
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_millis(1500) => {
                std::thread::sleep(Duration::from_millis(12))
            }
            Err(e) => {
                return Err(e)
                    .context("The memory folder is busy or does not support file locking");
            }
        }
    }
}

pub(super) fn directory_path(path: &Path, base: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && !path.is_symlink(),
        "Choose an absolute path to a real bot memory directory"
    );
    let mut root = Path::new("/");
    if cfg!(target_os = "macos") {
        // macOS exposes both temporary roots as system aliases.
        for (alias, expected) in [("/tmp", "private/tmp"), ("/var", "private/var")] {
            let alias = Path::new(alias);
            if path.starts_with(alias) && alias.read_link().is_ok_and(|p| p == Path::new(expected))
            {
                root = alias;
            }
        }
    }
    ensure!(
        crate::files::confined(root, path),
        "Choose a direct path without linked subdirectories"
    );
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_dir() && crate::store::owned(&info) && info.mode() & 0o022 == 0,
        "Choose a bot directory you own that others cannot edit"
    );
    let canonical = path.canonicalize()?;
    let state = base.canonicalize()?;
    ensure!(
        canonical.parent().is_some()
            && canonical != crate::store::user_home()?.canonicalize()?
            && !canonical.starts_with(&state)
            && !state.starts_with(&canonical),
        "Use a dedicated folder outside the state directory and home root"
    );
    Ok(())
}
