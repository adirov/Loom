import CLoomBridge
import Foundation

public final class LoomShape {
    public let id: UInt32
    public let keys: [String]
    private let keysHash: Int?
    private let isOrdered: Bool
    fileprivate let asciiKeys: Bool
    private let lookup: [String: Int]?

    fileprivate init(id: UInt32, keys: [String], editing old: LoomShape? = nil) {
        self.id = id
        self.keys = keys
        asciiKeys = old == nil && id != UInt32.max && keys.allSatisfy { $0.utf8.allSatisfy { $0 < 128 } }
        if let old, keys.count > LoomShape.sharedLimit, old.isOrdered || LoomShape.ascend(keys) {
            isOrdered = true
            keysHash = nil
            lookup = nil
            return
        }
        isOrdered = false
        keysHash = LoomShape.hash(keys)
        if keys.count > LoomShape.linearLimit {
            var d: [String: Int] = [:]
            d.reserveCapacity(keys.count)
            for (i, k) in keys.enumerated() { d[k] = i }
            lookup = d
        } else {
            lookup = nil
        }
    }

    private static func hash(_ keys: [String]) -> Int { keys.hashValue }

    static func ascend(_ keys: [String]) -> Bool {
        for i in keys.indices.dropFirst() where !(keys[i - 1] < keys[i]) { return false }
        return true
    }

    private static let policy = loom_shape_policy()
    static let linearLimit = policy.linear
    static let sharedLimit = policy.shared

    public var count: Int { keys.count }

    @inline(__always)
    public func index(of key: String) -> Int? {
        if let lookup { return lookup[key] }
        if isOrdered { return orderedIndex(of: key) }
        for i in 0..<keys.count where keys[i] == key { return i }
        return nil
    }

    private func orderedIndex(of key: String) -> Int? {
        let at = LoomShape.insertionIndex(of: key, in: keys)
        return at < keys.count && keys[at] == key ? at : nil
    }

    static func insertionIndex(of key: String, in keys: [String], from first: Int = 0) -> Int {
        var start = first
        var length = keys.count - first
        while length > 0 {
            let half = (length + 1) / 2
            start += keys[start + half - 1] < key ? half : 0
            length -= half
        }
        return start
    }

    func hasSameKeys(as other: LoomShape) -> Bool {
        self === other || keys.count == other.keys.count && keys.count > LoomShape.sharedLimit && InternKey(keys: keys) == InternKey(keys: other.keys)
    }

    func hash(into h: inout Hasher) { h.combine(keysHash ?? LoomShape.hash(keys)) }

    public static let empty = LoomShape(id: 1, keys: [])

    static func detached(sorted keys: [String]) -> LoomShape {
        keys.isEmpty ? empty : LoomShape(id: UInt32.max, keys: keys)
    }

    private struct InternKey: Hashable {
        let keys: [String]

        static func == (a: Self, b: Self) -> Bool {
            if #available(macOS 26, *), a.keys.span.isIdentical(to: b.keys.span) { return true }
            return a.keys.elementsEqual(b.keys, by: LoomText.identical)
        }

        func hash(into h: inout Hasher) { h.combine(keys) }
    }

    static let lock = NSLock()
    private static var table: [InternKey: LoomShape] = [InternKey(keys: []): empty]
    private static var nextId: UInt32 = 2
    private static var recentShapes = [LoomShape?](repeating: nil, count: policy.slots)
    static let pairFormLimit = policy.orders
    private static var pairForms = [[LoomPairForm]](repeating: [], count: sharedLimit + 1)

    static func pairForms(count: Int) -> [LoomPairForm] {
        lock.lock()
        defer { lock.unlock() }
        return pairForms[count]
    }

    fileprivate static func remember(_ form: LoomPairForm) {
        lock.lock()
        defer { lock.unlock() }
        let count = form.order.count
        let slot = loom_shape_pair_slot(pairForms[count].count, form.shape.id)
        if slot == pairForms[count].count {
            pairForms[count].append(form)
        } else {
            pairForms[count][slot] = form
        }
    }

    public static func of(sorted keys: [String]) -> LoomShape { of(sorted: keys, editing: nil) }

    private static func of(sorted keys: [String], editing old: LoomShape?) -> LoomShape {
        if keys.isEmpty { return empty }
        lock.lock()
        defer { lock.unlock() }
        let plan = loom_shape_plan(keys.count, table.count, nextId)
        let slot = Int(plan.slot)
        let key = InternKey(keys: keys)
        if let s = recentShapes[slot], s.keys.count == keys.count, InternKey(keys: s.keys) == key { return s }
        if plan.shared, let s = table[key] {
            recentShapes[slot] = s
            return s
        }
        let s = LoomShape(id: nextId, keys: keys, editing: old)
        nextId = plan.next
        if plan.remember { table[key] = s }
        recentShapes[slot] = s
        return s
    }

    static func recent(count: Int) -> LoomShape? {
        lock.lock()
        defer { lock.unlock() }
        return recentShapes[loom_shape_recent(count)]
    }

