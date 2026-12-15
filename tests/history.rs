mod shared;
use rusqlite::Connection;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde_json::{Value, json};
use shared::Sandbox;
use std::{fs, os::unix::fs::symlink, path::PathBuf};

const DAY: &str = "2026-04-04T12:00:00Z";
const ASK: &str = "Always use pnpm instead of npm.";
fn claude(s: &Sandbox, text: &str) -> Value {
    json!({
        "type": "user",
        "cwd": s.repo,
        "timestamp": DAY,
        "sessionId": "a",
        "message": {"role": "user", "content": text},
    })
}

fn codex(s: &Sandbox, source: &str) -> String {
    let meta = json!({
        "type": "session_meta",
        "payload": {"id": "b", "source": source, "cwd": s.repo},
    });
    let message = |role, text| {
        json!({
            "timestamp": DAY,
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": role,
                "content": [{"type": "input_text", "text": text}],
            },
        })
    };
    let answer = message("assistant", "Always use yarn.");
    let user = message("user", ASK);
    format!("{meta}\n{answer}\n{user}\n")
}
fn opencode(s: &Sandbox) -> PathBuf {
    let path = s.write(".local/share/opencode/opencode.db", []);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id, directory, parent_id, fork_session_id);
         CREATE TABLE session_message(session_id, time_created, type, data);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO session_v2 VALUES('d',?,NULL,NULL)",
        [s.repo.to_str().unwrap()],
    )
    .unwrap();
    for role in ["user", "synthetic"] {
        db.execute(
            "INSERT INTO session_message VALUES('d',1775304000000,?,?)",
            (role, json!({"text":ASK}).to_string()),
        )
        .unwrap();
    }
    path
}

