// Result types returned by archive operations.

/// Result of ``ZARArchive/create(from:options:)-([String],_)``.
public struct CreateReport: Sendable, Hashable {
    /// The block size used for the new commit, in bytes.
    ///
    /// ZAR splits data into blocks that are compressed independently, which is
    /// what allows parallel compression and random access. When you left the
    /// block size at its default, this is ``EncodingOptions/defaultBlockSize``.
    public let blockSize: Int
    /// Messages about inputs that were skipped or stored with caveats.
    ///
    /// Pass `strict: true` in ``CreateOptions`` to fail instead of collecting
    /// warnings.
    public let warnings: [String]
    /// The AEAD algorithm that was requested (used only when the archive is encrypted).
    public let algorithm: EncryptionAlgorithm

    init(json: JSONReader) throws {
        blockSize = try json["block_size"].integer()
        warnings = try json["warnings"].strings()
        algorithm = try EncryptionAlgorithm(json: json["aead"])
    }
}

/// The kind of a device node.
public enum DeviceKind: String, Sendable, Hashable {
    /// A character device, which transfers data byte by byte.
    case character
    /// A block device, which transfers data in fixed-size blocks.
    case block

    init(json: JSONReader) throws {
        guard let kind = DeviceKind(rawValue: try json.string()) else { throw json.mismatch("device kind") }
        self = kind
    }
}

/// An entry in an archive listing.
///
/// Entries come from ``ZARArchive/list(_:passwords:)``. Switch over ``kind``
/// to tell files from folders and links:
///
/// ```swift
/// for entry in try archive.list() {
///     switch entry.kind {
///     case .file(let size, _, _): print(entry.path, size)
///     case .directory:            print(entry.path + "/")
///     case .symlink(let target):  print(entry.path, "->", target)
///     default:                    break
///     }
/// }
/// ```
///
/// ## Topics
///
/// ### Identifying the entry
///
/// - ``path``
/// - ``kind``
/// - ``Kind``
///
/// ### Convenience accessors
///
/// - ``size``
/// - ``isFile``
/// - ``isDirectory``
public struct ArchiveEntry: Sendable, Hashable {
    /// What an entry is.
    public enum Kind: Sendable, Hashable {
        /// A regular file. `checksum` is the XXH3 checksum recorded for the content, if any.
        ///
        /// `blockIndices` are the indices of the blocks that hold the file's
        /// content. Several small files can share one block.
        case file(size: UInt64, blockIndices: [UInt32], checksum: UInt64?)
        /// A folder.
        case directory
        /// A symbolic link that points to `target`.
        case symlink(target: String)
        /// A named pipe (FIFO).
        case namedPipe
        /// A device node with its major and minor numbers.
        case device(DeviceKind, major: UInt32, minor: UInt32)
    }

    /// Archive-relative path using `/` separators.
    public let path: String
    /// What the entry is: a file, a folder, a link or a special file.
    public let kind: Kind

    /// The file size in bytes, or `nil` for entries that are not regular files.
    public var size: UInt64? {
        if case .file(let size, _, _) = kind { return size }
        return nil
    }

    /// Whether the entry is a regular file.
    public var isFile: Bool { size != nil }
    /// Whether the entry is a folder.
    public var isDirectory: Bool { kind == .directory }

    init(json: JSONReader) throws {
        path = try json["path"].string()
        switch try json["type"].string() {
        case "file":
            kind = .file(
                size: try json["size"].integer(),
                blockIndices: try json["block_indices"].array().map { try $0.integer() },
                checksum: try json["checksum"].optionalInteger())
        case "directory": kind = .directory
        case "symlink": kind = .symlink(target: try json["target"].string())
        case "named_pipe": kind = .namedPipe
        case "device":
            kind = .device(
                try DeviceKind(json: json["device_kind"]),
                major: try json["major"].integer(), minor: try json["minor"].integer())
        default: throw json["type"].mismatch("entry type")
        }
    }
}

