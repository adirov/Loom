import Foundation
import LoomCore

package protocol HostTextCache: AnyObject {
    func remove(_ id: String, through generation: UInt64)
}

public final class LoomHostText {
    public static let shared = LoomHostText()
    private static let generationLock = NSLock()
    private static var generation: UInt64 = 0
    private let lock = NSLock()

    private typealias Retired = (id: String, entry: Entry)

    private static func nextGenerations(_ count: Int) -> UInt64? {
        generationLock.lock()
        defer { generationLock.unlock() }
        guard UInt64(count) <= UInt64.max - generation else { return nil }
        let first = generation + 1
        generation += UInt64(count)
        return first
    }

    private struct Entry {
        let layout: LoomHostTextLayout
        let generation: UInt64
        var previous: String?
        var next: String?
        var caches = LoomWeakSet<AnyObject>()
    }

    private let limit: Int
    private let costLimit: Int
    let keepsTextForRegistration: Bool
    private var entries: [String: Entry] = [:]
    private var oldest: String?
    private var newest: String?
    private var totalCost = 0
    private var cachedNames: Value?
    private var nameVersion: UInt64 = 0 { didSet { cachedNames = nil } }

    var registeredNames: (version: UInt64, list: Value) {
        lock.withLock {
            let names = cachedNames ?? .list(entries.keys.map(Value.string))
            cachedNames = names
            return (nameVersion, names)
        }
    }

    public init(limit: Int = 4000, costLimit: Int = 24 * 1024 * 1024, keepsTextForRegistration: Bool = false) {
        self.limit = max(0, limit)
        self.costLimit = max(0, costLimit)
        self.keepsTextForRegistration = keepsTextForRegistration
    }

    func isNewestRegistration(_ generation: UInt64) -> Bool {
        keepsTextForRegistration && lock.withLock { (newest.flatMap { entries[$0]?.generation } ?? 0) == generation }
    }

    @discardableResult
    public func register(_ id: String, _ layout: LoomHostTextLayout) -> UInt64 {
        retiring { retired in
            let generation = Self.nextGenerations(1) ?? UInt64.max
            remove(id, into: &retired, replacing: true)
            linkNewest(id, Entry(layout: layout, generation: generation))
            totalCost += layout.estimatedCost
            while let oldest, entries.count > limit || totalCost > costLimit { remove(oldest, into: &retired) }
            return generation
        }
    }

    public func admit(_ batch: [(id: String, layout: LoomHostTextLayout)]) -> [UInt64]? {
        guard Set(batch.map(\.id)).count == batch.count else { return nil }
        let batchCost = batch.reduce(0) { $0 + $1.layout.estimatedCost }
        lock.lock()
        defer { lock.unlock() }
        guard batch.count <= limit - entries.count, batchCost <= costLimit - totalCost,
              !batch.contains(where: { entries[$0.id] != nil }),
              let first = Self.nextGenerations(batch.count) else { return nil }

        totalCost += batchCost
        return batch.enumerated().map { offset, item in
            let generation = first + UInt64(offset)
            linkNewest(item.id, Entry(layout: item.layout, generation: generation))
            return generation
        }
    }

    public func unregister(_ id: String) {
        retiring { retired in
            _ = Self.nextGenerations(1)
            remove(id, into: &retired)
        }
    }

    public func removeScope(_ scope: String) {
        retiring { retired in
            _ = Self.nextGenerations(1)
            let ids = entries.keys.filter { id in
                guard let separator = id.unicodeScalars.firstIndex(of: "/") else { return false }
                return id[..<separator] == scope
            }
            for id in ids { remove(id, into: &retired) }
        }
    }

    public func purge(keepingNewest count: Int) {
        retiring { retired in
            while let oldest, entries.count > max(0, count) { remove(oldest, into: &retired) }
        }
    }

    private func retiring<R>(_ update: (inout [Retired]) -> R) -> R {
        var retired: [Retired] = []
        let result = lock.withLock { update(&retired) }
        for (id, entry) in retired {
            for case let cache as HostTextCache in entry.caches.live { cache.remove(id, through: entry.generation) }
        }
        return result
    }

