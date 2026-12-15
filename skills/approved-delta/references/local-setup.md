# Install and verify the native runtime

Run the installer on the Mac where the agent runs, with the user's normal permissions. Check the client's event format in the [platform guide](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/platforms.md#install-automatic-hooks-on-a-mac). Choose only the adapters the user needs. This example verifies the universal release, then registers Claude Code and Codex.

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
  ./approved-delta install --hosts claude codex
)
```

On a fresh installation, omitting `--hosts` registers `claude`, `codex`, `grok`, and `opencode`. The `cursor`, `gemini`, and `copilot` adapters are opt-in. Add `--dry-run` to review the proposed changes before applying them. A repeat installation keeps registrations for other hosts. If the checksum fails, stop before execution and get both files from the same release. [Build from source](https://github.com/massimodeluisa/approved-delta/tree/v0.3.0#build-from-source).

Restart the selected clients. In Codex, review the Approved Delta commands in `/hooks`. In Grok Build, verify that the checkout is trusted. OpenCode 2.x loads the installed adapter through its server plugin API. Avoid registering the same hooks through two configurations.

Use the executable copied into the private state directory. With a custom state directory, use the copy there and pass the same `--home` or set `APPROVED_DELTA_HOME`. Run project commands from the relevant checkout or supply `--project`.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" --version
"$ad" doctor
"$ad" status
"$ad" list
"$ad" log
```

In `doctor`, check `runtime_matches_install` and the configuration values. A prompt timestamp confirms delivery. After changing a decision, open a fresh session if the client reads context at startup. Where context reaches the agent but the answer differs, compare `recall` and `list` before making another edit.

Use `storage sqlite` or `storage markdown` if the user asks to change the complete private ledger's format. Review the migration backup path and check `doctor` afterward. To detach a single host, check `uninstall --hosts HOST --dry-run` before running the same command without `--dry-run`. Use the same state and project-only scope as installation. [CLI reference](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/cli.md) and [recovery guide](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/recovery.md).

## Import reviewed history

Import only when the user requests it. Set `project` to the checkout they selected and use their actual date window. The example previews Claude Code's eligible local conversations for January. `--since` is inclusive and `--before` is exclusive. Readers for existing conversations are available for `claude`, `codex`, `grok`, and `opencode`.

```sh
project="$HOME/projects/example"
"$ad" history --project "$project" --hosts claude \
  --since 2026-01-01 --before 2026-02-01
```

Review the aggregate topics and counts. Check `scan_limited` and other diagnostics under `sources` before treating the preview as complete. Once the user has authorized that selection, repeat with the same project, host, and dates.

```sh
"$ad" history --project "$project" --hosts claude \
  --since 2026-01-01 --before 2026-02-01 --apply
"$ad" evidence --project "$project"
```

History supplies local observations. Live choices and undo receipts take precedence. Import leaves the original conversations intact. [History limits and diagnostics](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/cli.md#import-earlier-conversations).
