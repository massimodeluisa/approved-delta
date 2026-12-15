# Approved Delta CLI reference

Approved Delta uses one private state directory for the installed executable, the ledger, and a record of registered hooks. Commands that work with decisions also select a project within that directory.

## Run the executable

After an installation with the default state directory, set `ad` in your shell. The examples use `"$ad"` so the executable can stay outside `PATH`.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" --version
"$ad" memory directory --help
```

For the first installation, run `./approved-delta install` from the directory containing the downloaded executable. If you [build from source](../README.md#build-from-source), run `./target/release/approved-delta install` from the source checkout or set `ad` to the absolute path of that build. For a custom installation, set `ad` to the executable inside its state directory and pass the same `--home` to subsequent commands.

| Option | Effect |
| --- | --- |
| `--home DIRECTORY` | Selects the private state directory for this invocation. It takes precedence over `APPROVED_DELTA_HOME`. Both can be omitted to use `$HOME/.local/state/approved-delta`. |
| `--project DIRECTORY` | Selects a project where the command supports it. The CLI resolves the directory to its nearest Git root or uses the resolved directory outside Git. |
| `-h`, `--help` | Prints help for the selected command. `help` also accepts a command path, as in `"$ad" help memory directory`. |
| `-V`, `--version` | Prints the executable version. |

`status`, `list`, `evidence`, `log`, `undo`, `recall`, `check`, `export`, `record`, and all `memory` commands use the current directory when you omit `--project`. `history` scans all projects it can identify unless you give it a project. For `install` and `uninstall`, `--project` selects where the hook files live. Each checkout has its own project decisions. [How scope and recall work](operation.md#scope-and-recall).

## Install, inspect, and detach hooks

| Command | What it changes |
| --- | --- |
| `install [--hosts HOST ...] [--project DIRECTORY] [--dry-run]` | Copies the executable into the state directory and registers the selected adapters. Omit `--hosts` to register `claude`, `codex`, `grok`, and `opencode`. Use `cursor`, `gemini`, or `copilot` for the optional adapters. A repeat installation keeps hooks you previously registered for other hosts. |
| `uninstall [--hosts HOST ...] [--project DIRECTORY] [--dry-run]` | Detaches hooks. Omit `--hosts` to detach every registered adapter. The ledger, executable, and document links remain available. |
| `doctor` | Checks the installed executable and hook files, reports the storage format, and shows the most recent hook deliveries. |

Omit `--project` to use personal hook locations. Use a separate state directory for a project-only installation and supply the same `--project` and `--home` when detaching it. Copilot CLI project registration requires a Git repository root. Keep any host directory override set when inspecting, upgrading, or detaching hooks. The [platform guide](platforms.md) lists paths, event support, and approval steps.

`--dry-run` previews the planned hook changes. The `hosts` map reports `register`, `detach`, or `unchanged` for each selected host. `runtime_changed` reports whether installation would replace the executable. The first command below checks the proposed installation. The last previews detaching one host after installation.

```sh
"$ad" install --hosts claude codex --dry-run
"$ad" doctor
"$ad" uninstall --hosts claude --dry-run
```

In `doctor`, a `registered` configuration confirms that the expected file or command is present. A `last_prompt` timestamp confirms delivery. Where supported, `last_stop` and `last_session_start` show the corresponding events. A `null` timestamp means no delivery was recorded for that event. Check `runtime_matches_install` and the configuration values even when the command exits successfully. [Detach or recover an installation](recovery.md).

## Read, record, and undo decisions

| Command | Output or effect |
| --- | --- |
| `status` | Prints local counts, hook activity, and recorded outcomes. |
| `list` | Prints effective project preferences, tentative suggestions, and facts. |
| `evidence` | Prints up to 100 recent observations available to the project. |
| `log` | Prints recent change receipts for the project. |
| `recall QUERY` | Prints the Markdown context selected for a task. Quote the query as one argument. |
| `check QUERY` | Reads a sample response from standard input, up to 64 KiB. Prints `match`, `conflict`, or `unknown` for each applicable topic. |
| `record` | Reads one explicit standing preference or project fact from standard input, up to 3,600 bytes. Reports whether it recorded an observation and includes a receipt when the decision changed. |
| `undo RECEIPT` | Restores the prior value for the latest receipt on a topic. Use the receipt number from `log` in the project where it applies. |
| `export [--format markdown]` | Prints effective preferences as Markdown. Markdown is the default. |
| `export --format gbrain --entity ENTITY` | Prints JSON arguments for explicitly stated project facts recorded live. Supply the entity you intend to use. To link a page for ongoing sync, use `memory gbrain`. |

Set `project` to an existing checkout before running this example. After `log`, copy the receipt you want to undo and pass that number as the sole positional argument to `undo`.

```sh
project="$HOME/projects/example"
printf '%s\n' 'Always use pnpm.' | "$ad" record --project "$project"
"$ad" recall --project "$project" 'Add a JavaScript dependency'
printf '%s\n' 'pnpm add example' | "$ad" check --project "$project" 'Add a JavaScript dependency'
"$ad" log --project "$project"
```

`recall` and Markdown export print text. The inspection and edit commands and GBrain export print JSON. To see supported phrasing and why a decision might be absent, read [What the ledger remembers](decisions.md).

## Choose local storage

`storage sqlite` selects the default SQLite ledger. `storage markdown` selects a structured Markdown ledger in the same private state directory. When you migrate an existing ledger, the command keeps a backup and reports its path in `backup`. Check the active format with `doctor` after migrating. [Storage options](memory.md#choose-your-local-storage) · [Back up and recover a ledger](recovery.md).

## Connect a project document

Each project can connect one document. Each connection command accepts `--share-existing` to include eligible decisions already in the project. If such decisions exist, review them with `list` before using that option. Connected documents share eligible explicit project decisions. The personal GBrain connection carries only a project title and codename.

| Command | Required options and scope |
| --- | --- |
| `memory markdown` | `--file PATH` selects a dedicated private `.md` file at an absolute path. |
| `memory directory` | `--path DIRECTORY` selects an existing private bot directory at an absolute path. The managed file is `approved-delta.md`. Add `--read-history` to import eligible user-attributed Markdown into the local ledger. |
| `memory notion` | `--block ID` selects a dedicated plain-text Notion paragraph. Provide the token in `APPROVED_DELTA_NOTION_TOKEN`. |
| `memory gbrain` | `--personal --endpoint URL --source ID --slug approved-delta/NAME` selects a page on your personal GBrain source. Provide the token in `APPROVED_DELTA_GBRAIN_TOKEN`. Use an HTTPS endpoint ending in `/mcp`, or HTTP on loopback. |
| `memory sync` | Reconciles the ledger and document. Give `--prefer local` or `--prefer remote` to choose a side for conflicts. |
| `memory status` | Prints the destination and last sync result from the local state. |
| `memory disconnect` | Ends the link and keeps the local ledger and document. |

To use a dedicated Markdown file for the example project, review the decisions first and choose a private path.

```sh
"$ad" list --project "$project"
"$ad" memory markdown --project "$project" \
  --file "$HOME/project-decisions.md" --share-existing
