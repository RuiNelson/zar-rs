import CZarLib

/// The origin of a ``ZARSeekable/seek(offset:from:)`` request.
public enum SeekOrigin: Int32, Sendable, Hashable {
    /// Offsets count from the beginning of the stream.
    case start = 0
    /// Offsets count from the current position and may be negative.
    case current = 1
    /// Offsets count from the end of the stream and are usually negative.
    case end = 2
}

/// A byte source used by the streaming operations.
///
/// Conform a class to `ZARReadable` to feed data to
/// ``ZARArchive/create(writingTo:inputs:encoding:encryption:)``, or to let
/// ``ZARArchive/extractFile(_:from:to:passwords:at:)``
/// read an archive that does not live on disk. CoreZAR provides two ready-made
/// implementations: ``ZARMemoryStream`` and ``ZARFileStream``.
///
/// The protocol is class-bound because a stream carries state, and CoreZAR
/// keeps a reference to it for the duration of one call. Methods are called
/// synchronously, on the thread that runs the operation.
public protocol ZARReadable: AnyObject {
    /// Reads up to `buffer.count` bytes into `buffer` and returns the number
    /// read. Short reads are allowed; `0` means end of stream.
    ///
    /// - Parameter buffer: The memory to fill. It is valid only during this call.
    /// - Returns: The number of bytes stored in `buffer`, from `0` to `buffer.count`.
    func read(into buffer: UnsafeMutableRawBufferPointer) throws -> Int
}

/// A byte sink used by the streaming operations.
///
/// Conform a class to `ZARWritable` to receive an archive from
/// ``ZARArchive/create(writingTo:inputs:encoding:encryption:)`` or the content
/// of a file from ``ZARArchive/extractFile(_:to:passwords:at:)``. A writable
/// that is also ``ZARSeekable`` can hold the archive itself.
public protocol ZARWritable: AnyObject {
    /// Writes up to `buffer.count` bytes and returns the number written.
    /// Short writes are allowed, but writing zero bytes fails the operation.
    ///
    /// - Parameter buffer: The bytes to write. They are valid only during this call.
    /// - Returns: The number of bytes consumed, from `1` to `buffer.count`.
    func write(_ buffer: UnsafeRawBufferPointer) throws -> Int
}

/// A stream with a movable position.
///
/// Reading an archive requires random access, because ZAR keeps its table of
/// contents at the end of the file. That is why the archive side of every
/// streaming call must be both ``ZARReadable`` or ``ZARWritable`` *and*
/// `ZARSeekable`.
public protocol ZARSeekable: AnyObject {
    /// Moves the position and returns the new absolute offset.
    ///
    /// - Parameters:
    ///   - offset: The distance to move, relative to `origin`.
    ///   - origin: The point `offset` is measured from.
    /// - Returns: The new offset from the start of the stream.
    func seek(offset: Int64, from origin: SeekOrigin) throws -> UInt64
}

/// A named input for ``ZARArchive/create(writingTo:inputs:encoding:encryption:)``.
///
/// Each input becomes one regular file in the archive. The reader is consumed
/// until it reports end of stream.
public struct ZARStreamInput {
    /// The UTF-8 archive path of the entry.
    public var path: String
    /// The source of the file's content.
    public var reader: any ZARReadable

    /// Creates an input.
    ///
    /// - Parameters:
    ///   - path: The path of the file inside the archive, using `/` separators.
    ///   - reader: The source of the file's content.
    public init(path: String, reader: any ZARReadable) {
        self.path = path
        self.reader = reader
    }
}

