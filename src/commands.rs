use crate::{
    catalog,
    context::{measure, render, rules, select},
    external, grok, limit,
    memory::{self, Origin, Source},
    recognize, reports,
    store::{self, now, scope, transaction_with_files},
};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub(crate) struct Project {
    /// Use this project directory.
    #[arg(long, default_value = ".")]
    project: PathBuf,
}
#[derive(clap::ValueEnum, Clone)]
pub(crate) enum Output {
    Markdown,
    Gbrain,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Show local counts and hook activity.
    Status(Project),
    /// Show current preferences, suggestions and facts.
    List(Project),
    /// Show up to 100 recent observations.
    Evidence(Project),
    /// Show the most recent change receipts.
    Log(Project),
    /// Restore the previous value for a receipt.
    Undo {
        #[command(flatten)]
        target: Project,
        receipt: i64,
    },
    /// Preview what a new task would receive.
    Recall {
        #[command(flatten)]
        target: Project,
        query: String,
    },
    /// Compare a sample answer on standard input with the selected preferences.
    Check {
        #[command(flatten)]
        target: Project,
        query: String,
    },
    /// Write Markdown or personal fact arguments to standard output.
    Export {
        #[command(flatten)]
        target: Project,
        #[arg(long, value_enum, default_value = "markdown")]
        format: Output,
        #[arg(long)]
        entity: Option<String>,
    },
    /// Read one explicit preference or project fact from standard input.
    Record {
        #[command(flatten)]
        target: Project,
    },
}

impl Command {
    fn directory(&self) -> &Path {
        let project = match self {
            Self::List(p)
            | Self::Evidence(p)
            | Self::Log(p)
            | Self::Status(p)
            | Self::Recall { target: p, .. }
            | Self::Check { target: p, .. }
            | Self::Undo { target: p, .. }
            | Self::Export { target: p, .. }
            | Self::Record { target: p } => p,
        };
        &project.project
    }

    pub(crate) fn run(&self, base: &Path) -> Result<Value> {
        let dir = self.directory();
        let key = scope(dir)?;
        if matches!(
            self,
            Self::List(_) | Self::Recall { .. } | Self::Check { .. } | Self::Export { .. }
        ) {
            external::refresh_file(base, dir);
        }
        match self {
            Self::Status(_) => reports::status(&store::open(base)?, base, &key),
            Self::List(_) => Ok(json!(rules(&store::open(base)?, &key)?)),
            Self::Evidence(_) => reports::evidence(&store::open(base)?, &key),
            Self::Log(_) => reports::log(&store::open(base)?, &key),
            Self::Recall { query, .. } => {
                let selected = select(&store::open(base)?, &key, query)?;
                Ok(Value::String(render(&selected)))
            }
            Self::Check { query, .. } => {
                let answer = input(64 * 1024)?;
                let mut scores = json!({});
                for rule in select(&store::open(base)?, &key, query)? {
                    scores[&rule.topic] = json!(measure(&rule.topic, &rule.value, &answer));
                }
                Ok(scores)
            }
            Self::Export {
                format: Output::Markdown,
                ..
            } => Ok(Value::String(render(&rules(&store::open(base)?, &key)?))),
            Self::Export {
                format: Output::Gbrain,
                entity,
                ..
            } => {
                let entity = entity
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .context("Choose a personal entity with --entity")?;
                export_facts(&store::open(base)?, &key, entity)
            }
            Self::Undo { receipt, .. } => edit(base, dir, |db| {
                Ok(json!({"receipt": memory::undo(db, &key, *receipt)?}))
            }),
            Self::Record { .. } => {
                // Don't hold a write lock while the caller is still supplying input.
                let statement = input(3600)?;
                let decisions = recognize::decisions(statement.trim());
                let [item] = decisions.as_slice() else {
                    anyhow::bail!("Expected one unambiguous standing preference or project fact");
                };
                ensure!(
                    item.strength == "explicit",
                    "Expected an explicit standing decision"
                );
                edit(base, dir, |db| {
                    let source = Source {
                        scope: &key,
                        session: "direct",
                        host: "cli",
                        event: "",
                        at: now(),
                        origin: "live",
                    };
                    let change = memory::observe(db, &source, item)?;
                    Ok(json!({"recorded": change.inserted, "receipt": change.receipt}))
                })
            }
        }
    }
}

fn input(max_bytes: u64) -> Result<String> {
    let mut buf = String::new();
    io::stdin()
        .lock()
        .take(max_bytes.saturating_add(1))
        .read_to_string(&mut buf)?;
    limit::bytes("Standard input", buf.len(), max_bytes)?;
    Ok(buf)
}

fn edit(
    base: &Path,
    dir: &Path,
    change: impl FnOnce(&Connection) -> Result<Value>,
) -> Result<Value> {
    let mut result = transaction_with_files(base, |db, files| {
        let mut fields = change(db)?;
        fields["grok"] = json!(grok::sync(db, files, dir, false)?);
        Ok(fields)
    })?;
    // Remote failures leave the committed local receipt available for inspection and undo.
    if let Some(status) = external::after_edit(base, dir) {
        result["memory"] = status;
    }
    Ok(result)
}

fn export_facts(db: &Connection, key: &str, entity: &str) -> Result<Value> {
    let mut facts = vec![];
    for r in rules(db, key)? {
        if !r.global
            && catalog::fact(&r.topic)
            && r.basis == "explicit"
            && memory::origin_of(db, key, &r.topic, r.receipt)? == Origin::Live
        {
            facts.push(json!({
                "fact": r.text,
                "kind": "fact",
                "entity": entity,
                "infer_entity": false,
                "provenance": format!("User statement in Approved Delta receipt {}", r.receipt)
            }));
        }
    }
    Ok(Value::Array(facts))
}
