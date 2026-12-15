use crate::{
    config::{Host, hosts},
    context::{render, rules},
    files::{Changes, Edit, confined, digest, read},
    store::{self, configure, project, scope, user_home},
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const PATH: &str = ".grok/rules/approved-delta.md";
const EXCLUSION: &[u8] = b"/.grok/rules/approved-delta.md\n";

enum Projection {
    Refresh { from_grok: bool },
    Remove,
}

fn ignored(root: &Path) -> Result<bool> {
    let mut git = Command::new("/usr/bin/git");
    git.args([
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
        "check-ignore",
        "-q",
        "--",
        PATH,
    ])
    .current_dir(root)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .env_clear()
    .env("HOME", user_home()?)
    .env("PATH", "/usr/bin:/bin")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .env("GIT_OPTIONAL_LOCKS", "0");
    let mut child = git.spawn()?;
    if let Some(status) = child.wait_timeout(Duration::from_secs(1))? {
        return Ok(status.success());
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(false)
}
fn publish(
    db: &Connection,
    changes: &mut Changes,
    root: &Path,
    key: &str,
    mode: Projection,
) -> Result<Option<&'static str>> {
    let prev: Option<(String, bool)> = db
        .query_row(
            "SELECT digest,exclusion FROM projection WHERE scope=?",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut selected = match mode {
        Projection::Remove => Vec::new(),
        Projection::Refresh { from_grok } => {
            let selected = rules(db, key)?;
            if prev.is_none() && !from_grok && selected.iter().all(|rule| rule.global) {
                return Ok(None);
            }
            selected
        }
    };
    if prev.is_none() && selected.is_empty() {
        return Ok(None);
    }
    selected.sort_by_key(|r| !r.topic.starts_with("avoid:"));
    selected.truncate(24);
    let rules_file = root.join(PATH);
    let exclude = root.join(".git/info/exclude");
    if root == user_home()?.canonicalize()?
        || !root.join(".git").is_dir()
        || !confined(root, &exclude)
        || !confined(root, &rules_file)
        || !store::owned(&root.join(".git").metadata()?)
    {
        return Ok(Some("unsupported repository"));
    }
    let before = read(&rules_file)?;
    if prev.as_ref().map(|x| &x.0) != before.as_ref().map(|b| digest(b)).as_ref() {
        return Ok(Some("preserved unowned or edited rules"));
    }
    let original = read(&exclude)?;
    let content = original.as_deref().unwrap_or_default();
    let present = content
        .split_inclusive(|b| *b == b'\n')
        .any(|line| line == EXCLUSION);
    let own = prev.as_ref().map_or(!present, |v| v.1);
    let mut edits = Changes::default();
    if selected.is_empty() {
        if before.is_some() && !ignored(root)? {
            return Ok(Some("preserved rules outside Git exclusions"));
        }
        edits.apply(Edit::new(rules_file, before, None, None)?)?;
        if own && present {
            let bytes: Vec<u8> = content
                .split_inclusive(|b| *b == b'\n')
                .filter(|s| *s != EXCLUSION)
                .flatten()
                .copied()
                .collect();
            edits.apply(Edit::new(exclude, original, Some(bytes), None)?)?;
        }
        db.execute("DELETE FROM projection WHERE scope=?", [key])?;
        changes.absorb(edits);
        return Ok(Some("removed"));
    }
    let data = format!(
        "<!-- Approved Delta manages this local file. -->\n{}\n",
        render(&selected)
    )
    .into_bytes();
    if present && before.as_ref() == Some(&data) {
        return Ok(Some("unchanged"));
    }
    if !present {
        let mut bytes = content.to_vec();
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            bytes.push(b'\n')
        }
        bytes.extend_from_slice(EXCLUSION);
        edits.apply(Edit::new(exclude, original, Some(bytes), None)?)?;
    }
    if !ignored(root)? {
        return Ok(Some("skipped because Git could include local preferences"));
    }
    let hash = digest(&data);
    edits.apply(Edit::new(rules_file, before, Some(data), Some(0o600))?)?;
    db.execute(
        "INSERT OR REPLACE INTO projection VALUES(?,?,?,?)",
        (key, root.to_string_lossy().as_ref(), hash, own || !present),
    )?;
    changes.absorb(edits);
    Ok(Some("written"))
}
pub(crate) fn sync(
    db: &Connection,
    changes: &mut Changes,
    cwd: &Path,
    from_grok: bool,
) -> Result<Option<&'static str>> {
    if !hosts(db)?.contains(&Host::Grok) {
        return Ok(None);
    }
    let root = project(cwd)?;
    let key = scope(&root)?;
    let status = publish(db, changes, &root, &key, Projection::Refresh { from_grok })
        .unwrap_or(Some("could not update local rules"));
    if let Some(message) = status {
        configure(db, &format!("grok:{key}"), &message)?
    }
    Ok(status)
}
pub(crate) fn cleanup(base: &Path) -> Result<()> {
    let db = store::open(base)?;
    let mut st = db.prepare("SELECT scope,directory FROM projection")?;
    let paths = st
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                PathBuf::from(r.get::<_, String>(1)?),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(st);
    drop(db);
    for (key, root) in paths {
        if scope(&root).ok().as_ref() != Some(&key) {
            continue;
        }
        store::transaction_with_files(base, |db, changes| {
            if !hosts(db)?.contains(&Host::Grok) {
                let result = publish(db, changes, &root, &key, Projection::Remove)
                    .unwrap_or(Some("could not remove local rules"));
                configure(db, &format!("grok:{key}"), &result)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}
