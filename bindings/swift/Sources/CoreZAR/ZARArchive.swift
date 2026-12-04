/// A ZAR archive file.
///
/// `ZARArchive` is a lightweight value that names an archive path; every
/// method runs one synchronous zarlib operation on that file. Methods are
/// safe to call concurrently from multiple threads, but an archive must not be
/// modified while another operation reads it.
///
/// ```swift
/// import CoreZAR
///
/// let archive = ZARArchive(path: "backup.zar")
/// try archive.create(from: ["Sources", "README.md"])
/// for entry in try archive.list() where entry.isFile {
///     print(entry.path, entry.size ?? 0)
/// }
/// try archive.extract(to: "restored")
/// ```
///
/// ## How archives work
///
/// A ZAR archive is a history of *commits*. Creating an archive writes the first
/// commit. ``add(_:options:)-([String],_)`` and ``remove(_:)`` append more, and an
/// archive's contents at any moment are the result of applying its commits in
/// order. Nothing is rewritten when you append, and every earlier state stays
/// readable until you ``join(from:to:encoding:)`` or ``undo(commits:)`` commits.
/// See ``CommitID`` and ``CommitSelection`` for how to address that history.
///
/// Because creating an archive value does not touch the disk, constructing a
/// `ZARArchive` never fails and never throws. Errors surface when you call an
/// operation.
///
/// ## Where paths come from
///
/// Source paths given to ``create(from:options:)-([String],_)`` and ``add(_:options:)-([String],_)``
/// may also be `.zip`, `.7z`, `.rar`, `.iso`, `.tar`, `.tar.gz`, `.tgz` or
/// `.gz` files; their contents are imported with their internal paths.
///
/// Inside the archive, paths are relative and use `/` separators. An input
/// below the current directory keeps its path relative to that directory;
/// other inputs are stored under their own file or folder name. Paths that
/// contain `..` are rejected. Run your process from the directory you want to
/// archive, or pass relative paths.
///
/// > Important: Every operation is synchronous and can take a long time on
/// > large archives. In an app, call it off the main thread, for example from
/// > `Task.detached`.
///
/// ## Topics
///
/// ### Creating an archive value
///
/// - ``init(path:)``
/// - ``init(url:)``
/// - ``path``
/// - ``url``
///
/// ### Writing
///
/// - ``create(from:options:)-([String],_)``
/// - ``add(_:options:)-([String],_)``
/// - ``remove(_:)``
/// - ``join(from:to:encoding:)``
/// - ``undo(commits:)``
///
/// ### Reading the contents
///
/// - ``list(_:passwords:)``
/// - ``contents(of:at:passwords:)``
/// - ``data(of:at:passwords:)``
/// - ``grep(_:files:before:after:at:passwords:)``
///
/// ### Extracting files
///
/// - ``extract(to:options:)-(String,_)``
/// - ``extractToMemory(options:)``
/// - ``extractFile(_:to:passwords:at:)``
///
/// ### Inspecting history
///
/// - ``info(verbose:passwords:)``
/// - ``diff(from:to:passwords:)``
/// - ``crossCommitReferences(passwords:)``
/// - ``updateCommitDetails(_:name:description:passwords:)``
///
/// ### Verifying integrity
///
/// - ``check(recover:passwords:)``
///
/// ### Encrypting and decrypting
///
/// - ``encryptCommits(from:to:newPassword:algorithm:scope:passwords:output:strict:)``
/// - ``decryptCommits(from:to:passwords:output:strict:)``
///
/// ### Custom metadata
///
/// - ``customMetadata()``
/// - ``updateCustomMetadata(set:remove:)``
///
/// ### Streaming
///
/// - ``create(writingTo:inputs:encoding:encryption:)``
/// - ``extractFile(_:from:to:passwords:at:)``
public struct ZARArchive: Sendable, Hashable, CustomStringConvertible {
    /// The filesystem path of the archive.
    public let path: String

