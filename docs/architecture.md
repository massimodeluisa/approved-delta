# Architecture

Approved Delta 0.3.0 turns a supported standing instruction into a scoped ledger entry. On a later request, it selects relevant entries and hands them back through the agent's hook or rules file. The Rust executable owns recognition, records, and selection. The host controls when it invokes the executable, how it presents context to the model, and which instructions and permissions govern the task.

## From a prompt to later context

1. The CLI routes the hook command to the event adapter. The adapter validates the event, workspace, and session, checks the registered host and installation scope, and skips identified nested or background events. The store hashes the resolved nearest Git root, or the resolved directory outside Git, into a project key. An explicit global choice uses a separate scope. [Entry point](../src/main.rs), [event adapter](../src/hooks.rs), [scope](../src/store.rs).
2. The recognizer screens for temporary requests, quotes, and reported speech. The catalog defines topics, supported values, and how to render a choice. A prompt like `Always use pnpm.` can yield a standing package preference. A short correction can contribute evidence before a rule changes. [Recognizer](../src/recognize/mod.rs), [catalog](../src/catalog.rs).
3. The ledger deduplicates observations by delivery, updates active rules, and records changes and their provenance as receipts. Explicit decisions take precedence over recurring evidence. Feedback matches supported replies to recent suggestions and tallies the outcome. Undo restores the preceding choice from the latest receipt for its topic, including its provenance. [Decision transitions](../src/memory.rs), [feedback](../src/feedback.rs).
4. Context selection resolves local and inherited rules, then filters them against the new request. A one-off instruction can suppress a preference for that task. Adapters return context in the host's format. Cursor and Copilot deliver it at session start. Grok Build reads generated project rules, subject to Git exclusion and folder trust. [Context selection](../src/context.rs), [Grok Build projection](../src/grok.rs), [platform guide](platforms.md).

The ledger stores recognized values, provenance, and supported reply outcomes. Host transcripts remain in the host's own storage. Answer checks compare wording with selected preferences and leave tool execution unverified. The CLI uses the same selection path for `recall`. [Project commands](../src/commands.rs), [decision examples](decisions.md).

## Where data lives

| Storage | What it keeps | Where work happens |
| --- | --- | --- |
| Private SQLite | The complete local ledger | Indexed queries read the on-disk database. Updates commit through SQLite transactions. |
| Private Markdown | The same ledger in `memory.md` | Each open reads and validates the document and reconstructs the schema in in-memory SQLite. Changed state is serialized and atomically published. Time and memory use grow with the ledger. |
| Connected project document | Eligible explicit decisions for one project | An opt-in link exchanges a small set of typed rows with a local Markdown file or directory, a Notion paragraph, or a personal GBrain page. The complete ledger stays in the chosen private store. |

Both private stores share the ledger schema. Markdown checks the checksum and canonical layout, restores one row at a time, and binds values as SQL parameters. An advisory lock coordinates ledger updates. Migration stages and verifies the target before switching and keeps the previous ledger as a private backup. [Schema](../src/schema.sql), [storage modules](../src/store), [migration](../src/store/migration.rs), [recovery](recovery.md).

## How project sync resolves changes

The connector checks eligibility against the active receipt. Global rules, inferred suggestions, and history imports stay in the ledger. A reviewed connection can include existing eligible decisions through `--share-existing`. [Connection and eligibility](../src/external/mod.rs).

Sync compares local entries, the document, and their last common version. It merges edits to separate topics and stops when both sides changed one topic to different values. An accepted row removal clears the local choice with a receipt, which can expose an inherited global rule. An explicit local withdrawal still shadows that rule. A missing or invalid linked document stops sync. [Reconciliation](../src/external/reconcile.rs), [sync troubleshooting](memory.md#sync-and-resolve-a-conflict).

The reconciler records what it intends to send before publishing. A retry can recover an interrupted write if the destination still matches those entries. Local files use a directory lock and check current contents before replacement. Hosted calls run outside the ledger write transaction. GBrain checks the page revision on write. Notion is reread before updating, with a remaining window for concurrent edits. Hook-triggered hosted sync runs in a child process. Local document refresh can add filesystem work before the prompt. [Document I/O](../src/external/document.rs), [hosted adapters](../src/external/remote.rs).

## Work and allocation bounds

- Hook input is capped at 1 MiB of JSON, and the prompt path considers at most 8,192 characters. Inline context selects up to five entries. The Grok Build projection holds up to 24.
- Inference reads at most 64 recent observations for a topic and keeps up to eight distinct session votes in its recent window. The bound limits the evidence considered for each update.
- Private Markdown accepts up to 64 MiB on disk. That limit covers the serialized file. Peak memory also includes SQLite's in-memory tables and buffers for validation and serialization.
- Connected documents cap input at 256 KiB and 128 entries. The hosted transport caps response reads at 2 MiB. Archive import checks an eight-second scan budget per host. Directory history reads up to 16 changed files per sync. [Archive import limits](../src/history/mod.rs), [directory history limits](../src/external/directory.rs).

Latency depends on process startup, parsing, ledger reads and writes, and any enabled projection or sync work. The [evaluation notes](../evaluation/README.md) describe which paths were timed and what the harness exercised.

## Change behavior and verify it

- For a new recognized decision, update the catalog, recognizer, and relevance filter together. Add cases for standing and temporary requests and verify the effect on the local ledger. [Recognizer tests](../src/recognize/tests.rs) and [ledger tests](../src/memory_tests.rs) cover those boundaries.
- Keep host-specific settings in [`config.rs`](../src/config.rs) and [its optional adapters](../src/config/optional.rs). Add a representative event fixture when changing how a host delivers context. The [platform tests](../tests/platforms.rs), [integration tests](../tests/integration.rs), and [relay replay](../tests/relay.rs) use isolated state directories.
- For a change to storage or sync, test malformed input and interrupted operations alongside the successful path. Cover both private backends when the behavior crosses their shared interface. [Markdown tests](../tests/markdown.rs), [document tests](../tests/documents.rs), [boundary tests](../tests/boundaries.rs).

Run `make ci` from the repository root to check formatting, run Clippy and the test suites, test an optimized profile with assertions, and build the Rust documentation. Use `make audit` for the separate dependency check. The release check used `cargo-deny` 0.22.3. [Verification targets](../Makefile), [CLI guide](cli.md).
