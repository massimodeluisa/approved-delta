use crate::{
    files::{Changes, Edit, confined, digest, read},
    store::{
        configure, ephemeral, initialized, open, setting, storage, transaction_with_files,
        user_home,
    },
};
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{ErrorKind, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

mod optional;
pub(crate) use optional::COPILOT_EVENT;

pub(crate) const EVENTS: [&str; 2] = ["UserPromptSubmit", "Stop"];
pub(crate) const DEFAULT_HOSTS: [Host; 4] = [Host::Claude, Host::Codex, Host::Grok, Host::Opencode];
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, clap::ValueEnum, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Host {
    Claude,
    Codex,
    Grok,
    Opencode,
    Cursor,
    Gemini,
    Copilot,
}
impl Host {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Grok => "grok",
            Self::Opencode => "opencode",
            Self::Cursor => "cursor",
            Self::Gemini => "gemini",
            Self::Copilot => "copilot",
        }
    }
    pub(crate) fn dedicated(self) -> bool {
        matches!(self, Self::Grok | Self::Opencode | Self::Copilot)
    }
    pub(crate) fn optional(self) -> bool {
        matches!(self, Self::Cursor | Self::Gemini | Self::Copilot)
    }
    pub(crate) fn config(self, root: &Path, local: bool) -> Result<PathBuf> {
        let path = match self {
            Self::Claude => root.join(if local {
                ".claude/settings.local.json"
            } else {
                ".claude/settings.json"
            }),
            Self::Codex => if local {
                root.join(".codex")
            } else {
                env_dir("CODEX_HOME", root.join(".codex"))
            }
            .join("hooks.json"),
            Self::Grok => root.join(".grok/hooks/approved-delta.json"),
            Self::Opencode => if local {
                root.join(".opencode")
            } else {
                env_dir("XDG_CONFIG_HOME", root.join(".config")).join("opencode")
            }
            .join("plugins/approved-delta.js"),
            Self::Cursor | Self::Gemini | Self::Copilot => {
                return optional::path(self, root, local);
            }
        };
        if local {
            ensure!(
                confined(root, &path),
                "The hook must remain inside the project"
            )
        }
        if path.is_symlink() {
            ensure!(
                !local && !self.dedicated() && path.is_file(),
                "Refusing a linked hook file"
            );
            return Ok(path.canonicalize()?);
        }
        Ok(path)
    }

    pub(crate) fn installed_config(
        self,
        db: &Connection,
        root: &Path,
        local: bool,
    ) -> Result<PathBuf> {
        let path = self.config(root, local)?;
        if self.optional()
            && let Some(previous) = setting::<PathBuf>(db, &format!("path:{}", self.name()))?
        {
            ensure!(
                previous == path,
                "Restore the host's configuration directory from the original installation"
            );
        }
        Ok(path)
    }
}
pub(crate) fn env_dir(name: &str, default: PathBuf) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(default)
}
pub(crate) fn hosts(db: &Connection) -> Result<BTreeSet<Host>> {
    Ok(setting(db, "hosts")?.unwrap_or_default())
}
pub(crate) fn target(db: &Connection) -> Result<(PathBuf, bool)> {
    if let Some(target) = setting(db, "target")? {
        return Ok(target);
    }
    Ok((user_home()?.canonicalize()?, false))
}

fn quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', "'\"'\"'"))
    }
}

fn merge(data: Option<&[u8]>, cmd: &str, old: Option<&str>, remove: bool) -> Result<Vec<u8>> {
    let mut doc = data
        .map(optional::parse_json)
        .transpose()?
        .unwrap_or_else(|| json!({}));
    let original = doc.clone();
    let obj = doc
        .as_object_mut()
        .context("Expected a configuration object")?;
    let events = obj
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("Expected a hooks object")?;
    for event in EVENTS {
        let groups = events
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .context("Expected hook groups")?;
        let mut kept = Vec::with_capacity(groups.len() + 1);
        for mut group in groups.drain(..) {
            let fields = group.as_object().context("Invalid hook group")?.len();
            if let Some(entries) = group.get_mut("hooks") {
                let entries = entries.as_array_mut().context("Expected a hook list")?;
                let original_len = entries.len();
                entries.retain(|hook| {
                    !hook
                        .get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s == cmd || Some(s) == old)
                });
                if original_len > 0 && entries.is_empty() && fields == 1 {
                    continue;
                }
            }
            kept.push(group);
        }
        if !remove {
            kept.push(json!({"hooks":[{"type":"command","command":cmd,"timeout":5}]}))
        }
        if kept.is_empty() {
            events.remove(event);
        } else {
            *groups = kept;
        }
    }
    if events.is_empty() {
        obj.remove("hooks");
    }
    if let Some(bytes) = data
        && original == doc
    {
        return Ok(bytes.to_vec());
    }
    let mut out = serde_json::to_vec_pretty(&doc)?;
    out.push(b'\n');
    Ok(out)
}

