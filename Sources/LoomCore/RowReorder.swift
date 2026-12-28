import CLoomBridge
import Foundation
import LoomGeometry

public extension Element {
    var reorderableRow: (loop: Element, row: Element)? {
        var node: Element? = self
        while let row = node {
            if let loop = row.parent, loom_row_group(row.kind.rawValue, loop.kind.rawValue, loop.style.onMove != nil) { return (loop, row) }
            node = row.parent
        }
        return nil
    }

    var isMovableRow: Bool {
        !style.moveDisabled && !children.contains {
            loom_row_descend($0.kind.rawValue) ? !$0.isMovableRow : $0.style.moveDisabled
        }
    }

    var rowLineIsHorizontal: Bool { loom_row_horizontal(kind.rawValue) }

    func reorderIndex(of row: Element) -> Int? {
        isLazy ? row.locals.last?.asInt : children.firstIndex { $0 === row }
    }

    func movableRange(around index: Int, reach: Int = .max) -> ClosedRange<Int>? {
        let lazy = lazyRows, count = lazy == nil ? children.count : rowCount, headers = sectionRows ?? []
        guard index >= 0, index < count else { return nil }
        var first = index, last = index
        while first > 0, index - first <= reach, lazy == nil || lazy?[first - 1] != nil { first -= 1 }
        while last < count - 1, last - index <= reach, lazy == nil || lazy?[last + 1] != nil { last += 1 }
        let flags = (first...last).map { i -> UInt8 in
            (lazy == nil ? children[i] : lazy?[i]).map { $0.isMovableRow ? 2 : 1 } ?? 0
        }
        let found = loom_row_range(index, count, reach, first, flags, flags.count, lazy != nil, headers, headers.count)
        return found.low < 0 ? nil : found.low...found.high
    }

    func rowSlots(in container: Element) -> [CGRect] {
        let horizontal = container.rowLineIsHorizontal
        var end: CGFloat = 0
        return children.map { row in
            var slot = CGRect.null
            for view in row.layoutChildren {
                let r = loom_row_slot(.init(slot), .init(view.frame), view.mirroredInParent ? Double(LoomRowGeometry.mirrorWidth(container)) : .nan)
                slot = CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
            }
            let r = loom_row_empty(.init(slot), end, horizontal)
            slot = CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
            end = horizontal ? slot.maxX : slot.maxY
            return slot
        }
    }

    func reorderTarget(at point: CGPoint, moving row: Element, from hole: Int, slots: [CGRect], in container: Element, grid: Bool) -> Int? {
        let horizontal = container.rowLineIsHorizontal, mirrored = row.layoutChildren.first?.mirroredInParent == true
        let hit = loom_row_target(point.x, point.y, mirrored ? LoomRowGeometry.mirrorWidth(container) : .nan,
            container.style.logicalPadding.leading, container.style.padding.top, horizontal, grid, isLazy, hole, slots.map(LoomControlRect.init), slots.count)
        if !isLazy { return hit.index < 0 ? nil : hit.index }
        return grid ? gridIndex(at: CGPoint(x: hit.x, y: hit.y)) : lazyIndex(atMain: horizontal ? hit.x : hit.y)
    }
}
