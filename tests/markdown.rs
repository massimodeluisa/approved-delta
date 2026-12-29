mod shared;

use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use shared::{Sandbox, feed};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Stdio,
};

fn record(s: &Sandbox, text: &str) -> Value {
    serde_json::from_str(&s.call(&["record", "--project", "."], text)).unwrap()
}

fn reject(s: &Sandbox, command: &[&str]) {
    let run = s.command(command).output().unwrap();
    assert!(!run.status.success(), "{command:?} unexpectedly succeeded");
    assert!(!run.stderr.is_empty());
}

fn backup(reply: &Value) -> PathBuf {
    assert_eq!(reply["changed"], true);
    let file = PathBuf::from(reply["backup"].as_str().unwrap());
    assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        file.parent().unwrap().metadata().unwrap().mode() & 0o777,
        0o700
    );
    file
}

#[test]
fn markdown_persists_decisions_and_relays_through_four_hooks_without_sqlite() {
    let s = Sandbox::new();
    assert_eq!(
        s.json(&["storage", "markdown"]),
        json!({"storage":"markdown","changed":true,"backup":null})
    );
    s.json(&["install", "--project", "."]);
    let doc = s.state.join("memory.md");
    for file in [
        &doc,
        &s.state.join("storage"),
        &s.state.join("storage.lock"),
    ] {
        assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o600);
    }
    assert_eq!(s.state.metadata().unwrap().mode() & 0o777, 0o700);

    let decisions = [
        ("claude", "Always use pnpm."),
        ("codex", "The project codename is Caffè 雪."),
        ("grok", "Always use Conventional Commits."),
        ("opencode", "Never use em dashes."),
    ];
    for (host, prompt) in decisions {
        let body = json!({
            "cwd": s.repo, "session_id": format!("teach-{host}"),
            "hook_event_name": "UserPromptSubmit", "prompt": prompt,
        });
        s.call(&["hook", host], &body.to_string());
        s.call(&["hook", host], &body.to_string());
    }
    let evidence = s.json(&["evidence"]);
    assert_eq!(evidence.as_array().unwrap().len(), 4);
    for (host, _) in decisions {
        assert!(
            evidence
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["host"] == host)
        );
    }
    let value = fs::read_to_string(&doc).unwrap();
    assert!(value.contains("## Rules and decisions"));
    assert!(value.contains("## Recent receipts"));
    assert!(value.contains("Caffè 雪"));
    assert_eq!(s.json(&["doctor"])["storage"], "markdown");

    let snapshot = doc.metadata().unwrap();
    assert_eq!(s.json(&["list"]).as_array().unwrap().len(), 4);
    assert_eq!(doc.metadata().unwrap().ino(), snapshot.ino());
    assert_eq!(
        doc.metadata().unwrap().modified().unwrap(),
        snapshot.modified().unwrap()
    );
    let result = record(&s, "From now on, use yarn.");
    s.json(&["undo", &result["receipt"].as_i64().unwrap().to_string()]);
    assert!(
        s.call(&["recall", "Install a package"], "")
            .contains("pnpm")
    );
    s.json(&["uninstall", "--project", "."]);
    assert!(fs::read_dir(&s.state).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("sqlite")
    }));
}

fn read_ledger(path: &Path) -> Value {
    let contents = fs::read_to_string(path).unwrap();
    let ledger = contents.split_once("\n```json\n").unwrap().1;
    serde_json::from_str(ledger.strip_suffix("```\n").unwrap()).unwrap()
}