/// Information about one commit, as reported by ``ZARArchive/info(verbose:passwords:)``.
///
/// ```swift
/// for commit in try archive.info() {
///     print(commit.id, commit.name ?? "-", commit.size)
/// }
/// ```
///
/// Properties that need to read the commit header are `nil` when the header is
/// encrypted and no password was supplied. Pass `verbose: true` to receive
/// per-commit file statistics in ``details``.
///
/// ## Topics
///
/// ### Identifying the commit
///
/// - ``id``
/// - ``name``
/// - ``description``
///
/// ### Sizes and compression
///
/// - ``size``
/// - ``headerSize``
/// - ``dataSize``
/// - ``uncompressedSize``
/// - ``ratioPercent``
/// - ``headerCompression``
///
/// ### Encryption
///
/// - ``headerEncrypted``
/// - ``dataEncrypted``
/// - ``encryptionAlgorithm``
///
/// ### Deduplication and references
///
/// - ``crossCommitReferenceCount``
///
/// ### Detailed statistics
///
/// - ``details``
/// - ``Details``
/// - ``FileGroup``
/// - ``EntryMetadataCounts``
/// - ``HeaderCompression``
public struct CommitInfo: Sendable, Hashable {
    /// Compressed and uncompressed totals for one group of files (for example "text" or "image").
    public struct FileGroup: Sendable, Hashable {
        /// The number of files in the group.
        public let files: UInt64
        /// The stored size of the group's content in bytes.
        public let compressedSize: UInt64
        /// The original size of the group's content in bytes.
        public let uncompressedSize: UInt64
        /// Whether any block of the group is encrypted.
        public let hasEncryptedBlocks: Bool
    }

    /// Number of entries that carry each kind of saved metadata.
    public struct EntryMetadataCounts: Sendable, Hashable {
        /// Entries with a recorded owner.
        public let owner: UInt64
        /// Entries with a recorded group.
        public let group: UInt64
        /// Entries with recorded permissions.
        public let permissions: UInt64
        /// Entries with a recorded modification time.
        public let modificationTimes: UInt64
        /// Entries with a recorded creation time.
        public let creationTimes: UInt64
        /// Entries with a recorded access time.
        public let accessTimes: UInt64
    }

    /// Per-commit file statistics, present for verbose requests on readable headers.
    public struct Details: Sendable, Hashable {
        /// Totals per file group, keyed by group name.
        public let groups: [String: FileGroup]
        /// The number of files stored by reference to identical content in the same commit.
        public let deduplicatedFiles: UInt64
        /// The bytes that deduplication avoided storing.
        public let deduplicatedUncompressedSize: UInt64
        /// The number of symbolic links.
        public let symlinks: UInt64
        /// The number of named pipes.
        public let namedPipes: UInt64
        /// The number of device nodes.
        public let devices: UInt64
        /// How many entries carry each kind of saved metadata.
        public let entryMetadata: EntryMetadataCounts
    }

    /// Commit header compression statistics.
    public struct HeaderCompression: Sendable, Hashable {
        /// The stored size of the header in bytes.
        public let compressedSize: UInt64
        /// The size of the header before compression, if known.
        public let uncompressedSize: UInt64?
        /// The stored size as a percentage of the uncompressed size, if known.
        public let ratioPercent: Double?
    }

    /// The commit's identifier.
    public let id: CommitID
    /// Total commit size in bytes.
    public let size: UInt64
    /// The size of the commit header (the file list) in bytes.
    public let headerSize: UInt32
    /// The size of the commit's file data in bytes.
    public let dataSize: UInt64
    /// The name given when the commit was written, or `nil` when absent or when the header is locked.
    public let name: String?
    /// The description given when the commit was written, or `nil` when absent or when the header is locked.
    public let description: String?
    /// How many files in this commit are stored in an earlier commit,
    /// or `nil` when the header is locked.
    ///
    /// See ``ZARArchive/crossCommitReferences(passwords:)`` for the files themselves.
    public let crossCommitReferenceCount: Int?
    /// The original size of the commit's content in bytes, if known.
    public let uncompressedSize: UInt64?
    /// The commit's stored size as a percentage of its uncompressed size, if known.
    ///
    /// A value below `100` means the commit is smaller than the original data.
    /// Small or already-compressed inputs can exceed `100` because of the
    /// fixed framing overhead.
    public let ratioPercent: Double?
    /// Whether the commit header is encrypted.
    public let headerEncrypted: Bool
    /// Whether the commit's file data is encrypted.
    public let dataEncrypted: Bool
    /// The algorithm that protects the commit, or `nil` when it is not encrypted.
    public let encryptionAlgorithm: EncryptionAlgorithm?
    /// Compression statistics for the header, when reported.
    public let headerCompression: HeaderCompression?
    /// File statistics, present only for `verbose` requests on readable headers.
    public let details: Details?

