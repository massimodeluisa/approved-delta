mod shared;

use serde_json::json;
use shared::{Sandbox, feed};
use std::{fs, os::unix::fs::MetadataExt};

#[test]
fn invalid_inputs_leave_decisions_and_privileged_hosts_untouched() {
    let s = Sandbox::new();
    let path = s.write("bot/MEMORY.md", "User: Always use pnpm.");
    let before = fs::read(&path).unwrap();
    s.json(&["install", "--hosts", "claude", "--project", "."]);
    let base = json!({
        "hook_event_name":"UserPromptSubmit",
        "session_id":"sample",
        "cwd":s.repo,
        "prompt":"Always use pnpm."
    });

    let mut too_large = base.clone();
    too_large["message"] = json!("x".repeat(1024 * 1024));
    for input in ["{".to_owned(), too_large.to_string()] {
        let ignored = feed(s.command(&["hook", "claude"]), &input);
        assert!(ignored.status.success());
        assert!(ignored.stdout.is_empty() && ignored.stderr.is_empty());
    }
    assert!(
        s.call(&["hook", "codex"], &base.to_string())
            .trim()
            .is_empty()
    );
    assert!(
        !feed(s.command(&["record"]), &"x".repeat(3601))
            .status
            .success()
    );
    assert!(
        !feed(
            s.command(&["check", "install a package"]),
            &"x".repeat(65537)
        )
        .status
        .success()
    );
    assert_eq!(s.json(&["list"]), json!([]));
    assert_eq!(s.json(&["evidence"]), json!([]));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn an_inspection_keeps_the_original_markdown_file() {
    let s = Sandbox::new();
    s.json(&["storage", "markdown"]);
    s.call(&["record"], "Always use pnpm.");
    let path = s.state.join("memory.md");
    let before = fs::metadata(&path).unwrap().ino();
    for command in [
        &["list"][..],
        &["log"],
        &["status"],
        &["recall", "Install a JavaScript package"],
        &["export"],
        &["evidence"],
        &["check", "Install a JavaScript package"],
    ] {
        s.call(command, "");
        assert_eq!(fs::metadata(&path).unwrap().ino(), before);
    }
    assert!(!s.state.join("memory.sqlite3").exists());
}

#[test]
fn an_oversized_private_file_cannot_be_adopted_or_replaced() {
    let s = Sandbox::new();
    let path = s.home.path().join("shared.md");
    s.json(&["memory", "markdown", "--file", path.to_str().unwrap()]);
    let contents = "x".repeat(256 * 1024 + 1);
    fs::write(&path, &contents).unwrap();
    let response = feed(s.command(&["memory", "sync"]), "");
    assert!(!response.status.success());
    assert!(String::from_utf8_lossy(&response.stderr).contains("262144"));
    assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    assert!(s.json(&["memory", "status"])["error"].is_string());
}

#[test]
fn history_rejects_event_only_clients_before_opening_state() {
    let s = Sandbox::new();
    for client in ["cursor", "gemini", "copilot"] {
        let invalid = feed(s.command(&["history", "--apply", "--hosts", client]), "");
        assert_eq!(invalid.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("History import supports"));
    }
    assert!(!s.state.exists());
}