#[test]
fn round_trip_migration_preserves_rows_and_retains_unique_backups() {
    let s = Sandbox::new();
    s.json(&["install", "--project", "."]);
    record(&s, "Always use pnpm.");
    record(&s, "From now on, use bun.");
    let before = s.json(&["log"]);
    let sqlite = s.state.join("memory.sqlite3");
    let doc = s.state.join("memory.md");
    let original = Connection::open(&sqlite).unwrap();
    let at = f64::from_bits(0x3ff0_0000_0000_0001);
    original
        .execute("UPDATE observation SET at=?1 WHERE id=1", [at])
        .unwrap();
    original
        .execute("INSERT INTO tally VALUES('scope','topic','match',7)", [])
        .unwrap();
    original
        .execute(
            "INSERT INTO pending VALUES('session','scope','[]',?1)",
            [at],
        )
        .unwrap();
    original
        .execute(
            "INSERT INTO suggestion VALUES('session','scope','[]',?1)",
            [at],
        )
        .unwrap();
    original
        .execute(
            "INSERT INTO setting VALUES(?1,?2)",
            (
                "mock_externals",
                r#"{"notion":"テスト","sql":"DROP TABLE setting"}"#,
            ),
        )
        .unwrap();
    original
        .execute(
            "INSERT INTO setting VALUES(?1,?2)",
            ("binary", [0u8, 128, 255].as_slice()),
        )
        .unwrap();
    drop(original);

    let old_sqlite = backup(&s.json(&["storage", "markdown"]));
    assert!(!sqlite.exists());
    assert_eq!(s.json(&["log"]), before);
    let records = read_ledger(&doc);
    assert_eq!(records["observation"][0][11]["real"], "1.0000000000000002");
    assert_eq!(records["tally"][0][4], 7);
    assert_eq!(records["pending"][0][1], "session");
    assert_eq!(records["suggestion"][0][1], "session");
    assert_eq!(s.json(&["storage", "markdown"])["changed"], false);
    let old_markdown = backup(&s.json(&["storage", "sqlite"]));
    assert!(!doc.exists());
    assert_eq!(s.json(&["log"]), before);
    let restored = Connection::open(&sqlite).unwrap();
    let database_at: f64 = restored
        .query_row("SELECT at FROM observation WHERE id=1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(database_at.to_bits(), at.to_bits());
    let value: String = restored
        .query_row(
            "SELECT value FROM setting WHERE name='mock_externals'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(value, r#"{"notion":"テスト","sql":"DROP TABLE setting"}"#);
    let blob: Vec<u8> = restored
        .query_row("SELECT value FROM setting WHERE name='binary'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(blob, [0, 128, 255]);
    drop(restored);
    let second_sqlite = backup(&s.json(&["storage", "markdown"]));
    assert_ne!(second_sqlite, old_sqlite);
    assert_eq!(read_ledger(&doc), read_ledger(&old_markdown));
    assert!(old_sqlite.exists());
}

#[test]
fn parallel_processes_keep_every_receipt() {
    let s = Sandbox::new();
    s.json(&["storage", "markdown"]);
    let runs: Vec<_> = (0..16)
        .map(|index| {
            let mut child = s
                .command(&["record"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            std::io::Write::write_all(
                &mut stdin,
                format!("The project codename is Kite{index}.").as_bytes(),
            )
            .unwrap();
            child
        })
        .collect();
    for run in runs {
        let reply = run.wait_with_output().unwrap();
        assert!(
            reply.status.success(),
            "{}",
            String::from_utf8_lossy(&reply.stderr)
        );
    }
    let log = s.json(&["log"]);
    assert_eq!(log.as_array().unwrap().len(), 16);
    assert_eq!(log[0]["id"], 16);
    assert_eq!(log[15]["id"], 1);
    assert!(!s.state.join("memory.sqlite3").exists());
}

#[test]
fn refuses_tampered_linked_oversized_and_missing_ledgers() {
    let s = Sandbox::new();
    s.json(&["storage", "markdown"]);
    record(&s, "Always use pnpm.");
    let doc = s.state.join("memory.md");
    let edited = fs::read_to_string(&doc).unwrap().replace("pnpm", "yarn");
    fs::write(&doc, &edited).unwrap();
    reject(&s, &["list"]);
    reject(&s, &["storage", "sqlite"]);
    assert_eq!(fs::read_to_string(&doc).unwrap(), edited);

    let parked = s.state.join("parked.md");
    fs::rename(&doc, &parked).unwrap();
    reject(&s, &["list"]);
    assert!(!doc.exists() && !s.state.join("memory.sqlite3").exists());

    symlink(&parked, &doc).unwrap();
    reject(&s, &["list"]);
    assert!(doc.is_symlink());
    fs::remove_file(&doc).unwrap();
    fs::hard_link(&parked, &doc).unwrap();
    reject(&s, &["list"]);
    assert_eq!(doc.metadata().unwrap().nlink(), 2);
    fs::remove_file(&doc).unwrap();

    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&doc)
        .unwrap();
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .unwrap();
    file.set_len(64 * 1024 * 1024 + 1).unwrap();
    reject(&s, &["list"]);
}

#[test]
fn refuses_unknown_tables_and_wrong_row_width_even_with_a_valid_checksum() {
    let s = Sandbox::new();
    s.json(&["storage", "markdown"]);
    let doc = s.state.join("memory.md");
    let original = fs::read_to_string(&doc).unwrap();
    for (section, malformed) in [
        (
            "\"observation\": []",
            "\"observation\": [],\n  \"DROP TABLE setting\": []",
        ),
        (
            "\"setting\": []",
            "\"setting\": [\n    [1,\"setting\",\"null\",\"extra\"]\n  ]",
        ),
    ] {
        let body = original
            .split_once('\n')
            .unwrap()
            .1
            .replace(section, malformed);
        let hash = hex::encode(Sha256::digest(body.as_bytes()));
        let tampered = format!("<!-- Approved Delta ledger v1 {hash} -->\n{body}");
        fs::write(&doc, &tampered).unwrap();
        reject(&s, &["list"]);
        reject(&s, &["storage", "sqlite"]);
        assert_eq!(fs::read_to_string(&doc).unwrap(), tampered);
    }
}

#[test]
fn completes_an_interrupted_migration_using_the_verified_staged_file() {
    let s = Sandbox::new();
    let other = Sandbox::new();
    s.json(&["storage", "sqlite"]);
    other.json(&["storage", "markdown"]);
    let workspace = s.state.join(".storage-migration-interrupted");
    fs::create_dir(&workspace).unwrap();
    fs::set_permissions(&workspace, fs::Permissions::from_mode(0o700)).unwrap();
    let staged = workspace.join("memory.md");
    let original = workspace.join("memory.sqlite3");
    fs::copy(other.state.join("memory.md"), &staged).unwrap();
    fs::rename(s.state.join("memory.sqlite3"), &original).unwrap();
    let seal = |path: &Path| hex::encode(Sha256::digest(fs::read(path).unwrap()));
    s.write(
        s.state.join("storage"),
        json!({
            "workspace": ".storage-migration-interrupted",
            "source_digest": seal(&original),
            "staged_digest": seal(&staged),
            "target": "markdown",
        })
        .to_string(),
    );
    assert_eq!(s.json(&["list"]), json!([]));
    assert!(s.state.join("memory.md").exists());
    assert!(original.exists());
    assert!(!staged.exists());
    assert_eq!(s.json(&["doctor"])["storage"], "markdown");
}

#[test]
fn failed_ledger_write_restores_grok_rules_and_install_settings() {
    if rustix::process::geteuid().as_raw() == 0 {
        return;
    }
    let s = Sandbox::new();
    s.json(&["storage", "markdown"]);
    s.json(&["install", "--project", ".", "--hosts", "grok"]);
    record(&s, "Always use pnpm.");
    let rules = s.repo.join(".grok/rules/approved-delta.md");
    let original_rules = fs::read(&rules).unwrap();
    let original_config = b"{\"theme\":\"dark\"}\n";
    let config = s.write(s.repo.join(".claude/settings.local.json"), original_config);
    let original_ledger = fs::read(s.state.join("memory.md")).unwrap();

    fs::set_permissions(&s.state, fs::Permissions::from_mode(0o500)).unwrap();
    let edit = feed(s.command(&["record"]), "From now on, use yarn.");
    let install = s
        .command(&["install", "--project", ".", "--hosts", "claude"])
        .output()
        .unwrap();
    fs::set_permissions(&s.state, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(!edit.status.success(), "The ledger write should fail");
    assert!(
        !install.status.success(),
        "The install's ledger write should fail"
    );
    assert_eq!(fs::read(&rules).unwrap(), original_rules);
    assert_eq!(fs::read(&config).unwrap(), original_config);
    assert_eq!(
        fs::read(s.state.join("memory.md")).unwrap(),
        original_ledger
    );
    assert!(
        s.call(&["recall", "Install a package"], "")
            .contains("pnpm")
    );

    record(&s, "From now on, use yarn.");
    assert!(fs::read_to_string(rules).unwrap().contains("yarn"));
}

#[test]
fn closed_wal_database_migrates_after_refusing_an_active_writer() {
    let s = Sandbox::new();
    s.json(&["storage", "sqlite"]);
    record(&s, "Always use pnpm.");
    let sqlite = s.state.join("memory.sqlite3");
    let marker = fs::read(s.state.join("storage")).unwrap();
    let writer = Connection::open(&sqlite).unwrap();
    let mode: String = writer
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    writer.execute_batch("BEGIN IMMEDIATE;").unwrap();

    reject(&s, &["storage", "markdown"]);
    assert_eq!(fs::read(s.state.join("storage")).unwrap(), marker);
    assert!(!s.state.join("memory.md").exists());
    drop(writer);

    let original = fs::read(&sqlite).unwrap();
    let previous = backup(&s.json(&["storage", "markdown"]));
    assert_eq!(fs::read(previous).unwrap(), original);
    assert!(!sqlite.exists());
    assert!(!s.state.join("memory.sqlite3-wal").exists());
    assert!(!s.state.join("memory.sqlite3-shm").exists());
    assert!(
        s.call(&["recall", "Install a package"], "")
            .contains("pnpm")
    );
}
