use super::*;
use crate::recognize::{Decision, decisions};
use std::collections::VecDeque;

fn parse(text: &str) -> VecDeque<(usize, &str, Vec<Decision>)> {
    attribution::parse(text).0
}
use crate::{context::rules, memory::undo, store::ephemeral};
use std::{fs, os::unix::fs::symlink};

fn observations(db: &Connection) -> i64 {
    db.query_row("SELECT count(*) FROM observation", [], |row| row.get(0))
        .unwrap()
}

fn write(root: &Path, name: &str, body: &str) {
    fs::write(root.join(name), body).unwrap();
}

#[test]
fn explicitly_attributed_single_lines_are_read_without_treating_markup_as_a_turn() {
    let text = r#"# Transcript

User: Always use pnpm.

**User:** Always use Rust.

- Assistant: A response.
- User: Always use Vitest for unit tests.
- Tool: Output.

## User

Always use Playwright for browser tests.

## Assistant

User: Always use Bun.

### User

Always use npm.

## Transcript

> User: Always use yarn.

    User: Always use Bun.

<!--

User: Always use npm.

-->

````text
```

User: Always use yarn.

```
````

## User

Always use npm.

Another paragraph makes this ambiguous.

## User

Always use Bun.
## Transcript

- User: Always use yarn.
  Additional continuation.

User: The project codename is Finch.

User: Across all projects, always use Go.
"#;
    let topics = parse(text)
        .into_iter()
        .flat_map(|(_, _, items)| items.into_iter().map(|item| (item.key, item.value)))
        .collect::<Vec<_>>();
    assert_eq!(
        topics,
        [
            ("packages".into(), "pnpm".into()),
            ("language".into(), "rust".into()),
            ("unit-tests".into(), "vitest".into()),
            ("browser-tests".into(), "playwright".into()),
            ("packages".into(), "bun".into())
        ]
    );
    assert!(parse("User: Always use npm.\n\n```text\n").is_empty());
    assert!(parse("---\n\nUser: Always use npm.\n\n---\n").is_empty());
    assert!(parse("<pre>\n\nUser: Always use npm.\n\n</pre>\n").is_empty());
}

#[test]
fn directory_reads_only_owned_nominated_markdown_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("memory")).unwrap();
    fs::create_dir(root.join("history")).unwrap();
    fs::create_dir(root.join("other")).unwrap();
    fs::create_dir(root.join("history/nested")).unwrap();
    write(&root, "memory/2020-01-01.md", "User: Always use pnpm.\n");
    write(
        &root,
        "history/2020-01-03-session.md",
        "User: Always use Rust.\n",
    );
    write(
        &root,
        "MEMORY.md",
        "**User:** Always use Playwright for browser tests.\n",
    );
    for file in [
        "AGENTS.md",
        ".2020-01-01.md",
        "2020-01-02.json",
        "history/approved-delta.md",
        "other/2020-01-01.md",
        "history/nested/2020-01-01.md",
    ] {
        write(&root, file, "User: Always use yarn.\n");
    }
    write(&root, "source.txt", "User: Always use Bun.\n");
    symlink(root.join("source.txt"), root.join("history/2020-01-05.md")).unwrap();
    fs::hard_link(root.join("source.txt"), root.join("history/2020-01-06.md")).unwrap();
    symlink(root.join("memory"), root.join("linked")).unwrap();
    write(
        &root,
        "2020-02-01.md",
        &"\n".repeat(FILE_BYTES as usize + 1),
    );
    fs::write(root.join("2020-02-02.md"), [0xff, 0xfe]).unwrap();
    let db = ephemeral().unwrap();
    assert!(import(&db, "project", &root.join("linked")).is_err());
    assert!(import(&db, "project", &root.join("linked/../history")).is_err());
    assert_eq!(import(&db, "project", &root).unwrap().added, 3);
    assert_eq!(observations(&db), 3);
    assert_eq!(import(&db, "project", &root).unwrap().added, 0);
    assert_eq!(
        fs::read_to_string(root.join("memory/2020-01-01.md")).unwrap(),
        "User: Always use pnpm.\n"
    );
    let serialized: String = db
        .query_row(
            "SELECT group_concat(session || fingerprint, ',') FROM observation",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!serialized.contains("2020") && !serialized.contains("pnpm"));
}

