/// An error reported by czarlib or by the CoreZAR wrapper.
public struct ZARError: Error, Sendable, Hashable, CustomStringConvertible {
    /// The category of a ``ZARError``.
    public enum Code: Int32, Sendable, Hashable {
        /// The archive operation or the request was rejected by zarlib (C status 1).
        case operationFailed = 1
        /// czarlib rejected a pointer, callback, or allocation (C status 2).
        case invalidArgument = 2
        /// czarlib caught a Rust panic (C status 3).
        case internalPanic = 3
        /// CoreZAR rejected an argument before calling czarlib.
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

    public init(code: Code, message: String) {
        self.code = code
        self.message = message
    }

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
public struct ZARStreamError: Error, CustomStringConvertible {
    /// The error thrown by the Swift stream callback.
    public let underlying: any Error
    /// The error message reported by zarlib after the callback failed.
    public let message: String

    public var description: String { "\(message): \(underlying)" }
}