    private func linkNewest(_ id: String, _ entry: Entry) {
        if entries[id] == nil { nameVersion &+= 1 }
        var entry = entry
        entry.previous = newest
        entry.next = nil
        entries[id] = entry
        if let newest { entries[newest]?.next = id } else { oldest = id }
        newest = id
    }

    private func remove(_ id: String, into retired: inout [Retired], replacing: Bool = false) {
        guard let entry = replacing ? entries[id] : entries.removeValue(forKey: id) else { return }
        if !replacing { nameVersion &+= 1 }
        unlink(entry)
        totalCost -= entry.layout.estimatedCost
        retired.append((id, entry))
    }

    private func unlink(_ entry: Entry) {
        if let previous = entry.previous { entries[previous]?.next = entry.next } else { oldest = entry.next }
        if let next = entry.next { entries[next]?.previous = entry.previous } else { newest = entry.previous }
    }

    public func entry(_ id: String) -> (layout: LoomHostTextLayout, generation: UInt64)? {
        entry(id, attaching: nil)
    }

    package func entry(_ id: String, attaching cache: HostTextCache?) -> (layout: LoomHostTextLayout, generation: UInt64)? {
        lock.lock()
        defer { lock.unlock() }
        guard let entry = entries[id] else { return nil }
        if id != newest {
            unlink(entry)
            linkNewest(id, entry)
        }
        if let cache, !entry.caches.contains(cache) { entries[id]?.caches.insert(cache) }
        return (entry.layout, entry.generation)
    }

    func isCurrent(_ id: String, _ generation: UInt64) -> Bool { lock.withLock { entries[id]?.generation == generation } }

    public func layout(_ id: String) -> LoomHostTextLayout? { entry(id)?.layout }

    public var count: Int { lock.withLock { entries.count } }
    public var cost: Int { lock.withLock { totalCost } }

    public func removeAll() { purge(keepingNewest: 0) }

    public static let spanShape = LoomShape.of(sorted: ["gen", "host", "text"])

    @inline(__always)
    public static func span(id: String, generation: some BinaryInteger, text: String) -> Value {
        .record(LoomRecord(shape: spanShape, values: [.int(Int(generation)), .string(id), .string(text)]))
    }

    @inline(__always)
    public static func spans(id: String, generation: some BinaryInteger, text: String) -> Value {
        .list([span(id: id, generation: generation, text: text)])
    }

    public static func id(_ spans: Value) -> String? {
        guard case let .list(items) = spans, items.count == 1, case let .record(record) = items[0],
              let id = record["host"]?.asString, !id.isEmpty else { return nil }
        return id
    }
}

public struct LoomHostTextPublication {
    public let size: CGSize
    public let spans: Value
}

extension LoomHostText {
    @discardableResult
    public func publish(_ id: String, spans: Value, font: FontSpec, color: ColorRef? = nil, theme: LoomTheme, maxWidth: CGFloat,
                        alignment: LoomTextAlignment = .natural, lineLimit: Int? = nil, fixedColors: Bool = true) -> LoomHostTextPublication? {
        let parsed: LoomParsedSpans
        if case let .spans(value) = spans, !value.isEmpty || value.string.isEmpty {
            parsed = value
        } else {
            let rich = LoomSpans.parse(spans)
            parsed = rich.runs.isEmpty ? LoomParsedSpans(plain: rich.string) : LoomParsedSpans(rich)
        }
        guard !parsed.string.isEmpty, let layout = TextSystem.shapeSpans(parsed, font: font, color: color, theme: theme, maxWidth: maxWidth,
                                                                   alignment: alignment, lineLimit: lineLimit) else {
            unregister(id)
            return nil
        }
        let generation = register(id, fixedColors ? layout.withFixedColors() : layout)
        return LoomHostTextPublication(size: layout.size, spans: LoomHostText.spans(id: id, generation: generation, text: parsed.string))
    }
}
