# Local storage and project memory

Approved Delta keeps its full ledger on your machine. Choose SQLite or Markdown for that ledger. When a project needs to share selected decisions across checkouts, connect it to a separate Markdown file, a Markdown directory, a Notion paragraph, or a personal GBrain page. A project document works with either local storage format.

The examples use the installed binary. Set `ad="$HOME/.local/state/approved-delta/approved-delta"` in the shell you use for the project.

## Choose your local storage

SQLite is the default and uses `memory.sqlite3` in the state directory. Use `storage markdown` to start a Markdown ledger or migrate an existing one.

```sh
"$ad" storage markdown
"$ad" doctor
```

Markdown stores the complete ledger in `memory.md`, including settings, observations, and receipts. You can open the file to read the decisions and recent receipts. Make changes with `record` and `undo` so Approved Delta can retain the history and keep the file valid. Queries use SQLite in memory. A fresh Markdown home has no SQLite file.

To switch back, run `"$ad" storage sqlite`. A migration reports its private backup path in `backup` and keeps the previous ledger there. Both formats work offline and use private permissions for unencrypted files. Use an encrypted disk or volume for encryption at rest, including backups. The Markdown ledger supports up to 64 MiB.

The storage choice follows the state directory. If you install with `--home`, pass that same directory to `storage` and other CLI commands. See the [README](../README.md) for installation and the [platform guide](platforms.md) for hook setup.

## Connect a project document

Run these commands from the project root or pass `--project`. Each project can connect one document. Approved Delta syncs eligible explicit project decisions. The project document excludes raw conversations, archived decisions, inferred preferences, global rules, settings, and delivery history. GBrain accepts only the project title and codename. If the project already has eligible decisions, review `"$ad" list`, then add `--share-existing` to the connection command to include them.

### A local Markdown document

Choose a dedicated `.md` file with an absolute path in an existing directory outside the state directory. Approved Delta creates a missing file with private permissions. The file works offline when both checkouts can access it on the filesystem.

```sh
"$ad" memory markdown --file "$HOME/project-decisions.md"
"$ad" memory status
```

This example records the Nightjar codename and a preference for pnpm. Each topic occupies one line between the two headings.

```markdown
## Approved Delta v1

- codename = Nightjar
- packages = pnpm

## End Approved Delta
```

The [row reference](decisions.md#which-decisions-can-be-shared) gives the exact values for each topic. Keep both headings when editing the document. A missing section, an unsupported row, or unrelated text in this dedicated file stops sync and leaves the file intact. This editable document has a different purpose from the generated `memory.md` ledger.

### A Markdown directory for bots

Choose an existing private subdirectory with an absolute path and use it for one project. Keep it outside the Approved Delta state directory. Approved Delta creates `approved-delta.md` there and syncs the same project decisions as the single-file Markdown connection.

```sh
"$ad" memory directory --path "$HOME/project-memory"
```

Give your bot access to that directory and ask it to read or edit `approved-delta.md` using the same two headings and one row per topic. Approved Delta manages the shared document, and the bot manages its own settings and history. See [bot setup](bots.md).

Add `--read-history` when connecting the directory to import history into the local project ledger. Approved Delta checks `MEMORY.md` and Markdown logs whose names start with a date, such as `2026-12-15.md`. It looks in the directory and directly inside its `memory/` and `history/` subdirectories. It accepts supported project preferences from plain, explicitly attributed lines such as `User: Always use pnpm.` It skips quotes, fenced examples, and messages from other roles.

History files stay read-only. Each scan reads up to 16 changed files, up to 96 KiB per file and 512 KiB in total. History import respects live decisions, prior imports from other sources, and undo receipts. It keeps the resulting observations in the local ledger and excludes them from document sync. Use `--share-existing` separately to include eligible decisions you have reviewed.

### A Notion paragraph

Create a dedicated, plain-text paragraph block without children or formatting. Use a blank paragraph or place the two headings shown above on separate lines inside one paragraph block. Give the Notion integration read and update access to the page containing the paragraph. The connector reads and updates only the configured block. [Retrieve a block](https://developers.notion.com/reference/retrieve-a-block) and [Update a block](https://developers.notion.com/reference/update-a-block).

Supply `APPROVED_DELTA_NOTION_TOKEN` to the calling process through your environment or secret manager. Set `NOTION_BLOCK_ID` to the paragraph block ID before connecting.

```sh
"$ad" memory notion --block "$NOTION_BLOCK_ID"
```

Approved Delta checks the paragraph again before writing. An edit made between that check and the update can still race with the write. Review the dedicated paragraph before resolving a conflict.

### A personal GBrain page

Create a page in your personal GBrain source with a slug of the form `approved-delta/<project>` and put the two Markdown headings shown above in its body. Start with an empty section or use supported title and codename rows. Approved Delta requires a pre-existing page and keeps the content outside the section when writing the canonical page back.

Use a personal MCP endpoint ending in `/mcp` and a token with read and write access to that source. The CLI requires HTTPS for hosted endpoints and allows HTTP on loopback. Supply the token through `APPROVED_DELTA_GBRAIN_TOKEN`, then pass the endpoint and source ID. The `--personal` flag confirms that the endpoint, source, and token are personal.

```sh
"$ad" memory gbrain --personal \
  --endpoint "$GBRAIN_MCP_ENDPOINT" \
  --source "$GBRAIN_SOURCE_ID" \
  --slug approved-delta/example
```

Approved Delta uses `get_page` for the exact source and slug. It sends `put_page` with the revision returned by that read, so GBrain can reject the write if the page changed. The connector uses those two page tools only. [GBrain tool reference](https://github.com/garrytan/gbrain/blob/master/docs/mcp/TOOL_REFERENCE.md#get_page).

## Sync and resolve a conflict

`"$ad" memory sync` compares the local decisions, the document, and the last version they shared. Edits to different topics merge. If both sides change the same topic to different values, sync stops. Review the document and `"$ad" list`, then run `"$ad" memory sync --prefer local` or `"$ad" memory sync --prefer remote`. The choice applies to the conflicting topics. Accepted document edits produce local receipts you can undo.

Local file connections refresh at prompt time and before a compatible session requests startup context. Hooks also publish local changes. For a hosted connection, a submitted prompt can start a short-lived sync process after a local change or after a minute has passed. A failed attempt delays another change-triggered retry for ten seconds. Use `"$ad" memory sync` for an immediate foreground attempt. Notion and hosted GBrain need a network connection and the token in the calling process. For hooks, that process inherits its environment from the host agent. An outage can delay sync while local recording and recall continue from the ledger. `"$ad" memory status` shows the last sync result from local state without contacting the destination.

Approved Delta stores destination metadata in the ledger and receives tokens from the calling process. The application sends the selected text over HTTPS to hosted services. Storage encryption and retention after delivery depend on the destination and its backups. Run `"$ad" memory disconnect` to stop syncing and keep both the local ledger and the destination document.
