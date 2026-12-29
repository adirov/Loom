public struct LoomReversedListIndex {
    private var count = 0
    private var base = 0
    private var indices: [Int32] = []
    private var sparse: [Int: Int] = [:]

    public init(_ keys: [Int] = []) {
        count = keys.count
        guard let first = keys.first else { return }
        var lower = first
        var upper = first
        for key in keys {
            if key < lower { lower = key }
            if key > upper { upper = key }
        }
        if count < Int32.max, upper &- lower >= 0, upper &- lower < count * 2 + 64 {
            base = lower
            indices = [Int32](repeating: -1, count: upper - lower + 1)
            for (index, key) in keys.enumerated() {
                indices[key - lower] = Int32(index)
            }
        } else {
            sparse.reserveCapacity(count)
            for (index, key) in keys.enumerated() {
                sparse[key] = index
            }
        }
    }

    public subscript(key: Int) -> Int? {
        let orderIndex: Int
        if indices.isEmpty {
            guard let stored = sparse[key] else { return nil }
            orderIndex = stored
        } else {
            let offset = key &- base
            guard indices.indices.contains(offset) else { return nil }
            let stored = indices[offset]
            guard stored >= 0 else { return nil }
            orderIndex = Int(stored)
        }
        return count - 1 - orderIndex
    }

    public mutating func applyInsert(at insertionIndex: Int, inserted: ArraySlice<Int>, tail: ArraySlice<Int>, total: Int) -> Bool {
        guard count > 0, total < Int32.max, total == count + inserted.count, insertionIndex >= 0, insertionIndex == count - tail.count else { return false }
        if indices.isEmpty {
            for (offset, key) in inserted.enumerated() {
                sparse[key] = insertionIndex + offset
            }
            for (offset, key) in tail.enumerated() {
                sparse[key] = insertionIndex + inserted.count + offset
            }
            count = total
            return true
        }
        var neededUpper = base + (indices.count - 1)
        for key in inserted {
            if key < base { return false }
            if key > neededUpper { neededUpper = key }
        }
        let newSpan = (neededUpper &- base) &+ 1
        guard newSpan > 0, newSpan < total * 2 + 64, tail.allSatisfy({ indices.indices.contains($0 &- base) }) else { return false }
        if newSpan > indices.count {
            indices.append(contentsOf: repeatElement(-1, count: newSpan - indices.count))
        }
        for (offset, key) in inserted.enumerated() {
            indices[key - base] = Int32(insertionIndex + offset)
        }
        for (offset, key) in tail.enumerated() {
            indices[key - base] = Int32(insertionIndex + inserted.count + offset)
        }
        count = total
        return true
    }

    public mutating func applyRemove(at removalIndex: Int, removed: ArraySlice<Int>, tail: ArraySlice<Int>, total: Int) -> Bool {
        guard total >= 0, total == count - removed.count, removalIndex == total - tail.count, removalIndex >= 0 else { return false }
        guard total > 0 else {
            self = Self()
            return true
        }
        if indices.isEmpty {
            for key in removed {
                sparse.removeValue(forKey: key)
            }
            for (offset, key) in tail.enumerated() {
                sparse[key] = removalIndex + offset
            }
            count = total
            return true
        }
        guard indices.count <= total * 2 + 64, tail.allSatisfy({ indices.indices.contains($0 &- base) }) else { return false }
        for key in removed {
            let offset = key &- base
            if offset >= 0, offset < indices.count {
                indices[offset] = -1
            }
        }
        for (offset, key) in tail.enumerated() {
            indices[key - base] = Int32(removalIndex + offset)
        }
        count = total
        return true
    }
}

public struct LoomListPatch {
    public typealias Update = (oldPos: Int, newPos: Int, key: Int, value: Value)

    private static let limit = 16
    private let start: Int
    private let removed: Int
    private let inserted: [Value]
    private let updates: [Update]

    public init(at start: Int, removing: Int, inserting: [Value], updates: [Update]) {
        self.start = start
        removed = removing
        inserted = inserting
        self.updates = updates
    }

    public func apply(to rows: inout [Value]) {
        for update in updates {
            rows[update.oldPos] = update.value
        }
        if removed != 0 || !inserted.isEmpty {
            rows.replaceSubrange(start ..< start + removed, with: inserted)
        }
    }

