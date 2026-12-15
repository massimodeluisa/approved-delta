---
name: approved-delta
description: Set up and troubleshoot Approved Delta 0.3.0, a local project decision ledger. Use when configuring the macOS runtime, coding-agent hooks, a project Markdown document, a skill or plugin, or when checking recall, receipts, storage, and selective history import.
license: MIT
---

# Approved Delta

Approved Delta lets coding agents in the same checkout reuse supported standing decisions. It keeps a private ledger and can share eligible decisions through a separate project document. The skill supplies setup instructions. The binary, files, and permissions determine what the agent can actually do.

## Choose by what the agent can access

Identify the machine and project directory where the task runs. An editor can send work to a different machine with its own files and permissions.

| Available access | Setup |
| --- | --- |
| A local Mac, a shell, and a supported hook or server-plugin API | Follow [native setup](references/local-setup.md). Choose the adapter for the client that actually emits the events. |
| A local file or a dedicated folder | Follow [file and folder setup](references/other-agents.md#give-the-agent-one-file). Use a read-only grant for recall and separate approval for writes. |
| A local process or a tool gateway with a route to the Mac | Use [explicit CLI calls](references/other-agents.md#use-a-shell-or-application-tool) when automatic hooks are unavailable. |
| A client that accepts a skill or plugin | [Load the instructions](references/other-agents.md#load-the-skill-or-plugin), then use whichever file or execution access the client actually has. |
| An authorized hosted connector or a knowledge upload | Review [hosted access and snapshots](references/other-agents.md#use-a-hosted-tool-or-a-snapshot). Share only decisions the user selects for that destination. |

If the client only sees this file, use the [published platform guide](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/platforms.md) for the setup steps. Where the session has no access to the user's machine or selected file, give the appropriate local instructions and leave the ledger untouched.

## Record a standing decision and verify recall

Use a clear choice such as `For this project, always use pnpm instead of npm.` A prompt such as `For this task only, use npm.` describes an exception. With an installed hook, speak to the agent normally. When a local shell is the only route, use `record` or the explicit workflow in the reference. See the [accepted decisions and row values](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/decisions.md).

For a controlled check, use a disposable checkout. Record `The project codename is Sandpiper.` and ask a fresh session there for the codename without including the answer. Rename it to Nightjar and confirm the receipt with `log`. Use `undo RECEIPT` in that checkout to restore Sandpiper, then check another fresh session. A separate checkout starts with its own name facts.

`list` shows effective rules. `evidence` explains recent observations and `recall "Add a JavaScript dependency"` previews context for a query. An empty preview can mean the standing rule is irrelevant to the task or suppressed by a temporary exception. Current instructions and tool permissions take precedence.

## Import and share only what's requested

For earlier local conversations, preview `history` with a specific project, supported host, and date window. Apply only the same reviewed filters with `--apply`. See the [selective import example](references/local-setup.md#import-reviewed-history). For a bot Markdown directory, use `--read-history` only for a separately approved set of reviewed, user-attributed logs.

Keep the ledger, transcripts, backups, and credentials private. If the user chooses an ongoing connection, link one dedicated project document. Review `list` before using `--share-existing`. Imported observations, global rules, and inferred suggestions stay out of the shared document. [Project memory](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/memory.md).

## Recover from a missed or unwanted change

Check `doctor` for registration and the last delivery, then run `status` from the target checkout. Restart the host and check the relevant trust or hook settings if it has never delivered a prompt. A registered file alone does not establish that the host ran the adapter.

Use `log` to find the latest receipt for the topic before undoing it. Check `memory status` separately if a linked document missed an update. Resolve conflicting edits only after the user chooses which value to keep. To detach hooks while keeping receipts, preview `uninstall --dry-run`, then detach the authorized hosts. Use `memory disconnect` when the user wants to stop document sync and retain both copies. [Recovery and backups](https://github.com/massimodeluisa/approved-delta/blob/v0.3.0/docs/recovery.md).
