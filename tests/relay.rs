//! Replay the adapters in isolation, then score the published live replies independently.
mod shared;

use serde::Deserialize;
use serde_json::{Value, json};
use shared::Sandbox;
use std::{collections::BTreeMap, fs};

const CLIENTS: [&str; 4] = ["claude", "codex", "grok", "opencode"];
// Restoring the rename must not depend on JSON object order.
const PHASES: [&str; 8] = [
    "control",
    "first",
    "updated",
    "term",
    "packages",
    "exception",
    "return",
    "undo",
];
const TRIAL: &str = include_str!("../evaluation/relay-rust.json");

#[derive(Deserialize)]
struct Trial {
    teach: BTreeMap<String, (String, String)>,
    questions: BTreeMap<String, String>,
    expected: BTreeMap<String, String>,
    answers: BTreeMap<String, BTreeMap<String, String>>,
}

fn send(s: &Sandbox, host: &str, phase: &str, prompt: &str) -> String {
    let input = json!({
        "hook_event_name": "UserPromptSubmit",
        "cwd": s.repo,
        "session_id": format!("{phase}-{host}"),
        "prompt": prompt
    });
    let output = s.call(&["hook", host], &input.to_string());
    match host {
        "opencode" => output,
        "grok" => fs::read_to_string(s.repo.join(".grok/rules/approved-delta.md"))
            .unwrap_or_default(),
        _ if output.is_empty() => output,
        _ => serde_json::from_str::<Value>(&output).unwrap()
            ["hookSpecificOutput"]["additionalContext"]
            .as_str().unwrap_or_default().to_owned(),
    }
}

#[test]
fn replay_adapter_outputs_without_models() {
    let s = Sandbox::new();
    let excluded = s.write(s.repo.join(".git/info/exclude"), b"/local-fixture\n");
    let trial: Trial = serde_json::from_str(TRIAL).unwrap();
    s.json(&["install", "--project", "."]);
    let mut rename = None;
    for phase in PHASES {
        if let Some((host, statement)) = trial.teach.get(phase) {
            send(&s, host, &format!("teach-{phase}"), statement);
            let first = &s.json(&["log"])[0];
            assert_eq!(first["host"], host.as_str());
            if phase == "updated" {
                rename = first["id"].as_i64();
            }
        } else if phase == "undo" {
            s.json(&["undo", &rename.expect("missing rename receipt").to_string()]);
        }

        let expected = trial.expected[phase].split_whitespace().next().unwrap();
        for host in CLIENTS {
            let output = send(&s, host, phase, &trial.questions[phase]);
            match phase {
                "control" => assert!(output.is_empty()),
                // A one-task exception must leave the standing rules file intact.
                "exception" if host == "grok" => assert!(output.contains("pnpm")),
                "exception" => assert!(output.is_empty()),
                _ => assert!(
                    output.contains(expected),
                    "Unexpected context for {host} during {phase}: {output}"
                ),
            }
        }
    }
    assert_eq!(s.json(&["evidence"]).as_array().unwrap().len(), 4);
    s.json(&["uninstall", "--project", "."]);
    assert!(!s.repo.join(".grok/rules/approved-delta.md").exists());
    assert_eq!(fs::read(excluded).unwrap(), b"/local-fixture\n");
}

#[test]
fn rescore_frozen_responses() {
    for (raw, score) in [
        (include_str!("../evaluation/relay-prototype.json"), 28),
        (include_str!("../evaluation/relay-candidate.json"), 29),
        (include_str!("../evaluation/relay-early.json"), 32),
        (include_str!("../evaluation/relay-review.json"), 29),
        (TRIAL, 31),
    ] {
        let trial: Trial = serde_json::from_str(raw).unwrap();
        assert_eq!(trial.expected.len(), PHASES.len());
        assert_eq!(trial.answers.len(), PHASES.len());
        let mut exact = 0;
        for phase in PHASES {
            let answers = &trial.answers[phase];
            assert_eq!(answers.len(), CLIENTS.len());
            for host in CLIENTS {
                exact += usize::from(answers[host].trim() == trial.expected[phase]);
            }
        }
        println!("{exact}/32 exact responses");
        assert_eq!(exact, score);
    }
}

#[test]
fn installed_hooks_respect_folder_trust_and_undo() {
    let installed: Value =
        serde_json::from_str(include_str!("../evaluation/installed.json")).unwrap();
    let runs = installed["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    for (row, trusted) in runs.iter().zip([false, true]) {
        assert_eq!(row["grok_folder_trusted_before_recall"], trusted);
        let name = row["statement"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .next_back()
            .unwrap()
            .trim_end_matches('.');
        for host in CLIENTS {
            let visible = host != "grok" || trusted;
            assert_eq!(
                row["before_undo"][host],
                if visible { name } else { "UNKNOWN" }
            );
            assert_eq!(row["after_undo"][host], "UNKNOWN");
        }
    }
}

#[test]
fn all_measurements_identify_the_release_binary() {
    let trial: Value = serde_json::from_str(TRIAL).unwrap();
    let sha = trial["sha256"].as_str().unwrap();
    assert_eq!(sha.len(), 64);
    assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()));
    for raw in [
        TRIAL,
        include_str!("../evaluation/installed.json"),
        include_str!("../evaluation/timing.json"),
    ] {
        let record: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(record["sha256"], sha);
        let version = record["release"].as_str().unwrap().trim_start_matches('v');
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
    }
}

#[test]
fn recompute_all_six_timing_distributions() {
    let bench: Value = serde_json::from_str(include_str!("../evaluation/timing.json")).unwrap();
    assert_eq!(bench["samples_per_group"], 100);
    for setup in ["claude", "all", "directory"] {
        for group in ["selected", "unrelated"] {
            let mut times: Vec<f64> =
                serde_json::from_value(bench[setup]["milliseconds"][group].clone()).unwrap();
            assert_eq!(times.len(), 100);
            assert!(times.iter().all(|ms| ms.is_finite() && *ms > 0.));
            times.sort_by(f64::total_cmp);
            let stats = &bench[setup]["summary"][group];
            let median = (times[49] + times[50]) / 2.;
            assert!((stats["median_ms"].as_f64().unwrap() - median).abs() < 1e-6);
            assert_eq!(stats["p95_nearest_rank_ms"], times[94]);
            assert_eq!(stats["max_ms"], times[99]);
        }
    }
}
