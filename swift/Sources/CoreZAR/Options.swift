// Option types shared by the archive operations.

/// Passwords used to unlock encrypted commits.
///
/// An archive can hold commits that use different passwords. `PasswordSet`
/// tells an operation which password to try for which commit: `defaultPassword`
/// is tried for every encrypted commit without a specific entry in
/// `commitPasswords`, and a specific entry always takes precedence.
///
/// Because the type is expressible by string literal, the common case of one
/// shared password needs no ceremony:
///
/// ```swift
/// let files = try archive.list(.all, passwords: "correct horse")
///
/// // Different passwords for different commits.
/// let passwords = PasswordSet(default: "newer", commits: [1: "older"])
/// try archive.extract(to: "restored", options: ExtractOptions(passwords: passwords))
/// ```
///
/// > Important: Passwords are passed to zarlib as UTF-8. CoreZAR clears its
/// > serialized request buffers after each call, but Swift `String` values
/// > cannot be wiped. Obtain passwords from a secure prompt or the keychain,
/// > and avoid logging them.
///
/// ## Topics
///
/// ### Creating a password set
///
/// - ``init(default:commits:)``
/// - ``init(stringLiteral:)``
/// - ``none``
///
/// ### Properties
///
/// - ``defaultPassword``
/// - ``commitPasswords``
/// - ``isEmpty``
public struct PasswordSet: Sendable, Hashable, ExpressibleByStringLiteral {
    /// The password tried for every encrypted commit that has no entry in ``commitPasswords``.
    public var defaultPassword: String?
    /// Passwords for individual commits. They take precedence over ``defaultPassword``.
    public var commitPasswords: [CommitID: String]

    /// Creates a set of passwords.
    ///
    /// - Parameters:
    ///   - defaultPassword: The password for commits without a specific entry.
    ///   - commitPasswords: Passwords for individual commits.
    public init(default defaultPassword: String? = nil, commits commitPasswords: [CommitID: String] = [:]) {
        self.defaultPassword = defaultPassword
        self.commitPasswords = commitPasswords
    }

    /// Creates a set that contains only a default password.
    public init(stringLiteral value: String) {
        self.init(default: value)
    }

    /// No passwords.
    public static let none = PasswordSet()

    /// Whether the set contains no passwords at all.
    public var isEmpty: Bool { defaultPassword == nil && commitPasswords.isEmpty }

    func apply(to request: inout JSONObjectBuilder) {
        request.set("password", defaultPassword)
        if !commitPasswords.isEmpty {
            let members = commitPasswords.sorted { $0.key < $1.key }.map { ($0.key.description, JSONValue.string($0.value)) }
            request.set("passwords", .object(members))
        }
    }
}

/// Authenticated encryption algorithm for encrypted commits.
///
/// Both algorithms authenticate the data, so a wrong password or a tampered
/// archive fails with an error instead of producing garbage. The key is derived
/// from the password with Argon2id.
public enum EncryptionAlgorithm: String, Sendable, Hashable, CaseIterable {
    /// AES-256 in Galois/Counter Mode. This is the default, and it is fast on
    /// processors with AES instructions.
    case aes256GCM = "aes-256-gcm"
    /// ChaCha20-Poly1305. It is fast in software, which makes it a good fit for
    /// processors without AES acceleration.
    case chaCha20Poly1305 = "chacha20-poly1305"

    init(json: JSONReader) throws {
        guard let algorithm = EncryptionAlgorithm(rawValue: try json.string()) else {
            throw json.mismatch("encryption algorithm")
        }
        self = algorithm
    }
}

/// Which parts of a commit are encrypted.
///
/// A commit has a *header*, which lists its files, and *data*, which holds
/// their content. Protecting only the data keeps the archive browsable;
/// protecting the header as well hides even the file names.
public enum EncryptionScope: String, Sendable, Hashable, CaseIterable {
    /// Only file data. The commit header (file list) stays readable without a password.
    ///
    /// ``ZARArchive/list(_:passwords:)`` works without a password, and reading
    /// a file's content needs one.
    case data
    /// Only the commit header.
    case header
    /// Header and data (the default).
    ///
    /// Without the password, the archive reveals neither the names nor the
    /// content of the files in the commit.
    case headerAndData = "header-and-data"
}