#[test]
fn four_sources_preview_import_and_replay() {
    let s = Sandbox::new();
    let mut rows = vec![
        claude(&s, ASK),
        claude(&s, "The project codename is Quail."),
        claude(&s, "For all projects, use yarn."),
        claude(&s, "Password: never-store-this"),
    ];
    for field in ["isSidechain", "isMeta", "isCompactSummary", "toolUseResult"] {
        let mut f = claude(&s, "Always use npm.");
        f[field] = json!(true);
        rows.push(f);
    }
    let mut f = claude(&s, "Always use npm.");
    f["promptSource"] = json!("system");
    rows.push(f);
    let mut f = claude(&s, "");
    f["message"]["content"] = json!([{"type":"tool_result","text":"Always use npm."}]);
    rows.push(f);
    s.write(
        ".claude/projects/ex/a.jsonl",
        rows.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    for kind in ["cli", "exec", "sub_agent"] {
        s.write(format!(".codex/sessions/{kind}.jsonl"), codex(&s, kind));
    }
    let row = json!({"session_id":"c","timestamp":DAY,"prompt":ASK});
    let bash = json!({"session_id":"c","timestamp":DAY,"is_bash":true,"prompt":"Always use npm."});
    s.write(
        ".grok/sessions/g/prompt_history.jsonl",
        format!("{row}\n{bash}\n"),
    );
    s.write(
        ".grok/sessions/g/c/summary.json",
        json!({"info":{"cwd":s.repo},"agent_id":"normal","session_kind":"main"}).to_string(),
    );
    let file = opencode(&s);
    let saved = fs::read(&file).unwrap();
    let preview = s.json(&["history"]);
    assert_eq!(preview["candidate_count"], 4, "{preview}");
    for h in ["claude", "codex", "grok", "opencode"] {
        assert_eq!(preview["sources"][h]["recognized"], 1)
    }
    assert_eq!(preview["sources"]["claude"]["held_back"], 2);
    assert!(!s.state.exists());
    let first = s.json(&["history", "--apply"]);
    assert_eq!(first["observations_added"], 4);
    assert_eq!(first["changes"], 1);
    assert_eq!(s.json(&["history", "--apply"])["observations_added"], 0);
    assert_eq!(
        s.json(&["list"])[0]["text"],
        "Use pnpm for JavaScript packages."
    );
    assert_eq!(fs::read(&file).unwrap(), saved);
    let raw = fs::read(s.state.join("memory.sqlite3")).unwrap();
    for text in [s.repo.to_str().unwrap(), "never-store-this", "Quail", ASK] {
        assert!(!String::from_utf8_lossy(&raw).contains(text))
    }
}
#[test]
fn older_data_never_replaces_a_live_preference_or_undo() {
    let s = Sandbox::new();
    s.write(".claude/projects/ex/a.jsonl", claude(&s, ASK).to_string());
    s.call(&["record"], "Always use yarn.");
    assert_eq!(s.json(&["history", "--apply"])["protected_live"], 1);
    assert!(
        s.json(&["list"])[0]["text"]
            .as_str()
            .unwrap()
            .contains("yarn")
    );
    s.json(&["undo", "1"]);
    assert_eq!(s.json(&["history", "--apply"])["protected_live"], 1);
    assert_eq!(s.json(&["list"]), json!([]))
}
#[test]
fn dates_scopes_and_oversized_records() {
    let s = Sandbox::new();
    let mut body = "x".repeat(1024 * 1024 + 1);
    for at in [1775303999i64, 1775304000, 1775304000001] {
        let mut row = claude(&s, ASK);
        row["timestamp"] = json!(at);
        body += &format!("\n{row}")
    }
    let mut row = claude(&s, ASK);
    row["cwd"] = json!(s.home.path());
    body += &format!("\n{row}\n");
    s.write(".claude/projects/a/a.jsonl", body);
    let got = s.json(&["history", "--before", DAY, "--project", "."]);
    assert_eq!(got["candidate_count"], 1);
    assert_eq!(got["sources"]["claude"]["oversize_records"], 1);
    assert_eq!(got["sources"]["claude"]["outside_dates"], 3);
    assert_eq!(s.json(&["history", "--since", DAY])["candidate_count"], 2);
    assert_eq!(
        s.json(&["history", "--project", ".."])["candidate_count"],
        0
    )
}
#[test]
fn archive_decoding_and_link_boundaries() {
    let s = Sandbox::new();
    let body = codex(&s, "cli");
    let mut data = compress_to_vec(body.as_bytes(), CompressionLevel::Fastest);
    data.extend(compress_to_vec(body.as_bytes(), CompressionLevel::Fastest));
    let archive = s.write(".codex/archived_sessions/old.jsonl.zst", data);
    symlink(&archive, archive.with_file_name("alias.jsonl.zst")).unwrap();
    let result = s.json(&["history", "--hosts", "codex"]);
    assert_eq!(result["sources"]["codex"]["files"], 1);
    assert_eq!(result["candidate_count"], 2, "{result}");
    assert_eq!(s.json(&["history", "--apply"])["observations_added"], 1);
}

#[test]
fn oversized_and_hard_linked_archives_do_not_hide_other_sources() {
    let s = Sandbox::new();
    let path = s.write(".claude/projects/a/oversize.jsonl", []);
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let other = s.write("outside.jsonl", claude(&s, "Always use npm.").to_string());
    fs::hard_link(other, s.home.path().join(".claude/projects/a/alias.jsonl")).unwrap();
    s.write(".claude/projects/a/a.jsonl", claude(&s, ASK).to_string());

    let result = s.json(&["history", "--hosts", "claude"]);
    assert_eq!(result["candidate_count"], 1);
    assert_eq!(result["sources"]["claude"]["oversize_files"], 1);
    assert_eq!(result["sources"]["claude"]["unreadable"], 1);
    assert_eq!(result["sources"]["claude"]["scan_limited"], 1);
}

#[test]
fn legacy_opencode_excludes_synthetic_and_multipart_messages() {
    let s = Sandbox::new();
    let path = s.write(".local/share/opencode/opencode.db", []);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE session(id, directory, parent_id);
         CREATE TABLE message(session_id, id, time_created, data);
         CREATE TABLE part(message_id, data);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO session VALUES('s',?,NULL)",
        [s.repo.to_str().unwrap()],
    )
    .unwrap();
    for id in 1..=3 {
        db.execute(
            "INSERT INTO message VALUES('s',?,1775304000000,?)",
            (id, json!({"role":"user"}).to_string()),
        )
        .unwrap();
        for _ in 0..if id == 3 { 2 } else { 1 } {
            db.execute(
                "INSERT INTO part VALUES(?,?)",
                (
                    id,
                    json!({"type":"text","synthetic":id==2,"text":ASK}).to_string(),
                ),
            )
            .unwrap();
        }
    }
    drop(db);
    assert_eq!(s.json(&["history"])["candidate_count"], 1)
}
