# ``CoreZAR``

Create, inspect, and restore versioned ZAR archives, with fast parallel compression and optional encryption.

@Metadata {
    @DisplayName("CoreZAR")
    @PageImage(purpose: icon, source: "corezar-icon", alt: "Three stacked layers, representing the commits of an archive.")
    @PageColor(blue)
}

## Overview

CoreZAR is the Swift API for ZAR, an archive format that remembers its own history. Where a zip or tar file is one frozen snapshot, a ZAR archive is a sequence of *commits*. Every time you add files, remove files, or edit the archive, ZAR appends a commit instead of rewriting what is already there. You can then list, compare, search, and restore the archive as it was at any earlier commit.

![Three commits in sequence. The first adds hello.txt, the second adds notes.txt and changes hello.txt, and the third adds secret.txt.](commit-history.svg)

Under the hood, data is split into blocks that are compressed in parallel with Zstandard. Files can be read individually without unpacking the rest, identical content is stored once, and every block carries a checksum so that damage is detected. A commit can be protected with AES-256-GCM or ChaCha20-Poly1305, with a different password for each commit if you like.

CoreZAR wraps the C interface of the same Rust library that powers the `zarc` command-line tool. Archive operations are methods on ``ZARArchive``, options and results are Swift structs and enums, and failures are thrown as ``ZARError``.

### Create and read an archive

```swift
import CoreZAR

let archive = ZARArchive(path: "backup.zar")

// The first commit.
try archive.create(from: ["Documents"], options: CreateOptions(commitName: "baseline"))

// A later commit. Files that did not change are not stored again.
try archive.add(["Documents"], options: AddOptions(commitName: "docs_update"))

// Look at the archive as it is now, and as it was after the first commit.
let latest = try archive.list()
let original = try archive.list(.upTo(1))

// Read one file from the past without extracting anything.
let text = try archive.data(of: "Documents/hello.txt", at: 1)
```

### Use it in an app

Every operation is synchronous and thread-safe. Call it from a background task so that it never blocks your interface, and don't modify an archive while another operation is reading it. Archive values are cheap: ``ZARArchive`` only holds a path, and nothing touches the disk until you call an operation.

When the archive shouldn't live on disk at all, for example because it comes from a network response, the streaming API reads and writes archives through ``ZARMemoryStream`` or your own ``ZARReadable``, ``ZARWritable`` and ``ZARSeekable`` types.

### Build the native library first

CoreZAR links a static library that you build from the Rust sources in the repository. No binaries are distributed. The package's README explains the toolchain you need, and the build scripts for macOS, Linux, Windows, Android, WASI, and every Apple device platform.

## Topics

### Essentials

- ``ZARArchive``
- ``CommitID``

### Navigating history

- ``CommitSelection``
- ``CommitInfo``
- ``ArchiveDiff``
- ``CrossCommitReference``
- ``CommitFieldUpdate``

### Choosing what to read, write, and restore

- ``CreateOptions``
- ``AddOptions``
- ``ExtractOptions``
- ``MemoryExtractOptions``
- ``EncodingOptions``
- ``PathFilters``
- ``SavedMetadata``
- ``CollisionPolicy``
- ``ExistingFilePolicy``

### Reading results

- ``CreateReport``
- ``ArchiveEntry``
- ``ExtractionResult``
- ``GrepResult``
- ``CheckReport``
- ``DeviceKind``

### Protecting archives with passwords

- ``Encryption``
- ``EncryptionAlgorithm``
- ``EncryptionScope``
- ``PasswordSet``

### Streaming archives

- ``ZARReadable``
- ``ZARWritable``
- ``ZARSeekable``
- ``ZARStreamInput``
- ``ZARMemoryStream``
- ``ZARFileStream``
- ``SeekOrigin``

### Storing custom metadata

- ``MetadataValue``

### Handling errors

- ``ZARError``
- ``ZARStreamError``

### Calling the JSON dispatcher

- ``ZARLibrary``
