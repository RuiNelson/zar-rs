# zarserver

`zarserver` is a Rust server for authenticated remote access to ZAR archives.
It builds on zarlib's archive, TLS, authentication, and streaming APIs. The
streaming examples are useful starting points, not implementations of this
application or its protocol. See [zarclient](./zarclient.md) for client behavior.

**Implementation status:** The current server supports authenticated `info`,
`list-archives`, `list-commits`, `list-entries`, `read-metadata`, and limited
`download`, limited `upload-archive`, `delete-archive`, `rename-archive`, `delete-entries`, `rename-entry`, `update-metadata`, `update-commit-details`, `remove-commits`, `join-commits`, `change-encryption`, and
`operation-status`.
Reads use an in-memory snapshot limited to 32 MiB, at most 512 commits, 4 MiB per expanded header,
and 16 MiB of expanded headers in total. Entry listing and metadata reads accept archive
passwords with at most 128 MiB, four iterations, and four lanes per Argon2
derivation, and 6,291,456 KiB-iterations in total per archive pass. Exact-name
selection may require two passes. On Unix, snapshot change detection relies on file metadata and is
not a guarantee against uncooperative writers. The remaining operations and
guarantees below are requirements, not completed features.

`delete-archive` deletes a regular user archive with `write` permission; public
archives cannot be deleted. Each request requires a unique, client-supplied
32-character lowercase hexadecimal operation ID. Publication and the
per-user operation records are flushed before a committed response. Query
`operation-status` with the same ID and `write` permission. A live operation
is `in-progress`, a recorded deletion is `committed`, and an operation known
to have stopped before publication is `failed`. An unrecognized operation or
an interruption during publication is `unknown`; an unknown operation must not
be blindly replayed. Records expire after seven days and are cleaned up on later writes,
subject to a 4,096-entry per-user journal limit. As with snapshots, uncooperative local writers are not fully
excluded by the server's process-local mutation lock. At startup, a server
with user storage also takes an exclusive lock on `.zarserver.lock` in the
user-storage root and holds it for its lifetime, preventing another
cooperating server from using that root. The filesystem must support file
locking; administrators and other uncooperative writers can still bypass it.

`rename-archive` requires `write` and a user archive of at most 32 MiB. The
destination must be a portable archive name that does not collide, ignoring
case, with either namespace. The server creates a hard link without replacing
an existing destination, then removes the original name and flushes the
directory. The filesystem must support hard links and durable directory sync.
During publication both names may temporarily exist; interruption may leave
both names or only the destination, and the operation status is `unknown`.
External writers can race name checks and publication.

`delete-entries` requires `write` and a user archive. It accepts up to 256
explicit archive paths and appends a deletion commit while preserving history.
The archive must fit the 32 MiB snapshot and selected-file limits; commit,
header and block limits also apply. With `encrypted-entries-v1` and
`archive-passwords-v1`, encrypted histories can be modified using passwords
for all encrypted commits and a separate password for the new AES-256-GCM
header-and-data commit. Password-work limits match commit detail updates.
The server validates the
source, stages the complete result and atomically replaces the archive after a
second source comparison. Journal and operation-ID rules are the same as for
archive deletion. External writers are not locked out and can race the final
comparison and replacement.

`rename-entry` moves one entry or directory, including its descendants, in a
user archive. It requires `write`, preserves entry metadata and
history, and rejects missing sources, existing destinations, and moves into the
source. It uses the same limits, staged replacement, and journal rules as
`delete-entries`.

`update-metadata` requires `write` and `write-metadata` on a user archive. It
sets or removes up to 256 custom keys in one history-preserving commit, with
string, signed 64-bit integer, or finite floating-point values. The library's
key and value validation applies; reserved `zar.` keys cannot be changed.
It uses the same size, staging and journal restrictions as entry deletion.
Encrypted history additionally requires `encrypted-metadata-v1`, passwords
for all encrypted commits, and a separate new-commit encryption password.

