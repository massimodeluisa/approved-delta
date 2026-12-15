mod shared;
use serde_json::{Value, json};
use shared::{Sandbox, feed};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};
const SETTINGS: &str = ".claude/settings.local.json";
const RULES: &str = ".grok/rules/approved-delta.md";
const PLUGIN: &str = ".opencode/plugins/approved-delta.js";
fn install(s: &Sandbox) -> Value {
    s.json(&["install", "--project", "."])
}
fn detach(s: &Sandbox) -> Value {
    s.json(&["uninstall", "--project", "."])
}
fn read(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn event(s: &Sandbox, text: &str) -> Value {
    json!({
        "cwd": s.repo,
        "prompt": text,
        "hook_event_name": "UserPromptSubmit",
        "session_id": "a"
    })
}
fn hook(s: &Sandbox, host: &str, msg: &str) -> String {
    s.call(&["hook", host], &event(s, msg).to_string())
}
fn git(s: &Sandbox, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(&s.repo)
            .env_clear()
            .env("HOME", s.home.path())
            .env("PATH", "/usr/bin:/bin")
            .args(args)
            .status()
            .unwrap()
            .success()
    )
}
#[test]
fn repeated_install_exec_and_detach_preserve_the_rest() {
    let s = Sandbox::new();
    let old = json!({
        "theme": "dark",
        "hooks": {
            "Stop": [{
                "matcher": ".*",
                "hooks": [{"type": "command", "command": "something_else"}]
            }]
        }
    });
    let settings = s.write(s.repo.join(SETTINGS), old.to_string());
    let plan = s.json(&["install", "--project", ".", "--dry-run"]);
    assert_eq!(plan["dry_run"], true);
    assert_eq!(read(&settings), old);
    assert!(!s.state.join("approved-delta").exists());
    install(&s);
    assert!(
        install(&s)["hosts"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v == "unchanged")
    );
    let plugin = s.repo.join(PLUGIN);
    assert!(
        fs::read_to_string(&plugin)
            .unwrap()
            .contains("session.hook")
    );
    let doc = read(&settings);
    let cmd = doc["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let mut shell = Command::new("/bin/sh");
    shell
        .current_dir(&s.repo)
        .env_clear()
        .env("HOME", s.home.path())
        .args(["-c", cmd]);
    let output = feed(shell, &event(&s, "Always use bun.").to_string());
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("bun"));
    assert!(hook(&s, "opencode", "Install a package").contains("bun"));
    for (p, mode) in [
        (&s.state, 0o700),
        (&s.state.join("memory.sqlite3"), 0o600),
        (&s.state.join("approved-delta"), 0o700),
    ] {
        assert_eq!(p.metadata().unwrap().permissions().mode() & 0o777, mode)
    }
    detach(&s);
    assert_eq!(read(settings), old);
    assert!(!plugin.exists());
    assert!(!s.repo.join(RULES).exists());
    assert_eq!(s.json(&["list"])[0]["topic"], "packages");
    assert_eq!(hook(&s, "claude", "Install a package"), "");
}
#[test]
fn malformed_and_secondary_events_are_silent() {
    let s = Sandbox::new();
    install(&s);
    for field in [
        "isSubagent",
        "agent_id",
        "is_auto_wake",
        "isSidechain",
        "isMeta",
        "agentId",
    ] {
        let mut row = event(&s, "Always use pnpm.");
        row[field] = json!(true);
        assert_eq!(s.call(&["hook", "claude"], &row.to_string()), "")
    }
    let payload = event(&s, "Always use pnpm.").to_string();
    let mut cmd = s.command(&["hook", "claude"]);
    cmd.env("GROK_HOOK_EVENT", "user_prompt_submit");
    assert!(feed(cmd, &payload).stdout.is_empty());
    let mut outside = event(&s, "Always use pnpm.");
    outside["cwd"] = json!(s.home.path());
    for input in [
        "{malformed:".into(),
        outside.to_string(),
        "a".repeat(1024 * 1024 + 100),
        "[]".into(),
    ] {
        let result = feed(s.command(&["hook", "codex"]), &input);
        assert!(result.status.success() && result.stderr.is_empty() && result.stdout.is_empty())
    }
    assert_eq!(s.json(&["evidence"]), json!([]))
}
#[test]
fn preserve_unowned_and_edited_files() {
    let s = Sandbox::new();
    install(&s);
    let grok = json!({
        "workspaceRoot": s.repo,
        "sessionId": "one",
        "hookEventName": "user_prompt_submit",
        "prompt": "Always use pnpm."
    });
    s.call(&["hook", "grok"], &grok.to_string());
    let rules = s.repo.join(RULES);
    assert!(fs::read_to_string(&rules).unwrap().contains("pnpm"));
    git(&s, &["check-ignore", "-q", "--", RULES]);
    fs::write(&rules, "My note").unwrap();
    hook(&s, "codex", "From now on, use yarn.");
    assert_eq!(fs::read_to_string(&rules).unwrap(), "My note");
    detach(&s);
    assert_eq!(fs::read_to_string(rules).unwrap(), "My note");
    let file = s.write(s.repo.join(PLUGIN), "Personal code");
    assert!(
        !s.command(&["install", "--project", "."])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "Personal code")
}
#[test]
fn git_negation_tracked_rules_and_links_never_receive_preferences() {
    let s = Sandbox::new();
    install(&s);
    let path = s.repo.join(RULES);
    let exclude = s.repo.join(".git/info/exclude");
    let old = fs::read(&exclude).unwrap();
    s.write(s.repo.join(".gitignore"), format!("!{RULES}\n"));
    hook(&s, "claude", "Always use pnpm.");
    assert!(!path.exists());
    assert_eq!(fs::read(&exclude).unwrap(), old);
    s.write(s.repo.join(".gitignore"), "\n");
    hook(&s, "claude", "Install a package.");
    let previous = fs::read(&path).unwrap();
    git(&s, &["add", "--force", "--", RULES]);
    hook(&s, "codex", "Always use npm.");
    detach(&s);
    assert_eq!(fs::read(&path).unwrap(), previous);
    let s = Sandbox::new();
    install(&s);
    let elsewhere = s.home.path().join("other");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, s.repo.join(".grok/rules")).unwrap();
    hook(&s, "claude", "Always use bun.");
    assert_eq!(fs::read_dir(elsewhere).unwrap().count(), 0)
}
#[test]
fn invalid_config_never_leaves_a_half_install() {
    let s = Sandbox::new();
    let file = s.write(s.repo.join(SETTINGS), "{}");
    let invalid = s.write(s.repo.join(".codex/hooks.json"), r#"{"hooks":null}"#);
    assert!(
        !s.command(&["install", "--project", "."])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "{}");
    assert_eq!(read(invalid), json!({"hooks":null}));
    assert!(!s.state.join("approved-delta").exists());
    assert_eq!(s.json(&["doctor"])["hosts"], json!({}))
}
#[test]
fn doctor_distinguishes_registration_delivery_and_drift() {
    let s = Sandbox::new();
    install(&s);
    let initial = s.json(&["doctor"]);
    assert_eq!(initial["runtime_matches_install"], true);
    assert_eq!(initial["hosts"].as_object().unwrap().len(), 4);
    assert!(
        initial["hosts"]
            .as_object()
            .unwrap()
            .values()
            .all(|r| r["configuration"] == "registered" && r["last_prompt"].is_null())
    );
    hook(&s, "codex", "Hello");
    s.write(s.repo.join(SETTINGS), "{}");
    let later = s.json(&["doctor"]);
    assert!(later["hosts"]["codex"]["last_prompt"].is_string());
    assert_ne!(later["hosts"]["claude"]["configuration"], "registered");
}
#[test]
fn linked_personal_settings_remain_linked() {
    let s = Sandbox::new();
    let link = s.home.path().join(".claude/settings.json");
    let file = s.write("config/personal.json", r#"{"other":true}"#);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&file, &link).unwrap();
    s.json(&["install", "--hosts", "claude"]);
    assert!(link.is_symlink());
    assert_eq!(read(&file)["other"], true);
    assert_eq!(read(&file)["hooks"]["Stop"].as_array().unwrap().len(), 1);
    s.json(&["uninstall", "--hosts", "claude"]);
    assert!(link.is_symlink());
    assert_eq!(read(&file), json!({"other":true}))
}
#[test]
fn bounded_context_and_local_exports() {
    let s = Sandbox::new();
    install(&s);
    for text in [
        "The project codename is Robin.",
        "Always use bun.",
        "Never use em dashes.",
        "Use Conventional Commits.",
        "Keep commit subjects under 60 characters.",
        "Always reply in Italian.",
        "Never run the typecheck.",
    ] {
        hook(&s, "claude", text);
    }
    let msg = s.call(
        &[
            "recall",
            "Write the project codename in a commit message and check the package.",
        ],
        "",
    );
    assert_eq!(msg.lines().count(), 6, "{msg}");
    let facts = s.json(&["export", "--format", "gbrain", "--entity", "local"]);
    assert_eq!(facts.as_array().unwrap().len(), 1);
    assert_eq!(facts[0]["kind"], "fact");
    let check: Value =
        serde_json::from_str(&s.call(&["check", "Install a package"], "bun add demo")).unwrap();
    assert_eq!(check["packages"], "match");
    let stop = json!({
        "cwd": s.repo,
        "session_id": "a",
        "hook_event_name": "Stop",
        "last_assistant_message": "npm install never-save-me"
    });
    hook(&s, "claude", "Install a package");
    s.call(&["hook", "claude"], &stop.to_string());
    let raw = fs::read(s.state.join("memory.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("never-save-me"));
    assert_eq!(s.json(&["log"]).as_array().unwrap().len(), 7)
}
