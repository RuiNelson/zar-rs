/// The identifier of a commit inside a ZAR archive.
///
/// Every operation that changes an archive appends a *commit*, and each commit
/// is numbered in the order it was written: the first is `00000001`, the next
/// `00000002`, and so on. `CommitID` is the Swift form of that number. It is a
/// 32-bit value that ZAR writes as eight hexadecimal digits.
///
/// Because `CommitID` is expressible by integer literal, you rarely spell out
/// the type. Anywhere an API takes a commit, a plain number works:
///
/// ```swift
/// let diff = try archive.diff(from: 1, to: 2)
/// ```
///
/// To work with the textual form that tools such as `zarc` print, parse it with
/// ``init(_:)-(String)``, which returns `nil` for text that is not a valid ID:
///
/// ```swift
/// let first: CommitID = 1
/// let second = CommitID("00000002")   // CommitID(rawValue: 2)
/// let invalid = CommitID("2")         // nil: exactly eight digits are required
/// print(first, second!)               // 00000001 00000002
/// ```
///
/// Commit IDs are `Comparable`, so ranges and sorting behave as you expect.
///
/// ## Topics
///
/// ### Creating a commit ID
///
/// - ``init(_:)-(UInt32)``
/// - ``init(_:)-(String)``
/// - ``init(rawValue:)``
/// - ``init(integerLiteral:)``
///
/// ### Inspecting a commit ID
///
/// - ``rawValue``
/// - ``description``
public struct CommitID: RawRepresentable, Sendable, Hashable, Comparable, CustomStringConvertible,
    ExpressibleByIntegerLiteral
{
    /// The numeric value of the commit ID.
    public let rawValue: UInt32

    /// Creates a commit ID from its numeric value.
    ///
    /// - Parameter rawValue: The position of the commit, starting at `1`.
    public init(rawValue: UInt32) {
        self.rawValue = rawValue
    }

    /// Creates a commit ID from its numeric value.
    ///
    /// - Parameter rawValue: The position of the commit, starting at `1`.
    public init(_ rawValue: UInt32) {
        self.rawValue = rawValue
    }

    /// Parses an eight-digit hexadecimal commit ID.
    ///
    /// The text must contain exactly eight hexadecimal digits, in either case.
    /// This is the format that ``description`` produces.
    ///
    /// - Parameter text: A commit ID such as `"0000000a"`.
    /// - Returns: The parsed ID, or `nil` if `text` is not eight hexadecimal digits.
    public init?(_ text: String) {
        guard text.utf8.count == 8, text.utf8.allSatisfy(\.isHexDigit), let value = UInt32(text, radix: 16) else {
            return nil
        }
        rawValue = value
    }

    /// Creates a commit ID from an integer literal.
    ///
    /// This is what lets you write `archive.diff(from: 1, to: 2)`.
    public init(integerLiteral value: UInt32) {
        rawValue = value
    }

    /// The eight-digit lowercase hexadecimal representation used by ZAR.
    ///
    /// The value round-trips through ``init(_:)-(String)``.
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