`update-commit-details` requires `write` on a user archive and sets or clears
the name and/or description of a commit selected by ID. It preserves commit
IDs, history, encryption, and data. Password-protected histories require
`archive-passwords-v1` and `encrypted-commit-details-v1`, with passwords for
all encrypted commits. Passwords are sent only after authorization; the server
limits derivation to 128 MiB, four iterations and four lanes per commit, and
1,572,864 KiB-iterations per archive traversal. The selected commit's expanded
data blocks are limited to 32 MiB. It uses the same size, staging,
and journal restrictions as entry deletion. Publication interruptions can leave
an `unknown` outcome.

`remove-commits` requires `write` on a user archive. It removes
up to 512 explicitly selected commit IDs while retaining at least one commit.
It rejects duplicate or missing IDs, retained references to removed commits,
and retained history that cannot be replayed. Removing history can change the
resulting archive view. Password-protected history requires passwords for all
encrypted commits and negotiation of `archive-passwords-v1` and
`encrypted-remove-commits-v1`, with the same password-work limits as commit
detail updates. Retained encrypted commits are copied unchanged, and their
expanded data blocks are limited to 32 MiB in total. The size,
staging, and journal restrictions are the same as for entry deletion.

`join-commits` requires `write` on a user archive and combines an
inclusive commit-ID range into one commit with a fresh ID. The joined commit
does not retain the selected commits' names or descriptions. Retained later
commits may not reference the selected range. Expanded data blocks and declared
file sizes across the history are each limited to 32 MiB, in addition to the
other archive limits. The join is assembled in memory, with the encoded output
bounded as it is written. It uses the same staged publication and journal
rules as entry deletion. Encrypted history requires `encrypted-join-commits-v1`,
passwords for all encrypted commits, and a separate password for the new
AES-256-GCM header-and-data commit.

`upload-archive` creates a new user archive without overwriting an existing
name, or appends a commit to an existing user archive when `append-upload-v1`
is negotiated. It requires `write`, plus `write-metadata` when metadata is requested.
With `upload-commit-details-v1`, a request can set the uploaded commit's name
and description, independently of other metadata; zarlib's commit-detail
validation applies. An append preserves these details on the new commit.
With `encrypted-upload-v1`, a new archive can be encrypted with AES-256-GCM
for both header and data. Preserving metadata while encrypting additionally
requires `encrypted-metadata-upload-v1` and `write-metadata`. Its new-commit password
is requested only after authorization over TLS; encryption is performed by
the server and is not end-to-end encryption against it.
It accepts a single-commit archive that can be validated without passwords,
limited to 32 MiB of encoded data and 32 MiB of extracted files, with the
same block limits as downloads. Without metadata, the server reconstructs
files, directories, links, named pipes, and devices without filesystem metadata.
Older servers may reject metadata-free uploads containing non-file entries.
Names are checked against both namespaces before publication. Transfer uses
`ZARREC01`; `upload-resume-v1` permits up to eight authenticated reconnects
while the server remains running and requires at least two connection slots.
The publication and operation journal are flushed before a committed reply.
Transfer and validation failures known to precede publication are recorded as
`failed`. An operation interrupted by a server restart before publication
also reports `failed`; once publication begins, an interruption can still have
an `unknown` outcome. Records created by older servers without phase markers
remain `unknown` when interrupted.
After interruption, query the operation ID; unknown outcomes must not be
replayed automatically. Staging files older than one day are cleaned at
startup, hourly, and on a subsequent upload or mutation. A periodic sweep skips
active mutations and retries on the next interval; filesystem errors can delay
cleanup. Append requires an unencrypted single-commit overlay. Encrypted history
or a new encrypted commit uses `encrypted-append-upload-v1` and
`archive-passwords-v1`; all encrypted historical commits must be unlockable,
and the server receives a separate new-commit password. The server validates every retained block with a
32 MiB cumulative expansion limit, validates the resulting archive within the
32 MiB encoded and selected-file limits, stages it, and compares the destination
again before replacement. Uncooperative local writers can race the final
comparison.

