enum LazyEdit {
    @inline(__always)
    static func identical(_ a: Value, _ b: Value) -> Bool {
        switch (a, b) {
        case let (.record(x), .record(y)): return x.sameStorage(as: y)
        case let (.list(x), .list(y)): return sameListStorage(x, y)
        case let (.spans(x), .spans(y)): return x === y
        case let (.int(x), .int(y)): return x == y
        case let (.double(x), .double(y)): return x.bitPattern == y.bitPattern
        case let (.bool(x), .bool(y)): return x == y
        case let (.string(x), .string(y)): return x.utf8.elementsEqual(y.utf8)
        case (.null, .null): return true
        default: return false
        }
    }

    @inline(__always)
    static func sameListStorage(_ a: [Value], _ b: [Value]) -> Bool {
        if #available(macOS 10.14.4, *) {
            let lhs = a[...], rhs = b[...]
            if lhs.span.isIdentical(to: rhs.span) { return true }
        }
        return a.isEmpty && b.isEmpty
    }

    @inline(__always)
    static func same(_ a: Value, _ b: Value) -> Bool {
        identical(a, b) || a == b
    }
}
