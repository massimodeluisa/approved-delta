use super::Host;
use crate::files::confined;
use anyhow::{Context, Result, ensure};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};
use std::{
    env, fmt,
    path::{Path, PathBuf},
};

pub(crate) const COPILOT_EVENT: &str = "APPROVED_DELTA_COPILOT_EVENT";

pub(super) fn path(host: Host, root: &Path, local: bool) -> Result<PathBuf> {
    if host == Host::Copilot && local {
        ensure!(
            root.join(".git").exists(),
            "Choose the Copilot repository root"
        );
    }
    let override_dir = if local {
        None
    } else {
        match host {
            Host::Gemini => env::var_os("GEMINI_CLI_HOME"),
            Host::Copilot => env::var_os("COPILOT_HOME"),
            _ => None,
        }
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    };
    if let Some(dir) = &override_dir {
        ensure!(
            dir.is_absolute(),
            "Use an absolute host configuration directory"
        );
    }
    let base = override_dir.as_deref().unwrap_or(root);
    let path = match host {
        Host::Cursor => base.join(".cursor/hooks.json"),
        Host::Gemini => base.join(".gemini/settings.json"),
        Host::Copilot if local => base.join(".github/hooks/approved-delta.json"),
        Host::Copilot if override_dir.is_some() => base.join("hooks/approved-delta.json"),
        Host::Copilot => base.join(".copilot/hooks/approved-delta.json"),
        _ => anyhow::bail!("Expected an optional host"),
    };
    let anchor = if override_dir.is_some() {
        Path::new("/")
    } else {
        root
    };
    ensure!(
        confined(anchor, &path),
        "Refusing a linked or invalid hook path at {}",
        path.display()
    );
    Ok(path)
}

fn events(host: Host) -> Result<[&'static str; 2]> {
    Ok(match host {
        Host::Cursor => ["beforeSubmitPrompt", "sessionStart"],
        Host::Gemini => ["BeforeAgent", "AfterAgent"],
        Host::Copilot => ["userPromptSubmitted", "sessionStart"],
        Host::Claude | Host::Codex | Host::Grok | Host::Opencode => {
            anyhow::bail!("Expected an optional host")
        }
    })
}

fn entry(host: Host, event: &str, cmd: &str) -> Result<Value> {
    Ok(match host {
        Host::Cursor => json!({"command":cmd,"timeout":5}),
        Host::Gemini => json!({"type":"command","command":cmd,"timeout":5000}),
        Host::Copilot => {
            json!({"type":"command","bash":format!("{COPILOT_EVENT}={event} {cmd}"),"timeoutSec":5})
        }
        Host::Claude | Host::Codex | Host::Grok | Host::Opencode => {
            anyhow::bail!("Expected an optional host")
        }
    })
}

fn document(host: Host, data: Option<&[u8]>) -> Result<Value> {
    let doc = match data {
        Some(bytes) => parse_json(bytes)?,
        None if host == Host::Gemini => json!({}),
        None => json!({"version":1}),
    };
    ensure!(doc.is_object(), "Expected a configuration object");
    if host != Host::Gemini {
        ensure!(doc["version"] == 1, "Expected hook configuration version 1");
    }
    if let Some(hooks) = doc.get("hooks") {
        ensure!(hooks.is_object(), "Expected a hooks object");
    }
    Ok(doc)
}

fn same_command(host: Host, name: &str, hook: &Value, cmd: &str) -> bool {
    match host {
        Host::Copilot => {
            hook["bash"] == format!("{COPILOT_EVENT}={name} {cmd}") && hook["type"] == "command"
        }
        Host::Cursor => {
            hook["command"] == cmd && (hook.get("type").is_none() || hook["type"] == "command")
        }
        Host::Gemini => hook["command"] == cmd && hook["type"] == "command",
        Host::Claude | Host::Codex | Host::Grok | Host::Opencode => false,
    }
}