"$ad" memory status --project "$project"
"$ad" memory sync --project "$project"
```

A connected document can update local decisions. A successful `record` or `undo` can include a `memory` result with a separate sync error. The local receipt stays available when sync fails. Review the destination requirements and conflict examples in the [project memory guide](memory.md#connect-a-project-document).

## Import earlier conversations

Use `history` to preview local conversations from `claude`, `codex`, `grok`, and `opencode`. `--hosts HOST ...` selects a subset of those history readers. Add `--apply` to write the recognized observations to the ledger. Use `--since` for an inclusive lower bound and `--before` for an exclusive upper bound. Both accept ISO timestamps and local date-times. Dates start at local midnight. Keep the same project, host, and date filters when you apply a preview.

```sh
"$ad" history --project "$project" --hosts claude \
  --since 2026-01-01 --before 2026-02-01
"$ad" history --project "$project" --hosts claude \
  --since 2026-01-01 --before 2026-02-01 --apply
```

The report groups scan counts under `sources`. `candidate_count` counts eligible decisions found in the preview. `observations_added` counts new historical observations after `--apply`. `protected_live` counts candidates held back to protect existing decisions and reversals. Review the limits before treating a small result as representative of the whole archive.

| Diagnostic | Meaning |
| --- | --- |
| `scan_limited` | The scan hit a file, directory, time, or query limit. The counts may represent only part of the archive. |
| `oversize_files`, `oversize_records` | A file or record exceeded its size limit and was skipped. |
| `unreadable`, `invalid_records`, `unsupported_schema` | The scanner could not read a source, could not parse a record, or did not recognize an OpenCode database layout. |
| `outside_dates`, `unscoped`, `unresolved_sessions` | A record fell outside the date window or could not be mapped to the requested project. |
| `held_back` | The scan excluded project facts, replacement terms, or global preferences. |

Each host scan considers up to 20,000 candidate decisions and 4,096 workspaces, with an eight-second scan budget. File-based readers examine up to 32,768 directory entries and keep up to 4,096 matching archives. They read at most 256 MiB of decoded data per host. Each archive is limited to 64 MiB on disk and 64 MiB after decoding, with a 1 MiB limit per record. Zstandard archives also have a 64 MiB window limit and a 256-frame limit. Grok reads up to 4,096 session summaries per archive, with a 1 MiB limit per summary. The OpenCode reader caps the database at 1 GiB and the results at 100,000 rows. It interrupts a query after about ten million SQLite instructions or two seconds. [History formats and import boundaries](operation.md#import-boundaries).

### When a preview misses older sessions

The file readers start with the most recently modified archives. They check dates and projects as they read each record. If you see `scan_limited`, the reader may spend its entire budget on newer files even when you ask for an earlier date range.

If you have a smaller private archive under your home directory, point `CLAUDE_CONFIG_DIR` or `CODEX_HOME` at its root. Keep the [directory layout](operation.md#import-boundaries) the agent uses. For example, the Claude Code reader looks for `projects/` inside that root. Preview the counts before applying any decisions.

### When OpenCode reports an unreadable database

If a dotfile manager links `~/.local` to another folder, SQLite can refuse to open the database through that link. Check where your data directory lives.

```sh
data="$(realpath "${XDG_DATA_HOME:-$HOME/.local/share}")" && printf '%s\n' "$data"
```

If you recognize the directory and it contains your own `opencode/opencode.db`, use its physical path for one preview.

```sh
XDG_DATA_HOME="$data" "$ad" history --hosts opencode --project .
```

Look for `"files": 1` under `sources.opencode`. A successful read can still yield zero eligible decisions. The setting applies only to this command. Leave the database and its parent folder in place.

## Exit codes

A command exits `0` when it completes. CLI usage errors exit `2`, and command failures exit `1` with an explanation on standard error. A `check` result of `conflict` or `unknown` is a valid classification. Inspect the output to act on it. A partial history scan can also exit successfully, so check `sources` before relying on the totals.
