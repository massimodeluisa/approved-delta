mod files;
mod opencode;
use crate::{
    config::{DEFAULT_HOSTS, Host, chosen},
    memory::{Source, observe},
    recognize::{Decision, decisions},
    store::{self, GLOBAL, fingerprint, project, scope, user_home},
};
use anyhow::{Context, Result, ensure};
use jiff::{
    Timestamp,
    civil::{Date, DateTime, Time},
    tz::TimeZone,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const DECISIONS_PER_HOST: usize = 20_000;
const DISTINCT_WORKSPACES: usize = 4096;
const SCAN_TIME: Duration = Duration::from_secs(8);

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Scan selected local archives. The default includes claude, codex, grok and opencode.
    #[arg(long, num_args = 1.., value_parser = history_host)]
    hosts: Vec<Host>,
    /// Include turns on or after this local date or ISO timestamp.
    #[arg(long)]
    since: Option<String>,
    /// Exclude turns on or after this local date or ISO timestamp.
    #[arg(long)]
    before: Option<String>,
    /// Include only this project's history.
    #[arg(long)]
    project: Option<PathBuf>,
    /// Save the recognized observations. Without this flag the scan is read-only.
    #[arg(long)]
    apply: bool,
}

// New hook adapters can arrive before the host exposes a readable local archive.
fn history_host(name: &str) -> Result<Host, &'static str> {
    DEFAULT_HOSTS
        .into_iter()
        .find(|host| host.name() == name)
        .ok_or("History import supports claude, codex, grok and opencode only")
}

type Counts = BTreeMap<&'static str, u64>;

