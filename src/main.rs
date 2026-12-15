#![forbid(unsafe_code)]

// Patterns are compile-time literals. An invalid one is a defect in the recognizer.
macro_rules! rx {
    ($($pattern:literal),+ $(,)?) => {{
        static EXPR: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| match regex::Regex::new(concat!($($pattern),+)) {
                Ok(re) => re,
                Err(error) => panic!("Invalid built-in expression: {error}"),
            });
        &*EXPR
    }};
}
mod catalog;
mod commands;
mod config;
mod context;
mod external;
mod feedback;
mod files;
mod grok;
mod history;
mod hooks;
mod limit;
mod memory;
#[cfg(test)]
mod memory_tests;
mod recognize;
mod reports;
mod store;
use anyhow::Result;
use clap::{Parser, Subcommand};
use config::{Host, Install};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    version,
    about = "Keep project decisions local and reuse them across coding agents."
)]
struct Cli {
    /// Store memory and the installed runtime in this private directory.
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Register the agent hooks and install the native binary.
    Install(Install),
    /// Detach registered hooks and keep local memory.
    Uninstall(Install),
    /// Choose a private ledger for this installation. A migration keeps a backup.
    Storage {
        #[arg(value_enum)]
        kind: store::Storage,
    },
    /// Connect, inspect, sync or detach a project memory document.
    Memory(external::Options),
    /// Verify files and show when each hook last ran.
    Doctor,
    /// Preview or import decisions from existing local conversations.
    History(history::Options),
    /// Receive one event from an agent on standard input.
    #[command(hide = true)]
    Hook { host: Host },
    #[command(flatten)]
    Project(commands::Command),
}

fn emit(value: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    match value {
        Value::String(s) => out.write_all(s.as_bytes())?,
        other => serde_json::to_writer_pretty(&mut out, &other)?,
    }
    writeln!(out)?;
    Ok(())
}

fn run(cli: Cli) -> Result<()> {
    let base = store::state_path(cli.home)?;
    match cli.action {
        Action::Storage { kind } => emit(store::set_storage(&base, kind)?),
        Action::Memory(opts) => emit(external::run(&base, opts)?),
        Action::Doctor => {
            let mut report = reports::doctor(&store::open(&base)?, &base)?;
            report["storage"] = json!(store::storage(&base)?);
            emit(report)
        }
        Action::Install(opts) => {
            let result = config::install(&base, opts, false)?;
            if result["dry_run"] == false && result["hosts"]["codex"] == "register" {
                eprintln!("Review the Approved Delta commands once in Codex /hooks.")
            }
            emit(result)
        }
        Action::Uninstall(opts) => emit(config::install(&base, opts, true)?),
        Action::History(options) => emit(history::run(&base, options)?),
        Action::Hook { host } => {
            let result = hooks::handle(&base, host, io::stdin().lock())?;
            if !result.is_empty() {
                emit(Value::String(result))?;
            }
            Ok(())
        }
        Action::Project(action) => emit(action.run(&base)?),
    }
}
fn main() -> ExitCode {
    let cli = Cli::parse();
    let hook = matches!(cli.action, Action::Hook { .. });
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        // A local memory failure must never block a user prompt or disclose it on stderr.
        Err(_) if hook => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Approved Delta could not finish. {error:#}");
            ExitCode::FAILURE
        }
    }
}
