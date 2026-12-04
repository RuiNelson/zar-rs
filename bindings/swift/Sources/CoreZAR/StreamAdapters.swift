import Foundation

/// An in-memory, growable byte stream that can be read, written, and seeked.
///
/// `ZARMemoryStream` is the quickest way to try the streaming operations, and
/// the natural choice when archives live in memory, for example when they come
/// from or go to a network request or a database column.
///
/// ```swift
/// let archive = ZARMemoryStream()
/// try ZARArchive.create(writingTo: archive, inputs: [
///     ZARStreamInput(path: "hello.txt", reader: ZARMemoryStream(Array("hello".utf8))),
/// ])
/// archive.position = 0
/// let output = ZARMemoryStream()
/// try ZARArchive.extractFile("hello.txt", from: archive, to: output)
/// print(String(decoding: output.bytes, as: UTF8.self))   // hello
/// ```
///
/// After writing, the stream's ``position`` is at the end. Reset it to `0`
/// before you hand the stream to an operation that reads it.
///
/// Instances are not thread-safe.
///
/// ## Topics
///
/// ### Creating a stream
///
/// - ``init(_:)-([UInt8])``
/// - ``init(_:)-(Data)``
///
/// ### Inspecting the content
///
/// - ``bytes``
/// - ``data``
/// - ``position``
///
/// ### Reading, writing and seeking
///
/// - ``read(into:)``
/// - ``write(_:)``
/// - ``seek(offset:from:)``
public final class ZARMemoryStream: ZARReadable, ZARWritable, ZARSeekable {
    /// The stream content.
    public private(set) var bytes: [UInt8]
    /// The current read/write offset, at most `bytes.count`.
    ///
    /// Assigning a value outside `0...bytes.count` clamps it to that range.
    public var position: Int {
        didSet { position = min(max(position, 0), bytes.count) }
    }

    /// Creates a stream positioned at the start of `bytes`.
    ///
    /// - Parameter bytes: The initial content. The default is an empty stream.
    public init(_ bytes: [UInt8] = []) {
        self.bytes = bytes
        position = 0
    }

    /// Creates a stream positioned at the start of `data`.
    ///
    /// - Parameter data: The initial content.
    public convenience init(_ data: Data) {
        self.init([UInt8](data))
    }

    /// The stream content as `Data`.
    public var data: Data { Data(bytes) }

    /// Reads up to `buffer.count` bytes from the current position.
    ///
    /// - Returns: The number of bytes read, or `0` at the end of the stream.
    public func read(into buffer: UnsafeMutableRawBufferPointer) throws -> Int {
        let count = min(buffer.count, bytes.count - position)
        guard count > 0 else { return 0 }
        bytes.withUnsafeBytes { source in
            buffer.copyMemory(from: UnsafeRawBufferPointer(rebasing: source[position..<position + count]))
        }
        position += count
        return count
    }

    /// Writes `buffer` at the current position, overwriting existing bytes and
    /// extending the stream when it reaches the end.
    ///
    /// - Returns: The number of bytes written, which is always `buffer.count`.
    public func write(_ buffer: UnsafeRawBufferPointer) throws -> Int {
        let overlap = min(buffer.count, bytes.count - position)
        if overlap > 0 {
            bytes.replaceSubrange(position..<position + overlap, with: buffer.prefix(overlap))
        }
        bytes.append(contentsOf: buffer.dropFirst(overlap))
        position += buffer.count
        return buffer.count
    }

    /// Moves the position.
    ///
    /// Seeking past the end grows the stream and fills the gap with zeros.
    ///
    /// - Throws: ``ZARError`` if the target offset is negative or out of range.
    /// - Returns: The new position.
    public func seek(offset: Int64, from origin: SeekOrigin) throws -> UInt64 {
        let base: Int64
        switch origin {
        case .start: base = 0
        case .current: base = Int64(position)
        case .end: base = Int64(bytes.count)
        }
        let (target, overflow) = base.addingReportingOverflow(offset)
        guard !overflow, target >= 0, let newPosition = Int(exactly: target) else {
            throw ZARError(code: .invalidRequest, message: "seek to a negative or out-of-range offset")
        }
        if newPosition > bytes.count {
            bytes.append(contentsOf: repeatElement(0, count: newPosition - bytes.count))
        }
        position = newPosition
        return UInt64(newPosition)
    }
}

/// A file opened for streaming archive operations, backed by `FileHandle`.
///
/// Use `ZARFileStream` to read an archive from disk with
/// ``ZARArchive/extractFile(_:from:to:passwords:at:)``, or as the output for a
/// large file:
///
/// ```swift
/// let output = try ZARFileStream(creatingAt: "restored.bin")
/// try archive.extractFile("data.bin", to: output)
/// try output.close()
/// ```
///
/// The file is closed when the stream is deallocated or ``close()`` is called.
/// Call ``close()`` yourself when you need to know that the final flush
/// succeeded, because errors thrown while deallocating are discarded.
///
/// ## Topics
///
/// ### Opening a file
///
/// - ``init(readingFrom:)``
/// - ``init(creatingAt:)``
/// - ``init(handle:)``
///
/// ### Closing the file
///
/// - ``close()``
///
/// ### Reading, writing and seeking
///
/// - ``handle``
/// - ``read(into:)``
/// - ``write(_:)``
/// - ``seek(offset:from:)``
public final class ZARFileStream: ZARReadable, ZARWritable, ZARSeekable {
    /// The underlying file handle.
    public let handle: FileHandle
    private var isClosed = false

