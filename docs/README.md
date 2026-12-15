# Approved Delta documentation

Approved Delta gives agents in the same checkout a common record of the decisions you make there. A local hook can save a standing choice as you type. On a later task the agent gets the relevant choices, and you can inspect or reverse the changes.

## Start with one decision

[Install the macOS executable](../README.md#install) and restart your agents. In a disposable project, tell one agent "The project codename is Sandpiper." Ask a fresh session in that checkout for the name. Then run these commands from the project directory.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" doctor
"$ad" list
"$ad" recall "What is the project codename?"
"$ad" log
```

`doctor` tells you whether the hook has run. `list` shows what the project remembers, while `recall` shows what a particular task would receive. If the choice was a mistake, find its receipt in `log` and use `"$ad" undo NUMBER`.

## Choose the setup for your agent

| I want to… | Guide |
| --- | --- |
| Run hooks automatically, load a skill or install a plugin | [Connect an agent](platforms.md) |
| Find the right path for an editor, a desktop assistant, a cloud worker or a hosted chat | [Examples by capability](examples.md) |
| Give a bot a folder, verify its edits or read a Markdown history export | [Set up a bot](bots.md) |
| Keep a private Markdown ledger or share a file, Notion paragraph or personal GBrain page | [Choose storage and connect a document](memory.md) |
| See which phrases count as decisions, how to make exceptions and which rows a bot may write | [Decision reference](decisions.md) |
| Preview an import from an earlier conversation | [History filters and limits](cli.md#import-earlier-conversations) |

## Inspect, recover or extend an installation

If an agent misses a choice, first check whether the hook ran in the right project. A stored decision, a context selection and a correct model answer are three different observations. [How the local memory works](operation.md) explains where to check each one.

- The [CLI reference](cli.md) covers commands, options, environment variables and exit codes.
- [Backup and recovery](recovery.md) covers interrupted migrations, stale rules, conflicting edits and uninstall.
- The [architecture guide](architecture.md) follows a prompt through the Rust code and describes how to test a change.
- The [evaluation](../evaluation/README.md) includes the questions, individual replies, recognition cases and local timing samples.
