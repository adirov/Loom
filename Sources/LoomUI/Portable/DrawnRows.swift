import Foundation
import LoomGeometry
import LoomCore

struct LoomDrawnRows {
    struct Coverage: Equatable {
        var prefetches = false
        var projects = false
    }

    let createMargin: CGFloat
    let keepMargin: CGFloat
    let prefetchSlack: CGFloat
    let deferredDetach: Int

    static func range(of rows: Element, in visible: CGRect, margin: CGFloat) -> Range<Int> {
        let horizontal = rows.layoutParentKind == .hlist
        let pad = (horizontal ? rows.layoutParent?.style.logicalPadding.leading : rows.layoutParent?.style.padding.top) ?? 0
        let offsets = rows.rowOffsets
        let mirrored = rows.layoutParent.flatMap { horizontal && $0.rightToLeft ? $0.frame.width : nil }
        let near = mirrored.map { $0 - visible.maxX } ?? (horizontal ? visible.minX : visible.minY)
        let far = mirrored.map { $0 - visible.minX } ?? (horizontal ? visible.maxX : visible.maxY)
        var lo = max(0, LoomRowSearch.first(atOrAfter: near - margin - pad, in: offsets) - 1)
        if rows.isLazyGrid, lo < offsets.count { lo = rows.gridRowStart(lo) }
        let hi = min(offsets.count, LoomRowSearch.first(atOrAfter: far + margin - pad, in: offsets) + 1)
        return lo..<max(lo, hi)
    }

    static func surelyCreated(_ r: Range<Int>, edge: Int = 1) -> Range<Int> {
        r.count > 2 * edge ? (r.lowerBound + edge)..<(r.upperBound - edge) : r.lowerBound..<r.lowerBound
    }

    static func merge(_ a: Range<Int>, _ b: Range<Int>) -> Range<Int> {
        if a.isEmpty || a.upperBound < b.lowerBound || b.upperBound < a.lowerBound { return b }
        return min(a.lowerBound, b.lowerBound)..<max(a.upperBound, b.upperBound)
    }

    static func excluding(_ undrawn: [Int], from range: Range<Int>) -> Range<Int> {
        var created = range
        for i in undrawn where created.contains(i) {
            let before = created.lowerBound..<i
            let after = (i + 1)..<created.upperBound
            created = before.count >= after.count ? before : after
        }
        return created
    }

    static func subtract(_ a: Range<Int>, _ b: Range<Int>) -> [Range<Int>] {
        if a.isEmpty { return [] }
        if b.isEmpty || b.upperBound <= a.lowerBound || b.lowerBound >= a.upperBound { return [a] }
        var out: [Range<Int>] = []
        if a.lowerBound < b.lowerBound { out.append(a.lowerBound..<b.lowerBound) }
        if b.upperBound < a.upperBound { out.append(b.upperBound..<a.upperBound) }
        return out
    }

    static func isDrawn(_ row: Element) -> Bool {
        row.layoutChildren.allSatisfy { $0.style.hidden || $0.rendered }
    }

    static func stickyHeaderIsDrawn(_ rows: Element, in visible: CGRect) -> Bool {
        guard let slots = rows.lazyRows else { return false }
        if let pinned = rows.pinnedRow?.row, !isDrawn(pinned) { return false }
        let pad = rows.layoutParent?.style.padding.top ?? 0
        guard let (i, _) = rows.stickyHeader(top: visible.minY - pad + rows.stickyTopInset) else { return true }
        guard i >= 0, i < slots.count, let row = slots[i], isDrawn(row) else { return false }
        return true
    }

    func createdSpan(of rows: Element, in visible: CGRect, revisit: Bool) -> (span: ClosedRange<CGFloat>, projects: Bool) {
        let horizontal = rows.layoutParentKind == .hlist
        let lo = horizontal ? visible.minX : visible.minY, hi = horizontal ? visible.maxX : visible.maxY
        var span = (lo - createMargin)...(hi + createMargin)
        if revisit, let old = rows.createdSpan {
            let a = max(old.lowerBound, lo - keepMargin), b = min(old.upperBound, hi + keepMargin)
            if a <= span.upperBound && b >= span.lowerBound { span = min(a, span.lowerBound)...max(b, span.upperBound) }
        }
        let ahead = keepMargin - prefetchSlack
        return (span, createMargin < keepMargin && (span.lowerBound > lo - ahead || span.upperBound < hi + ahead))
    }

    func moves(_ list: Element, in visible: CGRect) -> Bool {
        let inner = visible.offsetBy(dx: -list.frame.minX, dy: -list.frame.minY)
        for rows in list.children where rows.isLazy {
            guard rows.rowOffsets.count == rows.rowCount else { return true }
            if rows.stickyRows != nil || rows.pinnedRow != nil || rows.touched { return true }
            let keep = Self.range(of: rows, in: inner, margin: keepMargin)
            let create = Self.range(of: rows, in: inner, margin: createMargin)
            let sure = rows.createdRange
            if !create.isEmpty && (create.lowerBound < sure.lowerBound || create.upperBound > sure.upperBound) { return true }
            let rendered = rows.renderedRange
            if rendered.lowerBound + deferredDetach * 2 < keep.lowerBound || rendered.upperBound > keep.upperBound + deferredDetach * 2 { return true }
        }
        return false
    }