/// Password-based encryption for new commits.
///
/// Set ``CreateOptions/encryption`` or ``AddOptions/encryption`` to encrypt the
/// commit that the operation writes. Commits are encrypted individually, so one
/// archive can mix plain and encrypted commits, or commits with different
/// passwords.
///
/// ```swift
/// try archive.create(
///     from: ["secrets"],
///     options: CreateOptions(
///         encryption: Encryption(password: password, algorithm: .chaCha20Poly1305, scope: .data)))
/// ```
///
/// See ``PasswordSet`` for how to supply passwords when you read the commit
/// back.
public struct Encryption: Sendable, Hashable {
    /// The password that protects the commit.
    public var password: String
    /// The algorithm that encrypts the commit.
    public var algorithm: EncryptionAlgorithm
    /// Which parts of the commit are encrypted.
    public var scope: EncryptionScope

    /// Creates an encryption setting.
    ///
    /// - Parameters:
    ///   - password: The password that protects the commit.
    ///   - algorithm: The algorithm. The default is AES-256-GCM.
    ///   - scope: What to encrypt. The default encrypts header and data.
    public init(password: String, algorithm: EncryptionAlgorithm = .aes256GCM, scope: EncryptionScope = .headerAndData) {
        self.password = password
        self.algorithm = algorithm
        self.scope = scope
    }

    func apply(to request: inout JSONObjectBuilder) {
        request.set("password", password)
        request.set("aead", algorithm.rawValue)
        request.set("encryption_scope", scope.rawValue)
    }
}

/// Block size and zstd compression level for new data.
///
/// ZAR splits data into blocks and compresses every block independently with
/// Zstandard. Larger blocks usually compress better. Smaller blocks make random
/// access to a single file cheaper. The defaults suit most data.
public struct EncodingOptions: Sendable, Hashable {
    /// Block size in bytes: `0` for automatic sizing, or 64 KiB through 32 MiB.
    ///
    /// Streaming creation does not support automatic sizing.
    public var blockSize: Int
    /// zstd compression level from -7 through 22.
    ///
    /// Higher levels compress better and run slower. Negative levels trade
    /// compression for speed.
    public var compressionLevel: Int

    /// The default block size (8 MiB).
    public static let defaultBlockSize = 8 * 1024 * 1024
    /// The default compression level (3).
    public static let defaultCompressionLevel = 3

    /// Creates encoding options.
    ///
    /// - Parameters:
    ///   - blockSize: The block size in bytes, or `0` for automatic sizing.
    ///   - compressionLevel: The zstd compression level.
    public init(blockSize: Int = EncodingOptions.defaultBlockSize, compressionLevel: Int = EncodingOptions.defaultCompressionLevel) {
        self.blockSize = blockSize
        self.compressionLevel = compressionLevel
    }

    func apply(to request: inout JSONObjectBuilder) throws {
        guard blockSize >= 0 else {
            throw ZARError(code: .invalidRequest, message: "block size must not be negative")
        }
        request.set("block_size", blockSize)
        request.set("compression_level", compressionLevel)
    }
}

/// fnmatch-style include and exclude patterns for files and folders.
///
/// Patterns use shell wildcards such as `*.swift` or `build*`. Leave a list
/// empty to apply no restriction of that kind.
///
/// ```swift
/// let filters = PathFilters(includeFiles: ["*.swift"], excludeFolders: [".build"])
/// ```
public struct PathFilters: Sendable, Hashable {
    /// Only files that match one of these patterns are processed.
    public var includeFiles: [String]
    /// Files that match one of these patterns are skipped.
    public var excludeFiles: [String]
    /// Only folders that match one of these patterns are processed.
    public var includeFolders: [String]
    /// Folders that match one of these patterns are skipped.
    public var excludeFolders: [String]

    /// Creates a set of filters.
    public init(
        includeFiles: [String] = [], excludeFiles: [String] = [],
        includeFolders: [String] = [], excludeFolders: [String] = []
    ) {
        self.includeFiles = includeFiles
        self.excludeFiles = excludeFiles
        self.includeFolders = includeFolders
        self.excludeFolders = excludeFolders
    }

    /// No filtering.
    public static let none = PathFilters()

    func apply(to request: inout JSONObjectBuilder) {
        request.setIfNotEmpty("include_files", includeFiles)
        request.setIfNotEmpty("exclude_files", excludeFiles)
        request.setIfNotEmpty("include_folders", includeFolders)
        request.setIfNotEmpty("exclude_folders", excludeFolders)
    }
}

