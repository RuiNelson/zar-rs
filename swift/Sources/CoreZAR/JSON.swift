// Minimal JSON support for the czarlib request/response protocol.
//
// CoreZAR does not depend on Foundation for JSON so that it behaves identically
// on every platform (including WASI and Android), keeps 64-bit integers exact,
// distinguishes integers from floating-point numbers, and lets request buffers
// that contain passwords be wiped after use.

/// A parsed or to-be-serialized JSON value.
enum JSONValue: Equatable {
    case null
    case bool(Bool)
    case int(Int64)
    case uint(UInt64)
    case double(Double)
    case string(String)
    /// An array whose elements are all integers in `0...255` (compact form for byte arrays).
    case bytes([UInt8])
    case array([JSONValue])
    /// Object members in document order.
    case object([(String, JSONValue)])

    static func == (lhs: JSONValue, rhs: JSONValue) -> Bool {
        switch (lhs, rhs) {
        case (.null, .null): return true
        case let (.bool(a), .bool(b)): return a == b
        case let (.int(a), .int(b)): return a == b
        case let (.uint(a), .uint(b)): return a == b
        case let (.double(a), .double(b)): return a == b
        case let (.string(a), .string(b)): return a == b
        case let (.bytes(a), .bytes(b)): return a == b
        case let (.array(a), .array(b)): return a == b
        case let (.object(a), .object(b)):
            return a.count == b.count && zip(a, b).allSatisfy { $0.0 == $1.0 && $0.1 == $1.1 }
        default: return false
        }
    }
}

// MARK: - Request building

/// Builds a JSON object, omitting `nil` optionals.
struct JSONObjectBuilder {
    private(set) var members: [(String, JSONValue)] = []

    mutating func set(_ key: String, _ value: JSONValue) {
        members.append((key, value))
    }

    mutating func set(_ key: String, _ value: String?) {
        if let value { members.append((key, .string(value))) }
    }

    mutating func set(_ key: String, _ value: Bool) {
        members.append((key, .bool(value)))
    }

    mutating func set<T: BinaryInteger>(_ key: String, _ value: T) {
        if let signed = Int64(exactly: value) {
            members.append((key, .int(signed)))
        } else {
            members.append((key, .uint(UInt64(value))))
        }
    }

    mutating func set(_ key: String, _ values: [String]) {
        members.append((key, .array(values.map(JSONValue.string))))
    }

    mutating func setIfNotEmpty(_ key: String, _ values: [String]) {
        if !values.isEmpty { set(key, values) }
    }

    mutating func merge(_ other: JSONObjectBuilder) {
        members += other.members
    }

    var value: JSONValue { .object(members) }
}

extension JSONValue {
    /// Serializes the value as compact UTF-8 JSON.
    func serialized() throws -> [UInt8] {
        var output: [UInt8] = []
        output.reserveCapacity(256)
        try write(to: &output)
        return output
    }

    private func write(to output: inout [UInt8]) throws {
        switch self {
        case .null: output += Array("null".utf8)
        case .bool(let value): output += Array((value ? "true" : "false").utf8)
        case .int(let value): output += Array(String(value).utf8)
        case .uint(let value): output += Array(String(value).utf8)
        case .double(let value):
            guard value.isFinite else {
                throw ZARError(code: .invalidRequest, message: "JSON numbers must be finite")
            }
            output += Array(String(value).utf8)
        case .string(let value): JSONValue.writeString(value, to: &output)
        case .bytes(let bytes):
            output.append(UInt8(ascii: "["))
            for (index, byte) in bytes.enumerated() {
                if index > 0 { output.append(UInt8(ascii: ",")) }
                output += Array(String(byte).utf8)
            }
            output.append(UInt8(ascii: "]"))
        case .array(let values):
            output.append(UInt8(ascii: "["))
            for (index, element) in values.enumerated() {
                if index > 0 { output.append(UInt8(ascii: ",")) }
                try element.write(to: &output)
            }
            output.append(UInt8(ascii: "]"))
        case .object(let members):
            output.append(UInt8(ascii: "{"))
            for (index, member) in members.enumerated() {
                if index > 0 { output.append(UInt8(ascii: ",")) }
                JSONValue.writeString(member.0, to: &output)
                output.append(UInt8(ascii: ":"))
                try member.1.write(to: &output)
            }
            output.append(UInt8(ascii: "}"))
        }
    }