extension ZARArchive {
    /// Writes a new single-commit archive into `archive` from named readers.
    ///
    /// Use this when the archive should not touch the file system: build it in
    /// memory with ``ZARMemoryStream``, or write it to a socket-backed stream of
    /// your own.
    ///
    /// ```swift
    /// let buffer = ZARMemoryStream()
    /// try ZARArchive.create(
    ///     writingTo: buffer,
    ///     inputs: [ZARStreamInput(path: "hello.txt", reader: ZARMemoryStream(Array("hello".utf8)))])
    /// ```
    ///
    /// The archive stream must be empty, writable, and seekable. Inputs are
    /// read to the end. Streaming creation does not deduplicate content or
    /// record filesystem metadata, and automatic block sizing (`0`) is not
    /// supported. On failure the archive may contain partial data; callers own
    /// and must flush and close their streams.
    ///
    /// - Parameters:
    ///   - archive: The empty stream that receives the archive.
    ///   - inputs: The files to store, each with its archive path and reader.
    ///   - encoding: Block size and compression level. The block size must be
    ///     between 64 KiB and 32 MiB.
    ///   - encryption: Encrypts the commit with a password when set.
    /// - Throws: ``ZARError``, or ``ZARStreamError`` if one of the streams throws.
    public static func create(
        writingTo archive: some ZARWritable & ZARSeekable,
        inputs: [ZARStreamInput],
        encoding: EncodingOptions = .init(),
        encryption: Encryption? = nil
    ) throws {
        var options = JSONObjectBuilder()
        try encoding.apply(to: &options)
        encryption?.apply(to: &options)
        let archiveContext = StreamContext(writer: archive, seeker: archive)
        let inputContexts = inputs.map { StreamContext(reader: $0.reader) }
        let paths = try inputs.map { try CStringStorage($0.path, name: "input path") }

        try withStreams([archiveContext] + inputContexts, keeping: paths) {
            var archiveStream = archiveContext.stream()
            var cInputs = zip(paths, inputContexts).map { path, context in
                czarlib_stream_input(path: path.pointer, stream: context.stream())
            }
            return try withOptions(options) { optionsPointer, error in
                cInputs.withUnsafeMutableBufferPointer { buffer in
                    czarlib_create_archive_from_readers(
                        &archiveStream, buffer.baseAddress, buffer.count, optionsPointer, error)
                }
            }
        }
    }

    /// Extracts one regular file from a seekable archive stream into `output`.
    ///
    /// This is the streaming counterpart of ``extractFile(_:to:passwords:at:)``
    /// for archives that are not on disk, such as one held in a
    /// ``ZARMemoryStream``. The stream must be positioned at offset zero.
    ///
    /// - Parameters:
    ///   - path: The archive path of the file, such as `"docs/readme.txt"`.
    ///   - archive: The stream that holds the archive.
    ///   - output: The sink that receives the file's content.
    ///   - passwords: Passwords for encrypted commits.
    ///   - commit: Read the file as it was at this commit. By default the
    ///     latest version is extracted.
    /// - Returns: The number of bytes written to `output`.
    /// - Throws: ``ZARError``, or ``ZARStreamError`` if one of the streams throws.
    @discardableResult
    public static func extractFile(
        _ path: String,
        from archive: some ZARReadable & ZARSeekable,
        to output: some ZARWritable,
        passwords: PasswordSet = .none,
        at commit: CommitID? = nil
    ) throws -> UInt64 {
        var options = JSONObjectBuilder()
        passwords.apply(to: &options)
        options.set("to", commit?.description)
        let archiveContext = StreamContext(reader: archive, seeker: archive)
        let outputContext = StreamContext(writer: output)
        let cPath = try CStringStorage(path, name: "archive path")
        var written: UInt64 = 0

        try withStreams([archiveContext, outputContext], keeping: [cPath]) {
            var archiveStream = archiveContext.stream()
            var outputStream = outputContext.stream()
            return try withOptions(options) { optionsPointer, error in
                czarlib_extract_single_file_to_writer(
                    &archiveStream, cPath.pointer, &outputStream, optionsPointer, &written, error)
            }
        }
        return written
    }

    /// Extracts one regular file from this archive into `output`.
    ///
    /// Unlike ``extract(to:options:)-(String,_)``, this streams the content in
    /// blocks and never holds the whole file in memory, so it is the right
    /// choice for large files.
    ///
    /// ```swift
    /// let output = try ZARFileStream(creatingAt: "movie.mov")
    /// let bytes = try archive.extractFile("media/movie.mov", to: output)
    /// try output.close()
    /// ```
    ///
    /// - Parameters:
    ///   - path: The archive path of the file.
    ///   - output: The sink that receives the file's content. You own it and
    ///     must close it.
    ///   - passwords: Passwords for encrypted commits.
    ///   - commit: Read the file as it was at this commit. By default the
    ///     latest version is extracted.
    /// - Returns: The number of bytes written to `output`.
    @discardableResult
    public func extractFile(
        _ path: String, to output: some ZARWritable, passwords: PasswordSet = .none, at commit: CommitID? = nil
    ) throws -> UInt64 {
        let archive = try ZARFileStream(readingFrom: self.path)
        return try ZARArchive.extractFile(path, from: archive, to: output, passwords: passwords, at: commit)
    }
}

// MARK: - Callback plumbing