    public func operations(order: [Int], rows: [Value]) -> [LoomListOp]? {
        let count = rows.count - removed + inserted.count
        guard rows.count == order.count, count > 0, !rows.isEmpty, count <= VM.collectionLimit,
              start >= 0, removed >= 0, start <= rows.count - removed, removed + inserted.count <= Self.limit else { return nil }
        var ops: [LoomListOp] = []
        ops.reserveCapacity(min(Self.limit, removed + inserted.count + updates.count))
        for index in (start ..< start + removed).reversed() {
            ops.append(.remove(key: .int(order[index]), at: index))
        }
        for (offset, value) in inserted.enumerated() {
            ops.append(.insert(at: start + offset, record: value))
        }
        for update in updates {
            guard rows.indices.contains(update.oldPos), order[update.oldPos] == update.key,
                  update.newPos >= 0, update.newPos < count else { return nil }
            if rows[update.oldPos] == update.value { continue }
            guard ops.count < Self.limit else { return nil }
            ops.append(.update(key: .int(update.key), record: update.value, at: update.newPos))
        }
        return ops
    }

    public static func operations(from old: [Value], keys before: [Int], to rows: [Value], keys after: [Int], sameOrder: Bool) -> [LoomListOp]? {
        let common = min(old.count, rows.count)
        let delta = rows.count - old.count
        guard old.count == before.count, rows.count == after.count, rows.count <= VM.collectionLimit,
              sameOrder ? delta == 0 : (common > 0 && delta != 0 && abs(delta) <= limit) else { return nil }
        var start = common
        if !sameOrder {
            start = 0
            while start < common, before[start] == after[start] { start += 1 }
        }
        var updates: [Update] = []
        for i in rows.indices where i < start || i >= start + max(0, delta) {
            let previous = i < start ? i : i - delta
            guard before[previous] == after[i] else { return nil }
            if old[previous] != rows[i] {
                guard updates.count + abs(delta) < limit else { return nil }
                updates.append((previous, i, after[i], rows[i]))
            }
        }
        let patch = Self(at: start, removing: max(0, -delta), inserting: Array(rows[start ..< start + max(0, delta)]), updates: updates)
        return patch.operations(order: before, rows: old)
    }
}

public protocol LoomListPublisher: AnyObject {
    func value(of name: String) -> Value?
    func set(_ name: String, _ value: Value)
    @discardableResult func applyListOps(_ name: String, _ edits: [LoomListOp]) -> Bool
    func publishList(_ slot: String, updates: [LoomListOp]?, count: Int, fallback: () -> [Value]) -> (rows: [Value], incremental: Bool)
}

extension LoomRustSession: LoomListPublisher {}
extension LoomTestPage: LoomListPublisher {
    public func applyListOps(_ name: String, _ edits: [LoomListOp]) -> Bool {
        guard let slot = document.slot(named: name), !edits.isEmpty else { return false }
        return pageSession?.send(LoomRustSession.listEvent(slot, nil, edits)).contains(slot) == true
    }
}

public extension LoomListPublisher {
    func publishList(_ slot: String, updates: [LoomListOp]?, count: Int, fallback: () -> [Value]) -> (rows: [Value], incremental: Bool) {
        if count <= VM.collectionLimit, let updates, applyListOps(slot, updates),
           let applied = value(of: slot)?.asList, applied.count == count {
            return (applied, true)
        }
        let rows = fallback()
        set(slot, .list(rows))
        return (rows, false)
    }
}

public struct LoomListChange {
    fileprivate let sourceCount: Int
    public let head: Int
    public let shift: Int
    public let positions: [Int]

