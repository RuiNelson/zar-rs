import CZarLib

/// Low-level access to the czarlib JSON operation dispatcher.
///
/// Most code should use ``ZARArchive``, which turns every operation into a
/// typed method with Swift options and results. Reach for `ZARLibrary` only
/// when you need a request field that has no typed counterpart yet: it accepts
/// any request documented in the czarlib guide (`bindings/czarlib/README.md` in the
/// repository), and gives you back the raw JSON response.
///
/// ```swift
/// let json = try ZARLibrary.executeJSON("info_archive", request: #"{"archive":"backup.zar"}"#)
/// ```
///
/// Calls are synchronous and safe to make from multiple threads. Like the
/// typed API, they clear the serialized request from memory before returning.
public enum ZARLibrary {
    /// Runs a czarlib operation with a JSON object request and returns the JSON response.
    ///
    /// - Parameters:
    ///   - operation: An operation name such as `"list_archive"`. The names
    ///     are listed in the czarlib guide.
    ///   - requestJSON: A UTF-8 JSON object that holds the operation's
    ///     required and optional fields. It must not contain a NUL character.
    /// - Returns: The JSON response text.
    /// - Throws: ``ZARError`` if the request is malformed or the operation fails.
    public static func executeJSON(_ operation: String, request requestJSON: String) throws -> String {
        var request = Array(requestJSON.utf8)
        defer { secureZero(&request) }
        return try execute(operation, request: &request) { String(decoding: $0, as: UTF8.self) }
    }

    /// Serializes `request`, runs the operation, and parses the JSON response.
    static func execute(_ operation: String, _ request: JSONObjectBuilder) throws -> JSONReader {
        var bytes = try request.value.serialized()
        defer { secureZero(&bytes) }
        let value = try execute(operation, request: &bytes) { try JSONParser.parse($0) }
        return JSONReader(value, path: operation)
    }

    private static func execute<Result>(
        _ operation: String,
        request: inout [UInt8],
        response decode: (UnsafeBufferPointer<UInt8>) throws -> Result
    ) throws -> Result {
        guard !operation.isEmpty else {
            throw ZARError(code: .invalidRequest, message: "operation must not be empty")
        }
        guard !operation.utf8.contains(0), !request.contains(0) else {
            throw ZARError(code: .invalidRequest, message: "operation and request must not contain NUL")
        }
        request.append(0)
        var response: UnsafeMutablePointer<CChar>?
        var message: UnsafeMutablePointer<CChar>?
        defer {
            czarlib_string_free(response)
            czarlib_string_free(message)
        }
        let status = operation.withCString { operationPointer in
            request.withUnsafeBufferPointer { requestBuffer in
                requestBuffer.withMemoryRebound(to: CChar.self) { requestChars in
                    czarlib_execute_json(operationPointer, requestChars.baseAddress, &response, &message)
                }
            }
        }
        guard status == 0 else {
            throw ZARError.status(status, message: message.map { String(cString: $0) })
        }
        guard let response else {
            throw ZARError(code: .invalidResponse, message: "czarlib returned no response")
        }
        return try decode(cStringBuffer(response))
    }
}

/// Returns the bytes of a NUL-terminated C string without copying them.
func cStringBuffer(_ pointer: UnsafePointer<CChar>) -> UnsafeBufferPointer<UInt8> {
    var length = 0
    while pointer[length] != 0 { length += 1 }
    // CChar and UInt8 are signed/unsigned variants and may alias each other.
    return UnsafeBufferPointer(start: UnsafeRawPointer(pointer).assumingMemoryBound(to: UInt8.self), count: length)
}

/// Overwrites the array's storage, then empties it.
func secureZero(_ bytes: inout [UInt8]) {
    bytes.withUnsafeMutableBytes { buffer in
        if let base = buffer.baseAddress { corezar_secure_zero(base, buffer.count) }
    }
    bytes.removeAll()
}
