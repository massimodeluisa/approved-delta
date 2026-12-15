use super::{
    context::{rules, select},
    feedback::{outcome, prompt},
    memory::{Source, observe, undo},
    recognize::decisions,
    store::{now, open, scope, transaction},
};
use anyhow::{Result, bail};
use rusqlite::Connection;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};
use tempfile::tempdir;

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("schema.sql")).unwrap();
    db
}
fn source(session: &str) -> Source<'_> {
    Source {
        scope: "repo",
        session,
        host: "claude",
        event: "",
        at: now(),
        origin: "live",
    }
}
fn text(db: &Connection, session: &str, text: &str) -> Result<Vec<i64>> {
    Ok(prompt(db, &source(session), text)?.1)
}
fn count(db: &Connection) -> i64 {
    db.query_row("SELECT count(*) FROM observation", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn aliases_share_git_scope_without_crossing_boundaries() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("project");
    fs::create_dir_all(root.join(".git"))?;
    fs::create_dir_all(root.join("src"))?;
    symlink(&root, tmp.path().join("link"))?;
    assert_eq!(scope(&root)?, scope(&tmp.path().join("link/src"))?);
    assert_ne!(scope(&root)?, scope(tmp.path())?);
    let db = db();
    text(&db, "one", "Always use bun.")?;
    let next = Source {
        host: "codex",
        ..source("b")
    };
    assert!(
        prompt(&db, &next, "Install a JavaScript package")?
            .0
            .contains("bun")
    );
    for msg in [
        "Install a Rust crate with Cargo",
        "Just this time, install with npm",
        "Write a poem",
        "Install with yarn",
        "Only for this PR, add a dependency",
    ] {
        assert!(select(&db, "repo", msg)?.is_empty(), "{msg}")
    }
    assert!(rules(&db, "elsewhere")?.is_empty());
    Ok(())
}

#[test]
fn session_votes_conflict_and_recovery() -> Result<()> {
    let db = db();
    text(&db, "a", "No, use pnpm.")?;
    text(&db, "a", "No, use pnpm.")?;
    assert_eq!(count(&db), 1);
    text(&db, "a", "No, use pnpm instead of npm.")?;
    assert!(rules(&db, "repo")?.is_empty());
    prompt(
        &db,
        &Source {
            host: "opencode",
            ..source("a")
        },
        "Actually use pnpm.",
    )?;
    assert_eq!(rules(&db, "repo")?[0].basis, "inferred");
    text(&db, "c", "Use npm.")?;
    assert!(rules(&db, "repo")?.is_empty());
    text(&db, "d", "Use pnpm.")?;
    assert!(rules(&db, "repo")?.is_empty());
    text(&db, "e", "Use pnpm.")?;
    assert_eq!(rules(&db, "repo")?[0].value, "pnpm");
    Ok(())
}
#[test]
fn abstraction_requires_independent_signals() -> Result<()> {
    let db = db();
    text(&db, "a", "Use the existing helper.")?;
    text(&db, "b", "Use the existing component.")?;
    assert!(rules(&db, "repo")?.is_empty());
    text(&db, "c", "Don't add another dependency.")?;
    assert!(
        select(&db, "repo", "Add a library")?[0]
            .text
            .contains("existing")
    );
    Ok(())
}
#[test]
fn local_precedence_and_latest_only_undo() -> Result<()> {
    let db = db();
    text(&db, "a", "For all projects, use yarn.")?;
    let old = text(&db, "a", "Always use npm.")?[0];
    let new = text(&db, "b", "Always use bun.")?[0];
    assert_eq!(rules(&db, "repo")?[0].value, "bun");
    assert_eq!(rules(&db, "elsewhere")?[0].value, "yarn");
    assert!(undo(&db, "repo", old).is_err());
    assert!(undo(&db, "elsewhere", new).is_err());
    undo(&db, "repo", new)?;
    assert_eq!(rules(&db, "repo")?[0].value, "npm");
    let event = Source {
        at: now() - 3600.0,
        ..source("c")
    };
    observe(&db, &event, &decisions("Always use bun.")[0])?;
    for sid in ["1", "2", "3"] {
        text(&db, sid, "Use bun.")?;
    }
    assert_eq!(rules(&db, "repo")?[0].value, "npm");
    Ok(())
}
#[test]
fn link_only_the_last_unambiguous_choice() -> Result<()> {
    let db = db();
    let src = source("one");
    outcome(&db, &src, "npm install demo-sensitive-name")?;
    text(&db, "one", "No, pnpm.")?;
    let pair: (String, String, String) =
        db.query_row("SELECT prior,value,signal FROM observation", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    assert_eq!(pair, ("npm".into(), "pnpm".into(), "correction".into()));
    assert!(rules(&db, "repo")?.is_empty());
    outcome(&db, &src, "npm install anything")?;
    text(&db, "one", "How is this project organized?")?;
    text(&db, "one", "No, bun.")?;
    assert_eq!(
        db.query_row("SELECT prior FROM observation WHERE value='bun'", [], |r| r
            .get::<_, String>(0))?,
        ""
    );
    for message in [
        "npm install demo\npnpm install demo",
        "npm install demo?",
        "avoid npm install",
        "An example of npm install",
    ] {
        outcome(&db, &src, message)?;
        assert_eq!(
            db.query_row("SELECT count(*) FROM suggestion", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
    }
    Ok(())
}
#[test]
fn reject_locally_and_undo_even_when_inherited() -> Result<()> {
    for initial in ["Always use pnpm.", "For all projects, always use pnpm."] {
        let db = db();
        text(&db, "a", initial)?;
        let cancel = text(&db, "a", "Stop using pnpm.")?[0];
        assert!(rules(&db, "repo")?.is_empty());
        assert_eq!(
            rules(&db, "elsewhere")?.len(),
            usize::from(initial.starts_with("For"))
        );
        undo(&db, "repo", cancel)?;
        for s in [
            "Stop using yarn.",
            "Only this time, don't use pnpm.",
            "Should we stop using pnpm?",
        ] {
            assert!(text(&db, "a", s)?.is_empty());
            assert_eq!(rules(&db, "repo")?[0].value, "pnpm");
        }
    }
    Ok(())
}
#[test]
fn delivery_retries_and_same_session_reversion() -> Result<()> {
    for ids in [true, false] {
        let db = db();
        for (i, tool) in ["yarn", "bun", "yarn", "npm"].into_iter().enumerate() {
            let event = if ids { i.to_string() } else { String::new() };
            let src = Source {
                event: &event,
                ..source("a")
            };
            let item = &decisions(&format!("Always use {tool}."))[0];
            assert!(observe(&db, &src, item)?.inserted);
            assert!(!observe(&db, &src, item)?.inserted);
            assert_eq!(rules(&db, "repo")?[0].value, tool);
        }
    }
    Ok(())
}
#[test]
fn old_evidence_and_undone_evidence_are_excluded() -> Result<()> {
    let db = db();
    let at = now();
    for (i, (session, time)) in [("a", at - 91.0 * 86400.0), ("b", at), ("c", at)]
        .into_iter()
        .enumerate()
    {
        observe(
            &db,
            &Source {
                at: time,
                ..source(session)
            },
            &decisions("Use pnpm.")[0],
        )?;
        assert_eq!(rules(&db, "repo")?.len(), usize::from(i == 2));
    }
    let id = rules(&db, "repo")?[0].receipt;
    undo(&db, "repo", id)?;
    text(&db, "d", "Use pnpm.")?;
    assert!(rules(&db, "repo")?.is_empty());
    Ok(())
}
#[test]
fn returned_text_cannot_vote() -> Result<()> {
    let db = db();
    observe(&db, &source("a"), &decisions("Always use bun.")[0])?;
    for s in ["npm install demo", "bun add demo", "Okay"] {
        text(&db, "b", "Install a JavaScript package")?;
        outcome(&db, &source("b"), s)?;
    }
    for (o, n) in [
        ("selected", 3),
        ("match", 1),
        ("conflict", 1),
        ("unknown", 1),
    ] {
        assert_eq!(
            db.query_row("SELECT n FROM tally WHERE outcome=?", [o], |r| r
                .get::<_, i64>(0))?,
            n
        );
    }
    assert_eq!(count(&db), 1);
    Ok(())
}
#[test]
fn global_ban_cannot_recommend_a_forbidden_language() -> Result<()> {
    let db = db();
    text(&db, "a", "For all projects, never use Ruby.")?;
    text(&db, "a", "Always use Ruby.")?;
    text(&db, "a", "Always use pnpm.")?;
    assert_eq!(rules(&db, "elsewhere")?[0].topic, "avoid:ruby");
    assert_eq!(select(&db, "repo", "Write code")?.len(), 1);
    assert!(
        select(&db, "repo", "Write a CLI")?[0]
            .text
            .contains("Do not use Ruby")
    );
    Ok(())
}
#[test]
fn private_storage_and_atomic_updates() -> Result<()> {
    let tmp = tempdir()?;
    let base = tmp.path().join("state");
    let res: Result<()> = transaction(&base, |db| {
        text(db, "a", "Use pnpm.")?;
        bail!("abort")
    });
    assert!(res.is_err());
    assert_eq!(count(&open(&base)?), 0);
    let file = base.join("memory.sqlite3");
    assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o600);
    let alias = tmp.path().join("link");
    symlink(&base, &alias)?;
    assert!(open(&alias).is_err());
    fs::hard_link(&file, tmp.path().join("copy"))?;
    assert!(open(&base).is_err());
    let public = tmp.path().join("public");
    fs::create_dir(&public)?;
    fs::set_permissions(&public, fs::Permissions::from_mode(0o755))?;
    assert!(open(&public).is_err());
    Ok(())
}

#[test]
fn undo_restores_the_original_source_for_an_unchanged_value() -> Result<()> {
    use super::memory::{Origin, from_document, origin_of};

    let db = db();
    let decision = decisions("Always use pnpm.")
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("Expected a recognized package preference"))?;
    let history = Source {
        origin: "history",
        ..source("history")
    };
    let historical_receipt = observe(&db, &history, &decision)?
        .receipt
        .ok_or_else(|| anyhow::anyhow!("Expected a history receipt"))?;
    assert_eq!(
        origin_of(&db, "repo", "packages", historical_receipt)?,
        Origin::History
    );

    let document_receipt = from_document(&db, "repo", "packages", Some("pnpm"))?
        .ok_or_else(|| anyhow::anyhow!("Expected a document receipt"))?;
    assert_eq!(
        origin_of(&db, "repo", "packages", document_receipt)?,
        Origin::Document
    );

    let live_receipt = observe(&db, &source("live"), &decision)?
        .receipt
        .ok_or_else(|| anyhow::anyhow!("Expected a live receipt"))?;
    assert_eq!(
        origin_of(&db, "repo", "packages", live_receipt)?,
        Origin::Live
    );

    let restored_document = undo(&db, "repo", live_receipt)?;
    assert_eq!(
        origin_of(&db, "repo", "packages", restored_document)?,
        Origin::Document
    );

    let changed = undo(&db, "repo", restored_document)?;
    assert_eq!(origin_of(&db, "repo", "packages", changed)?, Origin::Live);
    Ok(())
}

#[test]
fn corrupted_undo_origin_is_rejected() -> Result<()> {
    use super::memory::origin_of;

    let db = db();
    db.execute(
        "INSERT INTO change (id, scope, topic, value, basis, reason)
         VALUES (1, 'repo', 'packages', 'pnpm', 'explicit', 'undo 1')",
        [],
    )?;
    assert!(origin_of(&db, "repo", "packages", 1).is_err());
    Ok(())
}

#[test]
fn invalid_local_preference_does_not_reactivate_the_global_value() -> Result<()> {
    let db = db();
    text(&db, "global", "For all projects, use pnpm.")?;
    text(&db, "local", "Always use bun.")?;
    db.execute(
        "UPDATE rule
         SET value = 'unrecognized'
         WHERE scope = 'repo' AND topic = 'packages'",
        [],
    )?;
    assert!(rules(&db, "repo")?.is_empty());
    assert_eq!(rules(&db, "elsewhere")?[0].value, "pnpm");
    Ok(())
}

#[test]
fn unrelated_preferences_do_not_supply_a_project_name_after_undo() -> Result<()> {
    let db = db();
    text(&db, "rule", "For all projects, always reply in English.")?;
    let receipt = text(&db, "name", "The project codename is Sandpiper.")?[0];
    let query = "What is the project codename?";
    let before = prompt(&db, &source("read"), query)?.0;
    assert!(before.contains("The project codename is Sandpiper. (Project fact)"));

    undo(&db, "repo", receipt)?;
    let after = prompt(&db, &source("next"), query)?.0;
    assert!(after.contains("Reply in English. (User preference)"));
    assert!(!after.contains("Sandpiper"));
    assert!(!after.contains("(Project fact)"));
    assert!(!after.contains("Approved Delta"));
    Ok(())
}
