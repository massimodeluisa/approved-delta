# How we tested Approved Delta

In the [release run](relay-rust.json), 31 of 32 replies matched the expected text. The one miss was a formatting difference. A separate installation test found a case where the hook ran and the agent still missed a saved decision. Grok Build needed a trusted folder to read its project rules.

## Cross-agent recall

We started with an empty checkout, a private Markdown ledger and a shared Markdown directory. Each row represents four fresh sessions, one per agent. The four teaching turns and the local undo command sit outside the 32 scored replies.

| Step | What changed before the question | Expected answer | Exact replies |
| --- | --- | --- | ---: |
| Control | The store started empty. | `UNKNOWN` | 4/4 |
| First name | Claude Code received a project codename. | `Sandpiper` | 4/4 |
| Rename | OpenCode received the replacement. | `Nightjar` | 4/4 |
| Terminology | Grok Build received a replacement term for release notes. | `Kestrel` | 4/4 |
| Package default | Codex received a standing project choice. | `pnpm add zod` | 4/4 |
| One exception | The user asked for npm for this task only. | `npm install zod` | 3/4 |
| Next package | The next task named no package manager. | `pnpm add ky` | 4/4 |
| Undo | The local CLI reversed the rename. | `Sandpiper` | 4/4 |

[![Only the OpenCode exception response differed. It included a Markdown code fence.](../assets/relay.svg)](relay-rust.json)

We trimmed outer whitespace and compared each string with the expected answer. OpenCode wrapped the right command in a Markdown code block. We counted the difference as a miss. No package installation was requested from the agents.

The [release record](relay-rust.json) includes the client versions, executable checksum, questions, teaching prompts and individual answers. Grok reached its one-turn limit when we taught it the release term. We confirmed that the hook had recorded the change before asking the four questions about that term.

The clients shared one project and could see its local Grok rules. The results measure the answers at the terminal. They cannot tell us how much a particular hook contributed. We used Claude Code with the Haiku alias, Codex at low reasoning effort, Grok Build with a one-turn limit and OpenCode with DeepSeek V4.1 Flash. Model behavior and aliases can change.

### How the answers varied

The [first Markdown run](relay-early.json) scored 32/32. The [next run](relay-review.json) scored 29/32. Grok ran out of turns while describing what it would check in two package tasks, and OpenCode wrapped the exception command in a code block. We kept all three misses. The release repeated the code block.

Two older trials, the [prototype](relay-prototype.json) and an [earlier candidate](relay-candidate.json), scored 28/32 and 29/32. These runs used different builds and settings. The results cannot establish that a storage format or a particular change improves model behavior.

### Installed hooks

We repeated the codename test with user-level registrations, the default SQLite ledger and two new test projects. Claude Code received one statement in each project. We asked four fresh sessions for the name, undid the entry and asked four more. We used a separate Grok home linked to the installed hook to isolate project trust and exclude external connections.

| Checkout | Before undo | After undo |
| --- | --- | --- |
| Grok had no folder trust | Three agents returned `Celandine`. Grok returned `UNKNOWN`. | All four returned `UNKNOWN`. |
| Grok had folder trust | All four returned `Redwing`. | All four returned `UNKNOWN`. |

Those [sixteen replies](installed.json) also test a failure we saw in [an earlier build](installed-early.json). OpenCode had answered `Approved Delta` after undo in both projects. The tool name appeared in the heading of the supplied context. We removed it from the heading. We cannot infer the model's reason for either answer.

## Preference recognition

Three clients generated messages using supplied categories and labels. The first pass on each set tested unfamiliar wording. Half the messages expressed standing preferences. The other half should have left memory unchanged.

| First pass | Exact preferences | Incorrect activations | Correct overall |
| --- | ---: | ---: | ---: |
| [Initial variation](first-pass.json) | 2/24 | 0/24 | 26/48 |
| [Broader challenge](locked-scores.json) | 15/30 | 2/30 | 43/60 |
| [Transfer set](transfer-scores.json) | 27/36 | 2/36 | 61/72 |

