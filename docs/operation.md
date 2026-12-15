# How the local memory works

When an agent receives a prompt, its adapter looks for [supported decisions](decisions.md) and selects relevant context from the private ledger. Recognition and recall run on the Mac. They need no separate model call. A project can optionally [sync an external document](memory.md) with either the SQLite or Markdown ledger.

## Installation and upgrades

The [install commands](../README.md#install) put the native executable at `~/.local/state/approved-delta/approved-delta`. Install with `--hosts` to select a subset. Running the installer again updates the executable for every registered host and merges hook entries for the selected hosts. It checks the existing file digests before replacing dedicated configuration files. A personal Claude or Codex settings file may be a symlink to a file you own.

The universal macOS binary carries an ad hoc signature. The release checksum lets you check the download against the published bytes. You can also [build it from the locked dependencies](../README.md#build-from-source).

To upgrade, use the same state directory and include every previously registered host. The installer reads the existing ledger and updates the managed files. A [backup](recovery.md) lets you verify the upgrade against the previous state. Restart the clients and review only the new Approved Delta hooks in Codex. If you used a different state folder, supply `--home /path/to/state` or set `APPROVED_DELTA_HOME`. Keep the state folder outside your repository.

## How a correction changes later replies

The [recognizer](../src/recognize/mod.rs) checks for reported speech, pasted material, doubtful wording, temporary scope and reversed meanings before it considers a rule. It compares the remaining text with supported actions and values. A project name and a replacement term have more restricted syntax than ordinary prose. Unsupported messages usually leave no record. The filters can still make mistakes.

The [store](../src/memory.rs) distinguishes three cases.

1. A clear standing choice can change a rule immediately. A later explicit choice for the same topic supersedes it. The previous value stays in the change log.
2. A short correction or repeated task can contribute a vote. The compactor examines up to 64 recent observations for that topic, keeps one per session, then takes at most eight sessions within 90 days of the newest observation. At least two sessions must agree, the last two must agree, and the leading value must account for at least 80 percent of votes. One session cannot promote its own retries. The window limits the comparison. It does not expire an active preference after 90 days.
3. A contrary vote can withdraw an inferred suggestion. Fresh votes cannot overrule a standing explicit choice. An explicit rejection can withdraw a matching tool choice without guessing its replacement.

The reuse suggestion requires two different kinds of evidence, such as rejecting a new dependency and pointing to a helper that already does the job. This generalization is written into the recognizer. Approved Delta cannot invent arbitrary new categories or infer a personality.

When an answer contains a recognizable tool command, the adapter can keep the tool choice for the next direct correction in the same project and session. It considers that choice for one hour. It does not store the answer. Session identifiers are hashed with the agent name.

## Scope and recall

The nearest ancestor containing `.git` defines the project. Outside Git, the resolved working directory defines it. A different checkout or a renamed directory gets a different identity. Project identity uses a hash of the resolved path. The tool stores an actual directory path separately when it manages a Grok file so it can find the file during uninstall.

A direct phrase such as "For all projects, use pnpm" can set a global choice for supported topics. A local choice wins over the inherited one. Imported history cannot create global rules. A rejection of an inherited tool in one project affects that project.

Claude Code, Codex and OpenCode receive at most five relevant entries. A task mentioning an alternative or an explicit temporary exception can suppress recall for the turn. The context says that current instructions and permissions take precedence. Agents make their own decisions about the context they receive.

| Host | Registration | How context reaches the model |
| --- | --- | --- |
| Claude Code | `~/.claude/settings.json` | A `UserPromptSubmit` command returns additional context. A `Stop` hook observes available answer text. |
| Codex | `~/.codex/hooks.json` or `$CODEX_HOME/hooks.json` | The same two events run after the hook review. |
| Grok Build | `~/.grok/hooks/approved-delta.json` | A generated Markdown file supplies up to 24 project entries when a new session reads rules. |
| OpenCode 2.x | `~/.config/opencode/plugins/approved-delta.js` or the corresponding XDG path | The server plugin records the prompt and appends the selected context to the session. It has no Stop callback. |

The three optional adapters support different event formats and startup behavior. See [platform setup](platforms.md#install-automatic-hooks-on-a-mac) for selection and verification.

The default adapters use the [Claude Code hook API](https://code.claude.com/docs/en/hooks), [Codex hooks](https://developers.openai.com/codex/hooks/), [Grok Build hooks](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/10-hooks.md) and [OpenCode server plugins](https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/content/build/plugins/server.mdx). Their formats can change with the host.

Grok Build reads project rules in trusted folders. It ignores context sent to standard output by a prompt hook that allows the request. In a regular Git checkout, the adapter therefore adds `/.grok/rules/approved-delta.md` to `.git/info/exclude`, checks that Git ignores the path and writes the local copy. It skips linked worktrees, symlinked directories, tracked paths and unowned files. If you edit that file, the adapter preserves your copy and reports the conflict in `status`. It can then be stale. A change made while Grok is running may require opening a fresh session. A temporary request still takes precedence in the prompt, while the Markdown file retains the standing default.

`status` reports local context selections. When an answer is available, a lexical check can mark a match, a conflict or an unknown. A single tool name is weak evidence. A reply discussing two conflicting tools is often unscorable. Grok may supply no answer text. OpenCode has no outcome measurements. These counts cannot establish that a command ran or that a project changed.

## Data and permissions

The default directory is `~/.local/state/approved-delta`. The store expects a private directory with mode `0700` and private data files with mode `0600`. Both formats retain observations, rules, receipts, settings, temporary session state and counts. A Markdown ledger uses an in-memory SQLite database for queries and replaces `memory.md` after a change. Both formats store unencrypted data. Another process running as you can read it.

Structured observations can include recognized tool names, a short project name or a pair of terms from your message. A change receipt connects the old value and new value with its evidence. The tool keeps no copy of a raw prompt or answer. Your agent's own history, logs, backups and cloud settings are separate. Do not teach the tool secrets. Content filters and a Git exclusion cannot guarantee confidentiality.

The default installation works offline. A personal GBrain or Notion connection sends eligible project decisions to the destination you configured. A bot with folder access can read the shared file. In every setup the host may include selected context in an external model request. Share memory only among agents and projects that may see those preferences. Existing host memory features can still contribute separate instructions. Installing the tool does not change those features, authorize other hooks or approve tool calls.

`export --format markdown` prints effective preferences. `export --format gbrain --entity my-project` prints JSON for explicitly stated project facts only. Both commands write to standard output. The separate `memory gbrain` command can connect a personal page. Review `memory status` from the checkout before sharing anything.

## Import boundaries

`history` reads locally available records from the supported hosts. Preview prints aggregate counts and topics. Use `--apply` to add recognized decisions. Dates accepted by `--since` use local midnight. The exclusive `--before` accepts an ISO date or timestamp.

| Source | What the reader looks for |
| --- | --- |
| Claude Code | Top-level user messages under `~/.claude/projects/*/*.jsonl`, skipping known metadata, tool results and sidechains. |
| Codex | User input in `~/.codex/sessions` and `archived_sessions`, including `.jsonl.zst` files, which the executable decompresses in memory. Recognized subagent, fork and exec histories are excluded. |
| Grok Build | Non-shell rows from prompt history, matched to a session summary with a project directory. A saved prompt does not prove the agent executed it. |
| OpenCode | A read-only connection to `~/.local/share/opencode/opencode.db`, supporting the session-message and legacy message/part layouts. |

Large archives can hit the [scan limits](cli.md). Look for `scan_limited`, skipped files and unreadable sources in the report before applying the results. To import a bot's own Markdown logs, follow the separate [folder procedure](bots.md#read-a-markdown-history-folder).

The reader honors absolute `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `XDG_DATA_HOME` paths. It can follow a linked Claude projects directory owned by your account within your home directory. It skips linked transcript files. It rejects missing projects, unscoped sessions, historical names and global choices. It ignores JSONL records over one MiB. A host may represent generated text as user input. Preview the counts first and use a project and date range you trust. Running the same import twice does not count the same event twice. New live evidence for a topic takes precedence over imported evidence.

## Inspect or correct memory

From your project directory, you can preview the rules for a task or inspect the observations that led to a suggestion. You can also enter a supported standing preference directly through standard input.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" recall "Add a JavaScript dependency"
"$ad" evidence
printf '%s\n' 'For this project, always use Rust.' | "$ad" record
"$ad" log
```

Use `"$ad" undo NUMBER` with the latest receipt for that topic. An undo creates a receipt of its own. Imported evidence cannot overturn a live choice or an undo.

## Troubleshooting

Run `doctor` from the installed executable to compare the registered commands and the runtime digest with the installer's records. A missing timestamp means no matching event has been recorded. Restart the host, check its supported hook configuration and trust settings, then send a harmless prompt. A configuration can be registered while its host has disabled hooks.

Use `list` to see active preferences and `evidence` to distinguish a tentative observation from a rule. Use `log` to find the latest receipt for one topic. To undo a mistaken change, run `undo` with that receipt number in its project. The local store retains the earlier observation for audit. Use `uninstall` to detach all hosts or `uninstall --hosts grok` to detach one.

For migration, failed writes, broken document links and backup verification, see [recovery](recovery.md). The [CLI reference](cli.md) describes each public flag and result.

For experiments, choose a fresh private state directory with `--home` before the command and use `install --project` only inside a disposable repository. That option creates actual project configuration files. Keep them out of version control. Do not share a state directory between an experiment and a user installation.
