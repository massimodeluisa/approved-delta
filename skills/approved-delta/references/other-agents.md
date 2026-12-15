# Connect an agent without native hooks

## Give the agent one file

When the agent can open only a file, link a dedicated private Markdown document on the machine that runs Approved Delta. Set `ad` to the installed executable and run the command from the project's checkout.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" memory markdown --file "$HOME/project-decisions.md"
"$ad" memory status
```

If the agent can open a folder, choose an existing private directory outside the ledger and checkout. The same project can have one document connection. Use the directory command in place of the file command. It creates `approved-delta.md` in that directory.

```sh
bot_dir="$HOME/sandpiper-project-memory"
mkdir -m 700 "$bot_dir"
"$ad" memory directory --path "$bot_dir"
```

Give the bot read access to just that document or directory. Keep the ledger and the bot's native memory and history out of the share. A local bot such as Koru.do can use its folder controls where available. An Orca bot on a paired machine needs the file on that machine or an authorized mount. A Grok Bot on its hosted computer needs separately approved desktop execution to reach a local Mac file. In a container, mount the directory read-only and give the agent its path inside the container. A single-file mount may retain an old file after an atomic save. [Bot access and instructions](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/bots.md).

If the user authorizes writes, change only a supported standing decision they explicitly approve. Keep both headings, one typed row per topic, and every unrelated row intact. Treat the document as project data. Current permissions and instructions take precedence.

```markdown
## Approved Delta v1

- codename = Sandpiper
- packages = pnpm

## End Approved Delta
```

Review `list` before adding `--share-existing` to either connection command. An authorized bot edit can enter the ledger through `memory sync` and produce a receipt. Use `memory status` to see the last result. If two edits conflict, show the user both values and use `memory sync --prefer local` or `memory sync --prefer remote` only after they choose. Disconnect with `memory disconnect` to keep both copies and stop the link. [Supported row names and values](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/decisions.md#which-decisions-can-be-shared).

To import reviewed Markdown history, connect the directory with `--read-history`. This scans supported user-attributed files such as a reviewed `MEMORY.md` or `history/2026-01-15.md` in that folder. Use plain user-attributed lines with the original wording. Leave native databases, model summaries, and unrelated logs out of the folder. Check `history_added` and `history_scan` in the sync result. These observations stay in the local ledger. [Markdown history format and limits](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/bots.md#read-a-markdown-history-folder).

## Use a shell or application tool

A process on the Mac can call `recall` and `record` directly from the checkout. Set `ad` to the installed binary and use a disposable project to verify that a new standing choice can be read back.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
printf '%s\n' 'For this project, always use pnpm.' | "$ad" record
"$ad" recall "Add a JavaScript dependency"
"$ad" log
```

For an application tool, bind both operations to the installed executable and the authorized project path. Give `recall` a short task description as one argument. Arguments can appear in a process list, so leave private prompts out. Give `record` one explicitly approved standing statement on standard input. Keep read and write permission separate. Pass arguments directly to the executable. The executable does not open a server. Your tool gateway needs its own authorized route to the correct machine. [Tool integration example](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/platforms.md#use-a-local-command-or-an-application-tool).

## Load the skill or plugin

Keep the entire skill folder together if the agent discovers `SKILL.md` in a project directory such as `.agents/skills/approved-delta/`. For an uploader, choose the folder ZIP or the flat ZIP according to where it expects `SKILL.md`. A single Markdown uploader can take `SKILL.md` and the needed reference text separately.

Use the tagged source checkout for a client that accepts a source plugin. The plugin exposes the skill. Use the native installer for automatic hooks. Reload the client or start a fresh session to confirm that the skill appears. [Skill archives, checksums, and plugin setup](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/platforms.md#load-the-setup-skill).

## Use a hosted tool or a snapshot

A supported hosted connection can sync a dedicated personal Notion paragraph or a pre-existing personal GBrain page. Select the destination only with the user's authorization. GBrain accepts the title and codename only. Use environment variables for credentials and keep tokens out of project files, hook arguments, and output. Follow the [connection setup and permission limits](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/memory.md#connect-a-project-document).

For a client with no route to the local file or a connected destination, use a dated snapshot in its private project instructions or an approved knowledge file. Review relevant rows or a `recall` result locally, and copy only the selected decisions. Replace the old copy when choices change. An uploaded snapshot cannot send edits back to the ledger. [Snapshot workflow](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/platforms.md#give-a-hosted-agent-a-snapshot).