#[derive(clap::Args)]
pub(crate) struct Install {
    /// Limit changes to these agents. Installation defaults to Claude, Codex, Grok, and OpenCode.
    #[arg(long,num_args=1..,value_enum)]
    pub hosts: Vec<Host>,
    /// Limit hook files to this test project. Use a separate state directory.
    #[arg(long)]
    pub project: Option<PathBuf>,
    /// Preview the files that would change.
    #[arg(long)]
    pub dry_run: bool,
}
pub(crate) fn chosen(list: &[Host]) -> BTreeSet<Host> {
    (if list.is_empty() {
        &DEFAULT_HOSTS
    } else {
        list
    })
    .iter()
    .copied()
    .collect()
}
struct Plan {
    host: Host,
    edit: Edit,
    command: String,
    hash: String,
    optional_file: Option<(PathBuf, bool)>,
}

fn preview_path(path: &Path) -> Result<PathBuf> {
    let mut suffix = Vec::new();
    for candidate in path.ancestors() {
        match candidate.canonicalize() {
            Ok(mut prefix) => {
                prefix.extend(suffix.into_iter().rev());
                return Ok(prefix);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                suffix.push(candidate.file_name().context("Choose a state directory")?);
            }
            Err(error) => return Err(error.into()),
        }
    }
    anyhow::bail!("Choose a state directory")
}

fn runtime_bytes() -> Result<Vec<u8>> {
    const MAX_RUNTIME: u64 = 128 * 1024 * 1024;
    let binary = fs::File::open(env::current_exe()?)?;
    let mut executable = Vec::new();
    binary.take(MAX_RUNTIME + 1).read_to_end(&mut executable)?;
    ensure!(
        executable.len() as u64 <= MAX_RUNTIME,
        "The runtime exceeds 128 MiB"
    );
    Ok(executable)
}
fn plan(
    db: &Connection,
    host: Host,
    root: &Path,
    local: bool,
    state: &Path,
    remove: bool,
) -> Result<Plan> {
    let name = host.name();
    let path = host.installed_config(db, root, local)?;
    let existed = read(&path)?;
    let app = state.join("approved-delta");
    let argv = [
        app.to_str().context("Invalid executable path")?,
        "--home",
        state.to_str().context("Invalid state path")?,
        "hook",
        name,
    ];
    let command = argv.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    let old = setting::<String>(db, &format!("command:{name}"))?;
    let created =
        existed.is_none() || setting::<bool>(db, &format!("created:{name}"))?.unwrap_or(false);
    if host.dedicated()
        && let Some(existing) = existed.as_ref()
    {
        ensure!(
            setting::<String>(db, &format!("file:{name}"))? == Some(digest(existing)),
            "Refusing to overwrite an edited or unowned file at {}",
            path.display()
        );
    }
    let after = if remove && (existed.is_none() || host.dedicated()) {
        None
    } else if host == Host::Opencode {
        Some(
            include_str!("opencode.js")
                .replace("__APPROVED_DELTA_COMMAND__", &serde_json::to_string(&argv)?)
                .into_bytes(),
        )
    } else if host.optional() {
        optional::merge(
            host,
            existed.as_deref(),
            &command,
            old.as_deref(),
            remove,
            created,
        )
        .with_context(|| format!("Cannot merge {} as plain JSON", path.display()))?
    } else {
        Some(
            merge(existed.as_deref(), &command, old.as_deref(), remove)
                .with_context(|| format!("Cannot merge {} as plain JSON", path.display()))?,
        )
    };
    let hash = digest(after.as_deref().unwrap_or_default());
    let optional_file = host.optional().then(|| (path.clone(), created));
    let edit = Edit::new(path, existed, after, None)?;
    Ok(Plan {
        host,
        edit,
        command,
        hash,
        optional_file,
    })
}

