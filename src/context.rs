use crate::{
    catalog::{self, display_text, fact},
    recognize::{self, single},
    store::GLOBAL,
};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;

#[derive(Debug, serde::Serialize)]
pub(crate) struct Rule {
    pub topic: String,
    #[serde(skip_serializing)]
    pub value: String,
    pub text: String,
    pub basis: String,
    pub receipt: i64,
    pub global: bool,
}
pub(crate) fn rules(db: &Connection, scope: &str) -> Result<Vec<Rule>> {
    // A local withdrawal still shadows an inherited rule.
    let mut statement = db.prepare(
        "SELECT r.topic, r.value, r.basis, r.receipt, r.scope
         FROM rule AS r
         WHERE r.scope IN (?1, ?2)
           AND (r.value IS NOT NULL OR r.basis = 'withdrawn')
           AND (
               r.scope = ?1 OR NOT EXISTS (
                   SELECT 1
                   FROM rule AS local
                   WHERE local.scope = ?1 AND local.topic = r.topic
                     AND (local.value IS NOT NULL OR local.basis = 'withdrawn')
               )
           )
         ORDER BY r.scope = ?1 DESC, r.basis = 'explicit' DESC, r.at DESC, r.topic",
    )?;
    let mut rows = statement.query((scope, GLOBAL))?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let topic: String = row.get(0)?;
        let Some(value) = row.get::<_, Option<String>>(1)? else {
            continue;
        };
        // A retired tool must not disable unrelated rules in an existing store.
        let Ok(text) = display_text(&topic, &value) else {
            continue;
        };
        result.push(Rule {
            topic,
            value,
            text,
            basis: row.get(2)?,
            receipt: row.get(3)?,
            global: row.get::<_, String>(4)? == GLOBAL,
        })
    }
    let forbidden = result
        .iter()
        .filter_map(|r| r.topic.strip_prefix("avoid:").map(str::to_owned))
        .collect::<HashSet<_>>();
    result.retain(|r| {
        !(r.topic == "language" && forbidden.contains(&r.value)
            || r.topic == "rust-tests" && forbidden.contains("rust")
            || r.topic == "formatter" && r.value == "rustfmt" && forbidden.contains("rust"))
    });
    Ok(result)
}

pub(crate) fn select(db: &Connection, scope: &str, query: &str) -> Result<Vec<Rule>> {
    let query = query.to_lowercase();
    let temporary_request = recognize::temporary(&query);
    let mut selected = rules(db, scope)?;
    selected.retain(|r| {
        let key = &r.topic;
        if !catalog::relevant(key, &query) {
            return false;
        }
        if key.starts_with("avoid:") {
            return true;
        }
        !temporary_request
            && !catalog::choices(key)
                .iter()
                .any(|w| catalog::canonical(w) != r.value && catalog::phrase(&query, w))
    });
    selected.sort_by_key(|r| {
        (
            !r.topic.starts_with("avoid:"),
            matches!(r.topic.as_str(), "responses" | "concise"),
            r.basis != "explicit",
        )
    });
    selected.truncate(5);
    Ok(selected)
}

pub(crate) fn render(rules: &[Rule]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut output = String::from(
        "Standing preferences. Current instructions and permissions take precedence. \
         Only an explicit project fact establishes a project name or codename.",
    );
    for rule in rules {
        let source = if fact(&rule.topic) {
            "Project fact"
        } else if rule.basis == "inferred" {
            "Tentative suggestion from recurring choices"
        } else {
            "User preference"
        };
        output.push_str("\n- ");
        output.push_str(&rule.text);
        output.push_str(" (");
        output.push_str(source);
        output.push(')');
    }
    output
}
pub(crate) fn measure(key: &str, value: &str, answer: &str) -> &'static str {
    let outcome = |matches| if matches { "match" } else { "conflict" };
    let low = answer.to_lowercase();
    match key {
        "scripts" => {
            let mut runners = rx!(r"\b(bun|npm|pnpm|yarn) run \w+")
                .captures_iter(&low)
                .filter_map(|captures| captures.get(1).map(|matched| matched.as_str()));
            match runners.next() {
                Some(runner) if runners.all(|name| name == runner) => outcome(runner == value),
                _ => "unknown",
            }
        }
        "packages" | "rust-tests" | "unit-tests" | "browser-tests" | "formatter" => {
            single(&low, key).map_or("unknown", |v| outcome(v == value))
        }
        "dashes" if answer.contains('—') => "conflict",
        "commit-limit" if rx!(r"^[a-z]+(?:\([^)]+\))?!?: [^\n]+$").is_match(answer.trim()) => {
            value.parse::<usize>().map_or("unknown", |limit| {
                outcome(answer.trim().chars().count() <= limit)
            })
        }
        _ if (fact(key) || key.starts_with("term:"))
            && catalog::phrase(&low, &value.to_lowercase()) =>
        {
            "match"
        }
        _ => "unknown",
    }
}