    public static func of(_ keys: [String]) -> LoomShape {
        if keys.count < 2 || ascend(keys) { return of(sorted: keys) }
        return LoomShapeBuilder(keys).shape
    }

    public static func builder(_ keys: [String]) -> LoomShapeBuilder { LoomShapeBuilder(keys) }

    func inserting(_ key: String) -> (shape: LoomShape, at: Int) {
        let at = isOrdered ? LoomShape.insertionIndex(of: key, in: keys) : keys.firstIndex { $0 >= key } ?? keys.endIndex
        var k = keys
        k.insert(key, at: at)
        return (LoomShape.of(sorted: k, editing: self), at)
    }

    func removing(at i: Int) -> LoomShape {
        var k = keys
        k.remove(at: i)
        return LoomShape.of(sorted: k, editing: self)
    }
}

final class LoomPairForm {
    let shape: LoomShape
    let order: [Int]
    private let keys: [String]

    init?(_ pairs: [(String, Value)]) {
        order = pairs.indices.sorted { pairs[$0].0 < pairs[$1].0 }
        let sorted = order.map { pairs[$0].0 }
        guard LoomShape.ascend(sorted) else { return nil }
        shape = LoomShape.of(sorted: sorted)
        keys = pairs.map { $0.0 }
    }

    func values(of pairs: [(String, Value)]) -> [Value]? {
        if shape.asciiKeys {
            for i in keys.indices where pairs[i].0.utf8.count != keys[i].utf8.count || pairs[i].0 != keys[i] { return nil }
        } else {
            for i in keys.indices where !LoomText.identical(pairs[i].0, keys[i]) { return nil }
        }
        func value(_ i: Int) -> Value { pairs[order[i]].1 }
        switch order.count {
        case 1: return [value(0)]
        case 2: return [value(0), value(1)]
        case 3: return [value(0), value(1), value(2)]
        case 4: return [value(0), value(1), value(2), value(3)]
        case 5: return [value(0), value(1), value(2), value(3), value(4)]
        case 6: return [value(0), value(1), value(2), value(3), value(4), value(5)]
        case 7: return [value(0), value(1), value(2), value(3), value(4), value(5), value(6)]
        case 8: return [value(0), value(1), value(2), value(3), value(4), value(5), value(6), value(7)]
        default: return order.map { pairs[$0].1 }
        }
    }
}

public struct LoomShapeBuilder {
    public let shape: LoomShape
    let source: [Int]
    let identity: Bool

    public init(_ keys: [String]) {
        var order = keys.indices.sorted { keys[$0] < keys[$1] }
        var sorted: [String] = []
        sorted.reserveCapacity(order.count)
        for i in order.indices {
            let key = keys[order[i]]
            if sorted.last != key { sorted.append(key) }
            order[sorted.count - 1] = order[i]
        }
        if order.count > sorted.count { order.removeLast(order.count - sorted.count) }
        shape = .of(sorted: sorted)
        identity = shape.keys == keys
        source = order
    }

    public func make(_ values: [Value]) -> Value {
        .record(record(values))
    }

    @_disfavoredOverload
    public func make(_ values: Value...) -> Value { .record(record(values)) }

    public func record(_ values: [Value]) -> LoomRecord {
        if identity, values.count == shape.count { return LoomRecord(shape: shape, values: values) }
        return LoomRecord(shape: shape, values: source.map { $0 < values.count ? values[$0] : .null })
    }
}

public final class LoomRecordLiteral: Hashable {
    public let keys: [String]

    public init(_ keys: [String]) { self.keys = keys }

    public static func == (a: LoomRecordLiteral, b: LoomRecordLiteral) -> Bool { a.keys == b.keys }
    public func hash(into h: inout Hasher) { h.combine(keys) }
}

public struct LoomRecord: Hashable, Sequence {
    public private(set) var shape: LoomShape
    public private(set) var values: [Value]

    public init(shape: LoomShape, values: [Value]) {
        precondition(values.count == shape.count)
        self.shape = shape
        self.values = values
    }

    public init() {
        shape = .empty
        values = []
    }

    public init(_ dictionary: [String: Value]) {
        guard !dictionary.isEmpty else {
            shape = .empty
            values = []
            return
        }
        if let s = LoomShape.recent(count: dictionary.count), s.count == dictionary.count {
            var vals: [Value] = []
            vals.reserveCapacity(s.count)
            for k in s.keys {
                guard let i = dictionary.index(forKey: k) else { break }
                let pair = dictionary[i]
                guard s.asciiKeys ? pair.key.utf8.count == k.utf8.count : LoomText.identical(pair.key, k) else { break }
                vals.append(pair.value)
            }
            if vals.count == s.count {
                shape = s
                values = vals
                return
            }
        }
        let pairs = dictionary.sorted { $0.key < $1.key }
        shape = LoomShape.of(sorted: pairs.map { $0.key })
        values = pairs.map { $0.value }
    }

