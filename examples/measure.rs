//! Measure a real hook process with and without a matching package preference.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};
use tempfile::TempDir;

const SAMPLES: usize = 100;
const MATCHED: &str = "Add a JavaScript package to this project.";
const UNRELATED: &str = "Describe the phases of the moon.";

#[derive(Clone, Copy)]
enum Setup {
    Claude,
    All,
    MarkdownDirectory,
}

impl Setup {
    const ALL: [Self; 3] = [Self::Claude, Self::All, Self::MarkdownDirectory];

    fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::All => "all",
            Self::MarkdownDirectory => "directory",
        }
    }
}

struct Lab {
    home: TempDir,
    project: PathBuf,
    app: PathBuf,
}

impl Lab {
    fn new(executable: &Path, setup: Setup) -> Result<Self> {
        let home = tempfile::tempdir()?;
        let project = home.path().join("repo");
        fs::create_dir(&project)?;
        let state = home.path().join("state");
        let lab = Lab {
            home,
            project,
            app: state.join("approved-delta"),
        };
        let init = lab
            .command(Path::new("/usr/bin/git"))
            .args(["init", "-q"])
            .status()?;
        ensure!(init.success(), "Git init failed");
        if matches!(setup, Setup::MarkdownDirectory) {
            let storage = lab
                .command(executable)
                .arg("--home")
                .arg(&state)
                .args(["storage", "markdown"])
                .output()?;
            ensure!(storage.status.success(), "Markdown setup failed");
            let dir = lab.home.path().join("shared");
            fs::create_dir(&dir)?;
            let connected = lab
                .command(executable)
                .arg("--home")
                .arg(&state)
                .args(["memory", "directory", "--path"])
                .arg(dir)
                .output()?;
            ensure!(connected.status.success(), "Directory setup failed");
        }
        let mut installer = lab.command(executable);
        installer
            .arg("--home")
            .arg(&state)
            .args(["install", "--project", "."]);
        if matches!(setup, Setup::Claude) {
            installer.args(["--hosts", "claude"]);
        }
        ensure!(installer.output()?.status.success(), "Installation failed");
        lab.event("Always use pnpm.", true)?;
        Ok(lab)
    }

    fn command(&self, path: &Path) -> Command {
        let mut c = Command::new(path);
        c.env_clear()
            .env("HOME", self.home.path())
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&self.project);
        c
    }

    fn event(&self, text: &str, expected: bool) -> Result<f64> {
        let event = serde_json::to_vec(&json!({
            "hook_event_name": "UserPromptSubmit",
            "cwd": self.project,
            "session_id": "timing",
            "prompt": text
        }))?;
        let mut command = self.command(&self.app);
        command
            .arg("--home")
            .arg(self.home.path().join("state"))
            .args(["hook", "claude"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let start = Instant::now();
        let mut child = command.spawn()?;
        child
            .stdin
            .take()
            .context("Missing standard input")?
            .write_all(&event)?;
        let output = child.wait_with_output()?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        ensure!(output.status.success(), "Hook failed");
        let text = std::str::from_utf8(&output.stdout)?;
        ensure!(
            if expected {
                text.contains("Use pnpm")
            } else {
                text.is_empty()
            },
            "Unexpected context"
        );
        Ok((elapsed * 1000.0).round() / 1000.0)
    }
}

fn stats(values: &[f64]) -> Value {
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    let n = ordered.len();
    let median = (ordered[(n - 1) / 2] + ordered[n / 2]) / 2.0;
    json!({
        "median_ms": median,
        "p95_nearest_rank_ms": ordered[(95 * n).div_ceil(100) - 1],
        "max_ms": ordered[n - 1]
    })
}

fn main() -> Result<()> {
    let executable = PathBuf::from(
        env::args_os()
            .nth(1)
            .context("Supply a path to the release binary")?,
    )
    .canonicalize()?;
    let sha = format!("{:x}", Sha256::digest(fs::read(&executable)?));
    let labs = Setup::ALL
        .into_iter()
        .map(|setup| Lab::new(&executable, setup))
        .collect::<Result<Vec<_>>>()?;
    let mut samples: [Vec<f64>; Setup::ALL.len() * 2] =
        std::array::from_fn(|_| Vec::with_capacity(SAMPLES));

    // Rotate the first condition to distribute startup and thermal effects across groups.
    for round in 0..SAMPLES {
        for offset in 0..samples.len() {
            let i = (round + offset) % samples.len();
            let matches = i.is_multiple_of(2);
            samples[i].push(labs[i / 2].event(if matches { MATCHED } else { UNRELATED }, matches)?)
        }
    }
    let mut out = json!({
        "sha256": sha,
        "release": env!("CARGO_PKG_VERSION"),
        "arch": env::consts::ARCH,
        "samples_per_group": SAMPLES,
        "prompts": {"selected": MATCHED, "unrelated": UNRELATED}
    });
    for (i, setup) in Setup::ALL.into_iter().enumerate() {
        let selected = &samples[i * 2];
        let unrelated = &samples[i * 2 + 1];
        out[setup.key()] = json!({
            "milliseconds": {"selected": selected, "unrelated": unrelated},
            "summary": {"selected": stats(selected), "unrelated": stats(unrelated)}
        });
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