Each user is limited to 1 GiB across portable archive files and staging files,
including both the existing archive and its replacement while staging. Staging
files are additionally limited to 128 MiB per user. External files and
uncooperative writers are outside these accounting guarantees.

`download` supports a selected view of regular files as a new, unencrypted,
single-commit ZAR without metadata by default. With `download-metadata-v1`
and `read-metadata`, it can include selected custom and entry metadata. It requires `read`, and name-based
selection additionally requires `read-metadata`; it does not require `list`.
Without `directory-download-v1`, it rejects empty directories and special
entries instead of dropping them. With that capability, downloads receive
selected directories, links, and special entries. For directory destinations,
the client skips unsupported special entries with warnings and enforces link
containment.
The source snapshot, selected uncompressed files, and output archive are each
limited to 32 MiB. Block validation additionally limits each frame to 4 MiB,
each expanded block to 8 MiB, the archive to 8,192 blocks, and cumulative
decoded work to eight times the selected-output limit. The server compares
the source against a second snapshot before confirming completion. The
`block-stream-v1` capability uses `ZARREC01` framing; `download-resume-v1`
allows up to eight reauthenticated reconnects while both processes remain
running. Each transfer has a random user-bound ID and holds its source
snapshot through completion. Transfers requiring other representations are
unsupported.

`read-metadata` requires `read-metadata`, independently of `list`. It returns
the selected commits' effective custom metadata as a JSON `metadata` object;
each value has a `type` (`string`, `i64`, or `f64`) and a `value`. Non-finite
floats are rejected. Locked selected headers must be unlocked with the
negotiated archive-password exchange; file patterns are not accepted.

## Data sources and namespaces

- `--data` configures a read-only public source: either one ZAR file or a
  directory of ZAR files immediately inside that directory.
- `--user-data` configures a writable root containing a separate `user_<name>`
  directory for each user. Create a user's directory when first needed, with
  access restricted to the server account.
- At least one source must be configured. Public archives cannot be modified
  through the server; a user can access only their own writable archives.
- Requests explicitly select the `public` or `user` namespace. A public
  directory requires an archive name; a public single-file source does not.
  In the user namespace an omitted name means `<username>.zar`. Create a
  missing user archive only as part of a successful write operation. Reads,
  deletes, and failed writes must not create one.
- User archive names must not collide with public archive names, including
  the name of a single-file public source. Compare names case-insensitively
  on every platform and reject collisions at startup or before a write.
  Recheck after administrator changes to the public directory; do not silently
  select one of two colliding archives.

The public source and user-data root must not be the same, contain one
another, or resolve to overlapping locations through links or mount aliases.
Validate configured roots at startup. Restrict archive names to single,
portable `.zar` filenames: reject path separators, `.` and `..`, trailing
spaces or periods, Windows device names, and case-insensitive duplicates.
Only regular files are archives; do not follow archive symlinks or reparse
points. Treat archive entry paths as normalized relative ZAR paths. Use
handle-relative, no-follow filesystem operations or equivalent protections
against path traversal, link substitution, and time-of-check/time-of-use
races for archive access and temporary files. Fail closed when safe
containment cannot be established.

## Configuration and accounts

`zarserver.json` contains the server name, bind address and port, TLS
certificate chain and private-key paths, limits, and user records. Accounts
are administered locally; there is no remote administration. Reject invalid
configuration, duplicate users, and unknown configuration fields at startup.
Protect the configuration, TLS key, archive roots, and staging directory
from unauthorized access. Do not log credentials or archive passwords.

