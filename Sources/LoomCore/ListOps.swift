import Foundation
import CLoomBridge

public enum LoomListOps {
    public static var enabled: Bool = ProcessInfo.processInfo.environment["TG_LOOM_LIST_OPS"] != "0"
    public static var offMain: Bool = ProcessInfo.processInfo.environment["TG_LOOM_OFFMAIN_LIST_OPS"] == "1"
}

public enum LoomListOp: Equatable {
    case insert(at: Int, record: Value)
    case update(key: Value, record: Value, at: Int? = nil)
    case patch(key: Value, fields: [String: Value], at: Int? = nil)
    case remove(key: Value, at: Int? = nil)
    case move(key: Value, to: Int, from: Int? = nil)

    public var changesStructure: Bool {
        switch self {
        case .insert, .remove, .move: return true
        case .update, .patch: return false
        }
    }
}

public struct LoomKeyedListSlot: Hashable {
    public let slot: Int
    public let slotName: String
    public let field: String?
    public let keyPath: [String]?
    public let isLazy: Bool
}

public enum LoomListMerge {
    public struct Result<T> {
        public let removed: [Int]
        public let inserted: [(newIndex: Int, item: T, oldIndex: Int?)]
        public let updated: [(newIndex: Int, item: T, oldIndex: Int)]

        @inlinable
        public init(removed: [Int], inserted: [(newIndex: Int, item: T, oldIndex: Int?)], updated: [(newIndex: Int, item: T, oldIndex: Int)]) {
            self.removed = removed
            self.inserted = inserted
            self.updated = updated
        }
    }

    @inlinable
    public static func mergeSorted<T, ID: Hashable>(
        left: [T],
        right: [T],
        id: (T) -> ID,
        isEqual: (T, T) -> Bool,
        comesBefore: (T, T) -> Bool,
        allUpdated: Bool = false,
        assumeLeftSorted: Bool = false
    ) -> Result<T>? {
        mergeSorted(left: left[...], right: right[...], id: id, isEqual: isEqual, comesBefore: comesBefore, allUpdated: allUpdated, assumeLeftSorted: assumeLeftSorted)
    }

    @inlinable
    public static func mergeSorted<T, ID: Hashable>(
        left: ArraySlice<T>,
        right: ArraySlice<T>,
        id: (T) -> ID,
        isEqual: (T, T) -> Bool,
        comesBefore: (T, T) -> Bool,
        allUpdated: Bool = false,
        assumeLeftSorted: Bool = false
    ) -> Result<T>? {
        let nl = left.count
        let nr = right.count
        var removed: [Int] = []
        var inserted: [(newIndex: Int, item: T, oldIndex: Int?)] = []
        var updated: [(Int, T, Int)] = []
        var i = 0
        var j = 0
        var checkedL = 0
        var checkedR = 0
        while i < nl || j < nr {
            if !assumeLeftSorted && i > checkedL && i < nl {
                if comesBefore(left[relative: i], left[relative: i - 1]) { return nil }
                checkedL = i
            }
            if j > checkedR && j < nr {
                if comesBefore(right[relative: j], right[relative: j - 1]) { return nil }
                checkedR = j
            }
            if i < nl && j < nr {
                if id(left[relative: i]) == id(right[relative: j]) {
                    if allUpdated || !isEqual(left[relative: i], right[relative: j]) {
                        updated.append((j, right[relative: j], i))
                    }
                    i += 1
                    j += 1
                } else if comesBefore(left[relative: i], right[relative: j]) || !comesBefore(right[relative: j], left[relative: i]) {
                    removed.append(i)
                    i += 1
                } else {
                    inserted.append((j, right[relative: j], nil))
                    j += 1
                }
            } else if i < nl {
                removed.append(i)
                i += 1
            } else {
                inserted.append((j, right[relative: j], nil))
                j += 1
            }
        }
        if inserted.count <= 2 {
            for idx in inserted.indices {
                let target = id(inserted[idx].item)
                inserted[idx].oldIndex = (0..<nl).last { id(left[relative: $0]) == target }
            }
        } else if inserted.count <= nl / 32 {
            var matches: [ID: Int] = [:]
            matches.reserveCapacity(inserted.count * 2)
            for row in inserted { matches[id(row.item)] = -1 }
            var remaining = matches.count
            for idx in (0..<nl).reversed() {
                if let slot = matches.index(forKey: id(left[relative: idx])), matches.values[slot] == -1 {
                    matches.values[slot] = idx
                    remaining -= 1
                    if remaining == 0 { break }
                }
            }
            for idx in inserted.indices {
                if let old = matches[id(inserted[idx].item)], old >= 0 {
                    inserted[idx].oldIndex = old
                }
            }
        } else if nl > 0 {
            var previousIndices: [ID: Int] = [:]
            previousIndices.reserveCapacity(nl)
            for idx in 0..<nl {
                previousIndices[id(left[relative: idx])] = idx
            }
            for idx in inserted.indices {
                inserted[idx].oldIndex = previousIndices[id(inserted[idx].item)]
            }
        }
        return Result(removed: removed, inserted: inserted, updated: updated)
    }

