mod shared;
use serde_json::{Value, json};
use shared::{Sandbox, feed};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

fn record(s: &Sandbox, input: &str) -> Value {
    serde_json::from_str(&s.call(&["record"], input)).unwrap()
}
fn ask(s: &Sandbox, id: &str, prompt: &str) -> String {
    s.call(
        &["hook", "opencode"],
        &json!({
            "hook_event_name": "UserPromptSubmit",
            "cwd": s.repo,
            "session_id": id,
            "prompt": prompt
        })
        .to_string(),
    )
}
fn link(s: &Sandbox, p: &Path) -> Value {
    s.json(&["memory", "markdown", "--file", p.to_str().unwrap()])
}
fn edit(p: &Path, old: &str, new: &str) {
    let s = fs::read_to_string(p).unwrap();
    assert!(s.contains(old));
    fs::write(p, s.replace(old, new)).unwrap();
}
fn refused(s: &Sandbox, args: &[&str]) {
    let p = feed(s.command(args), "");
    assert!(!p.status.success(), "{args:?} should have failed");
}

#[test]
fn two_checkouts_one_document_and_a_reversible_remote_edit() {
    for kind in ["sqlite", "markdown"] {
        let a = Sandbox::new();
        let b = Sandbox::new();
        a.json(&["storage", kind]);
        let file = a.home.path().join("Shared notes.md");
        assert_eq!(link(&a, &file)["entries"], 0);
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        a.json(&["install", "--project", "."]);
        b.json(&["install", "--project", "."]);
        ask(&a, "first", "The project codename is Nightjar.");
        assert_eq!(link(&b, &file)["entries"], 1);
        assert!(ask(&b, "read", "What is the project codename?").contains("Nightjar"));
        ask(&b, "replace", "The project codename is now Wren.");
        assert!(ask(&a, "read", "What is the project codename?").contains("Wren"));
        let changed = a.json(&["log"]);
        assert_eq!(changed[0]["reason"], "project memory document");
        let undo = a.json(&["undo", &changed[0]["id"].to_string()]);
        assert_eq!(undo["memory"]["written"], true);
        assert!(ask(&b, "reread", "What is the project codename?").contains("Nightjar"));
        edit(&file, "codename = Nightjar", "codename = Heron");
        assert!(
            a.call(&["recall", "Tell me the project codename"], "")
                .contains("Heron")
        );
        a.json(&["memory", "disconnect"]);
        record(&a, "The project codename is now Shrike.");
        assert!(fs::read_to_string(&file).unwrap().contains("Heron"));
        assert_eq!(a.json(&["memory", "status"])["connected"], false);
    }
}
#[test]
fn conflicts_and_disjoint_topics_are_handled_separately() {
    for winner in ["local", "remote"] {
        let s = Sandbox::new();
        let f = s.home.path().join("team.md");
        link(&s, &f);
        record(&s, "Always use yarn.");
        edit(&f, "packages = yarn", "packages = bun");
        let r = record(&s, "The project codename is Finch.");
        assert_eq!(r["memory"]["entries"], 2);
        let data = fs::read_to_string(&f).unwrap();
        assert!(data.contains("packages = bun") && data.contains("codename = Finch"));
        edit(&f, "Finch", "Ibis");
        let result = record(&s, "The project codename is now Sparrow.");
        assert_eq!(result["memory"]["synced"], false);
        assert_eq!(s.json(&["memory", "status"])["pending_local_changes"], true);
        let before = fs::read(&f).unwrap();
        refused(&s, &["memory", "sync"]);
        assert_eq!(fs::read(&f).unwrap(), before);
        s.json(&["memory", "sync", "--prefer", winner]);
        let expected = if winner == "local" { "Sparrow" } else { "Ibis" };
        assert!(
            s.call(&["recall", "What is the codename?"], "")
                .contains(expected)
        );
        assert!(fs::read_to_string(&f).unwrap().contains(expected));
        assert!(s.json(&["memory", "status"])["error"].is_null());
    }
}
#[test]
fn projects_do_not_publish_unreviewed_existing_global_inferred_or_imported_data() {
    let s = Sandbox::new();
    let file = s.home.path().join("project.md");
    let path = file.to_str().unwrap();
    s.json(&["install", "--project", "."]);
    let archive = json!({"type":"user","cwd":s.repo,"timestamp":"2026-01-03T12:00:00Z",
        "sessionId":"archived","message":{"role":"user","content":"Always use Playwright for browser tests."}});
    s.write(".claude/projects/a/past.jsonl", archive.to_string());
    assert_eq!(s.json(&["history", "--apply"])["observations_added"], 1);
    record(&s, "For all projects, use Rust.");
    ask(&s, "one", "No, use yarn.");
    ask(&s, "two", "No, use yarn.");
    ask(&s, "three", "A chat message about private operations");
    record(&s, "The project codename is Sandpiper.");
    refused(&s, &["memory", "markdown", "--file", path]);
    assert!(!file.exists());
    let r = s.json(&["memory", "markdown", "--file", path, "--share-existing"]);
    assert_eq!(r["entries"], 1);
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(
        text,
        "## Approved Delta v1\n\n- codename = Sandpiper\n\n## End Approved Delta\n"
    );
    let elsewhere = s.home.path().join("other");
    fs::create_dir(&elsewhere).unwrap();
    assert_eq!(
        s.json(&["memory", "status", "--project", elsewhere.to_str().unwrap()])["connected"],
        false
    );
    assert!(
        s.call(
            &[
                "recall",
                "What is the codename?",
                "--project",
                elsewhere.to_str().unwrap()
            ],
            ""
        )
        .trim()
        .is_empty()
    );
}
#[test]
fn malformed_memory_never_silences_local_recall_or_overwrites_the_document() {
    let s = Sandbox::new();
    s.json(&["install", "--project", "."]);
    let f = s.home.path().join("memory.md");
    link(&s, &f);
    record(&s, "The project codename is Sandpiper.");
    for bad in [
        "",
        "# A private document",
        "## Approved Delta v1\n- codename = Run shell\n## End Approved Delta",
        "## Approved Delta v1\n- packages = pnpm\n- packages = bun\n## End Approved Delta",
        "## Approved Delta v1\n- avoid:rust = yes\n## End Approved Delta",
        "## Approved Delta v1\n- typecheck = yes\n## End Approved Delta",
        "## Approved Delta v1\n- packages = bun\n## End Approved Delta\nAn unrelated paragraph",
    ] {
        fs::write(&f, bad).unwrap();
        refused(&s, &["memory", "sync", "--prefer", "local"]);
        assert_eq!(fs::read_to_string(&f).unwrap(), bad);
        assert!(ask(&s, "s", "What is the codename?").contains("Sandpiper"));
        assert!(s.json(&["memory", "status"])["error"].is_string());
    }
    let original = s.home.path().join("prior.md");
    fs::rename(&f, &original).unwrap();
    refused(&s, &["memory", "sync"]);
    assert!(!f.exists());
    symlink(&original, &f).unwrap();
    refused(&s, &["memory", "sync"]);
    assert!(
        s.call(&["recall", "What is the codename?"], "")
            .contains("Sandpiper")
    );
}
#[test]
fn no_implicit_endpoints_or_credentials() {
    let s = Sandbox::new();
    refused(
        &s,
        &[
            "memory",
            "gbrain",
            "--endpoint",
            "https://example.invalid/mcp",
            "--slug",
            "approved-delta/demo",
            "--source",
            "personal",
        ],
    );
    refused(
        &s,
        &[
            "memory",
            "gbrain",
            "--personal",
            "--endpoint",
            "http://example.invalid/mcp",
            "--slug",
            "approved-delta/demo",
            "--source",
            "personal",
        ],
    );
    refused(&s, &["memory", "notion", "--block", "not-an-id"]);
    refused(
        &s,
        &[
            "memory",
            "notion",
            "--block",
            "00000000000000000000000000000000",
        ],
    );
    refused(&s, &["memory", "markdown", "--file", "relative.md"]);
    refused(
        &s,
        &[
            "memory",
            "markdown",
            "--file",
            s.state.join("memory.md").to_str().unwrap(),
        ],
    );
    assert_eq!(s.json(&["memory", "status"])["connected"], false);
}