Each user record contains a case-sensitive username, a salted Argon2id PHC
password hash, and the permissions below. Generate hashes with
`zarlib::auth::hash_password`; never store plaintext login passwords. Validate
and adapt the JSON records to `zarlib::auth::Users::from_reader`, which
accepts newline-separated `username:hash` records, rather than passing JSON
directly. Usernames are 1 to 64 ASCII bytes consisting of letters, digits,
`.`, `_`, and `-`, as required by `zarlib::auth`. Additionally reject names
that cannot form a portable default archive filename, including `.` and
`..`, trailing periods, and Windows device names. Reject usernames that
collide case-insensitively, even on case-sensitive filesystems. Login
passwords are 1 to 256 raw bytes; preserve their exact bytes, including any
newline in a password file.

Share a `zarlib::auth::AttemptLimiter` across connections. Its default is
five login attempts per user per 60-second fixed window, including successful
attempts; unknown usernames share a bucket. This is separate from the global
request and connection limits, is process-local, and resets on restart. A
cluster needs a shared limiter. Configure a nonzero login limit and interval;
authentication errors must not disclose whether a user exists.

Configure a global maximum number of application requests per minute and a
global maximum number of concurrent connections. Zero disables the
corresponding limit. Count requests and connections across all users, including
transfer connections; returning a rate-limit error must not execute a request.
Also bound handshake and I/O time, control-message and frame sizes, concurrent
transfers, archive input size, temporary storage, and per-user storage. These
resource limits are independent of the two zero-disables-limit settings.

## Transport and protocol

Require TLS for every connection, including recovery connections; never fall
back to plaintext. Use `zarlib::tls` with a server certificate chain and
private key. Clients validate the configured CA and the server DNS name or IP
address. Authenticate each connection with `zarlib::auth` before processing
application requests. TLS authenticates the server; the username/password
handshake authenticates the client. Archive encryption is independent of TLS.

Define a new, versioned application protocol; it is not wire-compatible with
the example protocols or `zcopy`. After authentication, exchange a protocol
version and capabilities, then length-prefixed UTF-8 JSON control messages
using unsigned 32-bit big-endian lengths. Limit control messages to 1 MiB and
reject invalid lengths, malformed messages, unknown required fields, and
unsupported versions before executing operations. Each request carries an
operation and request ID; each response carries the ID and either a result or
a structured error code and safe message. Define codes for invalid requests,
unauthorized access, not found, conflicts, resource limits, unsupported
features, and internal errors. Do not expose server filesystem paths or
secrets in responses. Negotiate optional capabilities explicitly; unsupported
required capabilities fail rather than being silently ignored.

For entry listings, metadata reads, and downloads that need archive passwords, negotiate
`archive-passwords-v1`. The request declares whether a default password and
up to 64 per-commit passwords follow, without including their contents. After
authorization and validation, the server acknowledges readiness; the client
then sends the default password followed by per-commit passwords in declared
order. Each is a big-endian length-prefixed binary frame of 1 to 4096 bytes.
Frames are held in zeroizing storage and are not logged or persisted. An
invalid or truncated secret frame terminates the connection.

Use zarlib's checksummed compressed blocks for transfer. Small writes may be
combined into blocks; do not promise a distinct archive block layout. For
resumable transfers, negotiate the separate `ZARREC01` recovery protocol and
use `send_recoverable_stream` and `receive_recoverable_stream` on a dedicated
authenticated connection per transfer direction. The application associates
each connection with a transfer ID, user, operation, and source version before
entering the recovery protocol. Configure socket timeouts before TLS and
re-authenticate and reauthorize on every reconnect. Bound transfer IDs and
reject attempts to attach another user or a different operation. A transfer ID
is not a substitute for authentication.

## Authorization and operations

Permissions default to false and are checked server-side on every request,
including reconnects and status queries. The rights are independent:

| Permission | Allowed operations |
| --- | --- |
| `list` | List visible archive names, entry paths and types, and commit IDs. |
| `read` | Download selected file contents. |
| `write` | Upload, delete, or rename user archives and entries; change commit names, descriptions, or encryption; join or remove commits. |
| `read-metadata` | Read custom metadata and filesystem metadata, commit names, and descriptions. |
| `write-metadata` | Set or remove custom metadata in user archives. |

