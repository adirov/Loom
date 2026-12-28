import Foundation
import LoomGeometry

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
    let extractor: ListKeyExtractor
}

struct ListTarget: Hashable {
    let slot: Int
    let field: String?

    @inline(__always)
    static func from(expr: Expr, slotLimit: Int? = nil) -> ListTarget? {
        let target: ListTarget
        switch expr.fast {
        case let .operand(.slot(s)):
            target = ListTarget(slot: s, field: nil)
        case let .operand(.slotField(s, f)):
            target = ListTarget(slot: s, field: f.name)
        default:
            return nil
        }
        if let slotLimit, target.slot < 0 || target.slot >= slotLimit { return nil }
        return target
    }

    @inline(__always)
    func matches(slot: Int, fields: [String]?) -> Bool {
        guard self.slot == slot else { return false }
        guard let fields, let field else { return true }
        return fields.contains(field)
    }
}

enum ResolvedListOp {
    case insert(at: Int, item: Value)
    case remove(at: Int)
    case move(from: Int, to: Int, key: Value)
}

struct PendingListOpBatch {
    struct ListReconciliation {
        let element: ElementLink
        let applied: Int
        let items: [Value]?
    }

    let oldCount: Int
    let ops: [ResolvedListOp]
    var reconciledLists: [ObjectIdentifier: ListReconciliation] = [:]
    var activeItems: [Value]?

    var hasReconciledLists: Bool {
        reconciledLists.values.contains { $0.element.element != nil }
    }

    mutating func recordReconciliation(of list: Element, items: [Value]? = nil) {
        reconciledLists[ObjectIdentifier(list)] = ListReconciliation(element: list.link, applied: ops.count, items: items)
    }

    func reconciliation(of list: Element) -> ListReconciliation? {
        guard let reconciliation = reconciledLists[ObjectIdentifier(list)], reconciliation.element.element === list else { return nil }
        return reconciliation
    }
}

enum ListKeyExtractor: Hashable {
    case identity
    case field(LoomFieldSite)
    case fieldPath([LoomFieldSite])
    case expr(Int32, Int, itemOnly: Bool = true)
    case constant(Value)

    var keyPath: [String]? {
        switch self {
        case .identity:
            return []
        case let .field(site):
            return [site.name]
        case let .fieldPath(sites):
            return sites.map(\.name)
        case .expr, .constant:
            return nil
        }
    }

    private static func fieldPathSites(in expr: Expr, base: Int) -> [LoomFieldSite]? {
        guard expr.code.count >= 3, case let .local(l) = expr.code[0], Int(l) == base else { return nil }
        var sites: [LoomFieldSite] = []
        sites.reserveCapacity(expr.code.count - 1)
        for idx in 1..<expr.code.count {
            guard case let .field(site) = expr.code[idx] else { return nil }
            sites.append(site)
        }
        return sites
    }

    private static func classify(_ x: Int32, base: Int, exprs: [Expr]) -> ListKeyExtractor {
        let ex = exprs[Int(x)]
        switch ex.fast {
        case let .operand(.local(l)) where l == base: return .identity
        case let .operand(.localField(l, site)) where l == base: return .field(site)
        default:
            if let sites = fieldPathSites(in: ex, base: base) { return .fieldPath(sites) }
            return .expr(x, base, itemOnly: usesOnlyItem(ex, base: base))
        }
    }

    static func from(node: Node, exprs: [Expr]) -> ListKeyExtractor {
        switch node.prop(.key) {
        case let .constant(v)?: return .constant(v)
        case let .expr(x)?: return classify(x, base: Int(node.locals), exprs: exprs)
        default: return .identity
        }
    }

    static func pure(node: Node, exprs: [Expr]) -> ListKeyExtractor? {
        guard case let .expr(x)? = node.prop(.key), exprs.indices.contains(Int(x)) else { return nil }
        let extractor = classify(x, base: Int(node.locals), exprs: exprs)
        if case let .expr(_, _, itemOnly) = extractor, !itemOnly { return nil }
        return extractor
    }

    private static func usesOnlyItem(_ ex: Expr, base: Int) -> Bool {
        guard ex.deps.isEmpty, !ex.calls, !ex.code.isEmpty else { return false }
        var usesItem = false
        for instr in ex.code {
            switch instr {
            case let .local(l):
                if Int(l) != base { return false }
                usesItem = true
            case .slot, .host, .apply, .each:
                return false
            case let .call(fn, _):
                if !fn.dependsOnlyOnArguments { return false }
            default:
                break
            }
        }
        return usesItem
    }
}

