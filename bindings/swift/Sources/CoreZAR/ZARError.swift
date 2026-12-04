/// An error reported by czarlib or by the CoreZAR wrapper.
///
/// Every failing operation in CoreZAR throws a `ZARError`, with one exception:
/// when a stream that you supplied throws, the operation throws a
/// ``ZARStreamError`` that carries your error.
///
/// Switch on ``code`` to decide how to react, and show ``message`` to people:
/// for failures that originate in zarlib it is a complete sentence that names
/// the file or commit involved.
///
/// ```swift
/// do {
///     try archive.extract(to: "restored")
/// } catch let error as ZARError where error.code == .operationFailed {
///     print("Could not restore: \(error.message)")
/// } catch {
///     throw error
/// }
/// ```
///
/// ## Topics
///
/// ### Understanding a failure
///
/// - ``code``
/// - ``message``
/// - ``description``
/// - ``Code``
///
/// ### Creating an error
///
/// - ``init(code:message:)``
public struct ZARError: Error, Sendable, Hashable, CustomStringConvertible {
    /// The category of a ``ZARError``.
    ///
    /// Positive values mirror the status codes of the C interface. Negative
    /// values are produced by CoreZAR itself.
    public enum Code: Int32, Sendable, Hashable {
        /// The archive operation or the request was rejected by zarlib (C status 1).
        ///
        /// This is the code you will see most often: a missing archive, a wrong
        /// password, a damaged block, an invalid commit name, or a file that
        /// already exists.
        case operationFailed = 1
        /// czarlib rejected a pointer, callback, or allocation (C status 2).
        case invalidArgument = 2
        /// czarlib caught a Rust panic (C status 3).
        ///
        /// This indicates a bug in zarlib. Please report it.
        case internalPanic = 3
        /// CoreZAR rejected an argument before calling czarlib.
        ///
        /// For example, a negative block size or a path that contains a NUL
        /// character.
        case invalidRequest = -1
        /// czarlib returned a response that CoreZAR could not interpret.
        case invalidResponse = -2
        /// czarlib returned a status code unknown to this version of CoreZAR.
        case unknown = -3
    }

    /// The category of the failure.
    public let code: Code
    /// A human-readable description, normally the message produced by zarlib.
    public let message: String

    /// Creates an error.
    ///
    /// - Parameters:
    ///   - code: The category of the failure.
    ///   - message: A human-readable description.
    public init(code: Code, message: String) {
        self.code = code
        self.message = message
    }

    /// The same text as ``message``.
    public var description: String { message }

    static func status(_ status: Int32, message: String?) -> ZARError {
        let code = Code(rawValue: status) ?? .unknown
        let fallback: String
        switch code {
        case .invalidArgument: fallback = "czarlib rejected an invalid argument"
        case .internalPanic: fallback = "internal Rust panic"
        default: fallback = "czarlib failed with status \(status)"
        }
        return ZARError(code: code, message: message ?? fallback)
    }
}

/// Wraps an error thrown by a ``ZARReadable``, ``ZARWritable`` or ``ZARSeekable``
/// stream together with the message reported by zarlib.
///
/// When a stream callback throws, zarlib stops the operation and reports a
/// generic I/O failure. CoreZAR keeps the original error so that you can find
/// out what really went wrong:
///
/// ```swift
/// do {
///     try ZARArchive.extractFile("report.pdf", from: source, to: sink)
/// } catch let error as ZARStreamError {
///     print("The stream failed: \(error.underlying)")
/// }
/// ```
///
/// A failed streaming operation can leave partial output behind. You still own
/// the streams, and are responsible for closing them.
public struct ZARStreamError: Error, CustomStringConvertible {
    /// The error thrown by the Swift stream callback.
    public let underlying: any Error
    /// The error message reported by zarlib after the callback failed.
    public let message: String

    /// The zarlib message followed by the underlying error.
    public var description: String { "\(message): \(underlying)" }
}