    public init?(from previousCount: Int, to count: Int, prefixLimit: Int, invalidated: Set<Int>,
                 sameKey: (Int, Int) -> Bool, unchanged: (Int, Int) -> Bool) {
        guard previousCount >= 0, count > 0, prefixLimit >= 0 else { return nil }
        let delta = count - previousCount
        let common = min(count, previousCount)
        guard abs(delta) <= 16 else { return nil }
        var start = 0
        if delta != 0 {
            while start < common, start < 32, sameKey(start, start) { start += 1 }
            guard start < 32 || start == common else { return nil }
        }
        var result = Set<Int>()
        for i in 0 ..< common {
            let current = i < start ? i : i + max(0, delta)
            let previous = i < start ? i : i + max(0, -delta)
            if unchanged(current, previous) { continue }
            guard result.count < 64, sameKey(current, previous) else { return nil }
            result.insert(current)
        }
        if max(count, previousCount) > prefixLimit, start < prefixLimit {
            let lower = max(start, prefixLimit + min(delta, 0))
            let upper = min(count, prefixLimit + max(delta, 0))
            result.formUnion(lower ..< upper)
        }
        for index in invalidated {
            guard index >= 0, index < previousCount else { return nil }
            if index < start {
                result.insert(index)
            } else if index >= start - min(delta, 0) {
                result.insert(index + delta)
            }
        }
        guard result.count <= 64 else { return nil }
        sourceCount = previousCount
        head = start
        shift = delta
        positions = result.filter { $0 < start || $0 >= start + delta }.sorted()
    }

    public func previousIndex(for index: Int) -> Int {
        index < head ? index : index - shift
    }

    public func applyReversed(to order: inout [Int], positions: inout LoomReversedListIndex,
                              inserting keys: [Int], retiring: (Int) -> Void) {
        if shift > 0 {
            let start = order.count - head
            order.insert(contentsOf: keys, at: start)
            if !positions.applyInsert(at: start, inserted: order[start ..< start + shift], tail: order[(start + shift)...], total: order.count) {
                positions = LoomReversedListIndex(order)
            }
        } else if shift < 0 {
            let end = order.count - head
            let start = end + shift
            for index in start ..< end { retiring(order[index]) }
            let updated = positions.applyRemove(at: start, removed: order[start ..< end], tail: order[end...], total: order.count + shift)
            order.removeSubrange(start ..< end)
            if !updated { positions = LoomReversedListIndex(order) }
        }
    }
}

public struct LoomReversedTableBatch {
    public typealias Row = (key: Int, value: Value)

    private let change: LoomListChange?
    private let keys: [Int]
    private let values: [Value]
    private let patch: LoomListPatch?
    public let operations: [LoomListOp]?
    public let changesOrder: Bool
    public let previousCount: Int

    public init(count: Int, order: [Int], rows: [Value], change: LoomListChange? = nil,
                invalidating: (Int) -> Void = { _ in }, row: (Int) -> Row) {
        previousCount = rows.count
        var keys: [Int] = []
        var values: [Value] = []
        var modified: [LoomListPatch.Update] = []
        let range: Range<Int>
        if let change, change.sourceCount == rows.count, order.count == rows.count, count - rows.count == change.shift {
            self.change = change
            modified.reserveCapacity(change.positions.count)
            for index in change.positions.reversed() {
                let old = rows.count - 1 - change.previousIndex(for: index)
                invalidating(order[old])
                let result = row(index)
                modified.append((old, count - 1 - index, result.key, result.value))
            }
            range = change.head ..< change.head + max(0, change.shift)
        } else {
            self.change = nil
            range = 0 ..< count
        }
        keys.reserveCapacity(range.count)
        values.reserveCapacity(range.count)
        for index in range.reversed() {
            let result = row(index)
            keys.append(result.key)
            values.append(result.value)
        }
        self.keys = keys
        self.values = values
        if let change = self.change {
            changesOrder = change.shift != 0
            let patch = LoomListPatch(at: rows.count - change.head + min(0, change.shift),
                                      removing: max(0, -change.shift), inserting: values, updates: modified)
            self.patch = patch
            operations = patch.operations(order: order, rows: rows)
        } else {
            changesOrder = keys != order
            patch = nil
            operations = LoomListPatch.operations(from: rows, keys: order, to: values, keys: keys, sameOrder: !changesOrder)
        }
    }

    public func install(order: inout [Int], positions: inout LoomReversedListIndex, retiring: (Int) -> Void = { _ in }) {
        guard changesOrder else { return }
        if let change {
            change.applyReversed(to: &order, positions: &positions, inserting: keys, retiring: retiring)
        } else {
            order = keys
            positions = LoomReversedListIndex(keys)
        }
    }

    public func replacement(for rows: [Value]) -> [Value]? {
        guard let patch else { return values }
        guard rows.count == previousCount else { return nil }
        var result = rows
        patch.apply(to: &result)
        return result
    }

    public var completeRows: [Value]? { patch == nil ? values : nil }
}
