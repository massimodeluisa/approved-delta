mod shared;

use serde_json::{Value, json};
use shared::{Sandbox, feed};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn hook(s: &Sandbox, host: &str, event: Value) -> String {
    s.call(&["hook", host], &event.to_string())
}

fn installed_hook(s: &Sandbox, command: &Value, event: Value) -> String {
    let mut child = Command::new("/bin/sh");
    child
        .env_clear()
        .env("HOME", s.home.path())
        .args(["-c", command.as_str().unwrap()]);
    let result = feed(child, &event.to_string());
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn adapters_are_opt_in_and_preserve_other_configuration() {
    let s = Sandbox::new();
    let preview = s.json(&["install", "--dry-run", "--hosts", "gemini"]);
    assert_eq!(preview["hosts"]["gemini"], "register");
    assert!(!s.state.exists());
    let original = s.json(&["install"]);
    assert_eq!(original["hosts"].as_object().unwrap().len(), 4);
    let cursor = s.write(
        ".cursor/hooks.json",
        r#"{"version":1,"hooks":{"beforeSubmitPrompt":[{"command":"./other"}],"sessionEnd":[{"command":"./keep"}]}}"#,
    );
    let gemini = s.write(
        ".gemini/settings.json",
        r#"{"ui":{"theme":"dark"},"hooks":{"BeforeAgent":[{"hooks":[{"type":"command","command":"./keep"}]}]}}"#,
    );
    let old_cursor = read(&cursor);
    let old_gemini = read(&gemini);
    let copilot = s.home.path().join(".copilot/hooks/approved-delta.json");
    let hosts = &["--hosts", "cursor", "gemini", "copilot"];
    let preview = s.json(&[&["install", "--dry-run"][..], hosts].concat());
    assert_eq!(preview["hosts"].as_object().unwrap().len(), 3);
    assert_eq!(read(&cursor), old_cursor);
    assert_eq!(read(&gemini), old_gemini);
    assert!(!copilot.exists());
    s.json(&[&["install"][..], hosts].concat());
    let doc = s.json(&["doctor"]);
    for host in &hosts[1..] {
        assert_eq!(doc["hosts"][host]["configuration"], "registered");
    }
    assert_eq!(
        read(&cursor)["hooks"]["beforeSubmitPrompt"][0]["command"],
        "./other"
    );
    assert_eq!(read(&gemini)["ui"]["theme"], "dark");
    assert_eq!(read(&copilot)["version"], 1);
    let same = s.json(&[&["install"][..], hosts].concat());
    for host in &hosts[1..] {
        assert_eq!(same["hosts"][host], "unchanged");
    }
    s.json(&[&["uninstall"][..], hosts].concat());
    assert_eq!(read(&cursor), old_cursor);
    assert_eq!(read(&gemini), old_gemini);
    assert!(!copilot.exists());
    assert_eq!(
        s.json(&[&["uninstall"][..], hosts].concat())["hosts"],
        json!({})
    );
    assert_eq!(s.json(&["doctor"])["hosts"].as_object().unwrap().len(), 4);
}

#[test]
fn gemini_injects_per_prompt_and_observes_one_final_response() {
    let s = Sandbox::new();
    s.json(&["install", "--hosts", "gemini"]);
    s.call(&["record"], "Always use pnpm.");
    let config = read(&s.home.path().join(".gemini/settings.json"));
    let before = json!({
        "cwd": s.repo,
        "session_id": "gemini-a",
        "hook_event_name": "BeforeAgent",
        "prompt": "Install a package."
    });
    let command = &config["hooks"]["BeforeAgent"][0]["hooks"][0]["command"];
    let prompt: Value = serde_json::from_str(&installed_hook(&s, command, before)).unwrap();
    assert!(
        prompt["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("pnpm")
    );
    assert!(prompt["hookSpecificOutput"].get("hookEventName").is_none());
    let after = json!({
        "cwd": s.repo,
        "session_id": "gemini-a",
        "hook_event_name": "AfterAgent",
        "prompt": "Install a package.",
        "prompt_response": "pnpm install sample",
        "stop_hook_active": false
    });
    let command = &config["hooks"]["AfterAgent"][0]["hooks"][0]["command"];
    assert_eq!(installed_hook(&s, command, after).trim(), "{}");
    let doc = s.json(&["doctor"]);
    assert!(doc["hosts"]["gemini"]["last_prompt"].is_string());
    assert!(doc["hosts"]["gemini"]["last_stop"].is_string());
}

#[test]
fn cursor_uses_workspace_roots_and_preserves_prompt() {
    let s = Sandbox::new();
    s.json(&[
        "install",
        "--project",
        s.repo.to_str().unwrap(),
        "--hosts",
        "cursor",
    ]);
    let config = read(&s.repo.join(".cursor/hooks.json"));
    let captured = installed_hook(
        &s,
        &config["hooks"]["beforeSubmitPrompt"][0]["command"],
        json!({
            "hook_event_name": "beforeSubmitPrompt",
            "workspace_roots": [s.repo],
            "conversation_id": "cursor-a",
            "generation_id": "one",
            "prompt": "Always use pnpm."
        }),
    );
    assert!(captured.is_empty());
    let output = hook(
        &s,
        "cursor",
        json!({
            "hook_event_name": "sessionStart",
            "workspace_roots": [s.repo],
            "session_id": "cursor-b",
            "is_background_agent": false
        }),
    );
    assert!(
        serde_json::from_str::<Value>(&output).unwrap()["additional_context"]
            .as_str()
            .unwrap()
            .contains("pnpm")
    );
    for roots in [
        json!([]),
        json!([s.repo, s.home.path()]),
        json!(["relative"]),
    ] {
        let event = json!({
            "hook_event_name": "sessionStart",
            "workspace_roots": roots,
            "session_id": "ignored",
            "cwd": s.repo
        });
        assert!(hook(&s, "cursor", event).is_empty());
    }
}

#[test]
fn copilot_without_a_session_can_only_record_explicit_decisions() {
    let s = Sandbox::new();
    s.json(&[
        "install",
        "--project",
        s.repo.to_str().unwrap(),
        "--hosts",
        "copilot",
        "claude",
    ]);
    let config = read(&s.repo.join(".github/hooks/approved-delta.json"));
    let bash = &config["hooks"]["userPromptSubmitted"][0]["bash"];
    for ts in [1000, 2000] {
        let input = json!({"cwd":s.repo,"timestamp":ts,"prompt":"Use yarn."});
        assert!(installed_hook(&s, bash, input).is_empty());
    }
    assert_eq!(s.json(&["evidence"]), json!([]));
    let session_start = &config["hooks"]["sessionStart"][0]["bash"];
    let initial = installed_hook(
        &s,
        session_start,
        json!({
            "cwd": s.repo,
            "timestamp": 3000,
            "source": "startup",
            "initialPrompt": "Always use pnpm."
        }),
    );
    assert!(initial.is_empty());
    assert_eq!(s.json(&["evidence"]), json!([]));
    let duplicate = json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "copilot-source",
        "timestamp": "2026-01-01T00:00:00Z",
        "cwd": s.repo,
        "prompt": "Always use pnpm."
    });
    assert!(hook(&s, "claude", duplicate.clone()).is_empty());
    assert_eq!(s.json(&["evidence"]), json!([]));
    let output = hook(
        &s,
        "copilot",
        json!({
            "hook_event_name": "UserPromptSubmit",
            "cwd": s.repo,
            "prompt": "Always use pnpm."
        }),
    );
    assert!(output.is_empty());
    let output = hook(
        &s,
        "copilot",
        json!({
            "hook_event_name": "SessionStart",
            "cwd": s.repo,
            "source": "startup",
            "initial_prompt": "Install a package."
        }),
    );
    assert!(
        serde_json::from_str::<Value>(&output).unwrap()["additionalContext"]
            .as_str()
            .unwrap()
            .contains("pnpm")
    );
    let evidence = s.json(&["evidence"]);
    assert_eq!(evidence.as_array().unwrap().len(), 1);
    let claude = json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "claude-source",
        "timestamp": "2026-01-01T00:00:00Z",
        "transcript_path": s.repo.join("unused.jsonl"),
        "cwd": s.repo,
        "prompt": "Always use bun."
    });
    assert!(hook(&s, "claude", claude).contains("receipt"));
    assert_eq!(s.json(&["evidence"]).as_array().unwrap().len(), 2);
}

