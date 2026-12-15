use crate::{
    catalog::display_text,
    context::{measure, render, rules, select},
    memory::{Source, observe, withdraw},
    recognize::{corrected, decisions, single, withdrawal},
    store::fingerprint,
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeMap;

const SUGGESTION_LIFETIME_SECONDS: f64 = 3_600.0;
const PENDING_LIFETIME_SECONDS: f64 = 86_400.0;

type Choices = BTreeMap<String, String>;

fn proposal(text: &str) -> Choices {
    if text.len() > 12800 || text.chars().count() > 3200 {
        return Choices::new();
    }
    let lower = text.to_lowercase();
    let ambiguous = lower.contains('?')
        || rx!(
            r"\b(?:avoid|instead of|not|never|don't|example|alternatively|previous|",
            r"tried|uninstall|rejected)\b",
        )
        .is_match(&lower);
    if ambiguous {
        return Choices::new();
    }
    let starts_with_command = rx!(
        r"(?m)^[ \t]*(?:[$>][ \t]+|`{1,3})?(?:npm|pnpm|bun|yarn|cargo|nextest|",
        r"jest|vitest|mocha|playwright|cypress|prettier|oxfmt|biome|rustfmt)\b",
    )
    .is_match(&lower);
    if !starts_with_command {
        return Choices::new();
    }

    let has_script_runner = rx!(r"\b(?:bun|npm|pnpm|yarn) run \w+").is_match(&lower);
    [
        if has_script_runner {
            "scripts"
        } else {
            "packages"
        },
        "rust-tests",
        "unit-tests",
        "browser-tests",
        "formatter",
    ]
    .into_iter()
    .filter_map(|k| single(&lower, k).map(|v| (k.to_owned(), v)))
    .collect()
}

fn tally(db: &Connection, scope: &str, topic: &str, outcome: &str) -> Result<()> {
    db.execute(
        "INSERT INTO tally (scope, topic, outcome, n)
         VALUES (?, ?, ?, 1)
         ON CONFLICT (scope, topic, outcome) DO UPDATE SET n = n + 1",
        (scope, topic, outcome),
    )?;
    Ok(())
}

pub(crate) fn prompt(db: &Connection, src: &Source<'_>, text: &str) -> Result<(String, Vec<i64>)> {
    let scope = src.scope;
    let mut receipts = vec![];
    let sid = fingerprint((src.host, src.session))?;
    let prior: Option<String> = db
        .query_row(
            "SELECT choices
             FROM suggestion
             WHERE scope = ? AND session = ? AND at > ?",
            (scope, &sid, src.at - SUGGESTION_LIFETIME_SECONDS),
            |row| row.get(0),
        )
        .optional()?;
    let prior: Choices = prior
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    db.execute(
        "DELETE FROM suggestion
         WHERE session = ? OR at < ?",
        (&sid, src.at - SUGGESTION_LIFETIME_SECONDS),
    )?;
    if let Some((topic, value)) = withdrawal(text) {
        if rules(db, scope)?
            .iter()
            .any(|r| r.topic == topic && r.value == value)
            && let Some(id) = withdraw(db, scope, topic, &value)?
        {
            receipts.push(id)
        }
    } else {
        let corrects_suggestion = !prior.is_empty() && corrected(text);
        for mut item in decisions(text) {
            if item.old.is_empty()
                && corrects_suggestion
                && let Some(old) = prior.get(&item.key)
                && *old != item.value
                && display_text(&item.key, old).is_ok()
            {
                item.old.clone_from(old);
                item.signal = "correction".to_owned();
            }
            let update = observe(db, src, &item)?;
            if let Some(id) = update.receipt {
                receipts.push(id)
            }
        }
    }
    let selected = select(db, scope, text)?;
    db.execute(
        "DELETE FROM pending
         WHERE at < ? OR session = ?",
        (src.at - PENDING_LIFETIME_SECONDS, &sid),
    )?;
    if !selected.is_empty() {
        let choices = selected
            .iter()
            .map(|r| (&r.topic, &r.value))
            .collect::<BTreeMap<_, _>>();
        db.execute(
            "INSERT INTO pending (session, scope, choices, at)
             VALUES (?, ?, ?, ?)",
            (&sid, scope, serde_json::to_string(&choices)?, src.at),
        )?;
        for topic in choices.keys() {
            tally(db, scope, topic, "selected")?
        }
    }
    Ok((render(&selected), receipts))
}

pub(crate) fn outcome(db: &Connection, src: &Source<'_>, message: &str) -> Result<()> {
    let sid = fingerprint((src.host, src.session))?;
    let observed = proposal(message);
    db.execute(
        "DELETE FROM suggestion
         WHERE session = ? OR at < ?",
        (&sid, src.at - SUGGESTION_LIFETIME_SECONDS),
    )?;
    if !observed.is_empty() {
        db.execute(
            "INSERT INTO suggestion (session, scope, choices, at)
             VALUES (?, ?, ?, ?)",
            (&sid, src.scope, serde_json::to_string(&observed)?, src.at),
        )?;
    }
    let pending: Option<String> = db
        .query_row(
            "SELECT choices
             FROM pending
             WHERE session = ? AND scope = ? AND at > ?",
            (&sid, src.scope, src.at - PENDING_LIFETIME_SECONDS),
            |row| row.get(0),
        )
        .optional()?;
    if let Some(json) = pending {
        for (k, v) in serde_json::from_str::<Choices>(&json)? {
            tally(db, src.scope, &k, measure(&k, &v, message))?
        }
    }
    db.execute(
        "DELETE FROM pending
         WHERE session = ? OR at < ?",
        (&sid, src.at - PENDING_LIFETIME_SECONDS),
    )?;
    Ok(())
}
