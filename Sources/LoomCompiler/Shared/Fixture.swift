import LoomCore

public struct LoomFixtureStep {
    public let name: String
    public let line: Int
    public let arguments: [Argument]

    public struct Argument {
        public let label: String?
        public let expression: LoomFixtureExpression
    }
}

public struct LoomFixtureBlock {
    public let name: String
    public let line: Int
    public let steps: [LoomFixtureStep]
}

public struct LoomFixtureError: Error, CustomStringConvertible {
    public let message: String

    public init(_ message: String) {
        self.message = message
    }

    public var description: String { message }
}

public struct LoomFixtureExpression {
    #if LOOM_NO_SWIFT_ENGINE
    let input: [String: Any]
    public let source: String
    #else
    let expression: ExprAST
    #endif

    static func describe(_ value: Value) -> String {
        switch value {
        case .null: return "nil"
        case let .string(text): return "\"\(text)\""
        case let .list(items): return "[" + items.prefix(8).map(describe).joined(separator: ", ") + (items.count > 8 ? ", … \(items.count) items" : "") + "]"
        case let .record(fields) where fields.isEmpty: return "[:]"
        case let .record(fields): return "[" + fields.sorted(by: { $0.key < $1.key }).prefix(8).map { "\($0.key): \(describe($0.value))" }.joined(separator: ", ") + (fields.count > 8 ? ", … \(fields.count) fields" : "") + "]"
        default: return value.text
        }
    }

    static let allowed = "A test expression holds literals, operators, .field, [index], a ? b : c, slot names or state(\"slot\"), element(\"id\"), the document's pure functions (statusText([\"count\": 3]), or call(\"statusText\", [[\"count\": 3]])) and built-in functions without lambdas (count, where, contains, indexOf, first, last, slice, keys, join, …); lambdas, handlers and action functions are not available"

    public static func unknownFunction(_ name: String) -> String {
        "unknown function \(name) in a test: the document has no func \(name). \(allowed)"
    }
}
