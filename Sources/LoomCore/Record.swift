import Foundation
import Synchronization

public final class LoomShape {
    public let id: UInt32
    public let keys: [String]
    private let keysHash: Int?
    private let isOrdered: Bool
    private let lookup: [String: Int]?

    fileprivate init(id: UInt32, keys: [String], editing old: LoomShape? = nil) {
        self.id = id
        self.keys = keys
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

    private static func hash(_ keys: [String]) -> Int {
        var h = Hasher()
        h.combine(keys)
        return h.finalize()
    }

    static func ascend(_ keys: [String]) -> Bool {
        for i in keys.indices.dropFirst() where !(keys[i - 1] < keys[i]) { return false }
        return true
    }

    static let linearLimit = 12
    static let sharedLimit = 64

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
        self === other || keys.count > LoomShape.sharedLimit && keys.count == other.keys.count && InternKey(keys: keys) == InternKey(keys: other.keys)
    }

    func hash(into h: inout Hasher) { h.combine(keysHash ?? LoomShape.hash(keys)) }

    public static let empty = LoomShape(id: 1, keys: [])

    static func detached(sorted keys: [String]) -> LoomShape {
        keys.isEmpty ? empty : LoomShape(id: UInt32.max, keys: keys)
    }

    private struct InternKey: Hashable {
        let keys: [String]

        static func == (a: Self, b: Self) -> Bool {
            a.keys.elementsEqual(b.keys, by: LoomText.identical)
        }

        func hash(into h: inout Hasher) { h.combine(keys) }
    }

    static let lock = NSLock()
    private static var table: [InternKey: LoomShape] = [InternKey(keys: []): empty]
    private static var nextId: UInt32 = 2
    static let internLimit = 1 << 14
    private static var recentShapes = [LoomShape?](repeating: nil, count: 32)
    static let pairFormLimit = 16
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
        if pairForms[count].count < pairFormLimit {
            pairForms[count].append(form)
        } else {
            pairForms[count][Int(form.shape.id) % pairFormLimit] = form
        }
    }

    public static func of(sorted keys: [String]) -> LoomShape { of(sorted: keys, editing: nil) }

    private static func of(sorted keys: [String], editing old: LoomShape?) -> LoomShape {
        if keys.isEmpty { return empty }
        lock.lock()
        defer { lock.unlock() }
        let slot = recentSlot(count: keys.count)
        let key = InternKey(keys: keys)
        if let s = recentShapes[slot], s.keys.count == keys.count, InternKey(keys: s.keys) == key { return s }
        let isShared = keys.count <= sharedLimit
        if isShared, let s = table[key] {
            remember(s, at: slot)
            return s
        }
        let s = LoomShape(id: nextId, keys: keys, editing: old)
        nextId &+= 1
        if nextId == 0 { nextId = 2 }
        if isShared, table.count < internLimit { table[key] = s }
        remember(s, at: slot)
        return s
    }

    private static func recentSlot(count: Int) -> Int { count & 15 | (count > sharedLimit ? 16 : 0) }

    private static func remember(_ s: LoomShape, at i: Int) {
        var list: [LoomShape?] = []
        swap(&list, &recentShapes)
        list[i] = s
        swap(&list, &recentShapes)
    }

    static func recent(count: Int) -> LoomShape? {
        lock.lock()
        defer { lock.unlock() }
        let recent = recentShapes[recentSlot(count: count)]
        return recent
    }

    public static func of(_ keys: [String]) -> LoomShape {
        if keys.count < 2 { return of(sorted: keys) }
        var sorted = keys
        sorted.sort()
        var count = 1
        for i in 1..<sorted.count where sorted[i] != sorted[count - 1] {
            if count != i { sorted[count] = sorted[i] }
            count += 1
        }
        if count < sorted.count { sorted.removeLast(sorted.count - count) }
        return of(sorted: sorted)
    }

    public static func builder(_ keys: [String]) -> LoomShapeBuilder { LoomShapeBuilder(keys) }

    func inserting(_ key: String) -> (shape: LoomShape, at: Int) {
        var at = 0
        if isOrdered {
            at = LoomShape.insertionIndex(of: key, in: keys)
        } else {
            while at < keys.count, keys[at] < key { at += 1 }
        }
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
        guard pairs[0].0 == keys[0] else { return nil }
        for i in keys.indices where !LoomText.identical(pairs[i].0, keys[i]) { return nil }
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
        let literal = LoomRecordLiteral(keys)
        shape = literal.shape
        source = literal.source
        identity = literal.isPlain
    }

    public func make(_ values: [Value]) -> Value {
        .record(record(values))
    }

    @_disfavoredOverload
    public func make(_ values: Value...) -> Value { .record(record(values)) }

    public func record(_ values: [Value]) -> LoomRecord {
        if identity, values.count == shape.count { return LoomRecord(shape: shape, values: values) }
        return LoomRecord(shape: shape, values: LoomRecordLiteral.permuted(values, 0, source))
    }
}