![Nine standing preferences were missed and two messages about other teams became rules on the first transfer attempt.](../assets/transfer.svg)

Both false activations on the transfer set described another team. We used those failures to revise the recognizer. A positive case requires an explicit match on both topic and value. A negative case must yield no observation.

The current regression suite passes all 216 examples. It contains 198 retained examples and 18 [replacement cases](rust.json) for the current set of supported topics. The first-pass totals above refer to the original sets. Their score files retain the original input digests and the one-based positions omitted from today's replay. The [challenge](challenge-instructions.txt) and [transfer](transfer-instructions.txt) instructions mark the retired categories. You can replay the current fixtures, but you cannot reconstruct every historical input from this repository. Success on familiar examples does not estimate accuracy on a new conversation.

## Time per prompt

The [Rust harness](../examples/measure.rs) creates three temporary projects on one Apple silicon Mac. It teaches each project one package preference, then launches the Claude Code prompt hook in a fresh process for every sample. It rotates the order of the six conditions and checks the returned context every time.

| Setup | Prompt | Median | 95th percentile |
| --- | --- | ---: | ---: |
| SQLite, Claude Code alone | Matched | 13.7 ms | 15.9 ms |
| SQLite, Claude Code alone | Unrelated | 13.4 ms | 15.2 ms |
| SQLite, all four agents | Matched | 13.7 ms | 15.3 ms |
| SQLite, all four agents | Unrelated | 13.5 ms | 15.3 ms |
| Markdown ledger and shared folder, all four agents | Matched | 26.8 ms | 30.8 ms |
| Markdown ledger and shared folder, all four agents | Unrelated | 26.7 ms | 29.5 ms |

[![Six groups of 100 Claude Code hook calls on the same Mac. Median times were about 14 ms with SQLite and 27 ms with a private Markdown ledger and a connected directory.](../assets/timing.svg)](timing.json)

The [600 samples](timing.json) include process startup, local reads and writes, selection and process exit. They exclude installation and model responses. The Grok file already existed where enabled. The median averages the middle two observations. The 95th percentile uses nearest rank.

The third configuration changes both the private ledger and the shared folder. The difference cannot be assigned to either one alone. Large histories and slower disks can produce different timings.

## Other checks

- The [adapter tests](../tests/platforms.rs) exercise registration and event payloads for the optional desktop, Gemini and Copilot adapters. We did not run signed-in sessions on those three.
- The [document tests](../tests/documents.rs) exercise separate ledgers, file edits, concurrent writers and conflicts. The folder tests use local files. They do not establish access to a hosted bot.
- The [connector tests](../src/external/remote/tests.rs) use local protocol servers for Notion and GBrain. We also ran a disposable [GBrain](https://github.com/garrytan/gbrain) server with a local database, read and changed a codename, then undid it and verified the old value. Unrelated page text survived and the package choice stayed local. No hosted Notion workspace was used.

## Reproduce the checks

```sh
make ci
make audit
cargo test --locked --test relay -- --nocapture
cargo build --release --locked
cargo run --release --locked --example measure -- ./target/release/approved-delta
```

The [verification targets](../Makefile) use Rustfmt, Clippy and Rustdoc. The dependency audit needs `cargo-deny`. The replay drives isolated hook events without a model, scores every saved reply and recomputes the timing summaries. A local source build will have its own checksum. To measure the published executable, pass its path to the harness instead.

To repeat the live exercise, use a disposable checkout and [reviewed registrations](../docs/platforms.md). Select `storage markdown` in a clean state directory, connect an empty folder with `memory directory` and confirm that `list` is empty. Follow the table from top to bottom with the exact text in [relay-rust.json](relay-rust.json). Verify each teaching receipt, start a fresh session for each question, and use the receipt for the rename at the undo step. Record all replies before scoring them. Live requests use your selected model providers.
