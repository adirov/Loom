import Foundation

package struct LoomHeldRow: Equatable {
    package let key: Value
    package var offset: CGFloat
    package var index: Int?

    package init(key: Value, offset: CGFloat) { (self.key, self.offset) = (key, offset) }

    package func place(in scroll: Element, of runtime: LoomRustSession) -> (index: Int, target: CGFloat?)? {
        for rows in runtime.lazyForEaches {
            guard let (owner, top) = rows.verticalListPlace, owner === scroll, let found = runtime.lazyIndex(of: key, in: rows, hint: index), rows.rowOffsets.indices.contains(found), found < rows.rowCount else { continue }
            let target = min(max(0, top + rows.rowOffsets[found] - offset), scroll.maxScrollOffset)
            return (found, target == scroll.scrollOffset.y ? nil : target)
        }
        return nil
    }

    package func settledOffset(in scroll: Element, of runtime: LoomRustSession) -> CGFloat? {
        for rows in runtime.lazyForEaches {
            guard let (owner, top) = rows.verticalListPlace, owner === scroll, let index, index >= 0, index < rows.rowCount,
                  rows.lazyRows?[index] != nil, runtime.lazyIndex(of: key, in: rows, hint: index) == index, index < rows.rowOffsets.count else { continue }
            let settled = top + rows.rowOffsets[index] - scroll.scrollOffset.y
            return abs(settled - offset) > 0.01 ? settled : nil
        }
        return nil
    }
}

package struct LoomHeldRows {
    package struct Hold {
        package weak var scroll: Element?
        package var row: LoomHeldRow
        package let once: Bool
    }

    package var first: LoomHeldRow?
    package var lists: [ObjectIdentifier: Hold] = [:]

    package init() {}

    package var isEmpty: Bool { first == nil && lists.isEmpty }
    package var needsPlacement: Bool { first.map { $0.index == nil } == true || lists.values.contains { $0.row.index == nil } }
    package var movesRows: Bool { lists.values.contains { $0.once } }

    package mutating func set(_ row: LoomHeldRow?, in scroll: Element, once: Bool = false) {
        lists[ObjectIdentifier(scroll)] = row.map { Hold(scroll: scroll, row: $0, once: once) }
    }

    package func holds(_ scroll: Element, firstScroll: @autoclosure () -> Element?) -> Bool {
        (first != nil && scroll === firstScroll()) || lists[ObjectIdentifier(scroll)]?.scroll === scroll
    }

    package mutating func release(_ scroll: Element?, firstScroll: @autoclosure () -> Element?) {
        guard let scroll else { self = LoomHeldRows(); return }
        if first != nil, scroll === firstScroll() { first = nil }
        lists[ObjectIdentifier(scroll)] = nil
    }

    package mutating func finishUpdate() {
        if movesRows { lists = lists.filter { !$0.value.once } }
    }

    package subscript(id: ObjectIdentifier?) -> LoomHeldRow? {
        get {
            guard let id else { return first }
            return lists[id]?.row
        }
        set {
            guard let id else { first = newValue; return }
            if let newValue { lists[id]?.row = newValue } else { lists[id] = nil }
        }
    }
}
