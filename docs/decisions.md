# What the ledger remembers

Approved Delta remembers project decisions with a defined topic, such as a package manager, a codename, or a word to use in release notes. Tell an agent what should apply next time. When the recognizer finds a clear standing decision, it records the value and gives you a receipt for the change.

## Say what should carry forward

| What you tell the agent | What the ledger can keep |
| --- | --- |
| `For this project, always use pnpm instead of npm.` | The package manager for this project. A later standing choice can replace it. |
| `The project codename is Sandpiper.` | An explicit project fact. `The project codename is now Nightjar` changes it and keeps a receipt for the rename. |
| `For release notes, always use Kestrel instead of Wren.` | The term Kestrel when a request mentions release notes. |
| `Always use single quotes for string literals in this codebase.` | A preference for string literals. |
| `Keep every commit subject to at most 60 characters.` | A limit for Git commit subjects. |
| `For this task only, use npm.` | A temporary request. The ledger keeps the standing package preference. |
| `No, use pnpm.` | With a live prompt hook, a short correction can count as evidence. Similar corrections in separate sessions may produce a suggestion. |

The [relay prompts](../evaluation/relay-rust.json) and [recognition fixtures](../evaluation/development.json) show more of the phrasing covered by the tests.

The recognizer works with a limited set of English and Italian patterns. It looks for cues that a sentence is temporary, quoted, uncertain, or about someone else's project. Ambiguous and unsupported requests usually leave no decision. Check the ledger when a choice matters.

## Where decisions apply

A project follows the nearest Git root or, outside Git, the resolved working directory. Another checkout can have its own decisions. `For all projects, always use yarn` creates a global choice for a supported topic. A local choice takes precedence, and project names and replacement terms stay scoped to their own project.

An explicit choice takes precedence over recurring evidence. A direct rejection such as `Stop using pnpm` can withdraw a matching preference in the current project without choosing another package manager. Receipts preserve the prior value. Use the latest receipt for a topic to undo a change. [How scope, recall, and undo work](operation.md#scope-and-recall).

## Which decisions can be shared

The private ledger includes observations, suggestions, and receipts. A connected document carries eligible explicit project decisions. Global rules, inferred suggestions, imported history, and raw chat text stay out of the document. Language exclusions such as `Never use Ruby` can apply in the local ledger and are outside the document's supported topics. A personal GBrain page accepts only `title` and `codename`. [Connect a project document](memory.md#connect-a-project-document).

A bot reads and, with your permission, edits the same rows in an `approved-delta.md` file. Use one `- topic = value` line per topic, between the two headings. Keep other text outside the dedicated file. The document supports up to 128 rows and 256 KiB.

```markdown
## Approved Delta v1

- codename = Nightjar
- packages = pnpm
- term:release notes = Kestrel

## End Approved Delta
```

Use the exact lowercase spellings in the table for named choices. Keep the intended capitalization in project names and replacement terms.

| Row key | Accepted values |
| --- | --- |
| `packages`, `scripts` | `pnpm`, `npm`, `yarn`, `bun` |
| `rust-tests` | `cargo test`, `nextest` |
| `unit-tests` | `vitest`, `jest`, `mocha` |
| `browser-tests` | `playwright`, `cypress`, `selenium`, `puppeteer` |
| `formatter` | `prettier`, `biome`, `oxfmt`, `rustfmt` |
| `indentation` | `tabs`, `spaces`, `2 spaces`, `4 spaces`, `two spaces`, `four spaces` |
| `quotes` | `single quotes`, `double quotes` |
| `headings` | `sentence case`, `title case` |
| `spelling` | `british english`, `american english`, `us english`, `uk english` |
| `responses` | `english`, `italian`, `italiano`, `inglese`, `japanese`, `ukrainian`, `russian`, `french`, `german`, `spanish`, `portuguese` |
| `language` | `rust`, `go`, `typescript`, `swift`, `javascript`, `java`, `ruby`, `kotlin`, `csharp`, `php` |
| `commit-limit` | A whole number from `20` through `120` |
| `title`, `codename` | A short project name |
| `term:<label>` | A short replacement term, where `<label>` names the context, as in `term:release notes` |

The writing and commit preferences below each take the value `yes`.

- `plain-prose` asks for natural, complete prose. `concise` asks for concise replies.
- `dashes` avoids em dashes in prose. `emoji` omits emoji in prose. `semicolons` omits trailing semicolons in JavaScript and TypeScript.
- `code-comments` asks for comments that explain why. `comments-english` uses English in source comments.
- `commit-format` uses Conventional Commits. `commit-body` keeps only the subject. `commits-english` uses English for commit messages.

Project names, term labels, and replacement terms can contain up to four space-separated words. Each word starts with a letter or digit and has at most 17 characters. In addition to letters and digits, the allowed characters are `.`, `_`, `+`, and `-`. Use at least one ASCII letter and keep the whole name within 52 characters and 120 UTF-8 bytes. The name and term filters also skip text that looks sensitive. [Give a bot access to the project document](bots.md).

## Inspect a missing or unexpected decision

Run these commands from the relevant checkout.

```sh
ad="$HOME/.local/state/approved-delta/approved-delta"
"$ad" list
"$ad" recall "Add a JavaScript dependency"
"$ad" log
```

`list` shows effective decisions. `recall` previews the context for a particular request, so an unrelated task or an explicit exception may return no package preference even when one appears in `list`. Use `evidence` to inspect recent observations behind a suggestion. If an answer is marked `unknown` in the outcome counts, the checker could not classify the reply from its wording. [Read the operating guide](operation.md#inspect-or-correct-memory).

To enter a standing decision directly, send one explicit statement to `record`.

```sh
printf '%s\n' 'For this project, always use pnpm instead of npm.' | "$ad" record
```

If document sync reports an unsupported or duplicate row, open the file and check the key and value against the table. A preference can supply context to an agent. Current instructions and tool permissions still apply. [Resolve a sync error or conflict](memory.md#sync-and-resolve-a-conflict).