    @inlinable
    public static func mergeKeyed<T, ID: Hashable>(
        left: [T],
        right: [T],
        id: (T) -> ID,
        isEqual: (T, T) -> Bool,
        allUpdated: Bool = false
    ) -> Result<T> {
        mergeKeyed(left: left[...], right: right[...], id: id, isEqual: isEqual, allUpdated: allUpdated)
    }

    @inlinable
    public static func mergeKeyed<T, ID: Hashable>(
        left: ArraySlice<T>,
        right: ArraySlice<T>,
        id: (T) -> ID,
        isEqual: (T, T) -> Bool,
        allUpdated: Bool = false
    ) -> Result<T> {
        let nl = left.count
        let nr = right.count
        var oldIndexById: [ID: Int] = [:]
        oldIndexById.reserveCapacity(nl)
        var i = 0
        while i < nl {
            oldIndexById[id(left[relative: i])] = i
            i += 1
        }

        var matchedOld = [Int](repeating: -1, count: nr)
        var j = 0
        var end = nr
        var oldEnd = nl
        if oldIndexById.count == nl {
            while j < nl, j < nr, id(left[relative: j]) == id(right[relative: j]) {
                matchedOld[j] = j
                j += 1
            }
            while end > j, oldEnd > j, id(left[relative: oldEnd - 1]) == id(right[relative: end - 1]) {
                oldEnd -= 1
                end -= 1
                matchedOld[end] = oldEnd
            }
        }
        let covered = j == oldEnd && oldIndexById.count == nl
        var hasNew = false
        for position in j..<end {
            if let index = oldIndexById[id(right[relative: position])] { matchedOld[position] = index }
            else { hasNew = true }
        }
        let lis = covered ? [] : longestIncreasingSubsequence(hasNew ? matchedOld.filter { $0 >= 0 } : matchedOld)
        let keepAll = covered || lis.count == nl
        var stayOld = [Bool](repeating: false, count: keepAll ? 0 : nl)
        var removed: [Int] = []
        if !keepAll {
            for oldIdx in lis { stayOld[oldIdx] = true }
            removed.reserveCapacity(nl - lis.count)
            for idx in 0..<nl where !stayOld[idx] { removed.append(idx) }
        }
        var inserted: [(Int, T, Int?)] = []
        var updated: [(Int, T, Int)] = []
        for j in 0..<nr {
            let oldIdx = matchedOld[j]
            if oldIdx >= 0 && (keepAll || stayOld[oldIdx]) {
                if allUpdated || !isEqual(left[relative: oldIdx], right[relative: j]) {
                    updated.append((j, right[relative: j], oldIdx))
                }
            } else {
                inserted.append((j, right[relative: j], oldIdx >= 0 ? oldIdx : nil))
            }
        }
        return Result(removed: removed, inserted: inserted, updated: updated)
    }

    @usableFromInline
    static func longestIncreasingSubsequence(_ values: [Int]) -> [Int] {
        guard values.count > 1 else { return values }
        var out = [Int](repeating: 0, count: values.count + 1)
        guard loom_list_subsequence(values, values.count, &out, out.count) == LOOM_BRIDGE_DONE, out[0] > 0, out[0] < values.count else { return values }
        return Array(out[1...out[0]])
    }

    public static func ops<T>(
        from result: Result<T>,
        left: [T],
        key: (T) -> Value,
        record: (T) -> Value,
        patch: ((_ old: T, _ new: T, _ key: Value, _ at: Int) -> LoomListOp?)? = nil
    ) -> [LoomListOp] {
        ops(from: result, left: left[...], indexOffset: 0, key: key, record: record, patch: patch)
    }