    /// Creates a value for the archive at `path`.
    ///
    /// The file does not need to exist yet: ``create(from:options:)-([String],_)`` creates it.
    ///
    /// - Parameter path: The path of the archive file, conventionally with a `.zar` extension.
    public init(path: String) {
        self.path = path
    }

    /// The archive's path.
    public var description: String { path }

    private func request() -> JSONObjectBuilder {
        var request = JSONObjectBuilder()
        request.set("archive", path)
        return request
    }

    // MARK: Writing

    /// Creates the archive with a first commit containing `paths`.
    ///
    /// ```swift
    /// let report = try archive.create(
    ///     from: ["Documents"],
    ///     options: CreateOptions(commitName: "baseline"))
    /// print(report.blockSize)
    /// ```
    ///
    /// Folders are added recursively. The operation fails if the archive file
    /// already exists, unless ``CreateOptions/overwrite`` is set.
    ///
    /// - Parameters:
    ///   - paths: Files, folders, or supported archive formats to store.
    ///   - options: Commit name, compression, encryption, filters and metadata.
    /// - Returns: A report with the block size and any warnings.
    /// - Throws: ``ZARError`` if an input cannot be read (with
    ///   ``CreateOptions/strict``), or the archive cannot be written.
    @discardableResult
    public func create(from paths: [String], options: CreateOptions = .init()) throws -> CreateReport {
        var request = request()
        request.set("paths", paths)
        request.set("commit_name", options.commitName)
        request.set("commit_description", options.commitDescription)
        try options.encoding.apply(to: &request)
        options.encryption?.apply(to: &request)
        options.filters.apply(to: &request)
        options.savedMetadata.apply(to: &request)
        request.set("include_special_files", options.includeSpecialFiles)
        request.set("overwrite", options.overwrite)
        request.set("strict", options.strict)
        request.set("verbose", options.verbose)
        return try CreateReport(json: ZARLibrary.execute("create_archive", request))
    }

    /// Appends a commit containing `paths`.
    ///
    /// The new commit records the current state of the inputs. Files that are
    /// unchanged are not stored again, so adding a folder that mostly stayed
    /// the same is cheap.
    ///
    /// When `options.encryption` is set, its password also unlocks existing
    /// encrypted commits; pass other commits' passwords in
    /// `options.passwords.commitPasswords`.
    ///
    /// - Parameters:
    ///   - paths: Files, folders, or supported archive formats to store.
    ///   - options: Commit name, compression, encryption, passwords, filters and metadata.
    /// - Returns: Warnings about skipped inputs.
    /// - Throws: ``ZARError`` if the archive does not exist or a commit cannot be appended.
    @discardableResult
    public func add(_ paths: [String], options: AddOptions = .init()) throws -> [String] {
        var request = request()
        request.set("paths", paths)
        request.set("commit_name", options.commitName)
        request.set("commit_description", options.commitDescription)
        try options.encoding.apply(to: &request)
        var passwords = options.passwords
        if let encryption = options.encryption {
            if let existing = passwords.defaultPassword, existing != encryption.password {
                throw ZARError(
                    code: .invalidRequest,
                    message: "the encryption password is also the default password for existing commits; "
                        + "put other passwords in passwords.commitPasswords")
            }
            passwords.defaultPassword = nil
            encryption.apply(to: &request)
        }
        passwords.apply(to: &request)
        options.filters.apply(to: &request)
        options.savedMetadata.apply(to: &request)
        request.set("include_special_files", options.includeSpecialFiles)
        request.set("strict", options.strict)
        request.set("verbose", options.verbose)
        return try ZARLibrary.execute("add_archive", request)["warnings"].strings()
    }

    /// Appends a commit that removes archive-relative `paths` (nothing is deleted from disk).
    ///
    /// Earlier commits keep the data, so you can still read the removed files
    /// at an earlier state, for example `archive.list(.upTo(1))`.
    ///
    /// - Parameter paths: Archive paths of the files or folders to remove.
    public func remove(_ paths: [String]) throws {
        var request = request()
        request.set("paths", paths)
        _ = try ZARLibrary.execute("remove_archive", request)
    }

