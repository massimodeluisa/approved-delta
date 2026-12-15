use super::{Host, SCAN_TIME, Scan, timestamp};
use crate::{
    config::env_dir,
    files::confined,
    hooks::{flag, nested},
    store::owned,
};
use anyhow::{Context, Result, ensure};
use rustix::fs::OFlags;
use ruzstd::decoding::StreamingDecoder;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Take},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

const RECORD_BYTES: u64 = 1024 * 1024;
const ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const HOST_BYTES: u64 = 256 * 1024 * 1024;
const DIRECTORY_ENTRIES: usize = 32_768;
const ARCHIVES: usize = 4096;
const FRAMES: usize = 256;
const SESSION_LOOKUPS: usize = 4096;

struct Archives {
    started: Instant,
    remaining: usize,
    limited: bool,
    items: BTreeSet<(SystemTime, PathBuf)>,
}

impl Archives {
    fn new(started: Instant) -> Self {
        Self {
            started,
            remaining: DIRECTORY_ENTRIES,
            limited: false,
            items: BTreeSet::new(),
        }
    }

    fn insert(&mut self, path: PathBuf, modified: SystemTime) {
        self.items.insert((modified, path));
        if self.items.len() > ARCHIVES {
            self.items.pop_first();
            self.limited = true;
        }
    }
}

fn collect(path: &Path, depth: u8, host: Host, archives: &mut Archives) -> Result<()> {
    if path.is_symlink() || !path.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        if archives.remaining == 0 || archives.started.elapsed() >= SCAN_TIME {
            archives.limited = true;
            break;
        }
        archives.remaining -= 1;
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && depth > 0 {
            collect(&entry.path(), depth - 1, host, archives)?;
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if match host {
            Host::Claude => depth == 0 && name.ends_with(".jsonl"),
            Host::Grok => depth == 0 && name == "prompt_history.jsonl",
            Host::Codex => name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"),
            Host::Opencode | Host::Cursor | Host::Gemini | Host::Copilot => false,
        } {
            let modified = entry
                .metadata()?
                .modified()
                .unwrap_or(SystemTime::UNIX_EPOCH);
            archives.insert(entry.path(), modified);
        }
    }
    Ok(())
}

pub(super) fn scan(scan: &mut Scan<'_>) -> Result<()> {
    let mut archives = Archives::new(scan.started);
    let mut visit = |base: &Path, name: &str, depth: u8| -> Result<()> {
        let path = base.join(name);
        if scan.host == Host::Claude && path.is_dir() {
            // A personal dotfile manager can link the host's projects directory.
            let resolved = path.canonicalize()?;
            if owned(&resolved.metadata()?)
                && resolved.starts_with(scan.root)
                && resolved != scan.root
            {
                collect(&resolved, depth, scan.host, &mut archives)?;
            }
        } else if !base.is_symlink() && confined(base, &path) {
            collect(&path, depth, scan.host, &mut archives)?;
        }
        Ok(())
    };
    match scan.host {
        Host::Claude => visit(
            &env_dir("CLAUDE_CONFIG_DIR", scan.root.join(".claude")),
            "projects",
            1,
        )?,
        Host::Codex => {
            let home = env_dir("CODEX_HOME", scan.root.join(".codex"));
            for dir in ["sessions", "archived_sessions"] {
                visit(&home, dir, 8)?;
            }
        }
        Host::Grok => visit(&scan.root.join(".grok"), "sessions", 1)?,
        Host::Opencode | Host::Cursor | Host::Gemini | Host::Copilot => return Ok(()),
    }
    if archives.limited {
        scan.limited();
    }
    let mut remaining = HOST_BYTES;
    for (_, path) in archives.items.into_iter().rev() {
        if remaining == 0 || scan.full() {
            scan.limited();
            break;
        }
        if scan_file(scan, &path, &mut remaining).is_err() {
            scan.count("unreadable");
        }
    }
    Ok(())
}

fn open_owned(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && owned(&meta) && meta.nlink() == 1,
        "Use regular history files owned by this account without hard links"
    );
    Ok(file)
}

fn scan_file(scan: &mut Scan<'_>, path: &Path, total_remaining: &mut u64) -> Result<()> {
    let file = open_owned(path)?;
    let size = file.metadata()?.len();
    if size > ARCHIVE_BYTES {
        scan.count("oversize_files");
        scan.limited();
        return Ok(());
    }
    scan.count("files");
    let mut state = State::default();
    let mut src = BufReader::with_capacity(64 * 1024, file.take(size));
    let budget = ARCHIVE_BYTES.min(*total_remaining);
    let mut remaining = budget;
    let result = if path.extension().is_some_and(|ext| ext == "zst") {
        compressed(scan, path, &mut state, &mut src, &mut remaining)
    } else {
        read_records(scan, path, &mut state, src, &mut remaining)
    };
    *total_remaining -= budget - remaining;
    if remaining == 0 || scan.full() {
        scan.limited();
    }
    result
}

fn compressed(
    scan: &mut Scan<'_>,
    path: &Path,
    state: &mut State,
    src: &mut impl BufRead,
    remaining: &mut u64,
) -> Result<()> {
    for _ in 0..FRAMES {
        if *remaining == 0 || scan.full() || src.fill_buf()?.is_empty() {
            return Ok(());
        }
        let decoder = StreamingDecoder::new_with_max_window_size(&mut *src, ARCHIVE_BYTES)
            .map_err(|error| anyhow::anyhow!("Invalid compressed history: {error}"))?;
        read_records(scan, path, state, BufReader::new(decoder), remaining)?;
    }
    if !src.fill_buf()?.is_empty() {
        scan.limited();
    }
    Ok(())
}