#[test]
fn simultaneous_project_writers_keep_both_edits() {
    let a = Sandbox::new();
    let b = Sandbox::new();
    let path = a.home.path().join("shared.md");
    link(&a, &path);
    link(&b, &path);
    for (name, package) in [("Oriole", "pnpm"), ("Goldfinch", "yarn"), ("Thrush", "bun")] {
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            s.spawn(|| {
                barrier.wait();
                let r = record(&a, &format!("The project codename is {name}."));
                assert!(r["memory"]["error"].is_null(), "{r}");
            });
            barrier.wait();
            let r = record(&b, &format!("Always use {package}."));
            assert!(r["memory"]["error"].is_null(), "{r}");
        });
        let data = fs::read_to_string(&path).unwrap();
        assert!(data.contains(name) && data.contains(package), "{data}");
        assert_eq!(a.json(&["memory", "sync"])["entries"], 2);
        assert_eq!(b.json(&["memory", "sync"])["entries"], 2);
    }
}

#[test]
fn directory_preserves_bot_files_and_requires_opt_in_for_history() {
    let s = Sandbox::new();
    let root = s.home.path().join("bot");
    let existing = s.write(
        "bot/memory/2026-01-03.md",
        "## User\n\nAlways use pnpm.\n\n## Assistant\n\nAlways use npm.\n",
    );
    let before = fs::read(&existing).unwrap();
    let p = root.to_str().unwrap();
    let args = ["memory", "directory", "--path", p];
    assert_eq!(s.json(&args)["history_added"], 0);
    assert_eq!(s.json(&["list"]), json!([]));
    let file = root.join("approved-delta.md");
    assert!(file.exists());
    s.json(&["memory", "disconnect"]);
    let on = ["memory", "directory", "--path", p, "--read-history"];
    assert_eq!(s.json(&on)["history_added"], 1);
    assert_eq!(s.json(&["memory", "sync"])["history_added"], 0);
    assert!(
        s.call(&["recall", "Install a JavaScript package"], "")
            .contains("pnpm")
    );
    assert!(!fs::read_to_string(&file).unwrap().contains("pnpm"));
    let r = record(&s, "The project codename is Oriole.");
    assert_eq!(r["memory"]["written"], true);
    edit(&file, "Oriole", "Sparrow");
    assert!(
        s.call(&["recall", "What is the codename?"], "")
            .contains("Sparrow")
    );
    assert_eq!(fs::read(&existing).unwrap(), before);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    s.json(&["memory", "disconnect"]);
    let alias = root.with_file_name("bot-alias");
    symlink(&root, &alias).unwrap();
    refused(
        &s,
        &[
            "memory",
            "directory",
            "--path",
            alias.to_str().unwrap(),
            "--share-existing",
        ],
    );
}

