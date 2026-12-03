/// The identifier of a commit inside a ZAR archive.
///
/// Commit IDs are 32-bit values written as eight hexadecimal digits, for
/// example `00000001`. Use an integer literal or parse the hexadecimal form:
///
/// ```swift
/// let first: CommitID = 1
/// let second = CommitID("00000002")  // nil for invalid text
/// ```
public struct CommitID: RawRepresentable, Sendable, Hashable, Comparable, CustomStringConvertible,
    ExpressibleByIntegerLiteral
{
    public let rawValue: UInt32

    public init(rawValue: UInt32) {
        self.rawValue = rawValue
    }

    public init(_ rawValue: UInt32) {
        self.rawValue = rawValue
    }

    /// Parses an eight-digit hexadecimal commit ID.
    public init?(_ text: String) {
        guard text.utf8.count == 8, text.utf8.allSatisfy(\.isHexDigit), let value = UInt32(text, radix: 16) else {
            return nil
        }
        rawValue = value
    }

    public init(integerLiteral value: UInt32) {
        rawValue = value
    }

    /// The eight-digit lowercase hexadecimal representation used by ZAR.
    public var description: String {
        let digits = String(rawValue, radix: 16)
        return String(repeating: "0", count: 8 - digits.count) + digits
    }

    public static func < (lhs: CommitID, rhs: CommitID) -> Bool {
        lhs.rawValue < rhs.rawValue
    }

    init(json: JSONReader) throws {
        guard let id = CommitID(try json.string()) else { throw json.mismatch("commit ID") }
        self = id
    }
}

extension UInt8 {
    fileprivate var isHexDigit: Bool {
        (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(self)
            || (UInt8(ascii: "a")...UInt8(ascii: "f")).contains(self)
            || (UInt8(ascii: "A")...UInt8(ascii: "F")).contains(self)
    }
}
