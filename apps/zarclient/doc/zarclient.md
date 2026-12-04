# zarclient

`zarclient` is a Rust client for [zarserver](./zarserver.md). It uses the
server's versioned protocol and zarlib's TLS, authentication, archive, and
streaming APIs; it is not wire-compatible with the streaming examples or
`zcopy`. Server permissions and source restrictions apply to every operation.

**Implementation status:** The current client supports `info`, `list-archives`,
`list-commits`, `list-entries`, `read-metadata`, limited `download`,
`upload`, `delete-archive`, `rename-archive`, `delete-entries`, `rename-entry`, `update-metadata`, `update-commit-details`, `remove-commits`, `join-commits`, `change-encryption`, and `operation-status`. The selection-based reads support ID
ranges, an exact last commit name, or commit-name patterns. It reads login passwords from a file or interactive
prompt and archive passwords for these reads from files. Uploads and mutations
remain limited as described below. The
remaining behavior below describes the intended implementation.

```text
zarclient upload --namespace user --source FOLDER --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef
```

This uploads selected entries from a bounded folder snapshot. Repeat
`--pattern` to filter paths. Selected empty directories and symbolic links are
retained without following links. On Unix, named pipes and character and block
devices are recorded without opening them. Other selected special files, such as
sockets, are rejected. Use `--include-metadata` to retain filesystem metadata.
An existing unencrypted single-commit
ZAR can also be supplied as the source; use `--include-metadata` to retain its
metadata. Uploads reconnect while both processes run, and the operation ID is
used to query uncertain completion. The server documents authorization and
size limits. The client takes cooperative shared locks while reading source
files and compares two folder snapshots; reading can update access times, so
access-time changes alone do not cause the snapshot comparison to fail.

Use `--commit-name` and `--commit-description` to set the uploaded commit's
details, including when appending. Names must contain 1-64 ASCII letters,
digits, underscores, or periods; descriptions allow up to eight 128-character
lines.

Use `--new-commit-password-file` to encrypt a newly created archive's header
and data with AES-256-GCM. It can be combined with `--include-metadata` for
folder or single-commit ZAR sources. The server receives the password and performs
encryption.

Use `--append` to add the upload as a new commit to an existing user archive.
The upload overlays matching paths and preserves earlier commits. For encrypted
history, provide `--archive-password-file` or repeat `--password-for COMMIT_ID=FILE`,
and supply a separate `--new-commit-password-file` for the encrypted new commit.
An encrypted new commit can also be appended to unencrypted history.
The server checks the destination again before publication; an interrupted
publication can still have an unknown outcome.

To delete a user archive, provide a unique 32-character lowercase hexadecimal
operation ID:

```text
zarclient delete-archive --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --yes
zarclient operation-status --operation-id 0123456789abcdef0123456789abcdef
```

Query status after an uncertain response; never replay an unknown outcome.

Rename a user archive with a unique operation ID and explicit confirmation:

```text
zarclient rename-archive --namespace user --archive backup.zar --destination renamed.zar --operation-id 0123456789abcdef0123456789abcdef --yes
```

An interrupted rename may leave both archive names. Check the operation status
and archive names before resolving an unknown outcome.

Delete archive entries with repeated `--path` arguments and explicit confirmation:

```text
zarclient delete-entries --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --path old.txt --yes
```

Entry deletion appends a commit and retains history. For encrypted history,
provide `--archive-password-file` or repeat `--password-for COMMIT_ID=FILE`,
and supply a separate `--new-commit-password-file` for the new encrypted commit.

Rename an entry or directory with explicit confirmation:

```text
zarclient rename-entry --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --from old.txt --to new.txt --yes
```

The rename preserves entry metadata and history and uses the same archive
limits, encrypted-history password options, and recovery rules as entry deletion.

Update custom metadata with a unique operation ID and explicit confirmation:

```text
zarclient update-metadata --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --set revision=3 --set-string code=007 --remove obsolete --yes
```

Repeat `--set`, `--set-string`, or `--remove` for multiple keys. `--set`
parses integers and finite floats before treating a value as text;
`--set-string` always stores text. The server requires both `write` and
`write-metadata`. For encrypted history, use the same historical password
options and separate `--new-commit-password-file` as entry deletion.

Change a commit name or description with explicit confirmation:

```text
zarclient update-commit-details --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --commit-id 00000001 --name backup --description "Initial backup" --yes
```

