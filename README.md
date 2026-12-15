<p align="center">
  <img src="assets/mark.svg" alt="" width="104" />
</p>

<h1 align="center">Approved Delta</h1>

<p align="center">
  <strong>Keep project decisions across coding agents.</strong><br />
  A local Rust CLI and an <a href="https://agentskills.io">Agent Skill</a> for Claude Code, Codex, Grok Build, OpenCode and other agents
</p>

<p align="center">
  <a href="https://github.com/massimodeluisa/approved-delta/releases/tag/v0.3.0"><img src="https://img.shields.io/badge/release-v0.3.0-b68370?style=flat-square" alt="Release v0.3.0" /></a>
  <a href="#build-from-source"><img src="https://img.shields.io/badge/Rust-2024-444444?style=flat-square" alt="Rust 2024 edition" /></a>
  <a href="#install"><img src="https://img.shields.io/badge/macOS-Apple%20silicon%20%7C%20Intel-555555?style=flat-square" alt="macOS on Apple silicon and Intel" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-b68370?style=flat-square" alt="MIT License" /></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#usage">Usage</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#results">Results</a> ·
  <a href="docs/">Documentation</a> ·
  <a href="#repository-structure">Structure</a>
</p>

<p align="center">
  <a href="assets/pavilion.svg"><img src="assets/pavilion.webp" alt="Four workstations share a single local archive of project decisions." width="800" /></a>
</p>

---

## What it does

Tell Claude Code, "For this project, always use pnpm instead of npm." Open Codex in the same checkout and ask for the command to add `zod`. Approved Delta gives Codex the package manager you chose.

Now ask for npm just this once. The next time you add a package, the project default is still pnpm.

A local hook listens for [specific decisions and corrections](docs/decisions.md). Once you install it, you can keep talking to the agent as you normally would. Each change has a receipt, so you can see what the agent picked up and undo it.

## Install

