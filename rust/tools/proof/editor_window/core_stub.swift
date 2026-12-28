// What the Swift targets around the editor window files hold and that is not built here: Value, LoomAccess and Element of LoomCore.
// The files of Sources/LoomTools/Portable, and Value.literal of DemoReplay.swift, come from the repository.
public enum LoomAccess: UInt8, CaseIterable, Comparable {
    case `public` = 0
    case user = 1
    case app = 2

    public static func < (a: LoomAccess, b: LoomAccess) -> Bool { a.rawValue < b.rawValue }

    public var name: String {
        switch self {
        case .public: return "public"
        case .user: return "user"
        case .app: return "app"
        }
    }
}

public struct SpanStub {
    public var values: [Value]
    public func asValueList() -> Value { .list(values) }
}

public enum Value: Equatable, ExpressibleByDictionaryLiteral, ExpressibleByBooleanLiteral {
    case null
    case bool(Bool)
    case int(Int)
    case double(Double)
    case string(String)
    case list([Value])
    case record([String: Value])
    case spans(SpanStub)

    public static func == (a: Value, b: Value) -> Bool {
        switch (a, b) {
        case (.null, .null): return true
        case let (.bool(x), .bool(y)): return x == y
        case let (.int(x), .int(y)): return x == y
        case let (.double(x), .double(y)): return x == y
        case let (.string(x), .string(y)): return x == y
        case let (.list(x), .list(y)): return x == y
        case let (.record(x), .record(y)): return x == y
        default: return false
        }
    }

    public init(dictionaryLiteral elements: (String, Value)...) { self = .record(Dictionary(uniqueKeysWithValues: elements)) }
    public init(booleanLiteral value: Bool) { self = .bool(value) }

    // As in Sources/LoomCore/Value.swift.
    public var asInt: Int? {
        switch self {
        case let .int(i): return i
        case let .double(d): return d.isFinite && Swift.abs(d) < 9.2e18 ? Int(d) : nil
        case let .bool(b): return b ? 1 : 0
        case let .string(s): return Int(s)
        default: return nil
        }
    }
}

public enum ElementKind: String { case vstack, hstack, text, box, list, forEach }

public struct ElementStyle {
    public var id = ""
    public var hidden = false
}

public final class Element {
    public let kind: ElementKind
    public var style = ElementStyle()
    public var rendered = true
    public var isLazy = false
    public var rowCount = 0
    public weak var parent: Element?
    public var children: [Element] = []

    public init(_ kind: ElementKind) { self.kind = kind }

    public func add(_ child: Element) {
        child.parent = self
        children.append(child)
    }
}
