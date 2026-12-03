import CZarLib

/// Origin of a ``ZARSeekable/seek(offset:from:)`` request.
public enum SeekOrigin: Int32, Sendable, Hashable {
    case start = 0
    case current = 1
    case end = 2
}

/// A byte source used by the streaming operations.
public protocol ZARReadable: AnyObject {
    /// Reads up to `buffer.count` bytes into `buffer` and returns the number
    /// read. Short reads are allowed; `0` means end of stream.
    func read(into buffer: UnsafeMutableRawBufferPointer) throws -> Int
}

/// A byte sink used by the streaming operations.
public protocol ZARWritable: AnyObject {
    /// Writes up to `buffer.count` bytes and returns the number written.
    /// Short writes are allowed, but writing zero bytes fails the operation.
    func write(_ buffer: UnsafeRawBufferPointer) throws -> Int
}

/// A stream with a movable position.
public protocol ZARSeekable: AnyObject {
    /// Moves the position and returns the new absolute offset.
    func seek(offset: Int64, from origin: SeekOrigin) throws -> UInt64
}

/// A named input for ``ZARArchive/create(writingTo:inputs:encoding:encryption:)``.
public struct ZARStreamInput {
    /// The UTF-8 archive path of the entry.
    public var path: String
    public var reader: any ZARReadable

    public init(path: String, reader: any ZARReadable) {
        self.path = path
        self.reader = reader
    }
}

extension ZARArchive {
    /// Writes a new single-commit archive into `archive` from named readers.
    ///
    /// The archive stream must be empty, writable, and seekable. Inputs are
    /// read to the end. Streaming creation does not deduplicate content or
    /// record filesystem metadata, and automatic block sizing (`0`) is not
    /// supported. On failure the archive may contain partial data; callers own
    /// and must flush and close their streams.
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
    /// - Returns: The number of bytes written.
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