    init(json: JSONReader) throws {
        id = try CommitID(json: json["id"])
        size = try json["size"].integer()
        headerSize = try json["header_size"].integer()
        dataSize = try json["data_size"].integer()
        name = try json["name"].optionalString()
        description = try json["description"].optionalString()
        crossCommitReferenceCount = try json["cross_commit_reference_count"].optionalInteger()
        uncompressedSize = try json["uncompressed_size"].optionalInteger()
        ratioPercent = try json["ratio_percent"].optionalDouble()
        headerEncrypted = try json["header_encrypted"].bool()
        dataEncrypted = try json["data_encrypted"].bool()
        encryptionAlgorithm = json["encryption_algorithm"].isNull
            ? nil : try EncryptionAlgorithm(json: json["encryption_algorithm"])
        let compression = json["header_compression"]
        headerCompression = compression.isNull
            ? nil
            : HeaderCompression(
                compressedSize: try compression["compressed_size"].integer(),
                uncompressedSize: try compression["uncompressed_size"].optionalInteger(),
                ratioPercent: try compression["ratio_percent"].optionalDouble())
        let details = json["details"]
        if details.isNull {
            self.details = nil
        } else {
            var groups: [String: FileGroup] = [:]
            for (name, group) in try details["groups"].object() {
                groups[name] = FileGroup(
                    files: try group["files"].integer(),
                    compressedSize: try group["compressed_size"].integer(),
                    uncompressedSize: try group["uncompressed_size"].integer(),
                    hasEncryptedBlocks: try group["has_encrypted_blocks"].bool())
            }
            let metadata = details["entry_metadata"]
            self.details = Details(
                groups: groups,
                deduplicatedFiles: try details["deduplicated_files"].integer(),
                deduplicatedUncompressedSize: try details["deduplicated_uncompressed_size"].integer(),
                symlinks: try details["symlinks"].integer(),
                namedPipes: try details["named_pipes"].integer(),
                devices: try details["devices"].integer(),
                entryMetadata: EntryMetadataCounts(
                    owner: try metadata["owner"].integer(),
                    group: try metadata["group"].integer(),
                    permissions: try metadata["permissions"].integer(),
                    modificationTimes: try metadata["modification_times"].integer(),
                    creationTimes: try metadata["creation_times"].integer(),
                    accessTimes: try metadata["access_times"].integer()))
        }
    }
}

/// Result of ``ZARArchive/check(recover:passwords:)``.
///
/// Inspect ``recoveries`` and ``recoveryMessages`` to learn whether repairs
/// were needed, and ``logicalStateReadable`` to learn whether the files can
/// still be read.
public struct CheckReport: Sendable, Hashable {
    /// The number of commits that were verified.
    public let commits: UInt64
    /// The number of data blocks whose checksum was verified.
    public let checkedBlocks: UInt64
    /// How many of the checked blocks are encrypted.
    public let encryptedBlocks: UInt64
    /// The number of repairs made. Always `0` unless `recover` was `true`.
    public let recoveries: UInt64
    /// Whether the archive's logical state (its files) can be read.
    public let logicalStateReadable: Bool
    /// A description of each repair or problem that was found.
    public let recoveryMessages: [String]

    init(json: JSONReader) throws {
        commits = try json["commits"].integer()
        checkedBlocks = try json["checked_blocks"].integer()
        encryptedBlocks = try json["encrypted_blocks"].integer()
        recoveries = try json["recoveries"].integer()
        logicalStateReadable = try json["logical_state_readable"].bool()
        recoveryMessages = try json["recovery_messages"].strings()
    }
}