    /// Merges the inclusive commit range `from`...`to` into one commit.
    ///
    /// Joining shrinks an archive whose intermediate history you no longer
    /// need. It also makes the individual states inside the range
    /// unreachable.
    ///
    /// The operation fails if a commit outside the range refers to data stored
    /// by a commit inside it. Use ``crossCommitReferences(passwords:)`` to see
    /// which commits depend on each other.
    ///
    /// - Parameters:
    ///   - from: The first commit to merge.
    ///   - to: The last commit to merge.
    ///   - encoding: Block size and compression level for the merged data.
    /// - Returns: Warnings reported while re-encoding.
    /// - Throws: ``ZARError`` if the range cannot be joined.
    @discardableResult
    public func join(from: CommitID, to: CommitID, encoding: EncodingOptions = .init()) throws -> [String] {
        var request = request()
        request.set("from_id", from.description)
        request.set("to_id", to.description)
        try encoding.apply(to: &request)
        return try ZARLibrary.execute("join_archive", request)["warnings"].strings()
    }

    /// Removes the last `commits` commits. The first commit cannot be removed.
    ///
    /// - Parameter commits: How many trailing commits to remove. It must be positive.
    /// - Throws: ``ZARError`` if `commits` is not positive, or if the operation
    ///   would remove the first commit.
    public func undo(commits: Int = 1) throws {
        guard commits > 0 else {
            throw ZARError(code: .invalidRequest, message: "commits must be positive")
        }
        var request = request()
        request.set("commits", commits)
        _ = try ZARLibrary.execute("undo_archive", request)
    }

    /// Encrypts the inclusive commit range `from`...`to` in physical commit order.
    ///
    /// The archive is rewritten in place unless you pass `output`.
    ///
    /// ```swift
    /// try archive.encryptCommits(from: 1, to: 3, newPassword: password, scope: .data)
    /// ```
    ///
    /// - Parameters:
    ///   - from: The first commit to encrypt.
    ///   - to: The last commit to encrypt.
    ///   - newPassword: The password for the transformed commits.
    ///   - algorithm: The encryption algorithm.
    ///   - scope: Which parts of each commit to encrypt.
    ///   - passwords: Current passwords for commits that are already encrypted.
    ///   - output: Write the result to another path instead of rewriting in place.
    ///   - strict: Fail instead of skipping encrypted commits without a current password.
    public func encryptCommits(
        from: CommitID, to: CommitID, newPassword: String,
        algorithm: EncryptionAlgorithm = .aes256GCM, scope: EncryptionScope = .headerAndData,
        passwords: PasswordSet = .none, output: String? = nil, strict: Bool = false
    ) throws {
        var request = request()
        request.set("from_id", from.description)
        request.set("to_id", to.description)
        request.set("new_password", newPassword)
        request.set("aead", algorithm.rawValue)
        request.set("encryption_scope", scope.rawValue)
        passwords.apply(to: &request)
        request.set("output", output)
        request.set("strict", strict)
        _ = try ZARLibrary.execute("encrypt_archive_commits", request)
    }

    /// Decrypts the inclusive commit range `from`...`to`.
    ///
    /// The archive is rewritten in place unless you pass `output`.
    ///
    /// - Parameters:
    ///   - from: The first commit to decrypt.
    ///   - to: The last commit to decrypt.
    ///   - passwords: The passwords that unlock the commits in the range.
    ///   - output: Write the result to another path instead of rewriting in place.
    ///   - strict: Fail instead of skipping encrypted commits without a password.
    public func decryptCommits(
        from: CommitID, to: CommitID, passwords: PasswordSet,
        output: String? = nil, strict: Bool = false
    ) throws {
        var request = request()
        request.set("from_id", from.description)
        request.set("to_id", to.description)
        passwords.apply(to: &request)
        request.set("output", output)
        request.set("strict", strict)
        _ = try ZARLibrary.execute("decrypt_archive_commits", request)
    }