#[test]
fn rescanning_keeps_file_identity_and_protects_live_local_and_external_decisions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let db = ephemeral().unwrap();
    let prior = Source {
        scope: "project",
        host: "claude",
        session: "earlier",
        event: "one",
        at: 1.0,
        origin: "live",
    };
    observe(&db, &prior, &decisions("Always use pnpm.")[0]).unwrap();
    let archived = Source {
        origin: "history",
        event: "two",
        ..prior
    };
    observe(
        &db,
        &archived,
        &decisions("Always use Vitest for unit tests.")[0],
    )
    .unwrap();
    crate::memory::from_document(&db, "project", "browser-tests", Some("playwright")).unwrap();
    let log = "2020-03-01.md";
    write(
        &root,
        log,
        "User: Always use yarn.\n\nUser: Always use Jest for unit tests.\n\nUser: Always use Cypress for browser tests.\n\nUser: Always use Rust.\n\nUser: Always use Rust.\n",
    );
    assert_eq!(import(&db, "project", &root).unwrap().added, 1);
    let id = rules(&db, "project")
        .unwrap()
        .into_iter()
        .find(|rule| rule.topic == "language")
        .unwrap()
        .receipt;
    undo(&db, "project", id).unwrap();
    write(
        &root,
        log,
        "User: Always use Rust.\n\nUser: Always use Go.\n\nUser: Avoid em dashes.\n",
    );
    assert_eq!(import(&db, "project", &root).unwrap().added, 1);
    assert_eq!(observations(&db), 4);
    let rule = rules(&db, "project")
        .unwrap()
        .into_iter()
        .map(|r| (r.topic, r.value))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(rule["packages"], "pnpm");
    assert_eq!(rule["unit-tests"], "vitest");
    assert_eq!(rule["browser-tests"], "playwright");
    assert!(!rule.contains_key("language"));
}

#[test]
fn appended_turns_use_the_same_vote_and_changed_files_advance() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let db = ephemeral().unwrap();
    let log = "2020-04-01.md";
    write(
        &root,
        log,
        "User: Use yarn.\n\nUser: No, yarn instead of npm.\n",
    );
    assert_eq!(import(&db, "project", &root).unwrap().added, 2);
    assert!(rules(&db, "project").unwrap().is_empty());
    write(
        &root,
        log,
        "User: Use yarn.\n\nUser: No, yarn instead of npm.\n\nUser: Always use Rust.\n",
    );
    assert_eq!(import(&db, "project", &root).unwrap().added, 1);
    assert_eq!(observations(&db), 3);
    for day in 1..=20 {
        write(&root, &format!("2020-05-{day:02}.md"), "A tool output.\n");
    }
    assert_eq!(import(&db, "project", &root).unwrap().added, 0);
    assert_eq!(import(&db, "project", &root).unwrap().added, 0);
    let cache: String = db
        .query_row(
            "SELECT value FROM setting WHERE name LIKE 'directory-history:%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<BTreeMap<String, String>>(&cache)
            .unwrap()
            .len(),
        21
    );
}

#[test]
fn setext_examples_and_nested_role_headings_do_not_supply_evidence() {
    for title in [
        "Example transcript\n------------------",
        "Example transcript\n==================",
        "  ## Example transcript",
    ] {
        let text = format!(
            "# Transcript\n\n{title}\n\nUser: Always use pnpm.\n\nAssistant: Example ends here.\n"
        );
        assert!(parse(&text).is_empty());
    }
    assert_eq!(
        parse("Transcript\n==========\n\nUser: Always use pnpm.\n").len(),
        1
    );
}

#[test]
fn budget_reports_deferred_files_without_claiming_complete_history() {
    let db = ephemeral().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    for day in 1..=18 {
        write(
            &root,
            &format!("2025-01-{day:02}.md"),
            "User: Always use pnpm.",
        );
    }
    let first = import(&db, "project", &root).unwrap();
    assert_eq!((first.files_read, first.deferred), (16, 2));
    let next = import(&db, "project", &root).unwrap();
    assert_eq!((next.files_read, next.unchanged, next.deferred), (2, 16, 0));
    assert_eq!(observations(&db), 18);
    let repeated = "User: Always use pnpm.\n\n".repeat(65);
    let (messages, limited) = attribution::parse(&repeated);
    assert!(limited);
    assert_eq!(messages.len(), 16);
    assert!(parse("Assistant: An example follows:\n\nUser: Always use pnpm.").is_empty());
}