/// A file whose content is stored in an earlier commit.
///
/// When you add a folder whose files did not change, the new commit lists
/// them but does not store their bytes again: it refers to the earlier commit
/// that holds the data. That keeps incremental backups small. It also means that
/// commits depend on each other, which is why ``ZARArchive/join(from:to:encoding:)``
/// refuses to merge a commit that a later one refers to.
public struct CrossCommitReference: Sendable, Hashable {
    /// The commit that lists the file.
    public let referencingCommit: CommitID
    /// The earlier commit that stores the file's data.
    public let sourceCommit: CommitID
    /// The archive path of the file.
    public let path: String

    init(json: JSONReader) throws {
        referencingCommit = try CommitID(json: json["referencing_commit"])
        sourceCommit = try CommitID(json: json["source_commit"])
        path = try json["path"].string()
    }
}

/// Differences between two commit snapshots.
///
/// Each category maps archive paths to their ``SizeChange``:
///
/// ```swift
/// let diff = try archive.diff(from: 1, to: 2)
/// for (path, change) in diff.added   { print("+", path, change.newSize ?? 0) }
/// for (path, _) in diff.removed      { print("-", path) }
/// for (path, change) in diff.changed { print("~", path, change.oldSize ?? 0, "->", change.newSize ?? 0) }
/// ```
public struct ArchiveDiff: Sendable, Hashable {
    /// Sizes of a changed entry; a missing side is `nil`, non-file entries have size zero.
    public struct SizeChange: Sendable, Hashable {
        /// The size at the first snapshot, or `nil` if the entry did not exist.
        public let oldSize: UInt64?
        /// The size at the second snapshot, or `nil` if the entry no longer exists.
        public let newSize: UInt64?
    }

    /// Entries that exist at the second snapshot but not at the first.
    public let added: [String: SizeChange]
    /// Entries that exist at the first snapshot but not at the second.
    public let removed: [String: SizeChange]
    /// Entries that exist at both snapshots with different content.
    public let changed: [String: SizeChange]

    /// Whether the two snapshots are identical.
    public var isEmpty: Bool { added.isEmpty && removed.isEmpty && changed.isEmpty }

    init(json: JSONReader) throws {
        func category(_ key: String) throws -> [String: SizeChange] {
            var result: [String: SizeChange] = [:]
            for (path, entry) in try json[key].object() {
                result[path] = SizeChange(
                    oldSize: try entry["old_size"].optionalInteger(), newSize: try entry["new_size"].optionalInteger())
            }
            return result
        }
        added = try category("added")
        removed = try category("removed")
        changed = try category("changed")
    }
}

/// Matching lines (and context lines) in one archive file.
///
/// ``ZARArchive/grep(_:files:before:after:at:passwords:)`` returns one result
/// per file that has at least one match.
public struct GrepResult: Sendable, Hashable {
    /// One line of a search result.
    public struct Line: Sendable, Hashable {
        /// One-based line number.
        public let lineNumber: UInt64
        /// The line content without its LF or CRLF terminator. It need not be UTF-8.
        public let bytes: [UInt8]
        /// `true` for a matching line, `false` for a context line.
        public let isMatch: Bool

        /// The line decoded as UTF-8, with invalid sequences replaced.
        public var text: String { String(decoding: bytes, as: UTF8.self) }
    }

    /// The archive path of the file.
    public let path: String
    /// The matching lines and their context, in file order.
    public let lines: [Line]

    init(json: JSONReader) throws {
        path = try json["path"].string()
        lines = try json["lines"].array().map { line in
            Line(
                lineNumber: try line["line_number"].integer(),
                bytes: try line["bytes"].bytes(),
                isMatch: try line["is_match"].bool())
        }
    }
}