#[test]
fn overrides_follow_the_native_directories() {
    let s = Sandbox::new();
    let home = s.home.path().canonicalize().unwrap();
    let copilot = home.join("copilot-config");
    let gemini = home.join("gemini-config");
    let mut cmd = s.command(&["install", "--hosts", "copilot", "gemini"]);
    cmd.env("COPILOT_HOME", &copilot)
        .env("GEMINI_CLI_HOME", &gemini);
    assert!(feed(cmd, "").status.success());
    assert!(copilot.join("hooks/approved-delta.json").is_file());
    assert!(gemini.join(".gemini/settings.json").is_file());
    assert!(!s.home.path().join(".copilot").exists());
    assert!(!s.home.path().join(".gemini").exists());
    let mut cmd = s.command(&["uninstall"]);
    cmd.env("COPILOT_HOME", &copilot)
        .env("GEMINI_CLI_HOME", &gemini);
    assert!(feed(cmd, "").status.success());
    assert!(!copilot.join("hooks/approved-delta.json").exists());
    assert!(!gemini.join(".gemini/settings.json").exists());
}

#[test]
fn new_adapters_refuse_links_and_conflicting_formats() {
    let s = Sandbox::new();
    let outside = s.write("original.json", "{}\n");
    fs::create_dir(s.home.path().join(".cursor")).unwrap();
    symlink(&outside, s.home.path().join(".cursor/hooks.json")).unwrap();
    assert!(
        !feed(s.command(&["install", "--hosts", "cursor"]), "")
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(outside).unwrap(), "{}\n");
    let gemini = s.write(".gemini/settings.json", "{\"hooks\":null}\n");
    assert!(
        !feed(s.command(&["install", "--hosts", "gemini"]), "")
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(gemini).unwrap(), "{\"hooks\":null}\n");
    let duplicate = "{\"ui\":false,\"ui\":true}\n";
    let gemini = s.write(".gemini/settings.json", duplicate);
    assert!(
        !feed(s.command(&["install", "--hosts", "gemini"]), "")
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(gemini).unwrap(), duplicate);
    let copilot = s.write(".copilot/hooks/approved-delta.json", "{}\n");
    assert!(
        !feed(s.command(&["install", "--hosts", "copilot"]), "")
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(copilot).unwrap(), "{}\n");
}