pub(crate) fn install(base: &Path, opts: Install, remove: bool) -> Result<Value> {
    let local = opts.project.is_some();
    let root = match opts.project {
        Some(project) => project,
        None => user_home()?,
    }
    .canonicalize()
    .context("Choose an existing folder")?;
    ensure!(root.is_dir(), "Choose a directory");
    let selected = chosen(&opts.hosts);
    let apply = |db: &Connection, files: &mut Changes| {
        let state = if opts.dry_run {
            preview_path(base)?
        } else {
            base.canonicalize()?
        };
        let mut active = hosts(db)?;
        let selected = if remove && opts.hosts.is_empty() {
            &active
        } else {
            &selected
        };
        ensure!(
            active.is_empty() || target(db)? == (root.clone(), local),
            "Use a separate state directory for this installation"
        );
        let app = state.join("approved-delta");
        let before = read(&app)?;
        let executable = runtime_bytes()?;
        let hash = digest(&executable);
        let prior = setting::<String>(db, "runtime")?;
        if let Some(bytes) = &before {
            ensure!(
                bytes == &executable || Some(digest(bytes)) == prior,
                "The installed runtime was edited externally"
            );
            ensure!(
                app.metadata()?.mode() & 0o100 != 0,
                "The installed runtime needs execute permission"
            );
        }
        let runtime_changed = !remove && before.as_ref() != Some(&executable);
        let plans = selected
            .iter()
            .filter(|h| !remove || active.contains(h))
            .map(|h| plan(db, *h, &root, local, &state, remove))
            .collect::<Result<Vec<_>>>()?;
        let mut changes = BTreeMap::new();
        if !opts.dry_run && !remove {
            files.apply(Edit::new(app, before, Some(executable), Some(0o700))?)?;
            configure(db, "runtime", &hash)?;
            if runtime_changed {
                db.execute("DELETE FROM setting WHERE name LIKE 'seen:%'", [])?;
            }
        }
        for p in plans {
            let host = p.host;
            let name = host.name();
            let changed = p.edit.changed();
            changes.insert(
                name,
                if !changed {
                    "unchanged"
                } else if remove {
                    "detach"
                } else {
                    "register"
                },
            );
            if opts.dry_run {
                continue;
            }
            files.apply(p.edit)?;
            if remove {
                active.remove(&host);
            } else {
                active.insert(host);
            }
            if changed || remove {
                db.execute(
                    "DELETE FROM setting WHERE name LIKE ?",
                    [format!("seen:{name}:%")],
                )?;
            }
            if remove {
                db.execute(
                    "DELETE FROM setting WHERE name IN (?,?,?,?)",
                    (
                        format!("command:{name}"),
                        format!("file:{name}"),
                        format!("path:{name}"),
                        format!("created:{name}"),
                    ),
                )?;
            } else {
                configure(db, &format!("command:{name}"), &p.command)?;
                configure(db, &format!("file:{name}"), &p.hash)?;
                if let Some((path, created)) = p.optional_file {
                    configure(db, &format!("path:{name}"), &path)?;
                    configure(db, &format!("created:{name}"), &created)?;
                }
            }
        }
        if !opts.dry_run {
            configure(db, "hosts", &active)?;
            configure(db, "target", &(&root, local))?;
        }
        Ok(json!({
            "hosts": changes,
            "dry_run": opts.dry_run,
            "state": state,
            "runtime_changed": runtime_changed,
        }))
    };
    let report = if opts.dry_run {
        let db = if initialized(base) {
            open(base)?
        } else {
            storage(base)?;
            ephemeral()?
        };
        apply(&db, &mut Changes::default())?
    } else {
        transaction_with_files(base, apply)?
    };
    if remove && !opts.dry_run && (opts.hosts.is_empty() || selected.contains(&Host::Grok)) {
        crate::grok::cleanup(base)?;
    }
    Ok(report)
}

pub(crate) fn optional_registration(
    host: Host,
    bytes: &[u8],
    command: &str,
) -> Result<&'static str> {
    optional::registration(host, bytes, command)
}