fn read_records(
    scan: &mut Scan<'_>,
    path: &Path,
    state: &mut State,
    reader: impl BufRead,
    remaining: &mut u64,
) -> Result<()> {
    let mut limited = reader.take(*remaining);
    let result = records(scan, path, state, &mut limited);
    *remaining = limited.limit();
    result
}

fn records(
    scan: &mut Scan<'_>,
    path: &Path,
    state: &mut State,
    reader: &mut Take<impl BufRead>,
) -> Result<()> {
    let mut line = Vec::with_capacity(4096);
    while !scan.full() {
        line.clear();
        let size = reader
            .by_ref()
            .take(RECORD_BYTES + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        if size as u64 > RECORD_BYTES {
            if !line.ends_with(b"\n") {
                reader.skip_until(b'\n')?;
            }
            scan.count("oversize_records");
            continue;
        }
        if reader.limit() == 0 && !line.ends_with(b"\n") {
            break;
        }
        let header = &line[..line.len().min(1400)];
        if ![
            "\"user\"",
            "\"session_meta\"",
            "\"turn_context\"",
            "\"prompt\"",
        ]
        .iter()
        .any(|marker| {
            header
                .windows(marker.len())
                .any(|window| window == marker.as_bytes())
        }) {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            scan.count("invalid_records");
            continue;
        };
        match scan.host {
            Host::Claude => claude(scan, path, &row),
            Host::Codex => state.codex(scan, &row),
            Host::Grok => state.grok(scan, path, &row),
            Host::Opencode | Host::Cursor | Host::Gemini | Host::Copilot => {}
        }
    }
    Ok(())
}

fn one<'a>(content: &'a Value, kind: &str) -> Option<&'a str> {
    if content.is_string() {
        return content.as_str();
    }
    let [part] = content.as_array()?.as_slice() else {
        return None;
    };
    if part["type"] != kind || flag(part, "synthetic") || flag(part, "ignored") {
        return None;
    }
    part["text"].as_str()
}
fn claude(scan: &mut Scan<'_>, path: &Path, row: &Value) {
    if row["type"] != "user"
        || nested(row)
        || flag(row, "toolUseResult")
        || !matches!(
            row["promptSource"].as_str(),
            None | Some("typed" | "queued" | "user")
        )
        || !matches!(row["turnOrigin"].as_str(), None | Some("human"))
        || row["message"]["role"] != "user"
    {
        return;
    }
    let session = row["sessionId"]
        .as_str()
        .or_else(|| path.file_stem()?.to_str());
    scan.accept(
        row["cwd"].as_str(),
        session,
        timestamp(&row["timestamp"]),
        one(&row["message"]["content"], "text"),
    )
}
#[derive(Default)]
struct State {
    cwd: Option<String>,
    sid: Option<String>,
    allowed: bool,
    locations: HashMap<String, Option<String>>,
}
impl State {
    fn codex(&mut self, scan: &mut Scan<'_>, row: &Value) {
        let p = &row["payload"];
        match row["type"].as_str() {
            Some("session_meta") => {
                self.cwd = p["cwd"].as_str().map(str::to_owned);
                self.sid = p["id"]
                    .as_str()
                    .or_else(|| p["session_id"].as_str())
                    .map(str::to_owned);
                let source = p["source"].to_string().to_lowercase().replace('_', "");
                self.allowed = !source.contains("subagent")
                    && source != "\"exec\""
                    && !flag(p, "forked_from_id")
                    && !nested(p);
            }
            Some("turn_context") => {
                if let Some(cwd) = p["cwd"].as_str() {
                    self.cwd = Some(cwd.to_owned())
                }
            }
            Some("response_item")
                if self.allowed && p["type"] == "message" && p["role"] == "user" && !nested(p) =>
            {
                scan.accept(
                    self.cwd.as_deref(),
                    self.sid.as_deref(),
                    timestamp(&row["timestamp"]),
                    one(&p["content"], "input_text"),
                )
            }
            _ => {}
        }
    }
    fn grok(&mut self, scan: &mut Scan<'_>, path: &Path, row: &Value) {
        let Some(sid) = row["session_id"]
            .as_str()
            .filter(|s| rx!(r"^[a-zA-Z0-9_-]{1,110}$").is_match(s))
        else {
            return;
        };
        if flag(row, "is_bash") || nested(row) {
            return;
        }
        if self.locations.len() >= SESSION_LOOKUPS && !self.locations.contains_key(sid) {
            scan.limited();
            return;
        }
        let location =
            self.locations
                .entry(sid.to_owned())
                .or_insert_with(|| match location(path, sid) {
                    Ok(dir) => dir,
                    Err(_) => {
                        scan.count("unresolved_sessions");
                        None
                    }
                });
        scan.accept(
            location.as_deref(),
            Some(sid),
            timestamp(&row["timestamp"]),
            row["prompt"].as_str(),
        )
    }
}
fn location(path: &Path, id: &str) -> Result<Option<String>> {
    let base = path.parent().context("Missing session directory")?;
    let summary = base.join(id).join("summary.json");
    ensure!(confined(base, &summary), "Unexpected session summary path");
    let file = open_owned(&summary)?;
    let mut bytes = Vec::new();
    file.take(RECORD_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= RECORD_BYTES,
        "Session summary is too large"
    );
    let data: Value = serde_json::from_slice(&bytes)?;
    if data["session_kind"]
        .to_string()
        .to_lowercase()
        .contains("subagent")
        || flag(&data, "is_subagent")
        || flag(&data, "isSubagent")
    {
        return Ok(None);
    }
    Ok(data["info"]["cwd"]
        .as_str()
        .or_else(|| data["git_root_dir"].as_str())
        .map(str::to_owned))
}