/// Filesystem metadata recorded for new entries. Nothing is recorded by default.
///
/// Recording metadata makes the archive larger, and is what lets
/// ``ExtractOptions/restoreMetadata`` put permissions and timestamps back.
///
/// ```swift
/// CreateOptions(savedMetadata: [.attributes, .modificationTime])
/// ```
public struct SavedMetadata: OptionSet, Sendable, Hashable {
    /// The raw bit mask.
    public let rawValue: UInt8

    /// Creates a set from its bit mask.
    public init(rawValue: UInt8) {
        self.rawValue = rawValue
    }

    /// Owner, group, and permissions.
    public static let attributes = SavedMetadata(rawValue: 1 << 0)
    /// The last modification time.
    public static let modificationTime = SavedMetadata(rawValue: 1 << 1)
    /// The creation time, where the file system records one.
    public static let creationTime = SavedMetadata(rawValue: 1 << 2)
    /// The last access time.
    public static let accessTime = SavedMetadata(rawValue: 1 << 3)
    /// The user name recorded with the commit.
    public static let user = SavedMetadata(rawValue: 1 << 4)

    /// Every kind of metadata.
    public static let all: SavedMetadata = [.attributes, .modificationTime, .creationTime, .accessTime, .user]

    func apply(to request: inout JSONObjectBuilder) {
        request.set("save_metadata", contains(.attributes))
        request.set("save_modification_time", contains(.modificationTime))
        request.set("save_creation_time", contains(.creationTime))
        request.set("save_access_time", contains(.accessTime))
        request.set("save_user", contains(.user))
    }
}

/// Selects which commits' changes a read operation applies.
///
/// An archive's state is built by applying its commits in order. A selection
/// chooses which commits take part, so you can look at the archive as it was at
/// any point in its history:
///
/// ```swift
/// try archive.list(.all)                       // the latest state
/// try archive.list(.upTo(2))                   // the state after commit 2
/// try archive.list(.range(from: 2, to: 3))     // only the changes of commits 2 and 3
/// try archive.list(.names(["release.*"]))      // commits named release.…
/// ```
///
/// ## Topics
///
/// ### Selections
///
/// - ``all``
/// - ``upTo(_:)``
/// - ``range(from:to:)``
/// - ``names(_:)``
public enum CommitSelection: Sendable, Hashable {
    /// Every commit (the latest state).
    case all
    /// An inclusive commit range; `nil` means the first or the last commit.
    ///
    /// Only the changes made by the commits in the range are applied. Earlier
    /// commits may still supply data that those changes refer to.
    case range(from: CommitID?, to: CommitID?)
    /// Commits whose names match any of the fnmatch patterns.
    ///
    /// Commits without a name never match.
    case names([String])

    /// The state at `commit`, including all earlier commits.
    ///
    /// - Parameter commit: The last commit to apply.
    public static func upTo(_ commit: CommitID) -> CommitSelection { .range(from: nil, to: commit) }

    func apply(to request: inout JSONObjectBuilder) {
        switch self {
        case .all:
            break
        case .range(let from, let to):
            request.set("from", from?.description)
            request.set("to", to?.description)
        case .names(let patterns):
            request.set("commit_names", patterns)
        }
    }
}

/// How extraction resolves two archive entries that map to the same destination path.
///
/// A collision happens when the paths of two entries differ only by letter
/// case, for example `Report.txt` and `report.txt`. Extraction compares paths
/// case-insensitively so that the result is the same on every file system.
///
/// > Note: ``ask`` prompts on a terminal. CoreZAR cannot show that prompt, so
/// > the extraction fails with a ``ZARError``. Choose another policy.
public enum CollisionPolicy: String, Sendable, Hashable, CaseIterable {
    /// Fail the extraction.
    case error
    /// Keep the entry from the latest commit.
    case latest
    /// Keep the first entry and skip the others.
    case first
    /// Extract every entry, giving later ones a new name. This is the default.
    case rename
    /// Ask interactively. Always fails when called from CoreZAR.
    case ask
}