Use `--clear-name` or `--clear-description` to remove a field; omitted fields
remain unchanged. The server requires `write` and uses the same staging and
recovery rules as entry deletion. For encrypted history, provide
`--archive-password-file` and, for differing commit passwords, repeat
`--password-for COMMIT_ID=FILE`; every encrypted commit must be unlockable.

Remove selected commits with explicit confirmation:

```text
zarclient remove-commits --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --commit-id 00000002 --yes
```

Repeat `--commit-id` to remove multiple commits. At least one commit must
remain; removal is rejected if retained commits reference removed ones or
cannot be replayed. Removing commits can change the archive view. The server
requires `write` and uses the same staging and recovery rules as entry deletion.
Encrypted history requires `--archive-password-file` or per-commit
`--password-for COMMIT_ID=FILE` options for all encrypted commits.

Join an inclusive range of commits with explicit confirmation:

```text
zarclient join-commits --namespace user --archive backup.zar --operation-id 0123456789abcdef0123456789abcdef --from 00000001 --to 00000002 --yes
```

The resulting commit has a fresh ID and does not retain the selected commit
names or descriptions. Later retained commits cannot reference the joined
range. The server requires `write` and bounded expanded history; publication
and recovery follow the server's documented rules. Encrypted history uses the
same historical and new-commit password options as entry deletion.

## Connection and credentials

Configure the server address, trusted PEM CA, expected server DNS name or IP,
username, connection and I/O timeouts, retry count, and retry delay through
`zarclient.json` and command-line overrides. Reject unknown or invalid
settings. Require verified TLS and username/password authentication; never
fall back to plaintext or disable certificate or hostname verification. A
recovery connection repeats TLS verification, authentication, and authorization.

Read the login password from a protected file or an interactive prompt, not
from command-line arguments or logs. Password-file bytes are used exactly,
including any newline; the login password is 1 to 256 bytes. Use zeroizing
storage for passwords. Login credentials, passwords for existing archive
commits, and the password for a newly encrypted commit are distinct inputs.
Allow per-commit archive passwords as well as a default, using zarlib's
`PasswordSet` semantics. Send archive passwords only over authenticated TLS,
only when required by an operation, and never persist or log them. The server
must access plaintext and necessary keys while performing archive operations;
archive encryption is not end-to-end encryption against the server.

For `list-entries`, `read-metadata`, and `download`, `--archive-password-file FILE` supplies the default
archive password and repeated `--password-for COMMIT_ID=FILE` options supply
per-commit overrides. File bytes are used exactly, including newlines; each
password is limited to 1 to 4096 bytes and at most 64 overrides are accepted.

For example, `zarclient read-metadata --namespace public --archive backup.zar`
prints the effective custom metadata as typed JSON. A `--to COMMIT_ID` or
other selection restricts the commits used to calculate the result.

`zarclient download --namespace public --archive backup.zar --destination local.zar`
creates a new local ZAR containing selected entries without metadata. When the
server lacks `directory-download-v1`, it rejects entries that its regular-file
view cannot represent.
It stages and validates the transfer before publishing. Optional
`--new-commit-name` and `--new-commit-description`
set the local commit details. `--new-commit-password-file FILE` encrypts the
local commit's header and data with AES-256-GCM; this password is separate from
any password used to read the server archive. Interrupted downloads reconnect up to `retry_count`
times (default three, maximum eight), waiting `retry_delay_ms` (default 100 ms)
between attempts. Both settings can also be supplied as `--retry-count` and
`--retry-delay-ms`; zero retries disables reconnects. A reconnect repeats TLS
verification, login, and authorization. Downloads cannot resume after either
process restarts. An existing local ZAR receives the selected files as a new
commit; `--append` additionally requires that it already exists. For encrypted
local history, supply `--local-archive-password-file` or repeat
`--local-password-for COMMIT_ID=FILE`, and use `--new-commit-password-file`
for the new encrypted commit. Local archive passwords are not sent to the server. The
client stages and validates the result before
replacement. Retained blocks and the appended commit share a 32 MiB expanded
data limit. The destination is compared with its original snapshot before
replacement, but an uncooperative writer can race that comparison. Metadata
can be included in a local ZAR with `--metadata` (or `--include-metadata`),
subject to `read-metadata` permission. See the server status
for size limits and unsupported entry types.

