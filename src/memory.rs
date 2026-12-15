use crate::{
    catalog::{display_text, fact},
    recognize::Decision,
    store::{GLOBAL, fingerprint, now},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::borrow::Cow;

const MAX_UNDO_DEPTH: usize = 4096;
const DOCUMENT_REASON: &str = "project memory document";
const VOTE_WINDOW_SECONDS: f64 = 90.0 * 86_400.0;
const MAX_VOTING_SESSIONS: usize = 8;

pub(crate) struct Source<'a> {
    pub scope: &'a str,
    pub host: &'a str,
    pub session: &'a str,
    pub event: &'a str,
    pub at: f64,
    pub origin: &'static str,
}
#[derive(Default, Debug)]
pub(crate) struct Update {
    pub inserted: bool,
    pub receipt: Option<i64>,
}
struct Current {
    value: Option<String>,
    basis: String,
    at: f64,
    receipt: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    History,
    Document,
    Live,
}

// An undo restores the exact previous source even when the stored value did not change.
pub(crate) fn origin_of(
    db: &Connection,
    scope: &str,
    topic: &str,
    mut receipt: i64,
) -> Result<Origin> {
    let mut provenance = db.prepare(
        "SELECT c.reason, o.origin
         FROM change AS c
         LEFT JOIN observation AS o ON o.id = c.evidence
         WHERE c.id = ? AND c.scope = ? AND c.topic = ? AND c.basis = 'explicit'",
    )?;
    let mut predecessor = db.prepare(
        "SELECT max(id)
         FROM change
         WHERE scope = ? AND topic = ? AND id < ?",
    )?;
    for _ in 0..MAX_UNDO_DEPTH {
        let (reason, origin): (String, Option<String>) = provenance
            .query_row((receipt, scope, topic), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        let Some(target) = reason.strip_prefix("undo ") else {
            return Ok(match (origin.as_deref(), reason.as_str()) {
                (Some("live"), _) => Origin::Live,
                (_, DOCUMENT_REASON) => Origin::Document,
                _ => Origin::History,
            });
        };
        let target: i64 = target.parse().context("Invalid undo receipt")?;
        ensure!(target > 0 && target < receipt, "Invalid undo receipt");
        receipt = predecessor
            .query_row((scope, topic, target), |row| row.get::<_, Option<i64>>(0))?
            .context("The undo receipt has no preceding change")?;
    }
    bail!("Undo provenance exceeds {MAX_UNDO_DEPTH} receipts")
}

fn current(db: &Connection, scope: &str, key: &str) -> Result<Option<Current>> {
    Ok(db
        .query_row(
            "SELECT value, basis, at, receipt
             FROM rule
             WHERE scope = ? AND topic = ?",
            (scope, key),
            |r| {
                Ok(Current {
                    value: r.get(0)?,
                    basis: r.get(1)?,
                    at: r.get(2)?,
                    receipt: r.get(3)?,
                })
            },
        )
        .optional()?)
}
#[derive(Clone, Copy)]
enum Reason<'a> {
    Stated,
    Document,
    MixedEvidence,
    Inferred { agreeing: usize, total: usize },
    Rejected(&'a str),
    Undo(i64),
}

impl Reason<'_> {
    fn text(self) -> Cow<'static, str> {
        match self {
            Self::Stated => "stated preference".into(),
            Self::Document => DOCUMENT_REASON.into(),
            Self::MixedEvidence => "mixed evidence".into(),
            Self::Inferred { agreeing, total } => format!("{agreeing} of {total} sessions").into(),
            Self::Rejected(value) => format!("user rejected {value}").into(),
            Self::Undo(receipt) => format!("undo {receipt}").into(),
        }
    }
}