/// Result of ``ZARArchive/extract(to:options:)-(String,_)``.
///
/// For a dry run (``ExtractOptions/dryRun``) the result describes what *would*
/// be written, and nothing touches the disk.
public struct ExtractionResult: Sendable, Hashable {
    /// An entry written (or planned, for dry runs) by an extraction.
    public struct Entry: Sendable, Hashable {
        /// What was written.
        public enum Kind: Sendable, Hashable {
            /// A regular file.
            case file
            /// A symbolic link that points to `target`.
            case symlink(target: String)
            /// A named pipe (FIFO).
            case namedPipe
            /// A device node with its major and minor numbers.
            case device(DeviceKind, major: UInt32, minor: UInt32)
        }

        /// Destination path.
        public let path: String
        /// The size of the entry's content in bytes.
        public let size: UInt64
        /// The blocks that hold the entry's content.
        public let blockIndices: [UInt32]
        /// What was written.
        public let kind: Kind
    }

    /// The directories that were created.
    public let directories: [String]
    /// The files and special entries that were written.
    public let entries: [Entry]
    /// Whether this result describes a dry run.
    public let dryRun: Bool

    init(json: JSONReader) throws {
        directories = try json["directories"].strings()
        dryRun = try json["dry_run"].bool()
        entries = try json["files"].array().map { item in
            let kind: Entry.Kind
            switch try item["type"].string() {
            case "file": kind = .file
            case "symlink": kind = .symlink(target: try item["target"].string())
            case "named_pipe": kind = .namedPipe
            case "device":
                kind = .device(
                    try DeviceKind(json: item["device_kind"]),
                    major: try item["major"].integer(), minor: try item["minor"].integer())
            default: throw item["type"].mismatch("entry type")
            }
            return Entry(
                path: try item["path"].string(),
                size: try item["size"].integer(),
                blockIndices: try item["block_indices"].array().map { try $0.integer() },
                kind: kind)
        }
    }
}

/// An archive-level custom metadata value.
///
/// Custom metadata is a dictionary of your own key/value pairs stored in the
/// archive, separate from file permissions and timestamps. Values are strings,
/// signed 64-bit integers or finite doubles, and the type is expressible by
/// literals so that you can write them inline:
///
/// ```swift
/// try archive.updateCustomMetadata(set: ["project": "example", "revision": 3, "ratio": 0.5])
/// ```
///
/// ## Topics
///
/// ### Cases
///
/// - ``string(_:)``
/// - ``integer(_:)``
/// - ``double(_:)``
///
/// ### Reading a value
///
/// - ``stringValue``
/// - ``integerValue``
/// - ``doubleValue``
/// - ``description``
public enum MetadataValue: Sendable, Hashable, CustomStringConvertible,
    ExpressibleByStringLiteral, ExpressibleByIntegerLiteral, ExpressibleByFloatLiteral
{
    /// A string value.
    case string(String)
    /// A signed 64-bit integer value.
    case integer(Int64)
    /// A finite floating-point number.
    case double(Double)

    /// Creates a string value from a string literal.
    public init(stringLiteral value: String) { self = .string(value) }
    /// Creates an integer value from an integer literal.
    public init(integerLiteral value: Int64) { self = .integer(value) }
    /// Creates a floating-point value from a float literal.
    public init(floatLiteral value: Double) { self = .double(value) }

    /// The value formatted as text.
    public var description: String {
        switch self {
        case .string(let value): return value
        case .integer(let value): return String(value)
        case .double(let value): return String(value)
        }
    }

    /// The string, or `nil` if the value is not a string.
    public var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    /// The integer, or `nil` if the value is not an integer.
    public var integerValue: Int64? {
        if case .integer(let value) = self { return value }
        return nil
    }

    /// The number as a `Double`, or `nil` if the value is a string.
    ///
    /// Integers are converted.
    public var doubleValue: Double? {
        switch self {
        case .double(let value): return value
        case .integer(let value): return Double(value)
        case .string: return nil
        }
    }

    var json: JSONValue {
        switch self {
        case .string(let value): return .string(value)
        case .integer(let value): return .int(value)
        case .double(let value): return .double(value)
        }
    }

    init(json: JSONReader) throws {
        switch json.value {
        case .string(let value): self = .string(value)
        case .int(let value): self = .integer(value)
        case .double(let value): self = .double(value)
        default: throw json.mismatch("string, integer, or number")
        }
    }
}
