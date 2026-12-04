# pyzarlib

`pyzarlib` provides Python bindings to the Rust `zarlib` archive library.
The package exposes high-level create, add, remove, join, undo, commit
encryption/decryption, custom metadata read/update, check, info, list, and
extract operations.

[`grep_archive`](#searching-archive-files) searches the contents of selected
regular files without extracting them.

`diff_archive(archive, start, end, *, password=None, passwords=None)` compares
complete snapshots and returns `added`, `removed`, and `changed` dictionaries
keyed by archive path. Each value has `old_size` and `new_size` in bytes;
missing sides are `None`, and non-file entries have size zero. Changes include
content, type, and stored metadata. Reversing the IDs reverses the comparison.
Equal IDs compare the commit with its predecessor, or an empty first snapshot.

`cross_commit_references(archive, password=None, passwords=None)` returns all
referencing and source commit IDs and paths. `info_archive` returns a
`cross_commit_reference_count` per commit and accepts the same password
arguments; a locked header has a count of `None`.

`remove_archive_commits(archive, commits, *, output=None, password=None,
passwords=None)` removes selected commit IDs and returns whether all retained
headers were replay-validated. It replaces the input unless `output` is given.
Referenced commits cannot be removed.

## Compressed transports

`CompressedStream(stream, *, legacy=False, next_write=None, next_read=None)`
wraps a caller-owned binary transport with checksummed compressed blocks.
`write(data)` may accept only part of its input; `read(size)` returns at most
one MiB. Call `flush()` before waiting for a peer; it also flushes the
underlying object. `finish()` flushes and returns that object without closing
it, discards unread decoded data, and makes the wrapper unusable even if
flushing fails. The wrapped object must provide the relevant `read`, `write`,
and `flush` methods.

`last_written_block()`, `last_read_block()`, and `next_write_block()` return
`None` or `(stream_id, block_index)`, where the ID is 16 bytes. Pass the next
IDs to a new wrapper to resume at block boundaries. Resume requires the caller
to coordinate acknowledgements and replay identical data; it does not reconnect
automatically. `legacy=True` selects the older format without IDs or resume.
Checksums detect corruption but do not encrypt or authenticate the transport.
See the [streaming guide](../../doc/streaming.md) for recovery limitations.

`create_archive` and `add_archive` accept optional `commit_name` and
`commit_description` keywords. Use `update_commit_details(archive, commit,
name=..., description=..., remove_name=False, remove_description=False,
password=None, passwords=None)` to change existing fields. `info_archive`
returns `name` and `description`, or `None` when absent or the header is
locked. Names contain 1-64 ASCII letters, digits, underscores or periods;
descriptions contain at most 8 lines of up to 128 Unicode characters each. Updating preserves the
commit ID and requires the selected commit's password when encrypted.
ZIP, 7z, RAR, ISO, TAR, TAR.GZ, TGZ, and GZ paths in `create_archive` and `add_archive` are
imported by their internal entry paths. Encrypted ZIP/7z/RAR sources and
ZIP/7z/RAR links are not supported. Multi-volume RAR archives and RAR special
entries are rejected. ISO import reads ISO 9660, preferring Rock Ridge over
Joliet and the primary namespace. ISO links, special entries, and UDF-only
images are not supported. ISO import is limited to 100,000 entries, 16 MiB of
directory metadata, and 64 directory levels. TAR symbolic links are preserved where the host
supports them, hard links are imported as regular files, and TAR special
entries are not supported.

The Python API provides `read_custom_metadata` and `update_custom_metadata`
for archive-level custom key/value metadata. The `zarc-py` CLI does not yet
include a metadata command; with the separate `zarc` CLI, values can also be
managed this way:

```sh
zarc meta backup.zar --set project=example
zarc meta backup.zar
zarc meta backup.zar --remove project
```

Each update appends a commit without file changes. This is distinct from
per-file permissions and timestamps; see the
[`zarc` guide](../../zarlib-cli/README.md#append-remove-and-compact-commits).

## Python compatibility

The package requires Python 3.9 or newer. The CI matrix covers standard CPython
3.9 through 3.15, plus free-threaded CPython 3.14t and 3.15t. The PyO3
extension declares that it does not require the GIL; concurrent-call tests
exercise the binding from multiple Python threads. A free-threaded test verifies
that importing the extension does not turn the GIL back on.

Compatibility review: the official
[Python 3.14](https://docs.python.org/3.14/whatsnew/3.14.html) and
[Python 3.15](https://docs.python.org/3.15/whatsnew/3.15.html) release notes and
porting sections, and the
[PyO3 free-threading guide](https://pyo3.rs/v0.30.1/free-threading.html).

## Build and install

Install [Maturin](https://maturin.rs) and build/install the package from this
directory:

```sh
python -m pip install maturin
maturin develop --release
```

To use mimalloc for allocations made by the Rust extension, enable its optional
Cargo feature:

```sh
maturin develop --release --features mimalloc
```

To build a wheel:

```sh
maturin build --release
```

Use `maturin build --release --features mimalloc` to build a wheel with mimalloc.

For development, install the package with pytest support and run the Python API
tests from this directory:

```sh
python -m pip install -e ".[test]"
maturin develop
python -m pytest
```

## Python zarc example

The package includes a Python CLI port of the main `zarc` archive commands.
Install the package to get the `zarc-py` command, or run the example entry point
from this directory:

```sh
zarc-py --help
python examples/zarc.py create backup.zar src/ README.md
zarc-py undo backup.zar 1
zarc-py list backup.zar
zarc-py check backup.zar
zarc-py extract backup.zar --output restored --dry-run
```

It supports create (`c`), add (`a`), remove (`r`), join (`j`), undo (`u`), check
(`k`), info (`i`), list (`l`), and extract (`e`), including path filters and
file list rules. Undo (`u`) removes trailing commits but never the first commit.
`--password` prompts without echo where encryption is supported. Progress bars
and interactive `ask` extraction policies are omitted because the current Python
binding does not provide an interactive progress callback. The source is in
[`python/pyzarlib/cli.py`](./python/pyzarlib/cli.py); it is an example consumer
of the same public Python API documented below, not a second archive
implementation.

The Python API tests exercise archive operations through `pyzarlib`; the
pytest suite also runs the complete native `zarlib` unit-test suite so
Rust-only framing, crypto, and data-model tests are included.

## Streaming binary files

`create_archive_from_streams(archive, inputs, *, block_size=8388608,
compression_level=3, password=None, aead="aes-256-gcm",
encryption_scope="header-and-data")` writes a new single-commit archive to an
**empty**, seekable binary writer. `inputs` is a sequence of `(archive_path,
binary_reader)` pairs. Each reader is consumed from its current position to EOF.
Regular files only are supported; there is no deduplication or filesystem
metadata. `block_size` is 64 KiB–32 MiB (automatic size `0` is not supported)
and `compression_level` is -7–22. A bytes password enables encryption;
`aead` is `"aes-256-gcm"` or `"chacha20-poly1305"`, and `encryption_scope`
is `"header"`, `"data"`, or `"header-and-data"`.

`extract_file_to_stream(archive, path, output, *, to=None, password=None,
passwords=None)` reads one regular file from a seekable binary archive and
writes it to a binary output at its current position, returning the number of
bytes written. `to` selects a commit as with `extract_archive`; `password`
is the default bytes password and `passwords` maps eight-digit commit IDs to
bytes passwords. The archive must begin at offset zero and not change during
extraction. Locked headers through the selected commit are an error.

Streams must implement `read(size) -> bytes`, `write(bytes) -> int`, and/or
`seek(offset, whence) -> int` as appropriate. Short reads and writes are
handled; invalid results and exceptions are propagated. The archive writer
must honor seeks (not append mode). File data is processed in bounded blocks,
not buffered in its entirety, although archive metadata grows with its entries.
The functions do not close or flush caller streams. Flush them explicitly if
needed. Failures can leave a partial archive or extracted output; discard it or
stage it separately if atomic publication is required. Concurrent calls may
use independent streams, but callers must synchronize access to shared streams.

```python
import io
import pyzarlib

archive = io.BytesIO()
pyzarlib.create_archive_from_streams(
    archive, [("hello.txt", io.BytesIO(b"hello")), ("empty", io.BytesIO())]
)
output = io.BytesIO()
pyzarlib.extract_file_to_stream(archive, "hello.txt", output)
assert output.getvalue() == b"hello"
```

Run the complete example with `python examples/streaming.py`. `BytesIO` is
used here for convenience; disk files and other compatible streams work too.

## Searching archive files

```text
grep_archive(archive, file_filter, pattern, *, before=0, after=0,
             to=None, password=None, passwords=None)
```

`archive` is a string or `pathlib.Path`. `file_filter` is a case-sensitive
glob matched against archive-relative paths before file contents are searched.
For example, `"*"` searches all regular files and `"*.py"` includes Python
files in subdirectories too. Directories, symlinks, and other non-regular
entries are not searched.

`pattern` is a line-based regex string using `fancy_regex` syntax, not Python's
`re` engine. Matching is case-sensitive by default; `(?i)` enables
case-insensitive matching. Lookaround and backreferences are supported.
`before` and `after` are non-negative counts of context lines, both defaulting
to zero. Overlapping context is returned once.

The function returns a list sorted by archive path. Each item has a `path`
string and a `lines` list sorted by line number. Each line is a dictionary
with a one-based `line_number`, `bytes` containing the original line without
its LF or CRLF terminator, and `is_match` indicating a match rather than
context. Files without matches are omitted; no matches returns `[]`.

The following self-contained example creates a temporary archive, searches it
case-insensitively, and distinguishes matching lines from context:

```python
from pathlib import Path
from tempfile import TemporaryDirectory

import pyzarlib

with TemporaryDirectory() as directory:
    source = Path(directory) / "notes.txt"
    source.write_bytes(b"first line\nTODO: check backup\r\nafter\n")
    archive = Path(directory) / "backup.zar"
    pyzarlib.create_archive(archive, [source])

    results = pyzarlib.grep_archive(
        archive, "*.txt", r"(?i)\b(todo|fixme)\b", before=1, after=1
    )
    for file in results:
        for line in file["lines"]:
            separator = ":" if line["is_match"] else "-"
            print(f"{file['path']}{separator}{line['line_number']}{separator}{line['bytes']!r}")
```

Output:

```text
notes.txt-1-b'first line'
notes.txt:2:b'TODO: check backup'
notes.txt-3-b'after'
```

Run the same example with `python examples/grep.py`. Decode `line["bytes"]`
explicitly when text is needed, for example
`line["bytes"].decode("utf-8", errors="replace")`. Non-UTF-8 bytes are
preserved in results; matching is Unicode-aware and invalid bytes cannot be
matched individually. Inline Unicode mode changes such as `(?-u:...)` are
not supported.

`to` selects an eight-hex-digit commit ID, as returned by `info_archive`;
the default is the latest state. For encrypted archives, provide a bytes
`password` as a fallback and/or `passwords={commit_id: password_bytes}` for
specific commits. A specific password takes precedence. Unlike partial
listing, grep fails if required headers or selected data cannot be unlocked.

Selected files are fully read and checked, including files with no matches;
unselected block payloads are not checked. Invalid regexes, authentication,
integrity, or search errors raise `RuntimeError`; an invalid password-map
commit ID raises `ValueError`. Keep the archive unchanged during the search.
Native searches run in parallel and release the Python GIL, but this API
returns results only after the search completes; it does not expose streaming
callbacks or reusable prepared headers. Memory use includes returned lines,
context, decoded blocks, and the longest line. See the
[Rust grep API](../../doc/zarlib-developer-guide.md#searching-files) for details.

## Example

```python
from pathlib import Path

import pyzarlib

created = pyzarlib.create_archive(
    "backup.zar",
    [Path("src"), Path("Cargo.toml")],
)
print(f"Created with {len(created['warnings'])} warning(s)")

for entry in pyzarlib.list_archive("backup.zar"):
    print(entry["path"], entry["type"], entry.get("size", ""))

report = pyzarlib.check_archive("backup.zar")
print(f"Checked {report['commits']} commit(s)")

plan = pyzarlib.extract_archive(
    "backup.zar",
    "restored",
    dry_run=True,
)
print(f"Would extract {len(plan['files'])} file(s)")

contents = pyzarlib.extract_archive_to_memory(
    "backup.zar",
    size_limit=1024 * 1024,
    offset=0,
)
for path, data in contents.items():
    print(path, len(data))
```

Read metadata as a dictionary of Python strings, integers, and floats. Set
and/or remove keys with `update_custom_metadata`. Keys contain at most 64
ASCII letters, digits, underscores, or periods; keys beginning with `zar.`
are reserved. String values are limited to 1024 Unicode characters. Existing
legacy keys can still be removed. Updates require an unencrypted archive:

```python
pyzarlib.update_custom_metadata(
    "backup.zar",
    set={"project": "example", "revision": 3},
)
metadata = pyzarlib.read_custom_metadata("backup.zar")
pyzarlib.update_custom_metadata("backup.zar", remove=["revision"])
```

## Password encryption: AES-256-GCM and ChaCha20-Poly1305

Password-encrypted creation supports independently encrypted headers and data.
The `encryption_scope` argument accepts `"data"`, `"header"`, or
`"header-and-data"` (the default). With `"data"`, `info_archive` and
`list_archive` can read the logical header without a password, but extracting
data still requires one. `info_archive` reports each commit's header/data
encryption status and AEAD algorithm.

Listing and extraction skip commits whose encrypted headers have no supplied
password, so their results can be a partial view of the archive. Extraction
still fails when a visible commit's data is encrypted and its password is
unavailable. An incorrect password fails authentication.

The `aead` argument accepts `"aes-256-gcm"` or `"chacha20-poly1305"` and
defaults to AES-256-GCM. Each commit has its own encryption descriptor. For
operations over multiple commits, pass `passwords={commit_id: password_bytes}`.
A single `password=b"..."` is a fallback tried for every encrypted commit not
listed in `passwords`; a specific entry takes precedence. The algorithm is
read from each commit's descriptor.

```python
from getpass import getpass
from pathlib import Path

import pyzarlib

password = getpass("Archive password: ").encode("utf-8")
inputs = [Path("secrets")]

for algorithm in ("aes-256-gcm", "chacha20-poly1305"):
    archive = f"secrets-{algorithm}.zar"
    pyzarlib.create_archive(
        archive,
        inputs,
        password=password,
        aead=algorithm,
    )

    check = pyzarlib.check_archive(archive, password=password)
    entries = pyzarlib.list_archive(archive, password=password)
    plan = pyzarlib.extract_archive(
        archive,
        f"restored-{algorithm}",
        password=password,
        dry_run=True,
    )
    print(algorithm, check["commits"], len(entries), len(plan["files"]))
```

In a real script, don't put a password in source code or command-line
arguments. The Python `zarc-py` CLI prompts without echo:

```sh
zarc-py create --password secrets-aes.zar secrets/
zarc-py create --password --aead chacha20-poly1305 secrets-chacha.zar secrets/
zarc-py check --password secrets-chacha.zar
zarc-py list --password secrets-chacha.zar
zarc-py extract --password --output restored/ secrets-chacha.zar
```

The archive stores the selected AEAD in its encryption descriptor. The
implementation creates fresh key/nonce material and uses Argon2id for
password-based key wrapping. Don't attempt to reuse nonces or store the
password in the archive. `add_archive` can append a new encrypted commit;
provide credentials for encrypted earlier commits when those commits need
validation. `remove_archive` and `join_archive` still reject encrypted archives
because encrypted stateful rewriting is not implemented.

Existing commits can be transformed over an inclusive commit-ID range. The
encryption function uses `new_password` for the resulting commits and accepts
`password`/`passwords` for the current passwords of any already-encrypted
commits. Decryption uses the current-password fields. Both support an optional
`output` path (otherwise the input is replaced atomically), AEAD/scope options
for encryption, and `strict`; when false, commits that lack a current password
are left unchanged.

```python
pyzarlib.encrypt_archive_commits(
    "backup.zar",
    "00000002",
    "00000003",
    b"new-password",
    output="encrypted-copy.zar",
    aead="chacha20-poly1305",
    passwords={"00000002": b"old-password"},
    strict=True,
)
pyzarlib.decrypt_archive_commits(
    "encrypted-copy.zar",
    "00000002",
    "00000003",
    password=b"new-password",
    strict=True,
)
```

### Different passwords per commit

The global `password` is used as a fallback; explicit commit IDs override it.
Commit IDs are the eight-hex-digit values returned by `info_archive`.

```python
commit_passwords = {
    "00000001": b"older-commit-password",
    "00000002": b"newer-commit-password",
}

entries = pyzarlib.list_archive("mixed.zar", passwords=commit_passwords)
contents = pyzarlib.extract_archive_to_memory(
    "mixed.zar",
    passwords=commit_passwords,
)
```

### Data-only encryption

```python
pyzarlib.create_archive(
    "visible-header.zar",
    ["public-index.txt"],
    password=b"data-password",
    encryption_scope="data",
)

print(pyzarlib.info_archive("visible-header.zar")[0]["data_encrypted"])
```

## Examples matching the `zarc` commands

These Python examples use the same operations as the `zarc` create, add,
remove, join, check, info, list, and extract commands. Run them from a working
directory containing `src/`, `README.md`, and any other referenced input
files. Inputs may be strings or `pathlib.Path` objects.
These examples use an unencrypted archive. Removing and joining encrypted
archives are not supported by the current high-level operations.

### Create

Equivalent CLI: `zarc create backup.zar src/ README.md`

```python
import pyzarlib

result = pyzarlib.create_archive("backup.zar", ["src", "README.md"])
print(f"Created using {result['block_size']} byte blocks")
```

### Add or replace files

Equivalent CLI: `zarc add backup.zar config.toml`

```python
import pyzarlib

pyzarlib.add_archive("backup.zar", ["config.toml"])
```

### List and inspect commits

Equivalent CLI: `zarc list backup.zar` and `zarc info backup.zar`

```python
import pyzarlib

for entry in pyzarlib.list_archive("backup.zar"):
    print(entry["path"], entry["type"], entry.get("size", ""))

for commit in pyzarlib.info_archive("backup.zar"):
    print(f"commit {commit['id']}: {commit['size']} bytes")
```

### Check integrity

Equivalent CLI: `zarc check backup.zar`

```python
import pyzarlib

report = pyzarlib.check_archive("backup.zar")
print(
    f"{report['commits']} commits checked; "
    f"{report['checked_blocks']} data blocks verified"
)
```

### Extract files

Equivalent CLI: `zarc extract backup.zar --output restored`

```python
import pyzarlib

plan = pyzarlib.extract_archive("backup.zar", "restored")
print(f"Extracted {len(plan['files'])} files")
```

Pass `dry_run=True` to preview the extraction without writing files.

### Remove a path

Equivalent CLI: `zarc remove backup.zar obsolete.txt`

```python
import pyzarlib

pyzarlib.remove_archive("backup.zar", ["obsolete.txt"])
```

Removal paths are archive-relative names, not filesystem paths to delete.
Removing a directory also removes its descendants from the effective table of
contents; earlier commits remain unchanged.

### Join a commit range

Equivalent CLI: `zarc join backup.zar --from <first-id> --to <last-id>`

The IDs are the eight-hex-digit commit IDs returned by `info_archive`. This
example compacts the first two commits in physical order:

```python
import pyzarlib

commits = pyzarlib.info_archive("backup.zar")
if len(commits) >= 2:
    result = pyzarlib.join_archive(
        "backup.zar",
        commits[0]["id"],
        commits[1]["id"],
    )
    print(f"Join completed with {len(result['warnings'])} warning(s)")
```

The range endpoints are inclusive and must identify a contiguous range in
physical commit order.

## API

Timestamp options are opt-in. Creation- or access-time recording fails if the
filesystem does not provide it for a stored entry. Access times depend on
filesystem policies and may change during reads. Imported archives use
staging-time filesystem timestamps, and extraction does not restore them.

- `create_archive(archive, paths, *, strict=False, overwrite=False,`
  `save_metadata=False, save_modification_time=False, save_creation_time=False, save_access_time=False,`
  `include_special_files=False,`
  `verbose=False, block_size=8388608, compression_level=3, password=None,`
  `include_files=None, exclude_files=None, include_folders=None,`
  `exclude_folders=None)`
  creates an archive and returns its resolved block size and warnings.
- `add_archive(archive, paths, *, strict=False, save_metadata=False,`
  `save_modification_time=False, save_creation_time=False, save_access_time=False,`
  `include_special_files=False, verbose=False,`
  `block_size=8388608, compression_level=3, include_files=None,`
  `exclude_files=None, include_folders=None, exclude_folders=None)`
  appends a commit and returns warnings.
- `remove_archive(archive, paths)` appends tombstones.
- `join_archive(archive, from_id, to_id, *, block_size=8388608,
  compression_level=3)` compacts a contiguous commit range and returns
  warnings.
- `encrypt_archive_commits(archive, from_id, to_id, new_password, *,
  output=None, aead="aes-256-gcm", encryption_scope="header-and-data",
  password=None, passwords=None, strict=False)` encrypts or re-encrypts an
  inclusive range. `password` and `passwords` unlock selected commits before
  re-encryption.
- `decrypt_archive_commits(archive, from_id, to_id, *, output=None,
  password=None, passwords=None, strict=False)` decrypts an inclusive range.
- `check_archive(archive, *, recover=False, password=None)` validates the
  archive and returns commit/block/recovery counts.
- `info_archive(archive, *, verbose=False)` returns commit size, compression,
  and optional detailed statistics.
- `list_archive(archive, *, from_commit=None, to=None, commit_names=None, password=None)` returns the
  effective TOC as dictionaries.
- `grep_archive(archive, file_filter, pattern, *, before=0, after=0,
  to=None, password=None, passwords=None)` searches selected files and returns
  grouped matching and context lines; see [Searching archive files](#searching-archive-files).
- `extract_archive(archive, destination, *, dry_run=False, from_commit=None, to=None, commit_names=None,
  password=None, collision="rename", existing="error", restore_metadata=False,
  restore_symlinks=False, restore_devices=False, include_files=None,
  exclude_files=None, include_folders=None, exclude_folders=None)` extracts
  selected entries and returns the resulting plan as dictionaries. Set
  `dry_run=True` to plan without writing files.
- `read_custom_metadata(archive)` returns the effective archive-level custom
  metadata as a dictionary.
- `update_custom_metadata(archive, *, set=None, remove=None)` sets and/or
  removes custom metadata keys and appends a metadata-only commit.
- `extract_archive_to_memory(archive, *, from_commit=None, to=None, commit_names=None, password=None,
  size_limit=None, offset=0, include_files=None, exclude_files=None,
  include_folders=None, exclude_folders=None)` returns a dictionary mapping
  archive-relative regular-file paths to `bytes`. The same `offset` is applied
  to each file; `size_limit` caps the number of bytes returned after that
  offset. Files are returned even when the offset is past end-of-file, in
  which case their value is `b""`. Directories, symlinks, pipes, and devices
  are omitted.

For list and extraction, `from_commit` and `to` specify inclusive commit IDs,
or `commit_names` supplies fnmatch patterns instead of a range. Only changes
from selected commits are applied; unnamed commits do not match names. Earlier
commits may supply referenced data. Matching names requires passwords for
encrypted headers. Extraction does not validate unselected, unreferenced data.

Password arguments accept `bytes` (or `None`). Input paths and destinations
accept strings and `pathlib.Path` values. Include/exclude arguments are
sequences of fnmatch patterns. Compression block size is 64 KiB through 32
MiB; `block_size=0` requests automatic sizing. Zstandard compression levels
range from -7 through 22.

`create_archive` also accepts `aead="aes-256-gcm"` or
`aead="chacha20-poly1305"` when creating an encrypted archive; the default is
AES-256-GCM. This option selects the password wrapping and content AEAD
algorithm. Read operations use the algorithm recorded in the archive and need
only the matching password.

Long-running Rust operations release the Python GIL. The initial binding does
not expose per-operation progress callbacks.