    public static func ops<T>(
        from result: Result<T>,
        left: ArraySlice<T>,
        indexOffset: Int = 0,
        key: (T) -> Value,
        record: (T) -> Value,
        patch: ((_ old: T, _ new: T, _ key: Value, _ at: Int) -> LoomListOp?)? = nil
    ) -> [LoomListOp] {
        if result.removed.isEmpty && result.inserted.isEmpty && result.updated.isEmpty { return [] }
        var ops: [LoomListOp] = []
        ops.reserveCapacity(result.removed.count + result.inserted.count + result.updated.count)
        var movedUpdates: [(newIndex: Int, item: T, oldIdx: Int)] = []
        if result.removed.isEmpty {
            for (index, item, _) in result.inserted { ops.append(.insert(at: index + indexOffset, record: record(item))) }
        } else {
            var pairs: [Int] = []
            pairs.reserveCapacity(result.inserted.count * 2)
            for (index, _, old) in result.inserted {
                pairs.append(index)
                pairs.append(old ?? -1)
            }
            let deleted = result.removed.count
            var plan = [Int](repeating: 0, count: deleted + pairs.count)
            guard loom_list_placements(result.removed, deleted, pairs, pairs.count, &plan, plan.count) == LOOM_BRIDGE_DONE else { return [] }
            for r in plan.prefix(deleted).reversed() where r >= 0 {
                ops.append(.remove(key: key(left[relative: r]), at: r + indexOffset))
            }
            for (position, insertion) in result.inserted.enumerated() {
                let target = plan[deleted + position * 2], from = plan[deleted + position * 2 + 1]
                if from >= 0, let old = insertion.oldIndex {
                    if from != target { ops.append(.move(key: key(left[relative: old]), to: target + indexOffset, from: from + indexOffset)) }
                    movedUpdates.append((insertion.newIndex, insertion.item, old))
                } else {
                    ops.append(.insert(at: target + indexOffset, record: record(insertion.item)))
                }
            }
        }

        @inline(__always)
        func appendUpdate(newIdx: Int, item: T, oldIdx: Int) {
            let k = key(item)
            if let patch, let op = patch(left[relative: oldIdx], item, k, newIdx + indexOffset) {
                ops.append(op)
            } else {
                let oldRec = record(left[relative: oldIdx])
                let newRec = record(item)
                if let op = LoomListMerge.diffUpdateOp(key: k, old: oldRec, new: newRec, at: newIdx + indexOffset) {
                    ops.append(op)
                }
            }
        }

        for (newIdx, item, oldIdx) in movedUpdates {
            appendUpdate(newIdx: newIdx, item: item, oldIdx: oldIdx)
        }

        for (newIdx, item, oldIdx) in result.updated {
            appendUpdate(newIdx: newIdx, item: item, oldIdx: oldIdx)
        }

        return ops
    }

    private static func changedKeys(_ old: LoomRecord, _ new: LoomRecord) -> [String] {
        if old.sameStorage(as: new) { return [] }
        var keys: [String] = []
        if old.shape.hasSameKeys(as: new.shape) {
            let a = old.values, b = new.values
            for i in 0..<a.count where !LazyEdit.same(a[i], b[i]) { keys.append(old.shape.keys[i]) }
            return keys
        }
        for (k, v) in old where new[k].map({ !LazyEdit.same(v, $0) }) ?? true { keys.append(k) }
        for (k, _) in new where old[k] == nil { keys.append(k) }
        return keys
    }

    public static func diffUpdateOp(key: Value, old: Value, new: Value, at index: Int) -> LoomListOp? {
        if LazyEdit.same(old, new) { return nil }
        if case let .record(oldRec) = old, case let .record(newRec) = new {
            if oldRec.sameStorage(as: newRec) { return nil }
            let changed = changedKeys(oldRec, newRec)
            if changed.isEmpty { return nil }
            if changed.count <= 12 && changed.count * 2 < newRec.count {
                var fields: [String: Value] = [:]
                fields.reserveCapacity(changed.count)
                var allPresent = true
                for f in changed {
                    if let v = newRec[f] {
                        fields[f] = v
                    } else {
                        allPresent = false
                        break
                    }
                }
                if allPresent { return .patch(key: key, fields: fields, at: index) }
            }
        }
        return .update(key: key, record: new, at: index)
    }

    public static func diff<T, ID: Hashable>(
        left: [T],
        right: [T],
        id: (T) -> ID,
        isEqual: (T, T) -> Bool,
        comesBefore: ((T, T) -> Bool)? = nil,
        key: (T) -> Value,
        record: (T) -> Value,
        patch: ((_ old: T, _ new: T, _ key: Value, _ at: Int) -> LoomListOp?)? = nil
    ) -> [LoomListOp] {
        let merged: Result<T>
        if let comesBefore, let sorted = mergeSorted(left: left, right: right, id: id, isEqual: isEqual, comesBefore: comesBefore) {
            merged = sorted
        } else {
            merged = mergeKeyed(left: left, right: right, id: id, isEqual: isEqual)
        }
        return ops(from: merged, left: left, key: key, record: record, patch: patch)
    }
}

extension ArraySlice {
    @inlinable subscript(relative index: Int) -> Element { self[startIndex + index] }
}