private struct MovePlanner {
    private let oldIndices: [Int]
    private var pending: [Int]
    private var shifts: [Int]

    init(removed: [Int], moved: Set<Int>) {
        var indices: [Int] = []
        indices.reserveCapacity(moved.count)
        for index in removed where moved.contains(index) { indices.append(index) }
        oldIndices = indices
        pending = (0...indices.count).map { $0 & -$0 }
        shifts = [Int](repeating: 0, count: pending.count)
    }

    private static func prefix(_ tree: [Int], _ end: Int) -> Int {
        var index = end
        var total = 0
        while index > 0 {
            total += tree[index]
            index -= index & -index
        }
        return total
    }

    private static func add(_ delta: Int, to tree: inout [Int], at position: Int) {
        var index = position + 1
        while index < tree.count {
            tree[index] += delta
            index += index & -index
        }
    }

    mutating func place(oldIndex: Int?, newIndex: Int, alreadyPlaced: Int, removed: [Int]) -> (from: Int?, to: Int) {
        var from: Int?
        if let oldIndex {
            let mover = oldIndices.indices.prefixEnd { oldIndices[$0] < oldIndex }
            if mover < oldIndices.count, oldIndices[mover] == oldIndex {
                let excluded = removed.indices.prefixEnd { removed[$0] < oldIndex }
                from = oldIndex - excluded + mover + Self.prefix(shifts, mover + 1)
                Self.add(-1, to: &pending, at: mover)
                Self.add(-1, to: &shifts, at: mover + 1)
            }
        }

        let keptRank = newIndex - alreadyPlaced - 1
        let deletedBefore = removed.indices.prefixEnd { index in removed[index] - index <= keptRank }
        let predecessor = keptRank + deletedBefore
        let cutoff = oldIndices.indices.prefixEnd { oldIndices[$0] <= predecessor }
        let target = newIndex + Self.prefix(pending, cutoff)
        Self.add(1, to: &shifts, at: cutoff)
        return (from, target)
    }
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
        left.withBuffer { lp in
            right.withBuffer { rp in
                let nl = lp.count
                let nr = rp.count
                var removed: [Int] = []
                var inserted: [(newIndex: Int, item: T, oldIndex: Int?)] = []
                var updated: [(Int, T, Int)] = []
                var i = 0
                var j = 0
                var checkedL = 0
                var checkedR = 0
                while i < nl || j < nr {
                    if !assumeLeftSorted && i > checkedL && i < nl {
                        if comesBefore(lp[i], lp[i - 1]) { return nil }
                        checkedL = i
                    }
                    if j > checkedR && j < nr {
                        if comesBefore(rp[j], rp[j - 1]) { return nil }
                        checkedR = j
                    }
                    if i < nl && j < nr {
                        if id(lp[i]) == id(rp[j]) {
                            if allUpdated || !isEqual(lp[i], rp[j]) {
                                updated.append((j, rp[j], i))
                            }
                            i += 1
                            j += 1
                        } else if comesBefore(lp[i], rp[j]) || !comesBefore(rp[j], lp[i]) {
                            removed.append(i)
                            i += 1
                        } else {
                            inserted.append((j, rp[j], nil))
                            j += 1
                        }
                    } else if i < nl {
                        removed.append(i)
                        i += 1
                    } else {
                        inserted.append((j, rp[j], nil))
                        j += 1
                    }
                }
                if inserted.count <= 2 {
                    for idx in inserted.indices {
                        let target = id(inserted[idx].item)
                        inserted[idx].oldIndex = (0..<nl).last { id(lp[$0]) == target }
                    }
                } else if inserted.count <= nl / 32 {
                    var matches: [ID: Int] = [:]
                    matches.reserveCapacity(inserted.count * 2)
                    for row in inserted { matches[id(row.item)] = -1 }
                    var remaining = matches.count
                    for idx in (0..<nl).reversed() {
                        if let slot = matches.index(forKey: id(lp[idx])), matches.values[slot] == -1 {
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
                        previousIndices[id(lp[idx])] = idx
                    }
                    for idx in inserted.indices {
                        inserted[idx].oldIndex = previousIndices[id(inserted[idx].item)]
                    }
                }
                return Result(removed: removed, inserted: inserted, updated: updated)
            }
        }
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
        left.withBuffer { lp in
            right.withBuffer { rp in
                let nl = lp.count
                let nr = rp.count
                var oldIndexById: [ID: Int] = [:]
                oldIndexById.reserveCapacity(nl)
                var i = 0
                while i < nl {
                    oldIndexById[id(lp[i])] = i
                    i += 1
                }

                var matchedOld = [Int](repeating: -1, count: nr)
                var keptOldIndices: [Int] = []
                keptOldIndices.reserveCapacity(Swift.min(nl, nr))
                var j = 0
                var end = nr
                var oldEnd = nl
                if oldIndexById.count == nl {
                    while j < nl, j < nr, id(lp[j]) == id(rp[j]) {
                        matchedOld[j] = j
                        keptOldIndices.append(j)
                        j += 1
                    }
                    while end > j, oldEnd > j, id(lp[oldEnd - 1]) == id(rp[end - 1]) {
                        oldEnd -= 1
                        end -= 1
                        matchedOld[end] = oldEnd
                    }
                }
                while j < end {
                    if let oldIdx = oldIndexById[id(rp[j])] {
                        matchedOld[j] = oldIdx
                        keptOldIndices.append(oldIdx)
                    }
                    j += 1
                }

                if end < nr { keptOldIndices.append(contentsOf: oldEnd..<nl) }
                let lis = longestIncreasingSubsequence(keptOldIndices)
                let keepAll = lis.count == nl
                var stayOld = [Bool](repeating: keepAll, count: nl)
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
                    if oldIdx >= 0 && stayOld[oldIdx] {
                        if allUpdated || !isEqual(lp[oldIdx], rp[j]) {
                            updated.append((j, rp[j], oldIdx))
                        }
                    } else {
                        inserted.append((j, rp[j], oldIdx >= 0 ? oldIdx : nil))
                    }
                }
                return Result(removed: removed, inserted: inserted, updated: updated)
            }
        }
    }

    @usableFromInline
    static func longestIncreasingSubsequence(_ values: [Int]) -> [Int] {
        let n = values.count
        guard n > 0 else { return [] }
        guard let split = (1..<n).first(where: { values[$0 - 1] >= values[$0] }) else { return values }
        let dropEarlier = split == 1 || values[split - 2] < values[split]
        var last = values[dropEarlier ? split : split - 1]
        var next = split + 1
        while next < n && last < values[next] {
            last = values[next]
            next += 1
        }
        if next == n {
            var kept = values
            kept.remove(at: dropEarlier ? split - 1 : split)
            return kept
        }

        var tails: [Int] = []
        var tailIndices: [Int] = []
        var prev = [Int](repeating: -1, count: n)
        tails.reserveCapacity(n)
        tailIndices.reserveCapacity(n)
        for i in 0..<n {
            let v = values[i]
            let count = tails.count
            if count == 0 || tails[count - 1] < v {
                if count > 0 { prev[i] = tailIndices[count - 1] }
                tails.append(v)
                tailIndices.append(i)
                continue
            }
            var hi = count - 1
            var lo = 0
            while lo < hi {
                let mid = (lo + hi) >> 1
                if tails[mid] < v { lo = mid + 1 } else { hi = mid }
            }
            if lo > 0 { prev[i] = tailIndices[lo - 1] }
            tails[lo] = v
            tailIndices[lo] = i
        }
        guard var k = tailIndices.last else { return [] }
        var pos = tails.count - 1
        while pos >= 0 {
            tails[pos] = values[k]
            k = prev[k]
            pos -= 1
        }
        return tails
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
        return left.withBuffer { lp in
            var removedSet = Set<Int>(minimumCapacity: result.removed.count)
            for r in result.removed { removedSet.insert(r) }

            var movedOld = Set<Int>()
            for (_, _, oldIdx) in result.inserted {
                if let oldIdx, removedSet.contains(oldIdx) { movedOld.insert(oldIdx) }
            }

            var pureDeletes: [Int] = []
            pureDeletes.reserveCapacity(result.removed.count - movedOld.count)
            for r in result.removed where !movedOld.contains(r) {
                pureDeletes.append(r)
            }

            var ops: [LoomListOp] = []
            ops.reserveCapacity(pureDeletes.count + result.inserted.count + result.updated.count)

            for r in pureDeletes.reversed() {
                ops.append(.remove(key: key(lp[r]), at: r + indexOffset))
            }

            var planner = movedOld.isEmpty ? nil : MovePlanner(removed: result.removed, moved: movedOld)
            var movedUpdates: [(newIndex: Int, item: T, oldIdx: Int)] = []

            for (placed, insertion) in result.inserted.enumerated() {
                let (newIdx, item, previousIndex) = insertion
                let oldIdx = previousIndex.flatMap { movedOld.remove($0) }
                let (from, target) = planner?.place(
                    oldIndex: oldIdx, newIndex: newIdx, alreadyPlaced: placed, removed: result.removed
                ) ?? (nil, newIdx)
                if let oldIdx, let from {
                    if from != target {
                        ops.append(.move(key: key(lp[oldIdx]), to: target + indexOffset, from: from + indexOffset))
                    }
                    movedUpdates.append((newIndex: newIdx, item: item, oldIdx: oldIdx))
                } else {
                    ops.append(.insert(at: target + indexOffset, record: record(item)))
                }
            }

            @inline(__always)
            func appendUpdate(newIdx: Int, item: T, oldIdx: Int) {
                let k = key(item)
                if let patch, let op = patch(lp[oldIdx], item, k, newIdx + indexOffset) {
                    ops.append(op)
                } else {
                    let oldRec = record(lp[oldIdx])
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
    }

    public static func diffUpdateOp(key: Value, old: Value, new: Value, at index: Int) -> LoomListOp? {
        if LazyEdit.same(old, new) { return nil }
        if case let .record(oldRec) = old, case let .record(newRec) = new {
            if oldRec.sameStorage(as: newRec) { return nil }
            let changed = LoomRuntime.changedKeys(oldRec, newRec)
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

extension Array {
    @inlinable @inline(__always)
    func withBuffer<R>(_ body: ([Element]) throws -> R) rethrows -> R {
        try body(self)
    }
}

enum ListGap {
    private static let tailShiftsPerMove = 16

    static func isWorthMoving(from start: Int, to index: Int, count: Int) -> Bool {
        abs(index - start) <= 1 + (count - start) / tailShiftsPerMove
    }
}

extension Array {
    mutating func moveGap(_ gap: Range<Int>, to index: Int, placeholder: Element) {
        guard index != gap.lowerBound else { return }
        var moving = placeholder
        if index < gap.lowerBound {
            for position in (index..<gap.lowerBound).reversed() {
                swap(&moving, &self[position])
                swap(&moving, &self[position + gap.count])
            }
        } else {
            for position in gap.lowerBound..<index {
                swap(&moving, &self[position + gap.count])
                swap(&moving, &self[position])
            }
        }
    }

    mutating func growGap(_ gap: Range<Int>, over index: Int, placeholder: Element) {
        moveGap(gap, to: index < gap.lowerBound ? index + 1 : index, placeholder: placeholder)
    }

    mutating func insert(_ elements: [Element], atEach indices: [Int], placeholder: Element) {
        guard let first = indices.first else { return }
        if indices.indices.allSatisfy({ indices[$0] == first + $0 }) { return insert(contentsOf: elements, at: first) }
        if indices.allSatisfy({ $0 == first }) { return insert(contentsOf: elements.reversed(), at: first) }
        insert(contentsOf: repeatElement(placeholder, count: indices.count), at: first)
        var gap = first..<(first + indices.count)
        for (element, index) in zip(elements, indices) {
            moveGap(gap, to: index, placeholder: placeholder)
            self[index] = element
            gap = (index + 1)..<(index + gap.count)
        }
    }
}

@usableFromInline
struct ListSectionBuffer<Element> {
    @usableFromInline let slice: ArraySlice<Element>

    @inlinable
    init(_ slice: ArraySlice<Element>) {
        self.slice = slice
    }

    @inlinable var count: Int { slice.count }

    @inlinable
    subscript(_ index: Int) -> Element {
        slice[slice.startIndex + index]
    }
}

extension ArraySlice {
    @inlinable @inline(__always)
    func withBuffer<R>(_ body: (ListSectionBuffer<Element>) throws -> R) rethrows -> R {
        try body(ListSectionBuffer(self))
    }
}

final class LoomUnfairLock {
    private let mutex = NSLock()

    @inline(__always)
    func lock() {
        mutex.lock()
    }

    @inline(__always)
    func unlock() {
        mutex.unlock()
    }
}