pub(super) fn merge(
    host: Host,
    data: Option<&[u8]>,
    cmd: &str,
    old: Option<&str>,
    remove: bool,
    created: bool,
) -> Result<Option<Vec<u8>>> {
    let mut doc = document(host, data)?;
    let original = doc.clone();
    let config = doc
        .as_object_mut()
        .context("Expected a configuration object")?;
    let hooks = config
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("Expected a hooks object")?;
    for name in events(host)? {
        if remove && !hooks.contains_key(name) {
            continue;
        }
        let items = hooks
            .entry(name)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .context("Expected a hook event array")?;
        let matches = |value: &Value| {
            same_command(host, name, value, cmd)
                || old.is_some_and(|prior| same_command(host, name, value, prior))
        };
        let mut position = None;
        if host == Host::Gemini {
            let mut kept = Vec::with_capacity(items.len());
            for (index, mut group) in items.drain(..).enumerate() {
                let keys = group
                    .as_object()
                    .context("Expected a hook group object")?
                    .len();
                let group_hooks = group
                    .get_mut("hooks")
                    .and_then(Value::as_array_mut)
                    .context("Expected a grouped hook array")?;
                ensure!(
                    group_hooks.iter().all(Value::is_object),
                    "Expected hook entry objects"
                );
                let prev = group_hooks.len();
                group_hooks.retain(|value| !matches(value));
                if prev != group_hooks.len() && group_hooks.is_empty() && keys == 1 {
                    position.get_or_insert(index.min(kept.len()));
                } else {
                    kept.push(group);
                }
            }
            *items = kept;
        } else {
            ensure!(
                items.iter().all(Value::is_object),
                "Expected hook entry objects"
            );
            position = items.iter().position(matches);
            items.retain(|value| !matches(value));
        }
        if !remove {
            let value = entry(host, name, cmd)?;
            items.insert(
                position.unwrap_or(items.len()),
                if host == Host::Gemini {
                    json!({"hooks":[value]})
                } else {
                    value
                },
            );
        } else if items.is_empty() && position.is_some() {
            hooks.remove(name);
        }
    }
    if hooks.is_empty()
        && original
            .get("hooks")
            .is_none_or(|value| value != &json!({}))
    {
        config.remove("hooks");
    }
    if remove && created && original != doc && doc == document(host, None)? {
        return Ok(None);
    }
    if let Some(bytes) = data
        && original == doc
    {
        return Ok(Some(bytes.to_vec()));
    }
    let mut out = serde_json::to_vec_pretty(&doc)?;
    out.push(b'\n');
    Ok(Some(out))
}

pub(super) fn registration(host: Host, bytes: &[u8], cmd: &str) -> Result<&'static str> {
    let doc = document(host, Some(bytes))?;
    for name in events(host)? {
        let items = doc["hooks"][name].as_array().into_iter().flatten();
        let count = if host == Host::Gemini {
            items
                .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
                .filter(|hook| same_command(host, name, hook, cmd))
                .count()
        } else {
            items
                .filter(|hook| same_command(host, name, hook, cmd))
                .count()
        };
        if count != 1 {
            return Ok("missing or duplicate command");
        }
    }
    let disabled = doc["disableAllHooks"] == true
        || host == Host::Gemini
            && (doc["hooksConfig"]["enabled"] == false
                || doc["hooksConfig"]["disabled"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item == cmd)));
    Ok(if disabled { "disabled" } else { "registered" })
}

pub(super) fn parse_json(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice::<UniqueJson>(bytes)?.0)
}

struct UniqueJson(Value);
impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = Value;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("JSON with unique object keys")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
                let mut result = Map::new();
                while let Some((key, value)) = map.next_entry::<String, UniqueJson>()? {
                    if result.insert(key, value.0).is_some() {
                        return Err(de::Error::custom("duplicate configuration key"));
                    }
                }
                Ok(Value::Object(result))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
                let mut result = Vec::new();
                while let Some(value) = seq.next_element::<UniqueJson>()? {
                    result.push(value.0);
                }
                Ok(Value::Array(result))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
                Ok(value.into())
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
                Ok(value.into())
            }
        }
        deserializer.deserialize_any(UniqueVisitor).map(Self)
    }
}
