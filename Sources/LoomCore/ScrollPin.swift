import CLoomBridge
import Foundation
import LoomGeometry

package struct LoomScrollPin {
    package static let rowLimit = 160

    package let scroll: Element
    package var offset: CGFloat
    package let edge: Bool, held: Bool, populated: Bool, maxBefore: CGFloat
    package private(set) var rows: [(row: Element, list: Element, y: CGFloat)] = []

    package init(_ scroll: Element, held: Bool) {
        (self.scroll, self.held, offset, maxBefore) = (scroll, held, scroll.scrollPosition, scroll.furthestScrollOffset)
        if loomRustControls {
            let plan = loom_pin_state(held, scroll.anchorsBottom, scroll.sticksToBottom, scroll.startsAtRight, offset, maxBefore, scroll.contentSize.height,
                                      scroll.contentLead, scroll.contentInsetTop, scroll.contentInsetBottom, scroll.style.padding.vertical)
            (edge, populated) = (plan.edge, plan.populated)
            return
        }
        edge = !held && (scroll.anchorsBottom ? scroll.sticksToBottom : scroll.startsAtRight ? offset >= maxBefore - 0.5 : offset <= 0.5)
        populated = scroll.contentSize.height - scroll.contentLead > scroll.contentInsetTop + scroll.contentInsetBottom + scroll.style.padding.vertical + 0.5
    }

    package var takesRows: Bool { loomRustControls ? loom_pin_rows(edge, held) : !edge && !held }
    package var staysAtBottom: Bool { loomRustControls ? loom_pin_bottom(edge, scroll.anchorsBottom, populated) : edge && scroll.anchorsBottom && populated }
    package var shift: CGFloat { scroll.scrollPosition - offset }

    package static func hasPlacedRows(_ list: Element) -> Bool {
        if loomRustControls { return loom_pin_placed(list.rowCount, list.offsetsLaidOut, list.rowOffsets.count, list.rowHeightList.count) }
        return list.rowCount > 0 && list.offsetsLaidOut && list.rowOffsets.count == list.rowCount && list.rowHeightList.count == list.rowCount
    }

    package mutating func pinRows(of list: Element, top: CGFloat, shownOffset: CGFloat, settled: Element?, sticky pinned: Element? = nil, limit: Int, unmeasured: Bool = false) {
        guard let built = list.lazyRows, limit == 1 || scroll.kind != .hscroll || scroll.style.text.isEmpty else { return }
        let offsets = list.rowOffsets
        let sticky = pinned ?? list.pinnedRow?.row
        if let settled, settled.parent === list, let index = settled.locals.last?.asInt, index >= 0, index < offsets.count,
           built[index] === settled, settled !== sticky {
            rows = [(settled, list, top + offsets[index])]
            return
        }
        let heights = list.rowHeightList
        let visibleTop = (scroll.startsAtRight ? -shownOffset : shownOffset) - top, visibleBottom = visibleTop + (scroll.kind == .hscroll ? scroll.frame.width : scroll.frame.height)
        let low = offsets.prefixEnd { $0 < visibleTop }
        var index = list.gridRowStart(max(0, low - 1))
        while index < offsets.count && offsets[index] < visibleBottom && rows.count < limit {
            let height = heights[index]
            if let row = built[index], row !== sticky, height > 0.5, offsets[index] + height > visibleTop + 0.5,
               !list.isLazyGrid || !list.gridSectionStart(index).header {
                rows.append((row, list, top + offsets[index]))
            }
            index += 1
        }
        guard unmeasured, rows.isEmpty, visibleTop >= 0 else { return }
        if visibleTop >= list.totalHeight {
            rows = [(list, list, top + list.totalHeight)]
        } else if case let index = list.gridRowStart(max(0, offsets.prefixEnd { $0 <= visibleTop } - 1)), let row = built[index], row !== sticky {
            rows = [(row, list, top + offsets[index])]
        }
    }

    package mutating func sortRows() {
        if rows.count > 1 { rows.sort { $0.y < $1.y } }
    }

    package func survivor(excluding moved: Set<ObjectIdentifier>) -> (index: Int, y: CGFloat)? {
        LoomListAnchor.survivor(count: rows.count, inGrid: rows.first?.list.isLazyGrid == true, excluding: moved, row: { rows[$0].row }, at: { place(of: rows[$0]) })
    }

    package func target(keeping index: Int, at y: CGFloat) -> CGFloat {
        if loomRustControls { return loom_pin_target(offset, maxBefore, scroll.furthestScrollOffset, scroll.elasticOffsets, scroll.startsAtRight, rows[index].y, y) }
        let overscrolled = scroll.elasticOffsets && (offset < 0 || offset > maxBefore + 0.5)
        let target = offset + (scroll.startsAtRight ? rows[index].y - y : y - rows[index].y)
        return overscrolled ? target : scroll.clampedScrollOffset(target)
    }

    var drift: CGFloat? {
        rows.compactMap { pin in place(of: pin).map { $0 - pin.y } }.min { abs($0) < abs($1) }
    }

    func at(_ offset: CGFloat) -> LoomScrollPin {
        guard offset != self.offset else { return self }
        var pin = LoomScrollPin(scroll, held: held)
        pin.rows = rows
        return pin
    }

    mutating func restore(excluding moved: Set<ObjectIdentifier> = []) -> Bool {
        guard takesRows, let (index, y) = survivor(excluding: moved) else { return false }
        scroll.settleScroll(at: target(keeping: index, at: y))
        rows = [rows[index]]
        return true
    }

    private func place(of pin: (row: Element, list: Element, y: CGFloat)) -> CGFloat? {
        guard let (scroll, top) = pin.list.listPlace, scroll === self.scroll else { return nil }
        if pin.row === pin.list { return top + pin.list.totalHeight }
        guard pin.row.parent === pin.list, let index = pin.row.locals.last?.asInt, index >= 0, index < pin.list.rowOffsets.count,
              pin.list.lazyRows?[index] === pin.row else { return nil }
        return top + pin.list.rowOffsets[index]
    }
}