struct Change<'a> {
    scope: &'a str,
    key: &'a str,
    value: Option<&'a str>,
    basis: &'a str,
    at: f64,
    evidence: Option<i64>,
    reason: Reason<'a>,
}
impl Change<'_> {
    fn save(self, db: &Connection) -> Result<Option<i64>> {
        let Self {
            scope,
            key,
            value,
            basis,
            at,
            evidence,
            reason,
        } = self;
        let previous = current(db, scope, key)?;
        let old = previous.as_ref().and_then(|p| p.value.as_deref());
        let old_basis = previous.as_ref().map_or("inactive", |p| p.basis.as_str());
        if !matches!(reason, Reason::Undo(_))
            && let Some(prior) = previous.as_ref()
        {
            if prior.at > at {
                return Ok(None);
            }
            if value == old && old_basis == basis {
                if basis != "explicit" {
                    return Ok(None);
                }
                let original = origin_of(db, scope, key, prior.receipt)?;
                let incoming = matches!(reason, Reason::Document) && original == Origin::History;
                let live = original != Origin::Live
                    && db.query_row(
                        "SELECT EXISTS (
                             SELECT 1 FROM observation WHERE id = ? AND origin = 'live'
                         )",
                        [evidence],
                        |row| row.get::<_, bool>(0),
                    )?;
                if !incoming && !live {
                    return Ok(None);
                }
            }
        }
        if let Some(v) = value {
            display_text(key, v)?;
        }
        db.execute(
            "INSERT INTO change (scope, topic, old, old_basis, value, basis, at, evidence, reason)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                scope,
                key,
                old,
                old_basis,
                value,
                basis,
                at,
                evidence,
                reason.text()
            ],
        )?;
        let id = db.last_insert_rowid();
        db.execute(
            "INSERT OR REPLACE INTO rule (scope, topic, value, basis, at, receipt)
             VALUES (?, ?, ?, ?, ?, ?)",
            (scope, key, value, basis, at, id),
        )?;
        Ok(Some(id))
    }
}
pub(crate) fn withdraw(
    db: &Connection,
    scope: &str,
    key: &str,
    value: &str,
) -> Result<Option<i64>> {
    Change {
        scope,
        key,
        value: None,
        basis: "withdrawn",
        at: now(),
        evidence: None,
        reason: Reason::Rejected(value),
    }
    .save(db)
}
pub(crate) fn undo(db: &Connection, scope: &str, id: i64) -> Result<i64> {
    let (owner, key, value, basis): (String, String, Option<String>, String) = db
        .query_row(
            "SELECT c.scope, c.topic, c.old, c.old_basis
             FROM change AS c
             JOIN rule AS r ON r.scope = c.scope AND r.topic = c.topic AND r.receipt = c.id
             WHERE c.id = ? AND c.scope IN (?, ?)",
            (id, scope, GLOBAL),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?
        .context("The receipt is missing or a newer change superseded it")?;
    Change {
        scope: &owner,
        key: &key,
        value: value.as_deref(),
        basis: &basis,
        at: now(),
        evidence: None,
        reason: Reason::Undo(id),
    }
    .save(db)?
    .context("No change to undo")
}

struct Vote {
    id: i64,
    value: String,
    session: String,
    signal: String,
    at: f64,
}
fn compact(db: &Connection, scope: &str, key: &str) -> Result<Option<i64>> {
    let active = current(db, scope, key)?;
    if active.as_ref().is_some_and(|r| r.basis == "explicit")
        || fact(key)
        || key.starts_with("term:")
        || key.starts_with("avoid:")
    {
        return Ok(None);
    }
    let cutoff: f64 = db.query_row(
        "SELECT coalesce(max(at), 0)
         FROM change
         WHERE scope = ? AND topic = ?
           AND (reason LIKE 'undo %' OR basis IN ('explicit', 'withdrawn'))",
        (scope, key),
        |row| row.get(0),
    )?;
    let mut statement = db.prepare(
        "SELECT id, value, session, signal, at
         FROM observation
         WHERE scope = ? AND topic = ? AND at > ?
         ORDER BY at DESC, id DESC
         LIMIT 64",
    )?;
    let mut votes = Vec::<Vote>::with_capacity(MAX_VOTING_SESSIONS);
    for row in statement.query_map((scope, key, cutoff), |r| {
        Ok(Vote {
            id: r.get(0)?,
            value: r.get(1)?,
            session: r.get(2)?,
            signal: r.get(3)?,
            at: r.get(4)?,
        })
    })? {
        let row = row?;
        if votes
            .first()
            .is_some_and(|latest| latest.at - row.at > VOTE_WINDOW_SECONDS)
        {
            break;
        }
        if !votes.iter().any(|v| v.session == row.session) {
            votes.push(row)
        }
        if votes.len() == MAX_VOTING_SESSIONS {
            break;
        }
    }
    let Some(latest) = votes.first() else {
        return Ok(None);
    };
    if active.as_ref().is_some_and(|r| latest.at < r.at) {
        return Ok(None);
    }
    let agreeing = || votes.iter().filter(|vote| vote.value == latest.value);
    let count = agreeing().count();
    let stable = count >= 2
        && count * 5 >= votes.len() * 4
        && votes.get(1).is_some_and(|vote| vote.value == latest.value)
        && (key != "reuse" || agreeing().any(|vote| vote.signal != latest.signal));
    let change = Change {
        scope,
        key,
        at: latest.at,
        evidence: Some(latest.id),
        basis: "conflict",
        value: None,
        reason: Reason::MixedEvidence,
    };
    if stable {
        return Change {
            basis: "inferred",
            value: Some(&latest.value),
            reason: Reason::Inferred {
                agreeing: count,
                total: votes.len(),
            },
            ..change
        }
        .save(db);
    }
    if active.is_some_and(|rule| rule.value.is_some() && rule.basis == "inferred") {
        return change.save(db);
    }
    Ok(None)
}

fn delivery(
    db: &Connection,
    source: &Source<'_>,
    item: &Decision,
    scope: &str,
    sid: &str,
) -> Result<Option<Value>> {
    if !source.event.is_empty() {
        return Ok(Some(json!(source.event)));
    }
    let last = db
        .query_row(
            "SELECT id, value, prior, strength, signal
             FROM observation
             WHERE scope = ? AND session = ? AND topic = ?
             ORDER BY id DESC
             LIMIT 1",
            (scope, sid, &item.key),
            |row| {
                let id: i64 = row.get(0)?;
                let same = row.get::<_, String>(1)? == item.value
                    && row.get::<_, String>(2)? == item.old
                    && row.get::<_, String>(3)? == item.strength
                    && row.get::<_, String>(4)? == item.signal;
                Ok((id, same))
            },
        )
        .optional()?;
    if let Some((_, true)) = last {
        let reaffirms = if item.strength == "explicit"
            && let Some(active) = current(db, scope, &item.key)?
        {
            active.value.as_ref() != Some(&item.value)
                || active.basis != "explicit"
                || source.origin == "live"
                    && origin_of(db, scope, &item.key, active.receipt)? != Origin::Live
        } else {
            false
        };
        if !reaffirms {
            return Ok(None);
        }
    }
    Ok(Some(json!(["after", last.map_or(0, |x| x.0)])))
}
pub(crate) fn observe(db: &Connection, source: &Source<'_>, item: &Decision) -> Result<Update> {
    ensure!(
        source.at.is_finite() && source.at > 0.0 && !source.session.is_empty(),
        "Invalid observation source"
    );
    let scope = if item.universal { GLOBAL } else { source.scope };
    display_text(&item.key, &item.value)?;
    let sid = fingerprint((source.host, source.session))?;
    let Some(event) = delivery(db, source, item, scope, &sid)? else {
        return Ok(Update::default());
    };
    let token = fingerprint((
        scope,
        &sid,
        event,
        &item.key,
        &item.value,
        &item.old,
        item.strength,
        &item.signal,
    ))?;
    let inserted = db.execute(
        "INSERT OR IGNORE INTO observation (
             fingerprint, scope, topic, value, prior, session, host, signal, strength, at, origin
         )
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            token,
            scope,
            item.key,
            item.value,
            item.old,
            sid,
            source.host,
            item.signal,
            item.strength,
            source.at,
            source.origin,
        ],
    )?;
    if inserted == 0 {
        return Ok(Update::default());
    }
    let evidence = db.last_insert_rowid();
    let receipt = if item.strength == "explicit" {
        let change = Change {
            scope,
            key: &item.key,
            value: Some(&item.value),
            basis: "explicit",
            at: source.at,
            evidence: Some(evidence),
            reason: Reason::Stated,
        }
        .save(db)?;
        db.execute(
            "UPDATE rule
             SET at = max(at, ?)
             WHERE scope = ? AND topic = ?",
            (source.at, scope, &item.key),
        )?;
        change
    } else {
        compact(db, scope, &item.key)?
    };
    Ok(Update {
        inserted: true,
        receipt,
    })
}

