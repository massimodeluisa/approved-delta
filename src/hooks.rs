use crate::{
    config::{COPILOT_EVENT, Host, hosts, target},
    context::{render, rules, select},
    feedback::{outcome, prompt},
    grok,
    memory::{Source, observe, withdraw},
    recognize::{decisions, withdrawal},
    store::{configure, initialized, now, scope, transaction_with_files},
};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{env, io::Read, path::Path};

pub(crate) const MAX_EVENT: u64 = 1024 * 1024;
const MAX_ID_BYTES: usize = 1024;
const MAX_WORKSPACE_BYTES: usize = 4096;

fn field<'a>(event: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        event
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    })
}
pub(crate) fn flag(row: &Value, key: &str) -> bool {
    match row.get(key) {
        None | Some(Value::Bool(false) | Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_i64() != Some(0),
        _ => true,
    }
}
pub(crate) fn nested(event: &Value) -> bool {
    [
        "agent_id",
        "agentId",
        "parent_agent_id",
        "parentAgentId",
        "is_subagent",
        "isSubagent",
        "isSidechain",
        "is_auto_wake",
        "isAutoWake",
        "isMeta",
        "isCompactSummary",
    ]
    .iter()
    .any(|k| flag(event, k))
        || field(event, &["agent_type", "agentType"]) == Some("subagent")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Prompt,
    Stop,
    SessionStart,
}

impl Kind {
    fn report_key(self) -> &'static str {
        match self {
            Self::Prompt => "userpromptsubmit",
            Self::Stop => "stop",
            Self::SessionStart => "sessionstart",
        }
    }
}

fn kind(host: Host, event: &Value) -> Option<Kind> {
    let named = field(event, &["hook_event_name", "hookEventName"])
        .filter(|value| value.len() <= 64)
        .map(|value| value.to_ascii_lowercase().replace('_', ""));
    let configured = if host == Host::Copilot {
        env::var(COPILOT_EVENT)
            .ok()
            .map(|value| value.to_ascii_lowercase())
    } else {
        None
    };
    match (host, named.as_deref().or(configured.as_deref())?) {
        (Host::Cursor, "beforesubmitprompt")
        | (Host::Gemini, "beforeagent")
        | (Host::Copilot, "userpromptsubmit" | "userpromptsubmitted") => Some(Kind::Prompt),
        (Host::Cursor | Host::Copilot, "sessionstart") => Some(Kind::SessionStart),
        (Host::Gemini, "afteragent") if !flag(event, "stop_hook_active") => Some(Kind::Stop),
        (host, "userpromptsubmit") if !host.optional() => Some(Kind::Prompt),
        (host, "stop") if !host.optional() => Some(Kind::Stop),
        _ => None,
    }
}

fn cwd(host: Host, event: &Value) -> Option<&Path> {
    let value = if host == Host::Cursor {
        let [workspace] = event.get("workspace_roots")?.as_array()?.as_slice() else {
            return None;
        };
        workspace.as_str()?
    } else {
        field(event, &["cwd", "workspaceRoot"])?
    };
    let path = Path::new(value);
    (path.is_absolute() && value.len() < MAX_WORKSPACE_BYTES && !value.contains('\0'))
        .then_some(path)
}

fn valid_id(id: &str) -> bool {
    id.len() <= MAX_ID_BYTES && !id.contains('\0')
}

fn remember_prompt(db: &Connection, src: &Source<'_>, text: &str, anonymous: bool) -> Result<()> {
    if let Some((topic, value)) = withdrawal(text) {
        if !anonymous
            && rules(db, src.scope)?
                .iter()
                .any(|r| r.topic == topic && r.value == value)
        {
            withdraw(db, src.scope, topic, &value)?;
        }
    } else {
        for decision in decisions(text) {
            if !anonymous || decision.strength == "explicit" {
                observe(db, src, &decision)?;
            }
        }
    }
    Ok(())
}

fn session_context(db: &Connection, host: Host, scope: &str, event: &Value) -> Result<String> {
    let selected = if let Some(initial) = field(event, &["initialPrompt", "initial_prompt"]) {
        select(db, scope, prompt_text(initial))?
    } else {
        rules(db, scope)?
            .into_iter()
            .filter(|r| r.basis == "explicit")
            .take(5)
            .collect()
    };
    let context = render(&selected);
    if context.is_empty() {
        return Ok(String::new());
    }
    Ok(if host == Host::Cursor {
        json!({"additional_context":context})
    } else {
        json!({"additionalContext":context})
    }
    .to_string())
}

fn prompt_text(text: &str) -> &str {
    &text[..text.char_indices().nth(8192).map_or(text.len(), |(i, _)| i)]
}

