# Connect an agent to Approved Delta

Start with the machine that actually runs the agent. An editor on your Mac may send a task to a remote worker. That worker has its own files, permissions and environment. The model name alone tells you very little about which setup will work.

| What the agent can do | Start here | What to expect |
| --- | --- | --- |
| It runs locally and supports one of the event formats below. | [Install a native adapter](#install-automatic-hooks-on-a-mac) | The agent supplies prompts automatically and receives the relevant decisions on its next supported event. |
| It can open a folder, including a mounted directory. | [Share a dedicated folder](bots.md) | The agent reads one Markdown document. Authorized edits can flow back into the project. |
| It supports `SKILL.md` or plugins. | [Load the setup skill](#load-the-setup-skill) | The agent can guide installation and recovery. It still needs permission to run the binary or open the document. |
| It can run a local process, but it has no matching adapter. | [Use two CLI calls](#use-a-local-command-or-an-application-tool) | The host can request context and record explicit decisions at the right moment. |
| It has a knowledge source, project files or instructions. | [Give it a snapshot](#give-a-hosted-agent-a-snapshot) | You control what leaves your machine. Refresh the copy when a decision changes. |
| It has an authorized connection to a personal workspace. | [Link one project document](memory.md#connect-a-project-document) | Approved Delta can sync a dedicated Notion paragraph or personal GBrain page. Check the scope and permissions first. |

The [examples by capability](examples.md) cover editors, desktop assistants, bots, remote workers, hosted chats and agent builders. Use the same tests below for a client released after this guide.

## Install automatic hooks on a Mac

The [native installer](../README.md#install) registers four adapters by default. To select a subset or add an optional adapter, give `install --hosts` the names you need. For example, `./approved-delta install --hosts claude codex copilot` registers those three on a fresh install. An upgrade keeps any other hosts you registered earlier. Remove a host with `uninstall --hosts HOST`.

| Event available in the client | Installer argument | How to verify it |
| --- | --- | --- |
| A prompt hook accepts extra context and a stop hook can see the reply. | `claude` or `codex` | Restart [Claude Code](https://code.claude.com/docs/en/hooks) or [Codex](https://developers.openai.com/codex/hooks/). In Codex, review both Approved Delta commands in `/hooks`. Look for a prompt timestamp in `doctor`. |
| A terminal prompt hook records the choice and the next session reads local rules. | `grok` | Open a reviewed, trusted checkout in [Grok Build Terminal UI](https://docs.grok.com/build/features/hooks). Use `grok inspect` to check the [project rules](https://docs.grok.com/build/features/project-rules). Check `status` for conflicts. |
| The client loads a server plugin that can extend the session. | `opencode` | Restart [OpenCode 2.x](https://opencode.ai/docs/plugins/) and send a prompt. The installer supplies the small JavaScript adapter that calls Rust. There is no stop event here. |
| A desktop client sends `workspace_roots`, `beforeSubmitPrompt` and `sessionStart`. | `cursor`, optional | Open one project in a [compatible Agents Window](https://docs.grok.com/build/agents-window/hooks). The adapter records prompts, and the next session requests context asynchronously. The first prompt can arrive before context does. |
| The CLI uses `BeforeAgent` and `AfterAgent` in `.gemini/settings.json`. | `gemini`, optional | Check that [Gemini CLI](https://geminicli.com/docs/hooks/reference/) still serves your account. Open a trusted checkout and send a prompt. The [successor CLI](https://antigravity.google/docs/cli/gcli-migration/) has a different configuration. |
| The CLI sends `userPromptSubmitted` and requests context at `sessionStart`. | `copilot`, optional | Start a new [Copilot CLI](https://docs.github.com/en/copilot/reference/hooks-reference) session. Project-level registration requires a Git root. Editor and cloud sessions can use [different hooks](https://docs.github.com/en/copilot/concepts/customizations/hooks). |

The first four adapters went through the [live recall test](../evaluation/README.md). Tests for the three optional adapters used local configurations and documented event payloads. We have no authenticated delivery results for those three.

Check for duplicate registrations when one client imports another client's hooks. For example, the [terminal and desktop clients](https://docs.grok.com/build/agents-window/reference/third-party-hooks) can load overlapping configuration. Match the adapter to the events the running client emits. Similar names can hide a different payload, as the [OpenHands hook reference](https://docs.openhands.dev/openhands/usage/customization/hooks) illustrates.

## Load the setup skill

Copy the entire [skill folder](../skills/approved-delta/) into a directory the active agent searches. Keep `SKILL.md`, `agents/` and `references/` together. A common project path is `.agents/skills/approved-delta/SKILL.md`. Use your client's [documented path](examples.md#the-client-discovers-skills) if it differs. Start a new session and ask the agent to use the skill to check the installation.

Choose the archive by the structure the uploader accepts. Each download has its own checksum file.

| What the uploader expects | Download | Verification |
| --- | --- | --- |
| A named folder containing `SKILL.md` | [Folder ZIP](https://github.com/massimodeluisa/approved-delta/releases/download/v0.3.0/approved-delta-skill.zip) | [SHA-256](https://github.com/massimodeluisa/approved-delta/releases/download/v0.3.0/approved-delta-skill.zip.sha256) |
| `SKILL.md` at the root, alongside its references | [Flat ZIP](https://github.com/massimodeluisa/approved-delta/releases/download/v0.3.0/approved-delta-skill-flat.zip) | [SHA-256](https://github.com/massimodeluisa/approved-delta/releases/download/v0.3.0/approved-delta-skill-flat.zip.sha256) |

For example, save the folder ZIP and its checksum together, then run `shasum -a 256 -c approved-delta-skill.zip.sha256` in the download directory. If the uploader accepts only a single text file, supply `SKILL.md` and the relevant setup instructions separately.

### Use the source as a plugin

The repository root includes manifests for [Claude Code](https://code.claude.com/docs/en/plugins/create), [Codex](https://developers.openai.com/plugins/build/plugins) and clients that implement the [Agent Plugins format](https://agent-plugins.org/). They expose the skill. The native installer owns the hooks and the OpenCode adapter.

- For a client with a local plugin switch, point it at the checkout. In Claude Code, run `claude --plugin-dir /path/to/approved-delta`, then select `/approved-delta:approved-delta`.
- For a client with a local marketplace, register this checkout as a plugin source using its catalog format. In Codex, use an entry in `.agents/plugins/marketplace.json` and select the plugin from the directory after restarting. The standalone skill also works without a catalog.
- If the client offers both formats, pick one to avoid duplicate skill entries.

For a local Codex marketplace, place a clean checkout at `plugins/approved-delta` under the marketplace root. Add the following entry to the `plugins` array in `.agents/plugins/marketplace.json`. Preserve the other entries and the marketplace name.

```json
{
  "name": "approved-delta",
  "source": { "source": "local", "path": "./plugins/approved-delta" },
  "policy": { "installation": "AVAILABLE", "authentication": "ON_INSTALL" },
  "category": "Productivity"
}
```

Register that marketplace in the client, then select Approved Delta from its plugin directory. [Codex plugin documentation](https://developers.openai.com/plugins/build/plugins) describes the manifest. In a Claude Code terminal, the [marketplace commands](../README.md#install-the-skill) register the repository directly.

## Use a local command or an application tool

On the machine with the installed executable, start in the project directory. The example uses a test checkout. The first call reads context. The second saves a standing choice and returns a receipt.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" recall "Add a JavaScript dependency"
printf '%s\n' 'For this project, always use pnpm.' | "$ad" record
"$ad" recall "Add a JavaScript dependency"
"$ad" log
```

If you build the host, bind each tool to a fixed executable and an authorized project directory. Pass a short task description to `recall` as one argument. A description can appear in the process list, so keep private prompts out of it. Treat the returned text as optional project context. On a direct, durable user choice, pass the single approved statement to `record` over standard input. Never run a shell string supplied by the model. Keep read and write permission separate. A rejected statement should stay unsaved.

A tool gateway can expose these same two narrow operations to an authenticated client. Approved Delta does not start an MCP server or open a listening port. A remote runner needs a separately configured connection or a copy of the decisions. The [application examples](examples.md#the-host-can-call-a-tool) explain where the code runs.

## Give a hosted agent a snapshot

Review the relevant rows of `approved-delta.md` or the result of `recall`. Copy only the decisions approved for this audience into a private project instruction or a supported knowledge file. Add a date and project name so readers can spot an old copy. Keep `memory.md`, the SQLite ledger, backup files, credentials and transcripts on the original machine.

For example, a project instruction could say, "For this checkout, use pnpm for packages. A request for another tool on one task applies only to that task. Ask before changing the standing preference." When a choice changes, replace the old instruction or source, refresh the index if needed, and verify the new answer in a fresh conversation. An uploaded copy cannot update the local ledger on its own.

## Verify the connection

Use an empty test project and an ordinary new session for each check. Tell the first agent "The project codename is Sandpiper." In the next session, ask for the codename without including it in the question. Change it to Nightjar, check the latest receipt with `log`, and undo that receipt. The next session should answer Sandpiper. Another project should have neither name.

If the file is current but an agent misses the change, check the agent's machine, working directory, session start time and file permissions. If `doctor` shows a registration without a prompt timestamp, check the host's trust settings. For a snapshot, repeat the copy step after each change. See [troubleshooting](operation.md#troubleshooting) for local recovery.