/// How extraction treats files that already exist at the destination.
///
/// > Note: ``ask`` prompts on a terminal. CoreZAR cannot show that prompt, so
/// > the extraction fails with a ``ZARError``. Choose another policy.
public enum ExistingFilePolicy: String, Sendable, Hashable, CaseIterable {
    /// Replace the existing file.
    case overwrite
    /// Leave the existing file untouched and continue.
    case skip
    /// Fail the extraction. This is the default.
    case error
    /// Ask interactively. Always fails when called from CoreZAR.
    case ask
}

/// A commit name or description edit for ``ZARArchive/updateCommitDetails(_:name:description:passwords:)``.
///
/// A string literal means ``set(_:)``:
///
/// ```swift
/// try archive.updateCommitDetails(2, name: "release.2", description: .remove)
/// ```
public enum CommitFieldUpdate: Sendable, Hashable, ExpressibleByStringLiteral {
    /// Keep the current value.
    case unchanged
    /// Replace the value.
    case set(String)
    /// Remove the value.
    case remove

    /// Creates an update that replaces the value with the literal.
    public init(stringLiteral value: String) {
        self = .set(value)
    }

    func apply(_ key: String, to request: inout JSONObjectBuilder) {
        switch self {
        case .unchanged: break
        case .set(let value): request.set(key, .string(value))
        case .remove: request.set(key, .null)
        }
    }
}

/// Options for ``ZARArchive/create(from:options:)-([String],_)``.
///
/// Every property has a sensible default, so `CreateOptions()` is a valid
/// choice. The properties you will use most are ``commitName`` and
/// ``encryption``.
///
/// ```swift
/// let options = CreateOptions(
///     commitName: "initial",
///     savedMetadata: [.attributes, .modificationTime],
///     filters: PathFilters(excludeFiles: [".DS_Store"]))
/// ```
public struct CreateOptions: Sendable, Hashable {
    /// A name for the commit.
    ///
    /// Names contain 1–64 ASCII letters, digits, underscores or periods. They
    /// let you select commits later with ``CommitSelection/names(_:)``.
    public var commitName: String?
    /// A description of the commit: at most 8 lines of up to 128 characters.
    public var commitDescription: String?
    /// Block size and compression level.
    public var encoding: EncodingOptions
    /// Encrypts the commit when set.
    public var encryption: Encryption?
    /// Include and exclude patterns for the input files and folders.
    public var filters: PathFilters
    /// The filesystem metadata to record. Nothing is recorded by default.
    public var savedMetadata: SavedMetadata
    /// Store named pipes and device nodes.
    public var includeSpecialFiles: Bool
    /// Replace an existing archive file.
    public var overwrite: Bool
    /// Fail on unreadable inputs instead of skipping them with a warning.
    public var strict: Bool
    /// Report additional informational warnings, for example about symbolic
    /// links that are stored but not restored by default.
    public var verbose: Bool

    /// Creates options for archive creation.
    public init(
        commitName: String? = nil, commitDescription: String? = nil,
        encoding: EncodingOptions = .init(), encryption: Encryption? = nil,
        filters: PathFilters = .none, savedMetadata: SavedMetadata = [],
        includeSpecialFiles: Bool = false, overwrite: Bool = false,
        strict: Bool = false, verbose: Bool = false
    ) {
        self.commitName = commitName
        self.commitDescription = commitDescription
        self.encoding = encoding
        self.encryption = encryption
        self.filters = filters
        self.savedMetadata = savedMetadata
        self.includeSpecialFiles = includeSpecialFiles
        self.overwrite = overwrite
        self.strict = strict
        self.verbose = verbose
    }
}

/// Options for ``ZARArchive/add(_:options:)-([String],_)``.
///
/// ```swift
/// let options = AddOptions(commitName: "docs_update", commitDescription: "Rewrite the setup guide")
/// ```
public struct AddOptions: Sendable, Hashable {
    /// A name for the new commit.
    ///
    /// Names contain 1–64 ASCII letters, digits, underscores or periods.
    public var commitName: String?
    /// A description of the new commit: at most 8 lines of up to 128 characters.
    public var commitDescription: String?
    /// Block size and compression level.
    public var encoding: EncodingOptions
    /// Encrypts the new commit.
    ///
    /// The password also unlocks existing commits that use the same password,
    /// so supply any other password in ``passwords``.
    public var encryption: Encryption?
    /// Passwords for existing encrypted commits.
    public var passwords: PasswordSet
    /// Include and exclude patterns for the input files and folders.
    public var filters: PathFilters
    /// The filesystem metadata to record. Nothing is recorded by default.
    public var savedMetadata: SavedMetadata
    /// Store named pipes and device nodes.
    public var includeSpecialFiles: Bool
    /// Fail on unreadable inputs instead of skipping them with a warning.
    public var strict: Bool
    /// Report additional informational warnings, for example about symbolic
    /// links that are stored but not restored by default.
    public var verbose: Bool