    public init(pairs: [(String, Value)]) {
        guard !pairs.isEmpty else {
            self.init()
            return
        }
        if pairs.count <= LoomShape.sharedLimit {
            for form in LoomShape.pairForms(count: pairs.count) {
                guard let values = form.values(of: pairs) else { continue }
                self.init(shape: form.shape, values: values)
                return
            }
            if let form = LoomPairForm(pairs) {
                LoomShape.remember(form)
                self.init(shape: form.shape, values: form.order.map { pairs[$0].1 })
                return
            }
        }
        self.init(Dictionary(pairs, uniquingKeysWith: { $1 }))
    }

    public var count: Int { values.count }
    public var isEmpty: Bool { values.isEmpty }
    public var keys: [String] { shape.keys }

    public subscript(key: String) -> Value? {
        get { shape.index(of: key).map { values[$0] } }
        set {
            if let i = shape.index(of: key) {
                if let newValue {
                    values[i] = newValue
                } else {
                    shape = shape.removing(at: i)
                    values.remove(at: i)
                }
            } else if let newValue {
                let (s, at) = shape.inserting(key)
                shape = s
                values.insert(newValue, at: at)
            }
        }
    }

    public var dictionary: [String: Value] {
        var d: [String: Value] = [:]
        d.reserveCapacity(values.count)
        for (k, v) in zip(shape.keys, values) { d[k] = v }
        return d
    }

    public func merging(_ other: LoomRecord) -> LoomRecord {
        var r = self
        for (k, v) in other { r[k] = v }
        return r
    }

    public func merging(_ other: [String: Value]) -> LoomRecord {
        var r = self
        for (k, v) in other { r[k] = v }
        return r
    }

    public func merging(_ other: [String: Value], uniquingKeysWith combine: (Value, Value) -> Value) -> LoomRecord {
        var r = self
        for (k, v) in other { r[k] = r[k].map { combine($0, v) } ?? v }
        return r
    }

    func merge(into keys: inout [String], _ merged: inout [Value]) {
        guard !keys.isEmpty else {
            keys.append(contentsOf: shape.keys)
            merged.append(contentsOf: values)
            return
        }
        var at = 0
        for (key, value) in self {
            at = LoomShape.insertionIndex(of: key, in: keys, from: at)
            if at < keys.count, keys[at] == key {
                merged[at] = value
            } else {
                keys.insert(key, at: at)
                merged.insert(value, at: at)
            }
            at += 1
        }
    }

    public struct Iterator: IteratorProtocol {
        let record: LoomRecord
        var i = 0
        public mutating func next() -> (key: String, value: Value)? {
            guard i < record.values.count else { return nil }
            defer { i += 1 }
            return (record.shape.keys[i], record.values[i])
        }
    }

    public func makeIterator() -> Iterator { Iterator(record: self) }

    @inline(__always)
    public func sameStorage(as other: LoomRecord) -> Bool {
        shape === other.shape && LazyEdit.sameListStorage(values, other.values)
    }

    public static func == (a: LoomRecord, b: LoomRecord) -> Bool {
        guard a.shape === b.shape || (a.shape.id != UInt32.max && a.shape.id == b.shape.id) || a.shape.keys == b.shape.keys else { return false }
        return a.values == b.values
    }

    public func hash(into h: inout Hasher) {
        shape.hash(into: &h)
        h.combine(values)
    }
}

extension LoomRecord: ExpressibleByDictionaryLiteral {
    public init(dictionaryLiteral elements: (String, Value)...) {
        self.init(pairs: elements)
    }
}

public struct LoomRecordFields {
    public struct Mismatch: Error { public init() {} }

    public let record: LoomRecord

    public init(_ value: Value?) throws {
        guard case let .record(record)? = value else { throw Mismatch() }
        self.record = record
    }

    public subscript(key: String) -> Value? { record[key].flatMap { $0.isNull ? nil : $0 } }
    public func value(_ key: String) throws -> Value { guard let v = record[key] else { throw Mismatch() }; return v }
    public func text(_ key: String) throws -> String { try Self.text(value(key)) }
    public func integer(_ key: String) throws -> Int { try Self.integer(value(key)) }
    public func flag(_ key: String) throws -> Bool { try Self.flag(value(key)) }
    public func list<T>(_ key: String, _ make: (Value) throws -> T) throws -> [T] { try Self.list(value(key), make) }
    public func optional<T>(_ key: String, _ make: (Value) throws -> T) throws -> T? { try self[key].map(make) }
    public func optionalText(_ key: String) throws -> String? { try optional(key, Self.text) }
    public func optionalTexts(_ key: String) throws -> [String]? { try optional(key) { try Self.list($0, Self.text) } }
    public static func text(_ value: Value?) throws -> String { guard case let .string(s)? = value else { throw Mismatch() }; return s }
    public static func integer(_ value: Value?) throws -> Int { guard case let .int(n)? = value else { throw Mismatch() }; return Int(n) }
    public static func flag(_ value: Value?) throws -> Bool { guard case let .bool(b)? = value else { throw Mismatch() }; return b }
    public static func list<T>(_ value: Value?, _ make: (Value) throws -> T) throws -> [T] {
        guard case let .list(items)? = value else { throw Mismatch() }
        return try items.map(make)
    }
}