struct Candidate {
    at: f64,
    scope: String,
    session: String,
    host: Host,
    item: Decision,
}
struct Scan<'a> {
    root: &'a Path,
    only: Option<String>,
    from: f64,
    to: f64,
    host: Host,
    counts: Counts,
    scopes: HashMap<String, Option<String>>,
    pending: Vec<Candidate>,
    accepted: usize,
    started: Instant,
}
fn time(s: &str) -> Option<f64> {
    let timestamp = s
        .parse::<Timestamp>()
        .or_else(|_| {
            let local = if s.len() == 10 {
                s.parse::<Date>()?.to_datetime(Time::midnight())
            } else {
                s.parse::<DateTime>()?
            };
            TimeZone::system()
                .to_ambiguous_timestamp(local)
                .unambiguous()
        })
        .ok()?;
    Some(timestamp.as_microsecond() as f64 / 1e6)
}
fn timestamp(value: &Value) -> f64 {
    if let Some(n) = value.as_f64() {
        return seconds(n);
    }
    value.as_str().and_then(time).unwrap_or(0.0)
}
fn seconds(timestamp: f64) -> f64 {
    if timestamp > 1e11 {
        timestamp / 1e3
    } else {
        timestamp
    }
}
fn normalized_scope(cwd: &str, home: &Path) -> Option<String> {
    let root = project(Path::new(cwd)).ok()?;
    if root.parent().is_none() || root == home {
        return None;
    }
    scope(&root).ok()
}
impl Scan<'_> {
    fn count(&mut self, key: &'static str) {
        *self.counts.entry(key).or_default() += 1
    }

    fn limited(&mut self) {
        self.counts.insert("scan_limited", 1);
    }

    fn full(&self) -> bool {
        self.accepted >= DECISIONS_PER_HOST
            || self.scopes.len() >= DISTINCT_WORKSPACES
            || self.started.elapsed() >= SCAN_TIME
    }

    fn accept(&mut self, cwd: Option<&str>, sid: Option<&str>, at: f64, body: Option<&str>) {
        let Some(text) = body.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        self.count("user_turns");
        if !at.is_finite() || at <= 0.0 || at < self.from || at >= self.to {
            self.count("outside_dates");
            return;
        }
        let (Some(cwd), Some(sid)) = (
            cwd.filter(|s| Path::new(s).is_absolute() && s.len() < 4096),
            sid.filter(|s| !s.is_empty() && s.len() <= 1024),
        ) else {
            self.count("unscoped");
            return;
        };
        let items = decisions(text);
        if items.is_empty() {
            return;
        }
        if items
            .iter()
            .any(|item| item.universal || item.key.starts_with("term:") || item.signal == "fact")
        {
            self.count("held_back");
            return;
        }
        let key = self
            .scopes
            .entry(cwd.to_owned())
            .or_insert_with(|| normalized_scope(cwd, self.root));
        let Some(key) = key
            .as_ref()
            .filter(|id| self.only.as_ref().is_none_or(|target| target == *id))
        else {
            self.count("unscoped");
            return;
        };
        for item in items.into_iter().take(DECISIONS_PER_HOST - self.accepted) {
            self.pending.push(Candidate {
                at,
                scope: key.clone(),
                session: sid.to_owned(),
                host: self.host,
                item,
            });
            self.accepted += 1;
        }
        self.count("recognized")
    }
}
fn apply(db: &Connection, items: &[Candidate]) -> Result<(usize, usize, usize)> {
    let mut protected = db.prepare(
        "SELECT EXISTS (
             SELECT 1 FROM observation
             WHERE scope IN (?1, ?2) AND topic = ?3 AND origin = 'live'
         ) OR EXISTS (
             SELECT 1 FROM change
             WHERE scope IN (?1, ?2) AND topic = ?3
             AND (reason LIKE 'undo %' OR basis = 'withdrawn'
                  OR reason LIKE 'project memory document%')
         )",
    )?;
    let mut protections = HashMap::new();
    let (mut added, mut changes, mut held) = (0, 0, 0);
    let mut exists = db.prepare(
        "SELECT EXISTS (
             SELECT 1 FROM observation
             WHERE scope = ? AND topic = ? AND session = ? AND value = ?
             AND origin = 'history' AND at BETWEEN ? AND ?
         )",
    )?;
    for c in items {
        let entry = protections.entry((c.scope.as_str(), c.item.key.as_str()));
        let blocked = match entry {
            std::collections::hash_map::Entry::Occupied(value) => *value.get(),
            std::collections::hash_map::Entry::Vacant(slot) => *slot.insert(
                protected.query_row((&c.scope, GLOBAL, &c.item.key), |r| r.get::<_, bool>(0))?,
            ),
        };
        if blocked {
            held += 1;
            continue;
        }
        let host = c.host.name();
        let sid = fingerprint((host, &c.session))?;
        if exists.query_row(
            (
                &c.scope,
                &c.item.key,
                sid,
                &c.item.value,
                c.at - 0.00001,
                c.at + 0.00001,
            ),
            |r| r.get::<_, bool>(0),
        )? {
            continue;
        }
        let source = Source {
            scope: &c.scope,
            host,
            session: &c.session,
            event: &fingerprint(("history", c.at))?,
            at: c.at,
            origin: "history",
        };
        let update = observe(db, &source, &c.item)?;
        added += usize::from(update.inserted);
        changes += usize::from(update.receipt.is_some())
    }
    Ok((added, changes, held))
}
pub(crate) fn run(base: &Path, options: Options) -> Result<Value> {
    let home = user_home()?.canonicalize()?;
    let dates = |s: &str| time(s).context("Enter a local date or an ISO timestamp");
    let from = options
        .since
        .as_deref()
        .map(dates)
        .transpose()?
        .unwrap_or(0.0);
    let now = store::now() + 1.0;
    let to = options
        .before
        .as_deref()
        .map(dates)
        .transpose()?
        .unwrap_or(now)
        .min(now);
    ensure!(from < to, "The date range is empty");
    let mut scan = Scan {
        root: &home,
        only: options.project.as_deref().map(scope).transpose()?,
        from,
        to,
        host: Host::Claude,
        counts: Counts::new(),
        scopes: HashMap::new(),
        pending: vec![],
        accepted: 0,
        started: Instant::now(),
    };
    let mut sources = json!({});
    for host in chosen(&options.hosts) {
        scan.host = host;
        scan.accepted = 0;
        scan.started = Instant::now();
        scan.scopes.clear();
        let res = match host {
            Host::Opencode => opencode::scan(&mut scan),
            _ => files::scan(&mut scan),
        };
        if res.is_err() {
            scan.count("unreadable")
        }
        sources[host.name()] = json!(std::mem::take(&mut scan.counts));
    }
    scan.pending.sort_by(|x, y| x.at.total_cmp(&y.at));
    let topics = scan
        .pending
        .iter()
        .map(|c| &c.item.key)
        .collect::<BTreeSet<_>>();
    let mut result = json!({
        "sources": sources,
        "candidate_count": scan.pending.len(),
        "topics": topics,
        "applied": options.apply,
    });
    if options.apply {
        let (added, changes, held) = store::transaction(base, |db| apply(db, &scan.pending))?;
        result["observations_added"] = json!(added);
        result["changes"] = json!(changes);
        result["protected_live"] = json!(held);
    }
    Ok(result)
}