    /// Creates options for appending a commit.
    public init(
        commitName: String? = nil, commitDescription: String? = nil,
        encoding: EncodingOptions = .init(), encryption: Encryption? = nil,
        passwords: PasswordSet = .none, filters: PathFilters = .none,
        savedMetadata: SavedMetadata = [], includeSpecialFiles: Bool = false,
        strict: Bool = false, verbose: Bool = false
    ) {
        self.commitName = commitName
        self.commitDescription = commitDescription
        self.encoding = encoding
        self.encryption = encryption
        self.passwords = passwords
        self.filters = filters
        self.savedMetadata = savedMetadata
        self.includeSpecialFiles = includeSpecialFiles
        self.strict = strict
        self.verbose = verbose
    }
}

/// Options for ``ZARArchive/extract(to:options:)-(String,_)``.
///
/// By default extraction restores the latest state, refuses to overwrite
/// existing files, and does not restore permissions, timestamps, symbolic links
/// or device nodes. Start with a ``dryRun`` when you are unsure what an
/// extraction will do.
///
/// ```swift
/// let options = ExtractOptions(
///     selection: .upTo(2),
///     existing: .overwrite,
///     restoreMetadata: true)
/// ```
public struct ExtractOptions: Sendable, Hashable {
    /// Which commits to restore. The default restores the latest state.
    public var selection: CommitSelection
    /// Passwords for encrypted commits.
    public var passwords: PasswordSet
    /// Include and exclude patterns for the files and folders to extract.
    public var filters: PathFilters
    /// How to resolve entries whose destination paths collide.
    public var collision: CollisionPolicy
    /// How to treat files that already exist at the destination.
    public var existing: ExistingFilePolicy
    /// Restore permissions and timestamps that were recorded with ``SavedMetadata``.
    public var restoreMetadata: Bool
    /// Recreate symbolic links.
    public var restoreSymlinks: Bool
    /// Recreate device nodes.
    public var restoreDevices: Bool
    /// Remove the top-level directory shared by all extracted paths.
    public var stripTopLevel: Bool
    /// Plan the extraction without writing files.
    public var dryRun: Bool

    /// Creates extraction options.
    public init(
        selection: CommitSelection = .all, passwords: PasswordSet = .none,
        filters: PathFilters = .none, collision: CollisionPolicy = .rename,
        existing: ExistingFilePolicy = .error, restoreMetadata: Bool = false,
        restoreSymlinks: Bool = false, restoreDevices: Bool = false,
        stripTopLevel: Bool = false, dryRun: Bool = false
    ) {
        self.selection = selection
        self.passwords = passwords
        self.filters = filters
        self.collision = collision
        self.existing = existing
        self.restoreMetadata = restoreMetadata
        self.restoreSymlinks = restoreSymlinks
        self.restoreDevices = restoreDevices
        self.stripTopLevel = stripTopLevel
        self.dryRun = dryRun
    }
}

/// Options for ``ZARArchive/extractToMemory(options:)``.
public struct MemoryExtractOptions: Sendable, Hashable {
    /// Which commits to read. The default reads the latest state.
    public var selection: CommitSelection
    /// Passwords for encrypted commits.
    public var passwords: PasswordSet
    /// Include and exclude patterns for the files to read.
    public var filters: PathFilters
    /// Byte offset applied to every file.
    public var offset: UInt64
    /// Maximum number of bytes returned per file after `offset`.
    public var sizeLimit: UInt64?

    /// Creates options for in-memory extraction.
    public init(
        selection: CommitSelection = .all, passwords: PasswordSet = .none,
        filters: PathFilters = .none, offset: UInt64 = 0, sizeLimit: UInt64? = nil
    ) {
        self.selection = selection
        self.passwords = passwords
        self.filters = filters
        self.offset = offset
        self.sizeLimit = sizeLimit
    }
}