On macOS, paste this into zsh or Bash. It downloads the [universal Rust binary](https://github.com/massimodeluisa/approved-delta/releases/tag/v0.3.0), verifies its checksum and registers Claude Code, Codex, Grok Build and OpenCode 2.x.

```sh
(
  set -e
  work=$(mktemp -d)
  builtin cd "$work"
  url=https://github.com/massimodeluisa/approved-delta/releases/download/v0.3.0
  curl -fsSLO "$url/approved-delta"
  curl -fsSLO "$url/SHA256SUMS"
  shasum -a 256 -c SHA256SUMS
  chmod +x approved-delta
  ./approved-delta install
)
```

To register just two agents, change the last command inside the parentheses to `./approved-delta install --hosts claude codex`. Add `--dry-run` to preview the changes. The [platform guide](docs/platforms.md) also covers optional adapters for `cursor`, `gemini` and `copilot`.

Restart the agents. In Codex, review both Approved Delta commands in `/hooks`. Grok Build reads project rules in trusted folders. Only trust a checkout you have reviewed.

### Install the skill

The [setup skill](skills/approved-delta/SKILL.md) gives your agent the instructions to install the executable, connect a project folder and diagnose a missed correction. If you use the [skills CLI](https://github.com/vercel-labs/skills), run this in your project.

```sh
npx skills add massimodeluisa/approved-delta --skill approved-delta
```

In Claude Code, you can install the same skill as a plugin.

```sh
claude plugin marketplace add massimodeluisa/approved-delta
claude plugin install approved-delta@approved-delta
```

If you already added the marketplace, you can run `/plugin install approved-delta@approved-delta` from a [Claude Code session](https://code.claude.com/docs/en/plugins/install). For clients that accept a ZIP, choose the [folder or flat archive](docs/platforms.md#load-the-setup-skill). Automatic capture starts when the native hooks run. The skill itself only supplies instructions.

## Usage

In a test checkout, tell one agent "The project codename is Sandpiper." Start a fresh session with another agent there and ask for the codename. Rename it to Nightjar, then look at what changed.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" doctor
"$ad" list
"$ad" log
```

Find the receipt number for the rename and run `"$ad" undo NUMBER`. The next session should see Sandpiper again. You can reverse the most recent change to a topic without disturbing the other decisions.

### Learn from earlier sessions

Installation leaves existing conversations alone. Use the first command to preview the topics and counts for the current checkout. Run the second if you want to keep those observations.

```sh
"$ad" history --project .
"$ad" history --project . --apply
```

You can [limit the import by agent and date](docs/cli.md#import-earlier-conversations). Live choices take priority. The importer skips project names, custom terms and cross-project instructions.

### Share a folder with a bot

If a bot can open a local folder, give it a dedicated one for this project. Run these commands from the checkout.

```sh
mkdir -m 700 "$HOME/sandpiper-project-memory"
"$ad" memory directory --path "$HOME/sandpiper-project-memory"
```

The bot reads `approved-delta.md` in that folder. Only eligible, explicit project decisions go into it. Review `"$ad" list` before adding `--share-existing` to the connection command. The [bot guide](docs/bots.md) includes standing instructions, an undo test and an optional reader for Markdown history.

You can also connect [one Markdown file, a Notion paragraph or a personal GBrain page](docs/memory.md#connect-a-project-document). The private ledger stays on your machine. It uses SQLite by default. Run `"$ad" storage markdown` to keep the full ledger in `memory.md` instead. Keep that file private.

## How it works

| What you say | What changes |
| --- | --- |
| "For this project, always use pnpm." | The checkout gets a standing package preference. |
| "For this task only, use npm." | The current request takes precedence. The preference stays in place. |
| "No, use pnpm." | A short correction can count as one vote. Repeated choices in separate sessions can become a tentative suggestion. |
| "Stop using pnpm." | Approved Delta withdraws the matching choice here and records a receipt. |

The [recognizer](src/recognize) checks supported English and Italian phrases locally. It needs no additional model call. Claude Code, Codex and OpenCode receive up to five relevant entries. Grok Build reads a locally ignored Markdown file when a trusted session starts. The [operating guide](docs/operation.md) explains how votes, scope and exceptions work.

## Results

In a checkout with a private Markdown ledger and a shared folder, four agents answered eight questions each in fresh sessions. **31 of 32 replies matched exactly.** OpenCode put the right command in a Markdown code block. All four restored the original codename after undo.

[![All replies matched except the OpenCode answer to the one-task exception.](assets/relay.svg)](evaluation/relay-rust.json)

Two earlier Markdown runs scored 32/32 and 29/32. The [evaluation](evaluation/README.md) includes the individual answers, an untrusted-folder failure, 216 recognition examples and 600 hook timings. These small trials measure recall and formatting in specific projects. They cannot predict how often an agent will follow a preference in your work.

## Privacy

The ledger contains structured observations, project terms and receipts. It stores no raw prompts or replies. Both local storage formats are unencrypted. The agent can send selected context to its model provider. A shared document makes its contents visible to anyone with access to it.

The default installation works offline. Hosted sync requires a connection you configure. Approved Delta cannot approve tool calls or enforce what a model says. To [detach the hooks](docs/recovery.md#detach-hooks) and keep your history, run `"$ad" uninstall`.

## Build from source

Use Rust 1.89 or newer and the macOS command line tools. From the repository root, run the following commands.

```sh
cargo test --locked
cargo build --release --locked
./target/release/approved-delta install
```

## Repository structure

| Path | Contents |
| --- | --- |
| [docs](docs/) | Setup, platform examples, commands, recovery and [architecture](docs/architecture.md) |
| [skills/approved-delta](skills/approved-delta/) | The setup skill and its offline references |
| [src/recognize](src/recognize/) | Supported decisions and exclusions |
| [src/memory.rs](src/memory.rs) | Session votes, receipts and undo |
| [src/store](src/store/) | Private storage and migration |
| [src/external](src/external/) | Shared files, directories, personal GBrain and Notion |
| [src/history](src/history/) | Read-only history import |
| [src/hooks.rs](src/hooks.rs) | Agent events and context delivery |
| [src/opencode.js](src/opencode.js) | The OpenCode server plugin that calls the Rust executable |
| [tests](tests/) | Installation, storage, import and adapter tests |
| [evaluation](evaluation/) | Synthetic inputs, live answers and timing data |

## License

Approved Delta is available under the [MIT license](LICENSE).
