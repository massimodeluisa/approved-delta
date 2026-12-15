use crate::{
    config::{EVENTS, Host, hosts, optional_registration, target},
    context::rules,
    files::{digest, read},
    store::{GLOBAL, setting},
};
use anyhow::Result;
use jiff::Timestamp;
use rusqlite::{Connection, types::ValueRef};
use serde_json::{Value, json};
use std::{os::unix::fs::MetadataExt, path::Path};

pub(crate) fn timestamp() -> String {
    format!("{:.0}", Timestamp::now())
}

fn registration(db: &Connection, host: Host, root: &Path, local: bool) -> Result<&'static str> {
    let name = host.name();
    let path = host.installed_config(db, root, local)?;
    let Some(bytes) = read(&path)? else {
        return Ok("missing");
    };
    if host.dedicated() && !host.optional() {
        return Ok(
            if setting::<String>(db, &format!("file:{name}"))? == Some(digest(&bytes)) {
                "registered"
            } else {
                "changed"
            },
        );
    }
    let Some(cmd) = setting::<String>(db, &format!("command:{name}"))? else {
        return Ok("missing command");
    };
    if host.optional() {
        if host.dedicated()
            && setting::<String>(db, &format!("file:{name}"))? != Some(digest(&bytes))
        {
            return Ok("changed");
        }
        return optional_registration(host, &bytes, &cmd);
    }
    let doc: Value = serde_json::from_slice(&bytes)?;
    for ev in EVENTS {
        let count = doc["hooks"][ev]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
            .filter(|entry| entry["command"] == cmd && entry["type"] == "command")
            .count();
        if count != 1 {
            return Ok("missing or duplicate command");
        }
    }
    Ok(if doc["disableAllHooks"] == true {
        "disabled"
    } else {
        "registered"
    })
}

fn events(db: &Connection, verify: bool) -> Result<Value> {
    let (root, local) = target(db)?;
    let mut events = json!({});
    for h in hosts(db)? {
        let name = h.name();
        let prompt = setting::<String>(db, &format!("seen:{name}:userpromptsubmit"))?;
        let stop = setting::<String>(db, &format!("seen:{name}:stop"))?;
        events[name] = if verify {
            let status = registration(db, h, &root, local).unwrap_or("unreadable");
            json!({"configuration":status,"last_prompt":prompt,"last_stop":stop})
        } else {
            json!({"userpromptsubmit":prompt,"stop":stop})
        };
        if matches!(h, Host::Cursor | Host::Copilot) {
            let start = setting::<String>(db, &format!("seen:{name}:sessionstart"))?;
            let key = if verify {
                "last_session_start"
            } else {
                "sessionstart"
            };
            events[name][key] = json!(start);
        }
    }
    Ok(events)
}

pub(crate) fn doctor(db: &Connection, base: &Path) -> Result<Value> {
    let app = base.join("approved-delta");
    let expected = setting::<String>(db, "runtime")?;
    let intact = app.metadata().is_ok_and(|m| m.mode() & 0o100 != 0)
        && read(&app)
            .ok()
            .flatten()
            .is_some_and(|data| Some(digest(&data)) == expected);
    let managed: i64 = db.query_row("SELECT count(*) FROM projection", [], |r| r.get(0))?;
    Ok(json!({
        "checked_at": timestamp(),
        "runtime_matches_install": intact,
        "hosts": events(db, true)?,
        "managed_grok_files": managed,
        "note": "A prompt timestamp confirms delivery. Registration alone only checks the files."
    }))
}

fn table(db: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<Value> {
    let mut statement = db.prepare(sql)?;
    let names = statement
        .column_names()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut rows = statement.query(params)?;
    let mut values = vec![];
    while let Some(row) = rows.next()? {
        let mut obj = json!({});
        for (i, name) in names.iter().enumerate() {
            obj[name] = match row.get_ref(i)? {
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(bytes) => json!(std::str::from_utf8(bytes)?),
                _ => Value::Null,
            };
        }
        values.push(obj)
    }
    Ok(Value::Array(values))
}
pub(crate) fn status(db: &Connection, base: &Path, scope: &str) -> Result<Value> {
    let mut totals = json!({});
    let mut stmt = db.prepare("SELECT origin,count(*) FROM observation GROUP BY origin")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let origin: String = r.get(0)?;
        totals[origin] = json!(r.get::<_, i64>(1)?)
    }
    let projects: i64 = db.query_row(
        "SELECT count(DISTINCT scope) FROM rule WHERE scope!='*' AND value IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    let observations: i64 = db.query_row(
        "SELECT count(*) FROM observation WHERE scope IN (?,?)",
        (scope, GLOBAL),
        |r| r.get(0),
    )?;
    let outcomes = table(
        db,
        "SELECT topic,outcome,n FROM tally WHERE scope=? ORDER BY topic,outcome",
        [scope],
    )?;
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "hosts": hosts(db)?,
        "local_store": base,
        "active_here": rules(db, scope)?.len(),
        "last_events": events(db, false)?,
        "totals": totals,
        "projects_with_preferences": projects,
        "grok_projection": setting::<String>(db, &format!("grok:{scope}"))?,
        "observations_here": observations,
        "outcomes": outcomes
    }))
}
pub(crate) fn evidence(db: &Connection, scope: &str) -> Result<Value> {
    table(
        db,
        "SELECT id, host, topic, value, prior, strength, signal, origin, at
         FROM observation WHERE scope IN (?, ?)
         ORDER BY at DESC, id DESC LIMIT 100",
        (scope, GLOBAL),
    )
}
pub(crate) fn log(db: &Connection, scope: &str) -> Result<Value> {
    table(
        db,
        "SELECT c.id, c.topic, c.old, c.value, c.basis, c.at, c.reason,
                o.host, o.signal, o.prior, o.origin
         FROM change c LEFT JOIN observation o ON o.id = c.evidence
         WHERE c.scope IN (?, ?) ORDER BY c.id DESC LIMIT 100",
        (scope, GLOBAL),
    )
}