To extract the selected entries into an existing directory, use
`download --directory --destination DIRECTORY`. Existing files are rejected
unless `--overwrite` is specified; replacements produce warnings. Files are
published individually after transfer validation, and failures report the
number already published. Empty directories are created, safe links to selected
files or directories are preserved, and unsupported special entries are skipped
with warnings. Link targets are normalized before publication; links to
unselected entries or other links are rejected. Symlinked
or reparse-point destination components are rejected. On Windows, reserved names are skipped with warnings and
case-insensitive collisions are resolved in sorted path order with `--overwrite`.

## Remote selection and commands

Select the `public` or `user` namespace explicitly. For a public directory,
provide the archive filename; a public single-file source needs no filename.
For the user namespace, the archive defaults to `<username>.zar` when omitted.
A missing user archive is created only by a successful write. Archive naming,
permissions, and selection rules are defined in [zarserver](./zarserver.md).

Support server info, archive and entry listing, download, upload, user archive
and entry deletion and rename, commit detail and encryption changes, commit
joins and removal, and custom metadata operations. Report permission,
selection, version, and other server errors without retrying them as network
failures. Supply commit names and descriptions when requested. Default to
non-destructive behavior; require explicit confirmation or an appropriate
noninteractive option for destructive commands.

File patterns filter the selected archive view or, for upload, the local
folder. No patterns selects all entries. Commit selection uses an inclusive ID
range, an exact last name, or commit-name patterns; these alternatives are
mutually exclusive. See the server specification for replay, duplicate-name,
unmatched-pattern, and cross-commit reference behavior.

## Download

Choose either a local directory or a local ZAR destination. Downloaded files
are materialized from the selected view; history is not copied. For a ZAR
destination, create one new commit with a new ID, optional name, description,
and encryption. Append one commit if the destination archive exists. Stage
and validate the result before atomic publication; preserve the existing
archive on failure. The streaming archive creation API requires an empty,
seekable destination and does not append by itself, so additional zarlib
operations or staging are required.

`--metadata` requests filesystem entry metadata and custom archive metadata
for a ZAR destination, subject to server permissions and supported archive
operations. Without it, do not transfer or preserve that metadata. Metadata
download to a directory is not supported. Fail explicitly when requested
metadata cannot be read or represented; do not silently create an incomplete
archive.

Use `change-encryption --namespace user --archive ARCHIVE --operation-id ID
--from FIRST --to LAST --mode encrypt|reencrypt|decrypt --yes` to transform a
commit range. Encrypt and re-encrypt require `--new-commit-password-file`;
existing encrypted history additionally requires `--archive-password-file`
or repeated `--password-for COMMIT_ID=FILE`. The server receives these passwords.

For a directory destination:

- Reject existing files unless `--overwrite` is specified; warn before
  replacing them. Detect case-insensitive filename collisions on Windows and
  require `--overwrite`, with a warning and a deterministic winner.
- Reject paths that escape the destination or traverse an existing symlink or
  reparse point. Validate link targets before creating symlinks.
- On Windows, create symlinks when permitted. Otherwise materialize the
  target's file contents only if it resolves to an accessible regular file
  inside the selected view; report an error when that is impossible.
- Skip unsupported Unix special files and OS-reserved names with warnings.
  Do not silently skip ordinary files or permit an unsafe path.
- Stage files before replacing destination files. Report partial completion
  if a multi-file download fails after some files have been published; do not
  claim whole-directory atomicity.

## Upload and recovery

Upload from a local folder, optionally filtered by file patterns. Supply
optional commit name, description, and a separate new-commit encryption
password. Transfer filesystem and custom metadata only when explicitly
requested and authorized. Lock files being uploaded where the platform and
other processes cooperate; also stage a stable snapshot or detect changes,
because advisory locks cannot guarantee that a source remains unchanged.
Abort on source changes rather than upload mixed versions.

On transient connection failure, reconnect within the configured retry count
and delay, using the same authenticated peer and transfer ID. A zero retry
count disables reconnects. Both sides use zarlib's recoverable stream API;
resume is limited to the running transfer and does not survive process
restart. Do not retry authentication, authorization, protocol, integrity, or
local source/destination errors as transient failures. If the remote archive
changes during download, stop with an error and do not publish mixed data.

After an uncertain upload completion, query the operation ID before any
retry. Report an unknown outcome when the server cannot confirm it; never
automatically repeat an unknown mutation. Clean up local staging files after
failure or cancellation, and report any already-published output.
