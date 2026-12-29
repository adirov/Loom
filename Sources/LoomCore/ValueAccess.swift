extension VM {
    static func field(_ base: Value, _ name: String) -> Value {
        switch base {
        case let .record(r): return r[name] ?? .null
        case let .list(l):
            switch name {
            case "count": return .int(l.count)
            case "first": return l.first ?? .null
            case "last": return l.last ?? .null
            case "isEmpty": return .bool(l.isEmpty)
            default: return .null
            }
        case let .string(s):
            switch name {
            case "count": return s.utf8.count > stringLimit ? .null : .int(s.count)
            case "isEmpty": return .bool(s.isEmpty)
            case "upper": return string(s.uppercased())
            case "lower": return string(s.lowercased())
            default: return .null
            }
        default: return .null
        }
    }

    static func sortOrder(_ a: Value, _ b: Value) -> Int {
        compare(a, b) ?? (a.isNull ? 1 : 0) - (b.isNull ? 1 : 0)
    }

    static func compare(_ a: Value, _ b: Value) -> Int? {
        switch (a, b) {
        case let (.string(x), .string(y)): return x < y ? -1 : (x > y ? 1 : 0)
        case let (.int(x), .int(y)): return x < y ? -1 : (x > y ? 1 : 0)
        case let (.int(x), .double(y)): return integerDoubleOrder(x, y)
        case let (.double(x), .int(y)): return -integerDoubleOrder(y, x)
        default:
            guard let x = a.asDouble, let y = b.asDouble else { return nil }
            return x < y ? -1 : (x > y ? 1 : 0)
        }
    }

    @inline(__always)
    static func integerDoubleOrder(_ integer: Int, _ number: Double) -> Int {
        let rounded = Double(integer)
        if rounded < number { return -1 }
        if rounded > number { return 1 }
        if rounded == number {
            guard let exact = Int(exactly: number) else { return -1 }
            return integer < exact ? -1 : (integer > exact ? 1 : 0)
        }
        return 0
    }
}