    func coverage(of rows: Element, in viewport: CGRect, reach: CGRect?, padding: CGFloat, margin: CGFloat, lazyKeep: CGFloat) -> Coverage? {
        guard let span = rows.createdSpan, let realized = rows.realizedSpan, let slots = rows.lazyRows,
              viewport.minY >= span.lowerBound, viewport.maxY <= span.upperBound else { return nil }
        let offsets = rows.rowOffsets
        let heights = rows.rowHeightList
        let top = viewport.minY - (rows.layoutParent?.style.padding.top ?? 0)
        let bottom = top + viewport.height
        let extra = viewport.height * padding
        let create = Self.range(of: rows, in: viewport, margin: createMargin)
        var missingPadding = false
        for index in Self.range(of: rows, in: viewport, margin: extra) {
            let height = heights[index]
            if !LoomRowGeometry.measured(height)
                || (offsets[index] <= bottom + extra && offsets[index] + height >= top - extra && slots[index] == nil) {
                guard !create.contains(index) else { return nil }
                missingPadding = true
            }
        }
        guard createdRowsAreDrawn(rows, create, slots, offsets, heights, top: top, bottom: bottom) else { return nil }
        let outside = rowsOutside(rows, viewport, reach)
        guard outside <= deferredDetach * 2 else { return nil }
        let ahead = keepMargin - prefetchSlack
        let retained = viewport.height * max(0.25, lazyKeep + 0.5)
        return Coverage(prefetches: missingPadding || offsets[realized.lowerBound] + heights[realized.lowerBound] < top - retained
                            || offsets[realized.upperBound] > bottom + retained || margin > padding,
                        projects: outside >= deferredDetach || viewport.minY - ahead < span.lowerBound || viewport.maxY + ahead > span.upperBound || leaves(span, reach))
    }

    func coverage(ofList list: Element, in viewport: CGRect, reach: CGRect?, padding: CGFloat, margin: CGFloat, lazyKeep: CGFloat, skipsGrids: Bool) -> Coverage? {
        let top = viewport.minY - list.style.padding.top
        let bottom = top + viewport.height
        let extra = viewport.height * max(padding, margin)
        let retained = viewport.height * max(0.25, lazyKeep + 0.5)
        let ahead = keepMargin - prefetchSlack
        var result = Coverage()
        var hasRows = false
        for rows in list.children {
            guard !rows.touched, rows.dirty.isEmpty else { return nil }
            guard let slots = rows.lazyRows else {
                guard rows.kind.isTransparent, rows.children.isEmpty else { return nil }
                continue
            }
            guard !slots.isEmpty else { continue }
            guard Self.canMove(rows, in: viewport, skipsGrids: skipsGrids) else { return nil }
            guard let span = rows.createdSpan,
                  viewport.minY >= span.lowerBound, viewport.maxY <= span.upperBound else { return nil }
            let offsets = rows.rowOffsets
            let heights = rows.rowHeightList
            guard offsets.count == slots.count, heights.count == slots.count else { return nil }
            hasRows = true
            for index in Self.range(of: rows, in: viewport, margin: extra) where offsets[index] <= bottom + extra {
                let height = heights[index]
                guard LoomRowGeometry.measured(height) else { return nil }
                if offsets[index] + height >= top - extra, slots[index] == nil { return nil }
            }
            guard createdRowsAreDrawn(rows, Self.range(of: rows, in: viewport, margin: createMargin), slots, offsets, heights, top: top, bottom: bottom) else { return nil }
            let outside = rowsOutside(rows, viewport, reach)
            guard outside == 0 || (createMargin < keepMargin && outside <= deferredDetach * 2) else { return nil }
            result.projects = result.projects || outside >= deferredDetach
                || (createMargin < keepMargin && (viewport.minY - ahead < span.lowerBound || viewport.maxY + ahead > span.upperBound))
                || leaves(span, reach)
            if let realized = rows.realizedSpan {
                result.prefetches = result.prefetches || offsets[realized.lowerBound] + heights[realized.lowerBound] < top - retained
                    || offsets[realized.upperBound] > bottom + retained
            }
        }
        return hasRows ? result : nil
    }

    static func canMove(_ rows: Element, in viewport: CGRect, skipsGrids: Bool) -> Bool {
        let sticks = rows.stickyRows != nil || rows.pinnedRow != nil
        if !skipsGrids, rows.isLazyGrid || sticks { return false }
        return !sticks || stickyHeaderIsDrawn(rows, in: viewport)
    }

    private func createdRowsAreDrawn(_ rows: Element, _ create: Range<Int>, _ slots: [Element?], _ offsets: [CGFloat], _ heights: [CGFloat], top: CGFloat, bottom: CGFloat) -> Bool {
        let created = rows.createdRange
        for index in create where !created.contains(index)
            && offsets[index] < bottom + createMargin && offsets[index] + heights[index] > top - createMargin {
            guard let row = slots[index], Self.isDrawn(row) else { return false }
        }
        return true
    }

    private func rowsOutside(_ rows: Element, _ viewport: CGRect, _ reach: CGRect?) -> Int {
        let keep = Self.range(of: rows, in: reach.map { viewport.union($0) } ?? viewport, margin: keepMargin)
        let rendered = rows.renderedRange
        return max(0, keep.lowerBound - rendered.lowerBound) + max(0, rendered.upperBound - keep.upperBound)
    }

    private func leaves(_ span: ClosedRange<CGFloat>, _ reach: CGRect?) -> Bool {
        reach.map { $0.minY < span.lowerBound || $0.maxY > span.upperBound } == true
    }
}