    private static let hexDigits = Array("0123456789abcdef".utf8)

    private static func writeString(_ string: String, to output: inout [UInt8]) {
        output.append(UInt8(ascii: "\""))
        for byte in string.utf8 {
            switch byte {
            case UInt8(ascii: "\""): output += [UInt8(ascii: "\\"), UInt8(ascii: "\"")]
            case UInt8(ascii: "\\"): output += [UInt8(ascii: "\\"), UInt8(ascii: "\\")]
            case 0x0A: output += [UInt8(ascii: "\\"), UInt8(ascii: "n")]
            case 0x0D: output += [UInt8(ascii: "\\"), UInt8(ascii: "r")]
            case 0x09: output += [UInt8(ascii: "\\"), UInt8(ascii: "t")]
            case 0x00..<0x20:
                output += [
                    UInt8(ascii: "\\"), UInt8(ascii: "u"), UInt8(ascii: "0"), UInt8(ascii: "0"),
                    hexDigits[Int(byte >> 4)], hexDigits[Int(byte & 0x0F)],
                ]
            default: output.append(byte)
            }
        }
        output.append(UInt8(ascii: "\""))
    }
}

// MARK: - Parsing

struct JSONParser {
    private let bytes: UnsafeBufferPointer<UInt8>
    private var index = 0
    private var depth = 0
    private static let maximumDepth = 512

    static func parse(_ bytes: UnsafeBufferPointer<UInt8>) throws -> JSONValue {
        var parser = JSONParser(bytes: bytes)
        parser.skipWhitespace()
        let value = try parser.parseValue()
        parser.skipWhitespace()
        guard parser.index == bytes.count else { throw parser.error("trailing characters") }
        return value
    }

    static func parse(_ bytes: [UInt8]) throws -> JSONValue {
        try bytes.withUnsafeBufferPointer { try parse($0) }
    }

    private init(bytes: UnsafeBufferPointer<UInt8>) {
        self.bytes = bytes
    }

    private func error(_ message: String) -> ZARError {
        ZARError(code: .invalidResponse, message: "invalid JSON response at byte \(index): \(message)")
    }

    private var current: UInt8? { index < bytes.count ? bytes[index] : nil }

    private mutating func skipWhitespace() {
        while let byte = current, byte == 0x20 || byte == 0x0A || byte == 0x0D || byte == 0x09 {
            index += 1
        }
    }

    private mutating func expect(_ literal: String) throws {
        for byte in literal.utf8 {
            guard current == byte else { throw error("expected '\(literal)'") }
            index += 1
        }
    }

    private mutating func parseValue() throws -> JSONValue {
        guard let byte = current else { throw error("unexpected end of input") }
        switch byte {
        case UInt8(ascii: "{"): return try parseObject()
        case UInt8(ascii: "["): return try parseArray()
        case UInt8(ascii: "\""): return .string(try parseString())
        case UInt8(ascii: "t"):
            try expect("true")
            return .bool(true)
        case UInt8(ascii: "f"):
            try expect("false")
            return .bool(false)
        case UInt8(ascii: "n"):
            try expect("null")
            return .null
        case UInt8(ascii: "-"), UInt8(ascii: "0")...UInt8(ascii: "9"):
            return try parseNumber()
        default:
            throw error("unexpected character")
        }
    }

    private mutating func enter() throws {
        depth += 1
        if depth > JSONParser.maximumDepth { throw error("nesting too deep") }
    }

    private mutating func parseObject() throws -> JSONValue {
        try enter()
        defer { depth -= 1 }
        index += 1
        var members: [(String, JSONValue)] = []
        skipWhitespace()
        if current == UInt8(ascii: "}") {
            index += 1
            return .object(members)
        }
        while true {
            skipWhitespace()
            guard current == UInt8(ascii: "\"") else { throw error("expected object key") }
            let key = try parseString()
            skipWhitespace()
            try expect(":")
            skipWhitespace()
            members.append((key, try parseValue()))
            skipWhitespace()
            if current == UInt8(ascii: ",") {
                index += 1
                continue
            }
            try expect("}")
            return .object(members)
        }
    }