    /// Opens an existing file for reading.
    ///
    /// - Parameter path: The path of the file.
    /// - Throws: ``ZARError`` if the file cannot be opened.
    public init(readingFrom path: String) throws {
        guard let handle = FileHandle(forReadingAtPath: path) else {
            throw ZARError(code: .invalidRequest, message: "cannot open '\(path)' for reading")
        }
        self.handle = handle
    }

    /// Creates (or truncates) a file and opens it for reading and writing.
    ///
    /// - Parameter path: The path of the file.
    /// - Throws: ``ZARError`` if the file cannot be created.
    public init(creatingAt path: String) throws {
        guard FileManager.default.createFile(atPath: path, contents: nil),
            let handle = FileHandle(forUpdatingAtPath: path)
        else {
            throw ZARError(code: .invalidRequest, message: "cannot create '\(path)'")
        }
        self.handle = handle
    }

    /// Wraps an open handle. The stream closes it when deallocated.
    ///
    /// - Parameter handle: A handle opened for the access that the stream
    ///   will be used for.
    public init(handle: FileHandle) {
        self.handle = handle
    }

    deinit {
        try? close()
    }

    /// Flushes and closes the file.
    ///
    /// Calling `close()` more than once has no effect.
    public func close() throws {
        guard !isClosed else { return }
        isClosed = true
        try handle.close()
    }

    /// Reads up to `buffer.count` bytes from the current position.
    ///
    /// - Returns: The number of bytes read, or `0` at the end of the file.
    public func read(into buffer: UnsafeMutableRawBufferPointer) throws -> Int {
        guard let data = try handle.read(upToCount: buffer.count), !data.isEmpty else { return 0 }
        return data.copyBytes(to: buffer)
    }

    /// Writes `buffer` at the current position.
    ///
    /// - Returns: The number of bytes written, which is always `buffer.count`.
    public func write(_ buffer: UnsafeRawBufferPointer) throws -> Int {
        try handle.write(contentsOf: Data(buffer))
        return buffer.count
    }

    /// Moves the file offset.
    ///
    /// - Throws: ``ZARError`` if the target offset is negative or out of range.
    /// - Returns: The new offset from the start of the file.
    public func seek(offset: Int64, from origin: SeekOrigin) throws -> UInt64 {
        let base: Int64
        switch origin {
        case .start: base = 0
        case .current: base = Int64(try handle.offset())
        case .end: base = Int64(try handle.seekToEnd())
        }
        let (target, overflow) = base.addingReportingOverflow(offset)
        guard !overflow, target >= 0 else {
            throw ZARError(code: .invalidRequest, message: "seek to a negative or out-of-range offset")
        }
        try handle.seek(toOffset: UInt64(target))
        return UInt64(target)
    }
}

// MARK: - Foundation conveniences

extension ZARArchive {
    /// Creates a value for a file URL.
    ///
    /// - Parameter url: A file URL. Only its path is used.
    public init(url: URL) {
        self.init(path: url.path)
    }

    /// The archive location as a file URL.
    public var url: URL { URL(fileURLWithPath: path) }

    /// Creates the archive with a first commit containing the files at `urls`.
    ///
    /// This is the `URL` form of ``create(from:options:)-([String],_)``; see it for details.
    ///
    /// - Parameters:
    ///   - urls: The files and folders to store.
    ///   - options: Commit name, compression, encryption and filters.
    /// - Returns: A report with the block size used and any warnings.
    @discardableResult
    public func create(from urls: [URL], options: CreateOptions = .init()) throws -> CreateReport {
        try create(from: urls.map(\.path), options: options)
    }

    /// Appends a commit containing the files at `urls`.
    ///
    /// This is the `URL` form of ``add(_:options:)-([String],_)``; see it for details.
    ///
    /// - Parameters:
    ///   - urls: The files and folders to store.
    ///   - options: Commit name, compression, encryption and filters.
    /// - Returns: Warnings about skipped inputs.
    @discardableResult
    public func add(_ urls: [URL], options: AddOptions = .init()) throws -> [String] {
        try add(urls.map(\.path), options: options)
    }

    /// Extracts the selected state into the directory at `url`.
    ///
    /// This is the `URL` form of ``extract(to:options:)-(String,_)``; see it for details.
    ///
    /// - Parameters:
    ///   - url: The destination directory.
    ///   - options: Which commits to restore, and how to treat existing files.
    /// - Returns: The directories and files that were written.
    @discardableResult
    public func extract(to url: URL, options: ExtractOptions = .init()) throws -> ExtractionResult {
        try extract(to: url.path, options: options)
    }

    /// Reads the content of one regular file as `Data`.
    ///
    /// - Parameters:
    ///   - path: The archive path of the file.
    ///   - commit: Read the file as it was at this commit. By default the
    ///     latest version is returned.
    ///   - passwords: Passwords for encrypted commits.
    public func data(of path: String, at commit: CommitID? = nil, passwords: PasswordSet = .none) throws -> Data {
        Data(try contents(of: path, at: commit, passwords: passwords))
    }
}
