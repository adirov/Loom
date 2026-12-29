import CLoomBridge
import Foundation

open class RowDrag {
    public enum Fate: UInt8 { case goesOn, reverts, ends }
    public let loop: Element, row: Element, container: Element
    public var drag: ReorderDrag
    private let runtime: LoomRuntime
    private var order: [Int]?, slots: [CGRect] = []

    public init?(_ loop: Element, _ row: Element, in runtime: LoomRuntime, down: CGPoint, slot: CGRect) {
        guard let container = row.layoutChildren.first?.layoutParent, let index = loop.reorderIndex(of: row), let range = loop.movableRange(around: index) else { return nil }
        (self.loop, self.row, self.container, self.runtime) = (loop, row, container, runtime)
        drag = ReorderDrag(from: index, range: range, down: down, row: slot, horizontal: container.rowLineIsHorizontal, hold: loop.style.hold,
                           grid: loom_row_grid(loop.isLazyGrid, container.kind == .grid, row.layoutChildren.count), lazy: loop.isLazy)
    }

    public var isCurrent: Bool {
        var top = loop
        while let parent = top.parent { top = parent }
        return loom_row_current(row.parent === loop, loop.reorderIndex(of: row) ?? -1, drag.hole, loop.displayOrder == order, top === runtime.root)
    }

    public func fate(isBusy: Bool) -> Fate {
        return Fate(rawValue: loom_row_fate(isBusy, isCurrent, drag.phase.rawValue)) ?? .goesOn
    }

    public func lift(at origin: CGPoint) -> Bool {
        order = loop.displayOrder
        guard isCurrent else { return false }
        if !drag.lazy { slots = loop.rowSlots(in: container) }
        drag.lift(at: origin)
        runtime.holdDisplayOrder(for: self)
        return true
    }

    public func hole(at p: CGPoint) -> Int? {
        guard let found = loop.reorderTarget(at: p, moving: row, from: drag.hole, slots: slots, in: container, grid: drag.grid) else { return nil }
        let index = drag.destination(found) { runtime.realize(loop, row: $0)?.isMovableRow == true }
        return index == drag.hole ? nil : index
    }

    public func moveHole(to index: Int, tellsPage: Bool = true) -> Bool {
        guard runtime.moveRow(loop, from: drag.hole, to: index, tellsPage: tellsPage) else { return false }
        drag.moveHole(to: index)
        order = loop.displayOrder
        return true
    }

    public func land() { drag.land() }

    public func finish(emit: Bool) {
        let moves = loom_row_emit(emit, drag.from, drag.hole, isCurrent)
        runtime.releaseDisplayOrder()
        if moves { runtime.performMove(loop, from: drag.from, to: drag.hole) }
    }
}