    private mutating func parseArray() throws -> JSONValue {
        try enter()
        defer { depth -= 1 }
        index += 1
        skipWhitespace()
        if current == UInt8(ascii: "]") {
            index += 1
            return .array([])
        }
        // Byte arrays (file contents, grep lines) are common and can be large:
        // keep them compact while every element is an integer in 0...255.
        var compact: [UInt8] = []
        while let byte = fastByte() {
            compact.append(byte)
            skipWhitespace()
            if current == UInt8(ascii: ",") {
                index += 1
                skipWhitespace()
                continue
            }
            try expect("]")
            return .bytes(compact)
        }
        var values = compact.map { JSONValue.int(Int64($0)) }
        while true {
            skipWhitespace()
            values.append(try parseValue())
            skipWhitespace()
            if current == UInt8(ascii: ",") {
                index += 1
                continue
            }
            try expect("]")
            return .array(values)
        }
    }

    /// Parses an unsigned integer of at most three digits in 0...255 that is
    /// followed by a delimiter; leaves the index untouched otherwise.
    private mutating func fastByte() -> UInt8? {
        var position = index
        var value = 0
        var digits = 0
        while position < bytes.count, bytes[position] >= UInt8(ascii: "0"), bytes[position] <= UInt8(ascii: "9") {
            value = value * 10 + Int(bytes[position] - UInt8(ascii: "0"))
            digits += 1
            position += 1
            if digits > 3 { return nil }
        }
        guard digits > 0, value <= 255, !(digits > 1 && bytes[index] == UInt8(ascii: "0")) else { return nil }
        if position < bytes.count {
            let next = bytes[position]
            guard next == UInt8(ascii: ",") || next == UInt8(ascii: "]") || next == 0x20 || next == 0x0A
                || next == 0x0D || next == 0x09
            else { return nil }
        }
        index = position
        return UInt8(value)
    }

    private mutating func parseNumber() throws -> JSONValue {
        let start = index
        var isInteger = true
        if current == UInt8(ascii: "-") { index += 1 }
        guard let first = current, first >= UInt8(ascii: "0"), first <= UInt8(ascii: "9") else {
            throw error("invalid number")
        }
        if first == UInt8(ascii: "0") {
            index += 1
        } else {
            skipDigits()
        }
        if current == UInt8(ascii: ".") {
            isInteger = false
            index += 1
            guard skipDigits() > 0 else { throw error("invalid number fraction") }
        }
        if current == UInt8(ascii: "e") || current == UInt8(ascii: "E") {
            isInteger = false
            index += 1
            if current == UInt8(ascii: "+") || current == UInt8(ascii: "-") { index += 1 }
            guard skipDigits() > 0 else { throw error("invalid number exponent") }
        }
        let text = String(decoding: UnsafeBufferPointer(rebasing: bytes[start..<index]), as: UTF8.self)
        if isInteger {
            if let value = Int64(text) { return .int(value) }
            if let value = UInt64(text) { return .uint(value) }
        }
        guard let value = Double(text) else { throw error("number out of range") }
        return .double(value)
    }

    @discardableResult
    private mutating func skipDigits() -> Int {
        let start = index
        while let byte = current, byte >= UInt8(ascii: "0"), byte <= UInt8(ascii: "9") {
            index += 1
        }
        return index - start
    }