    /// Edits the name and/or description of `commit` without changing commit IDs.
    ///
    /// Names contain 1-64 ASCII letters, digits, underscores or periods;
    /// descriptions contain at most 8 lines of up to 128 characters.
    ///
    /// ```swift
    /// try archive.updateCommitDetails(2, name: "release.2", description: .remove)
    /// ```
    ///
    /// - Parameters:
    ///   - commit: The commit to edit.
    ///   - name: The new name, ``CommitFieldUpdate/remove`` to delete it, or ``CommitFieldUpdate/unchanged``.
    ///   - description: The new description, ``CommitFieldUpdate/remove`` to delete it, or ``CommitFieldUpdate/unchanged``.
    ///   - passwords: Passwords that unlock the commit if its header is encrypted.
    /// - Throws: ``ZARError`` if both `name` and `description` are ``CommitFieldUpdate/unchanged``.
    public func updateCommitDetails(
        _ commit: CommitID, name: CommitFieldUpdate = .unchanged,
        description: CommitFieldUpdate = .unchanged, passwords: PasswordSet = .none
    ) throws {
        guard name != .unchanged || description != .unchanged else {
            throw ZARError(code: .invalidRequest, message: "update the name, the description, or both")
        }
        var request = request()
        request.set("commit", commit.description)
        name.apply("name", to: &request)
        description.apply("description", to: &request)
        passwords.apply(to: &request)
        _ = try ZARLibrary.execute("update_commit_details", request)
    }

    // MARK: Custom metadata

    /// Reads the archive-level custom key/value metadata.
    ///
    /// - Returns: The stored values keyed by name, or an empty dictionary if
    ///   none were set.
    public func customMetadata() throws -> [String: MetadataValue] {
        var result: [String: MetadataValue] = [:]
        for (key, value) in try ZARLibrary.execute("read_custom_metadata", request()).object() {
            result[key] = try MetadataValue(json: value)
        }
        return result
    }

    /// Sets and removes custom metadata keys by appending a commit without file
    /// changes. Requires an unencrypted archive.
    ///
    /// ```swift
    /// try archive.updateCustomMetadata(set: ["project": "example", "revision": 3])
    /// try archive.updateCustomMetadata(remove: ["revision"])
    /// ```
    ///
    /// - Parameters:
    ///   - values: Keys to set, with their values.
    ///   - keys: Keys to remove.
    public func updateCustomMetadata(set values: [String: MetadataValue] = [:], remove keys: [String] = []) throws {
        var request = request()
        let members = values.sorted { $0.key < $1.key }.map { ($0.key, $0.value.json) }
        request.set("set", .object(members))
        request.set("remove", keys)
        _ = try ZARLibrary.execute("update_custom_metadata", request)
    }

    // MARK: Reading

    /// Verifies every commit and block.
    ///
    /// Use it to confirm that a backup is intact before you rely on it. The
    /// check reads the whole archive, so it takes time proportional to the
    /// archive's size.
    ///
    /// ```swift
    /// let report = try archive.check()
    /// print("\(report.checkedBlocks) blocks verified in \(report.commits) commits")
    /// ```
    ///
    /// > Important: Blocks of encrypted commits are verified only when you
    /// > supply their password. Without it the check still succeeds, but
    /// > ``CheckReport/checkedBlocks`` does not count those blocks.
    ///
    /// - Parameters:
    ///   - recover: Repair a damaged archive tail where possible.
    ///   - passwords: Passwords for encrypted commits.
    /// - Returns: A report on the verified commits and blocks.
    /// - Throws: ``ZARError`` if damage is found that cannot be repaired.
    public func check(recover: Bool = false, passwords: PasswordSet = .none) throws -> CheckReport {
        var request = request()
        request.set("recover", recover)
        passwords.apply(to: &request)
        return try CheckReport(json: ZARLibrary.execute("check_archive", request))
    }

