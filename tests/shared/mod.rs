use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};
use tempfile::{Builder, TempDir};

pub struct Sandbox {
    pub home: TempDir,
    pub repo: PathBuf,
    pub state: PathBuf,
}
impl Sandbox {
    pub fn new() -> Self {
        let home = Builder::new().prefix("delta's test ").tempdir().unwrap();
        let repo = home.path().join("repo");
        let state = home.path().join("state");
        fs::create_dir(&repo).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&repo)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", home.path())
                .status()
                .unwrap()
                .success()
        );
        Self { home, repo, state }
    }
    pub fn command(&self, argv: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_approved-delta"));
        cmd.current_dir(&self.repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.home.path())
            .env("APPROVED_DELTA_HOME", &self.state)
            .args(argv);
        cmd
    }
    pub fn call(&self, args: &[&str], input: &str) -> String {
        let output = feed(self.command(args), input);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
    pub fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.call(args, "")).unwrap()
    }
    pub fn write(&self, path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.home.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }
}
pub fn feed(mut command: Command, input: &str) -> Output {
    let mut proc = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = proc.stdin.take().unwrap().write_all(input.as_bytes());
    proc.wait_with_output().unwrap()
}
