# Back up and recover Approved Delta

Keep a private copy of the state directory before changing formats, moving the installation, or repairing a failed migration. The full directory holds decisions, receipts, settings, and the storage selection. A linked project document holds only the decisions eligible for sharing. Back up that document separately if you need a copy of its contents. See [local storage and project memory](memory.md) and the [command reference](cli.md).

## Back up and verify

Close the agents that use this installation and let any running Approved Delta command finish. Run the backup from the project you want to verify. Set `state` to your installation's absolute state path if you use a custom `--home`. The example copies the live directory to a new private backup, then verifies a separate copy.

```sh
state="$HOME/.local/state/approved-delta"
ad="$state/approved-delta"
project="$(pwd -P)"
umask 077
backup="$(mktemp -d "$HOME/approved-delta-backup.XXXXXXXX")" &&
cp -Rp "$state/." "$backup/" &&
check="$(mktemp -d "$HOME/approved-delta-check.XXXXXXXX")" &&
cp -Rp "$backup/." "$check/" &&
"$ad" --home "$check" doctor &&
"$ad" --home "$check" log --project "$project"
```

Check the reported `storage` and compare the receipts with the ones you expect for that checkout. Approved Delta scopes receipts to the checkout's absolute path, so verify from the original checkout location. `doctor` and `log` can inspect the working copy without contacting a linked document. Keep the backup on a private volume and use disk encryption if you need encryption at rest.

## Change format or recover a ledger

Use `"$ad" --home "$state" storage markdown` or `"$ad" --home "$state" storage sqlite`. A completed migration reports the previous ledger in `backup`. Keep that path and confirm the new format with `doctor`. If the migration stops midway, retry the same command after closing any other program using the SQLite ledger. Approved Delta can resume a prepared migration once the files pass validation.

If the CLI reports a missing ledger, a checksum error, or a permissions problem, preserve the current directory for inspection. The state directory should belong to your account and use mode `0700`. The ledger and `storage` marker use `0600`. Use regular files and a real directory owned by your account. Restore from a verified backup if the current ledger fails validation. If the installed executable is unavailable, use a working copy of Approved Delta with `--home`.

To inspect a migration backup by itself, create a new private state directory. Copy a SQLite backup into it as `memory.sqlite3`. For a Markdown backup, generate the storage marker in a separate temporary state directory and copy that marker alongside the backup ledger. Set `ledger_backup` to the exact backup file reported by migration before running the Markdown example.

```sh
restore="$(mktemp -d "$HOME/approved-delta-restore.XXXXXXXX")" &&
marker_home="$(mktemp -d "$HOME/approved-delta-marker.XXXXXXXX")" &&
"$ad" --home "$marker_home" storage markdown &&
cp -p "$marker_home/storage" "$restore/storage" &&
cp -p "$ledger_backup" "$restore/memory.md" &&
"$ad" --home "$restore" doctor &&
"$ad" --home "$restore" log --project "$project"
```

For a ledger-only copy, `doctor` reports `runtime_matches_install` as false until you install the runtime. Verify the storage format and receipts first.

To put a checked full backup back into service, keep the hosts closed. Move the existing state directory to an unused location that you will retain. Copy the checked directory back to the original absolute path so the installed hooks point to the restored state. Run `doctor` again and inspect the project's receipts. A backup can carry older document sync state. Check `memory status` and disconnect the project before reopening the hosts if you need time to review its link.

## Resolve a sync conflict

Run `memory status` for the affected project. If both copies changed the same topic, review the linked document and the local decisions with `list`. Run `memory sync --prefer local` to keep the local value for conflicts, or `memory sync --prefer remote` to accept the document's value. The choice applies to conflicting topics. Check the result with `memory status` and use `log` to inspect any local receipts.

If sync reports a missing section or invalid document, preserve that copy for review. You can use `memory disconnect` to stop syncing before linking a reviewed document. See the [document format and sync rules](memory.md#sync-and-resolve-a-conflict).

## Check stale Grok Build rules

Run `status` for the project and check `grok_projection`. Use `recall` to see the current decisions for a task, then compare them with the generated `.grok/rules/approved-delta.md` file if it exists. After a successful update, open a fresh Grok Build session so it can read the rules again. If the adapter reports a preserved edit or a Git exclusion problem, keep the file for review and check the repository and host setup. See [operation and troubleshooting](operation.md#troubleshooting).

## Detach hooks

Run `uninstall --dry-run` with the same state directory and project scope you used for installation. Review the preview, then run `uninstall` with those same options. Add `--hosts grok` to detach only Grok Build. The ledger stays available for inspection. To stop a linked project document from syncing, run `memory disconnect` for that project separately. The disconnect keeps both copies of the memory.