    private mutating func parseString() throws -> String {
        index += 1
        var scalars: [UInt8] = []
        var runStart = index
        while true {
            guard let byte = current else { throw error("unterminated string") }
            if byte == UInt8(ascii: "\"") {
                scalars += UnsafeBufferPointer(rebasing: bytes[runStart..<index])
                index += 1
                break
            }
            if byte < 0x20 { throw error("control character in string") }
            if byte != UInt8(ascii: "\\") {
                index += 1
                continue
            }
            scalars += UnsafeBufferPointer(rebasing: bytes[runStart..<index])
            index += 1
            guard let escape = current else { throw error("unterminated escape") }
            index += 1
            switch escape {
            case UInt8(ascii: "\""): scalars.append(UInt8(ascii: "\""))
            case UInt8(ascii: "\\"): scalars.append(UInt8(ascii: "\\"))
            case UInt8(ascii: "/"): scalars.append(UInt8(ascii: "/"))
            case UInt8(ascii: "b"): scalars.append(0x08)
            case UInt8(ascii: "f"): scalars.append(0x0C)
            case UInt8(ascii: "n"): scalars.append(0x0A)
            case UInt8(ascii: "r"): scalars.append(0x0D)
            case UInt8(ascii: "t"): scalars.append(0x09)
            case UInt8(ascii: "u"):
                var code = try parseHex4()
                if (0xD800...0xDBFF).contains(code) {
                    try expect("\\u")
                    let low = try parseHex4()
                    guard (0xDC00...0xDFFF).contains(low) else { throw error("invalid surrogate pair") }
                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00)
                } else if (0xDC00...0xDFFF).contains(code) {
                    throw error("unpaired surrogate")
                }
                guard let scalar = Unicode.Scalar(code) else { throw error("invalid unicode escape") }
                scalars += Array(String(Character(scalar)).utf8)
            default:
                throw error("invalid escape")
            }
            runStart = index
        }
        return String(decoding: scalars, as: UTF8.self)
    }

    private mutating func parseHex4() throws -> UInt32 {
        var value: UInt32 = 0
        for _ in 0..<4 {
            guard let byte = current else { throw error("truncated unicode escape") }
            let digit: UInt32
            switch byte {
            case UInt8(ascii: "0")...UInt8(ascii: "9"): digit = UInt32(byte - UInt8(ascii: "0"))
            case UInt8(ascii: "a")...UInt8(ascii: "f"): digit = UInt32(byte - UInt8(ascii: "a") + 10)
            case UInt8(ascii: "A")...UInt8(ascii: "F"): digit = UInt32(byte - UInt8(ascii: "A") + 10)
            default: throw error("invalid unicode escape")
            }
            value = value << 4 | digit
            index += 1
        }
        return value
    }
}

// MARK: - Typed access to response values

/// Read-only accessor used to map JSON responses to CoreZAR model types.
struct JSONReader {
    let value: JSONValue
    let path: String

    init(_ value: JSONValue, path: String = "response") {
        self.value = value
        self.path = path
    }

    func mismatch(_ expected: String) -> ZARError {
        ZARError(code: .invalidResponse, message: "\(path): expected \(expected)")
    }

    var isNull: Bool { value == .null }

    subscript(key: String) -> JSONReader {
        if case .object(let members) = value, let member = members.first(where: { $0.0 == key }) {
            return JSONReader(member.1, path: "\(path).\(key)")
        }
        return JSONReader(.null, path: "\(path).\(key)")
    }

    func object() throws -> [(String, JSONReader)] {
        guard case .object(let members) = value else { throw mismatch("object") }
        return members.map { ($0.0, JSONReader($0.1, path: "\(path).\($0.0)")) }
    }

    func array() throws -> [JSONReader] {
        switch value {
        case .array(let values):
            return values.enumerated().map { JSONReader($1, path: "\(path)[\($0)]") }
        case .bytes(let bytes):
            return bytes.enumerated().map { JSONReader(.int(Int64($1)), path: "\(path)[\($0)]") }
        default:
            throw mismatch("array")
        }
    }

    func string() throws -> String {
        guard case .string(let string) = value else { throw mismatch("string") }
        return string
    }

    func optionalString() throws -> String? {
        isNull ? nil : try string()
    }

    func bool() throws -> Bool {
        guard case .bool(let flag) = value else { throw mismatch("boolean") }
        return flag
    }

    func integer<T: FixedWidthInteger>(_: T.Type = T.self) throws -> T {
        switch value {
        case .int(let number): if let converted = T(exactly: number) { return converted }
        case .uint(let number): if let converted = T(exactly: number) { return converted }
        default: break
        }
        throw mismatch("integer in range of \(T.self)")
    }

    func optionalInteger<T: FixedWidthInteger>(_: T.Type = T.self) throws -> T? {
        isNull ? nil : try integer(T.self)
    }

    func double() throws -> Double {
        switch value {
        case .double(let number): return number
        case .int(let number): return Double(number)
        case .uint(let number): return Double(number)
        default: throw mismatch("number")
        }
    }

    func optionalDouble() throws -> Double? {
        isNull ? nil : try double()
    }

    func bytes() throws -> [UInt8] {
        switch value {
        case .bytes(let bytes): return bytes
        case .array(let values):
            if values.isEmpty { return [] }
            throw mismatch("array of bytes")
        default: throw mismatch("array of bytes")
        }
    }

    func strings() throws -> [String] {
        try array().map { try $0.string() }
    }
}