/// Holds a Swift stream for the duration of a call and records the first
/// error thrown by one of its callbacks.
private final class StreamContext {
    let reader: (any ZARReadable)?
    let writer: (any ZARWritable)?
    let seeker: (any ZARSeekable)?
    var error: (any Error)?

    init(reader: (any ZARReadable)? = nil, writer: (any ZARWritable)? = nil, seeker: (any ZARSeekable)? = nil) {
        self.reader = reader
        self.writer = writer
        self.seeker = seeker
    }

    /// The C view of this context. Valid while the context is alive.
    func stream() -> czarlib_stream {
        czarlib_stream(
            context: Unmanaged.passUnretained(self).toOpaque(),
            read: reader == nil ? nil : streamRead,
            write: writer == nil ? nil : streamWrite,
            seek: seeker == nil ? nil : streamSeek)
    }

    static func from(_ pointer: UnsafeMutableRawPointer?) -> StreamContext {
        Unmanaged<StreamContext>.fromOpaque(pointer!).takeUnretainedValue()
    }
}

private let streamRead: czarlib_read_callback = { context, buffer, capacity, count in
    let state = StreamContext.from(context)
    count?.pointee = 0
    do {
        let read = try state.reader!.read(into: UnsafeMutableRawBufferPointer(start: buffer, count: capacity))
        guard read >= 0, read <= capacity else {
            throw ZARError(code: .invalidResponse, message: "read returned \(read) for a \(capacity)-byte buffer")
        }
        count?.pointee = read
        return 0
    } catch {
        state.error = state.error ?? error
        return 1
    }
}

private let streamWrite: czarlib_write_callback = { context, buffer, length, count in
    let state = StreamContext.from(context)
    count?.pointee = 0
    do {
        let written = try state.writer!.write(UnsafeRawBufferPointer(start: buffer, count: length))
        guard written >= 0, written <= length else {
            throw ZARError(code: .invalidResponse, message: "write returned \(written) for \(length) bytes")
        }
        count?.pointee = written
        return 0
    } catch {
        state.error = state.error ?? error
        return 1
    }
}

private let streamSeek: czarlib_seek_callback = { context, origin, offset, position in
    let state = StreamContext.from(context)
    do {
        guard let origin = SeekOrigin(rawValue: origin) else {
            throw ZARError(code: .invalidArgument, message: "invalid seek origin \(origin)")
        }
        position?.pointee = try state.seeker!.seek(offset: offset, from: origin)
        return 0
    } catch {
        state.error = state.error ?? error
        return 1
    }
}

/// Keeps the contexts alive while `body` runs and converts a failure into the
/// most useful error: the Swift error thrown by a callback when there is one.
private func withStreams(
    _ contexts: [StreamContext], keeping strings: [CStringStorage], _ body: () throws -> Void
) throws {
    do {
        try withExtendedLifetime((contexts, strings), body)
    } catch let error as ZARError {
        if let underlying = contexts.lazy.compactMap(\.error).first {
            throw ZARStreamError(underlying: underlying, message: error.message)
        }
        throw error
    }
}

/// Serializes streaming options, passes them as a C string with an error slot,
/// and converts a nonzero status into a ``ZARError``.
private func withOptions(
    _ options: JSONObjectBuilder,
    _ call: (UnsafePointer<CChar>, UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>) -> Int32
) throws {
    var bytes = try options.value.serialized()
    bytes.append(0)
    defer { secureZero(&bytes) }
    var message: UnsafeMutablePointer<CChar>?
    defer { czarlib_string_free(message) }
    let status = bytes.withUnsafeBufferPointer { buffer in
        buffer.withMemoryRebound(to: CChar.self) { call($0.baseAddress!, &message) }
    }
    guard status == 0 else {
        throw ZARError.status(status, message: message.map { String(cString: $0) })
    }
}

/// An owned, NUL-terminated copy of a Swift string.
private final class CStringStorage {
    let pointer: UnsafeMutablePointer<CChar>

    init(_ string: String, name: String) throws {
        let utf8 = Array(string.utf8)
        guard !utf8.contains(0) else {
            throw ZARError(code: .invalidRequest, message: "\(name) must not contain NUL")
        }
        pointer = .allocate(capacity: utf8.count + 1)
        for (index, byte) in utf8.enumerated() {
            pointer[index] = CChar(bitPattern: byte)
        }
        pointer[utf8.count] = 0
    }

    deinit {
        pointer.deallocate()
    }
}