fn copilot_compat_payload(event: &Value) -> bool {
    event["timestamp"].is_string()
        && event.get("permission_mode").is_none()
        && match field(event, &["hook_event_name"]) {
            Some("UserPromptSubmit") => event.get("transcript_path").is_none(),
            Some("Stop") => event["stop_reason"] == "end_turn",
            _ => false,
        }
}

pub(crate) fn handle(base: &Path, host: Host, input: impl Read) -> Result<String> {
    let mut buf = vec![];
    input.take(MAX_EVENT + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_EVENT {
        return Ok(String::new());
    }
    let event: Value = serde_json::from_slice(&buf)?;
    if nested(&event)
        || host == Host::Cursor && flag(&event, "is_background_agent")
        || host == Host::Claude
            && (env::var_os("GROK_HOOK_EVENT").is_some()
                || flag(&event, "workspaceRoot")
                // Copilot can import the project's Claude hook configuration.
                || copilot_compat_payload(&event))
    {
        return Ok(String::new());
    }
    let (Some(cwd), Some(kind)) = (cwd(host, &event), kind(host, &event)) else {
        return Ok(String::new());
    };
    let session = if host == Host::Cursor {
        field(&event, &["conversation_id", "session_id"])
    } else {
        field(&event, &["session_id", "sessionId"])
    };
    if session.is_some_and(|id| !valid_id(id))
        || session.is_none() && host != Host::Copilot
        || !initialized(base)
    {
        return Ok(String::new());
    }
    let txt = match kind {
        Kind::Prompt => match field(&event, &["prompt"]) {
            Some(text) => prompt_text(text),
            None => return Ok(String::new()),
        },
        Kind::Stop if host == Host::Gemini => field(&event, &["prompt_response"]).unwrap_or(""),
        Kind::Stop => {
            field(&event, &["last_assistant_message", "lastAssistantMessage"]).unwrap_or("")
        }
        Kind::SessionStart => "",
    };
    let turn = if host == Host::Cursor {
        field(&event, &["generation_id"])
    } else {
        field(&event, &["turn_id", "promptId", "prompt_id", "turnId"])
    }
    .filter(|id| valid_id(id))
    .unwrap_or("");
    let scope = scope(cwd)?;
    if matches!(kind, Kind::Prompt | Kind::SessionStart) {
        crate::external::before_prompt(base, cwd, host);
    }
    let src = Source {
        scope: &scope,
        host: host.name(),
        session: session.unwrap_or("\0copilot-unknown-session"),
        event: turn,
        at: now(),
        origin: "live",
    };
    let mut accepted_prompt = false;
    let output = transaction_with_files(base, |db, files| {
        if !hosts(db)?.contains(&host) {
            return Ok(String::new());
        }
        let (root, local) = target(db)?;
        if local && !cwd.canonicalize()?.starts_with(root) {
            return Ok(String::new());
        }
        configure(
            db,
            &format!("seen:{}:{}", host.name(), kind.report_key()),
            &crate::reports::timestamp(),
        )?;
        match kind {
            Kind::SessionStart => return session_context(db, host, &scope, &event),
            Kind::Stop if host == Host::Gemini => {
                if !txt.is_empty() {
                    outcome(db, &src, txt)?;
                }
                return Ok("{}".to_owned());
            }
            Kind::Stop => {
                outcome(db, &src, txt)?;
                return Ok(String::new());
            }
            Kind::Prompt => accepted_prompt = true,
        }
        if matches!(host, Host::Cursor | Host::Copilot) {
            remember_prompt(db, &src, txt, session.is_none())?;
            grok::sync(db, files, cwd, false)?;
            return Ok(String::new());
        }
        let (context, receipts) = prompt(db, &src, txt)?;
        grok::sync(db, files, cwd, host == Host::Grok)?;
        match host {
            Host::Opencode => Ok(context),
            Host::Grok => Ok(String::new()),
            _ => {
                let mut result = json!({});
                if !context.is_empty() {
                    result["hookSpecificOutput"] = if host == Host::Gemini {
                        json!({"additionalContext":context})
                    } else {
                        json!({"hookEventName":"UserPromptSubmit","additionalContext":context})
                    };
                }
                if let Some(id) = receipts.last() {
                    result["systemMessage"] = json!(format!(
                        "Approved Delta updated local memory (receipt {id})."
                    ))
                }
                Ok(if host != Host::Gemini && result == json!({}) {
                    String::new()
                } else {
                    result.to_string()
                })
            }
        }
    })?;
    if accepted_prompt {
        crate::external::after_prompt(base, cwd, host);
    }
    Ok(output)
}