    /// Describes every commit.
    ///
    /// ```swift
    /// for commit in try archive.info() {
    ///     print(commit.id, commit.name ?? "-", commit.size)
    /// }
    /// ```
    ///
    /// - Parameters:
    ///   - verbose: Add per-commit file statistics in ``CommitInfo/details``.
    ///   - passwords: Passwords for commits with encrypted headers. Without
    ///     them, the properties that need the header are `nil`.
    /// - Returns: One ``CommitInfo`` per commit, in commit order.
    public func info(verbose: Bool = false, passwords: PasswordSet = .none) throws -> [CommitInfo] {
        var request = request()
        request.set("verbose", verbose)
        passwords.apply(to: &request)
        return try ZARLibrary.execute("info_archive", request).array().map(CommitInfo.init(json:))
    }

    /// Lists files whose content is stored in an earlier commit. Requires
    /// passwords for all encrypted headers.
    ///
    /// - Parameter passwords: Passwords for encrypted commits.
    /// - Returns: One ``CrossCommitReference`` per referencing file.
    public func crossCommitReferences(passwords: PasswordSet = .none) throws -> [CrossCommitReference] {
        var request = request()
        passwords.apply(to: &request)
        return try ZARLibrary.execute("cross_commit_references", request).array().map(CrossCommitReference.init(json:))
    }

    /// Lists the entries of the selected state. Commits whose encrypted
    /// headers cannot be unlocked are skipped, so the result can be partial.
    ///
    /// ```swift
    /// let latest = try archive.list()
    /// let atFirstCommit = try archive.list(.upTo(1))
    /// ```
    ///
    /// - Parameters:
    ///   - selection: The commits to apply. The default lists the latest state.
    ///   - passwords: Passwords for commits with encrypted headers.
    /// - Returns: Files, folders, links and special files, with their archive paths.
    public func list(_ selection: CommitSelection = .all, passwords: PasswordSet = .none) throws -> [ArchiveEntry] {
        var request = request()
        selection.apply(to: &request)
        passwords.apply(to: &request)
        return try ZARLibrary.execute("list_archive", request).array().map(ArchiveEntry.init(json:))
    }

    /// Compares the complete snapshots at `from` and `to`. Equal IDs compare a
    /// commit with its predecessor.
    ///
    /// ```swift
    /// let diff = try archive.diff(from: 1, to: 2)
    /// let whatCommit3Changed = try archive.diff(from: 3, to: 3)
    /// ```
    ///
    /// - Parameters:
    ///   - from: The commit of the first snapshot.
    ///   - to: The commit of the second snapshot.
    ///   - passwords: Passwords for encrypted commits.
    /// - Returns: The entries that were added, removed or changed.
    public func diff(from: CommitID, to: CommitID, passwords: PasswordSet = .none) throws -> ArchiveDiff {
        var request = request()
        request.set("start", from.description)
        request.set("end", to.description)
        passwords.apply(to: &request)
        return try ArchiveDiff(json: ZARLibrary.execute("diff_archive", request))
    }

    /// Searches regular files for a line-based regular expression.
    ///
    /// ```swift
    /// for file in try archive.grep("(?i)TODO|FIXME", files: "*.swift", before: 1, after: 1) {
    ///     for line in file.lines where line.isMatch {
    ///         print("\(file.path):\(line.lineNumber): \(line.text)")
    ///     }
    /// }
    /// ```
    ///
    /// - Parameters:
    ///   - pattern: A `fancy_regex` byte regex; supports lookaround and
    ///     backreferences, and `(?i)` for case-insensitive matching.
    ///   - fileFilter: A case-sensitive glob over archive paths; `"*"` selects every file.
    ///   - before: Context lines before each match.
    ///   - after: Context lines after each match.
    ///   - commit: Search the state at this commit instead of the latest.
    ///   - passwords: Passwords for encrypted commits.
    /// - Returns: Results ordered by path; files without matches are omitted.
    /// - Throws: ``ZARError`` if `before` or `after` is negative or the pattern is invalid.
    public func grep(
        _ pattern: String, files fileFilter: String = "*", before: Int = 0, after: Int = 0,
        at commit: CommitID? = nil, passwords: PasswordSet = .none
    ) throws -> [GrepResult] {
        guard before >= 0, after >= 0 else {
            throw ZARError(code: .invalidRequest, message: "context line counts must not be negative")
        }
        var request = request()
        request.set("file_filter", fileFilter)
        request.set("pattern", pattern)
        request.set("before", before)
        request.set("after", after)
        request.set("to", commit?.description)
        passwords.apply(to: &request)
        return try ZARLibrary.execute("grep_archive", request).array().map(GrepResult.init(json:))
    }