The public namespace never permits writes. Uploads or downloads that include
metadata require both the relevant data permission and metadata permission.
Listing or downloading without `read-metadata` must not expose metadata in
responses, headers, errors, or transferred payloads. Selecting commits by name
or name pattern also requires `read-metadata`. A write that includes
metadata requires `write` and `write-metadata`; changing commit names or
descriptions requires `write`. Do not infer extra permissions from another
right. An authenticated `info` request returns server name, version,
capabilities, and the caller's rights; it includes visible archive names only
when `list` is granted.

Support listing and downloading selected entries from both namespaces.
Support uploads, entry and archive deletion and rename, commit detail and
encryption changes, commit joins and removal, and custom metadata operations
only in the user namespace. Use zarlib operations where applicable. Report
unsupported combinations rather than silently dropping requested changes.

## Selection and metadata

For list and download, no commit selection means all commits. A selection is
either an inclusive ID range with optional endpoints, an exact last commit
name, or one or more commit-name patterns. These forms are mutually
exclusive. Resolve an exact last name to its ID before selecting all commits
through it; return an error if the name is absent or not unique. Reject
missing IDs and reversed ranges. Patterns are case-sensitive zarlib/globset
patterns, with the same separator and escaping behavior as `FilterSet` and
`CommitSelection`, not an unspecified platform `fnmatch`. Unnamed commits do
not match name patterns; no matching commits produces an empty selection.

Replay selected commits in archive order against an initially empty view;
ignore deletion of absent paths, but report other invalid changes. Retain
access to referenced data in unselected commits when needed to materialize
selected files. Apply file patterns to the resulting view, preserving paths;
no patterns means all entries. Listing and downloading use the same view.
Selection does not preserve history in a downloaded local archive. Fail if
the required encrypted headers or content cannot be unlocked.

Distinguish filesystem entry metadata from custom archive metadata. Custom
metadata follows zarlib's supported string, signed integer, and floating-point
types and key/value limits; `zar.` keys are reserved. It is not arbitrary
binary data. Current custom metadata update APIs reject encrypted archives.
The selected metadata reader accepts archive passwords; the older whole-archive
reader does not unlock encrypted headers. Return an explicit error instead of
reporting incomplete metadata as complete. Specify metadata requested on transfer explicitly; do
not include it by default. For a selected view, apply custom metadata changes
from selected commits in archive order, including removals; report unsupported
selection or encryption combinations rather than substituting metadata from
the entire archive.

`change-encryption` requires `write`, `change-encryption-v1`, and
`archive-passwords-v1`. It encrypts, re-encrypts, or decrypts an inclusive
commit range, preserves the remaining commits, and requires passwords for all
encrypted history. Encrypting and re-encrypting use a separate new password
and AES-256-GCM header-and-data encryption. A range that would split a
cross-commit reference is rejected. Password work, expanded data, and encoded
output are bounded; publication follows the mutation journal rules above.

## Consistency and recovery

Serialize mutations per user archive, including upload, metadata changes,
rename, delete, and commit operations. Coordinate with readers and local
administration so downloads observe a stable archive version; detect an
external change and fail rather than combine versions. Hold the appropriate
lock or snapshot through transfer and publication. Use private staging files
on the destination filesystem, validate complete input and archive integrity,
then publish atomically. A failed operation must not expose a partial archive
or damage an existing one. Clean up abandoned staging data within a bounded
retention period.

Recovery retains in-memory stream state while both endpoints are running; it
does not resume across process restarts. A block acknowledgement means a write
was accepted, not durably committed, and the final acknowledgement can be
lost. The application must keep the source stable and stage partial output.
Use unique operation IDs and an authenticated status query so a client can
distinguish committed, in-progress, failed, and unknown outcomes; never
blindly replay a mutation with an unknown outcome. Record committed outcomes
durably and couple them to publication so a restart cannot incorrectly report
a committed operation as failed. Specify retention and return `unknown` after
expiry; an uncommitted interrupted transfer is aborted on restart.
