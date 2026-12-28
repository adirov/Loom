extension Operand {
    @inline(__always)
    func value(_ slots: [Value], _ scope: LocalScope) -> Value {
        var steps = 0
        return scope.withValues { value(slots, $0, &steps) }
    }

    @inline(__always)
    func value(_ slots: [Value], _ locals: ValueBuffer, _ steps: inout Int) -> Value {
        value(slots, &steps) { locals.at($0) }
    }

    @inline(__always)
    func value(_ slots: [Value], _ steps: inout Int, local: (Int) -> Value?) -> Value {
        switch self {
        case let .constant(v): return v
        case let .slot(s): return s >= 0 && s < slots.count ? slots[s] : .null
        case let .slotField(s, f):
            guard s >= 0 && s < slots.count else { return .null }
            let base = slots[s]
            if let v = f.read(value: base) { return v }
            return VM.chargedField(base, f, &steps)
        case let .local(l): return local(l) ?? .null
        case let .localField(l, f):
            guard let base = local(l) else { return .null }
            if let v = f.read(value: base) { return v }
            return VM.chargedField(base, f, &steps)
        }
    }
}

extension VM {
    static func cost(_ v: Value) -> Int {
        switch v {
        case let .list(l): return l.count
        case let .record(r): return r.count
        case let .spans(s): return s.count
        case let .string(s): return s.utf8.count >> 5
        default: return 0
        }
    }

    @inline(never)
    static func chargedField(_ base: Value, _ site: LoomFieldSite, _ steps: inout Int) -> Value {
        if case let .string(s) = base { steps += s.utf8.count >> 5 }
        return field(base, site.name)
    }

    static let entryShape = LoomShape.builder(["key", "value"])

    static func entries(_ value: Value) -> Value {
        guard case let .record(record) = value else { return value }
        return .list(record.map { entryShape.make(.string($0.key), $0.value) })
    }

    @inline(__always)
    static func field(_ base: Value, _ site: LoomFieldSite) -> Value {
        if case let .record(r) = base { return site.read(r) }
        return field(base, site.name)
    }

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

    @inline(__always)
    static func precedes(_ a: Value, _ b: Value, earlier: Bool) -> Bool {
        switch (a, b) {
        case let (.int(x), .int(y)): return earlier ? x <= y : x < y
        case let (.string(x), .string(y)): return earlier ? x <= y : x < y
        default:
            let order = sortOrder(a, b)
            return order == 0 ? earlier : order < 0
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

    static func joined(_ a: String, _ b: String) -> Value {
        a.utf8.count + b.utf8.count > stringLimit ? .null : .string(a + b)
    }
}