public final class LoomRecordLiteral: Hashable {
    public let keys: [String]
    public let shape: LoomShape
    let source: [Int]
    let isPlain: Bool

    public init(_ keys: [String]) {
        self.keys = keys
        let shape = LoomShape.of(keys)
        self.shape = shape
        if keys == shape.keys {
            self.source = Array(keys.indices)
            self.isPlain = true
            return
        }
        var source = [Int](repeating: -1, count: shape.count)
        for (i, k) in keys.enumerated() {
            if let index = shape.index(of: k) { source[index] = i }
        }
        self.source = source
        self.isPlain = false
    }

    static func permuted(_ values: [Value], _ base: Int, _ source: [Int]) -> [Value] {
        var out: [Value] = []
        out.reserveCapacity(source.count)
        let end = values.count
        for j in source {
            let i = base + j
            out.append(i < end ? values[i] : .null)
        }
        return out
    }

    @inline(__always)
    func make(_ values: ValueBuffer, from base: Int) -> LoomRecord {
        let end = Swift.min(values.count, base + shape.count)
        if isPlain { return LoomRecord(shape: shape, values: base < end ? Array(values[base..<end]) : []) }
        var out: [Value] = []
        out.reserveCapacity(source.count)
        for j in source {
            out.append(values.at(base + j) ?? .null)
        }
        return LoomRecord(shape: shape, values: out)
    }

    @inline(__always)
    func make(_ values: [Value], from base: Int) -> LoomRecord {
        if isPlain, base == 0, values.count == shape.count { return LoomRecord(shape: shape, values: values) }
        if isPlain { return LoomRecord(shape: shape, values: Array(values[base..<Swift.min(values.count, base + shape.count)])) }
        return LoomRecord(shape: shape, values: LoomRecordLiteral.permuted(values, base, source))
    }

    public static func == (a: LoomRecordLiteral, b: LoomRecordLiteral) -> Bool { a.keys == b.keys }
    public func hash(into h: inout Hasher) { h.combine(keys) }
}

public class LoomFieldSite: Hashable, CustomDebugStringConvertible {
    public let name: String

    fileprivate init(_ name: String) { self.name = name }
    public var debugDescription: String { String(reflecting: name) }

    public static func make(_ name: String) -> LoomFieldSite {
        if #available(macOS 15, *) { return CachedFieldSite(name) }
        return LoomFieldSite(name)
    }

    fileprivate var cache: UInt64 {
        get { 0 }
        set {}
    }

    @inline(__always)
    public func read(_ r: LoomRecord) -> Value {
        let c = cache
        if UInt32(truncatingIfNeeded: c >> 32) == r.shape.id {
            let i = Int(UInt32(truncatingIfNeeded: c))
            return i < r.values.count ? r.values[i] : .null
        }
        return miss(r)
    }

    @inline(__always)
    func read(value: Value) -> Value? {
        let c = cache
        guard let id = value.recordShapeID else { return nil }
        if UInt32(truncatingIfNeeded: c >> 32) == id { return value.recordField(Int(UInt32(truncatingIfNeeded: c))) }
        guard case let .record(r) = value else { return nil }
        return miss(r)
    }

    private func miss(_ r: LoomRecord) -> Value {
        let shape = r.shape
        let index = shape.index(of: name)
        if shape.id != UInt32.max {
            cache = UInt64(shape.id) << 32 | UInt64(index.map(UInt32.init) ?? UInt32.max)
        }
        guard let index else { return .null }
        return r.values[index]
    }

    public static func == (a: LoomFieldSite, b: LoomFieldSite) -> Bool { a.name == b.name }
    public func hash(into h: inout Hasher) { h.combine(name) }
}

@available(macOS 15, *)
private final class CachedFieldSite: LoomFieldSite {
    private let word = Atomic<UInt64>(0)

    override var cache: UInt64 {
        get { word.load(ordering: .relaxed) }
        set { word.store(newValue, ordering: .relaxed) }
    }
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
                guard let i = dictionary.index(forKey: k), LoomText.identical(dictionary[i].key, k) else { break }
                vals.append(dictionary[i].value)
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

    mutating func takeList(at index: Int) -> [Value]? {
        guard index >= 0, index < values.count else { return nil }
        var value = Value.null
        swap(&value, &values[index])
        if case let .list(list) = value { return list }
        values[index] = value
        return nil
    }

    mutating func putValue(_ value: Value, at index: Int) {
        values[index] = value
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

extension Value {
    @inline(__always)
    var recordShapeID: UInt32? {
        if case let .record(r) = self { return r.shape.id }
        return nil
    }

    @inline(__always)
    func recordField(_ i: Int) -> Value {
        if case let .record(r) = self { return i < r.values.count ? r.values[i] : .null }
        return .null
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