    /// Extracts the selected state into `destination`.
    ///
    /// By default this restores the latest state and fails if a destination
    /// file already exists. Set ``ExtractOptions/dryRun`` to see what would be
    /// written, and ``ExtractOptions/selection`` to restore an earlier state.
    ///
    /// ```swift
    /// let result = try archive.extract(
    ///     to: "restored",
    ///     options: ExtractOptions(selection: .upTo(1), existing: .overwrite))
    /// print("restored \(result.entries.count) files")
    /// ```
    ///
    /// - Parameters:
    ///   - destination: The directory to extract into. It is created if needed.
    ///   - options: The commits to restore, filters and conflict policies.
    /// - Returns: The directories and files that were written, or planned for a dry run.
    @discardableResult
    public func extract(to destination: String, options: ExtractOptions = .init()) throws -> ExtractionResult {
        var request = request()
        request.set("destination", destination)
        options.selection.apply(to: &request)
        options.passwords.apply(to: &request)
        options.filters.apply(to: &request)
        request.set("collision", options.collision.rawValue)
        request.set("existing", options.existing.rawValue)
        request.set("restore_metadata", options.restoreMetadata)
        request.set("restore_symlinks", options.restoreSymlinks)
        request.set("restore_devices", options.restoreDevices)
        request.set("strip_top_level", options.stripTopLevel)
        request.set("dry_run", options.dryRun)
        return try ExtractionResult(json: ZARLibrary.execute("extract_archive", request))
    }

    /// Extracts regular files into memory, keyed by archive path.
    ///
    /// czarlib transfers content as JSON, so this is meant for small files; use
    /// ``extractFile(_:to:passwords:at:)`` to stream large files.
    ///
    /// ```swift
    /// let small = try archive.extractToMemory(
    ///     options: MemoryExtractOptions(filters: PathFilters(includeFiles: ["*.json"]), sizeLimit: 4096))
    /// ```
    ///
    /// - Parameter options: The commits to read, filters, and an offset and
    ///   size limit that apply to every file.
    /// - Returns: The bytes of each file, keyed by archive path.
    public func extractToMemory(options: MemoryExtractOptions = .init()) throws -> [String: [UInt8]] {
        var request = request()
        options.selection.apply(to: &request)
        options.passwords.apply(to: &request)
        options.filters.apply(to: &request)
        request.set("offset", options.offset)
        if let sizeLimit = options.sizeLimit { request.set("size_limit", sizeLimit) }
        var files: [String: [UInt8]] = [:]
        for (path, content) in try ZARLibrary.execute("extract_archive_to_memory", request).object() {
            files[path] = try content.bytes()
        }
        return files
    }

    /// Reads the content of one regular file into memory.
    ///
    /// ```swift
    /// let readme = try archive.contents(of: "README.md")
    /// let original = try archive.contents(of: "README.md", at: 1)
    /// ```
    ///
    /// - Parameters:
    ///   - path: The archive path of the file.
    ///   - commit: Read the file as it was at this commit. By default the
    ///     latest version is returned.
    ///   - passwords: Passwords for encrypted commits.
    /// - Returns: The file's bytes.
    public func contents(of path: String, at commit: CommitID? = nil, passwords: PasswordSet = .none) throws -> [UInt8] {
        let output = ZARMemoryStream()
        let archive = try ZARFileStream(readingFrom: self.path)
        try ZARArchive.extractFile(path, from: archive, to: output, passwords: passwords, at: commit)
        return output.bytes
    }
}