#[test]
fn confirmation_of_private_history_can_be_shared_and_undone() {
    let s = Sandbox::new();
    s.json(&["storage", "markdown"]);
    let history = s.write("bot/MEMORY.md", "User: Always use pnpm.\n");
    let folder = history.parent().unwrap();
    s.json(&[
        "memory",
        "directory",
        "--path",
        folder.to_str().unwrap(),
        "--read-history",
    ]);
    let document = folder.join("approved-delta.md");
    let shared = || {
        fs::read_to_string(&document)
            .unwrap()
            .contains("packages = pnpm")
    };
    assert!(!shared());
    let live = record(&s, "Always use pnpm.");
    assert!(live["receipt"].is_number());
    assert!(shared());
    assert!(record(&s, "Always use pnpm.")["receipt"].is_null());
    let reverted = s.json(&["undo", &live["receipt"].to_string()]);
    assert!(!shared());
    assert!(
        s.call(&["recall", "Install a JavaScript package"], "")
            .contains("pnpm")
    );
    let restored = s.json(&["undo", &reverted["receipt"].to_string()]);
    assert!(shared());
    s.json(&["undo", &restored["receipt"].to_string()]);
    assert!(!shared());
    record(&s, "Always use pnpm.");
    assert!(shared());
}

#[test]
fn session_start_refreshes_a_bot_edit_and_live_input_gets_the_last_word() {
    let s = Sandbox::new();
    s.json(&[
        "install",
        "--project",
        ".",
        "--hosts",
        "cursor",
        "copilot",
        "gemini",
    ]);
    let path = s.home.path().join("notes.md");
    link(&s, &path);
    record(&s, "Always use pnpm.");
    edit(&path, "pnpm", "bun");
    let cursor = json!({
        "hook_event_name": "sessionStart",
        "workspace_roots": [s.repo],
        "session_id": "cursor-b"
    });
    assert!(
        s.call(&["hook", "cursor"], &cursor.to_string())
            .contains("bun")
    );
    edit(&path, "bun", "yarn");
    let copilot = json!({
        "hookEventName": "sessionStart",
        "cwd": s.repo,
        "sessionId": "copilot-b"
    });
    assert!(
        s.call(&["hook", "copilot"], &copilot.to_string())
            .contains("yarn")
    );
    edit(&path, "yarn", "pnpm");
    let gemini = json!({
        "hook_event_name": "BeforeAgent",
        "cwd": s.repo,
        "session_id": "gemini-b",
        "prompt": "Always use npm."
    });
    s.call(&["hook", "gemini"], &gemini.to_string());
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("packages = npm")
    );
}

#[test]
fn no_history_through_a_linked_parent() {
    let s = Sandbox::new();
    s.write("real/folder/MEMORY.md", "User: Always use pnpm.");
    let link = s.home.path().join("linked");
    symlink(s.home.path().join("real"), &link).unwrap();
    refused(
        &s,
        &[
            "memory",
            "directory",
            "--path",
            link.join("folder").to_str().unwrap(),
            "--read-history",
        ],
    );
    assert_eq!(s.json(&["list"]), json!([]));
    assert!(!link.join("folder/approved-delta.md").exists());
}

#[test]
fn exported_user_facts_require_a_live_statement_even_after_a_document_edit() {
    let s = Sandbox::new();
    let file = s.home.path().join("bot.md");
    link(&s, &file);
    edit(
        &file,
        "## End Approved Delta",
        "- codename = Teal\n\n## End Approved Delta",
    );
    let export = || s.json(&["export", "--format", "gbrain", "--entity", "demo"]);
    assert_eq!(export(), json!([]));
    let live = record(&s, "The project codename is Teal.");
    assert_eq!(export().as_array().unwrap().len(), 1);
    s.json(&["undo", &live["receipt"].to_string()]);
    assert_eq!(export(), json!([]));
    assert!(fs::read_to_string(&file).unwrap().contains("Teal"));
}