pub(crate) fn from_document(
    db: &Connection,
    scope: &str,
    key: &str,
    value: Option<&str>,
) -> Result<Option<i64>> {
    ensure!(scope != GLOBAL, "Documents only apply to a project");
    Change {
        scope,
        key,
        value,
        basis: if value.is_some() {
            "explicit"
        } else {
            "inactive"
        },
        at: now(),
        evidence: None,
        reason: Reason::Document,
    }
    .save(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_excessively_deep_undo_provenance() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("schema.sql"))?;
        let last_receipt = (MAX_UNDO_DEPTH as i64) * 2 + 1;
        db.execute(
            "WITH RECURSIVE ids(id) AS (
                 VALUES (1)
                 UNION ALL
                 SELECT id + 1 FROM ids WHERE id < ?
             )
             INSERT INTO change (id, scope, topic, value, basis, reason)
             SELECT id, 'repo', 'packages', 'pnpm', 'explicit',
                    CASE WHEN id <= 2 THEN 'historical result' ELSE 'undo ' || (id - 1) END
             FROM ids",
            [last_receipt],
        )?;

        assert_eq!(
            origin_of(&db, "repo", "packages", last_receipt - 2)?,
            Origin::History
        );
        let error = origin_of(&db, "repo", "packages", last_receipt)
            .expect_err("depth limit should stop provenance traversal");
        assert!(error.to_string().contains("Undo provenance exceeds"));
        Ok(())
    }
}
