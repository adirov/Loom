// What the Swift targets around the preview files hold and that is not built here: the Value of LoomCore.
// Value.literal (DemoReplay.swift), the device presets (EditorTheme.swift), LoomElementDiff and LoomToolError come from the repository.
public struct SpanStub {
    public var values: [Value]
    public func asValueList() -> Value { .list(values) }
}

public enum Value: Equatable {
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
}
