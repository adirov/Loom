import LoomGeometry

public struct GridGeometry: Equatable {
    public var columns: Int
    public var cellWidth: CGFloat
    public var spacing, rowSpacing: CGFloat
    public var width, cellHeight: CGFloat

    @inline(__always)
    public func x(column: Int) -> CGFloat { CGFloat(column) * (cellWidth + spacing) }
}

extension Element {
    @inline(__always)
    public var isLazyGrid: Bool { gridGeometry != nil && isLazy }

    package var isLazyGridCell: Bool {
        guard let list = layoutParent, list.kind == .list else { return false }
        return list.children.first?.isLazyGrid == true
    }

    public func gridSectionStart(_ i: Int) -> (start: Int, header: Bool) {
        guard let s = sectionRows, !s.isEmpty else { return (0, false) }
        let a = s.prefixEnd { $0 <= i }
        guard a > 0 else { return (0, false) }
        let h = s[a - 1]
        return h == i ? (i, true) : (h + 1, false)
    }

    public func gridColumn(_ i: Int) -> Int? {
        guard let g = gridGeometry else { return nil }
        let (start, header) = gridSectionStart(i)
        return header ? nil : (i - start) % g.columns
    }

    public func gridRowStart(_ i: Int) -> Int {
        guard let g = gridGeometry else { return i }
        let (start, header) = gridSectionStart(i)
        return header ? i : start + (i - start) / g.columns * g.columns
    }

    public func gridCellRect(_ i: Int) -> CGRect? {
        guard let g = gridGeometry, i >= 0, i < rowOffsets.count, rowHeights.count == rowOffsets.count else { return nil }
        guard let col = gridColumn(i) else {
            return CGRect(x: 0, y: rowOffsets[i], width: g.width, height: headerHeight(at: i))
        }
        let h = LoomRowGeometry.measured(rowHeights[i]) ? rowHeights[i] : rowHeightEstimate
        return CGRect(x: g.x(column: col), y: rowOffsets[i], width: g.cellWidth, height: h)
    }

    public func lazyIndex(atMain y: CGFloat) -> Int? {
        let offsets = rowOffsets
        guard !offsets.isEmpty, offsets.count == rowCount else { return nil }
        return max(0, offsets.prefixEnd { $0 <= y } - 1)
    }

    public func gridIndex(at p: CGPoint) -> Int? {
        guard let g = gridGeometry else { return nil }
        let offsets = rowOffsets
        guard offsets.count == rowCount, let first = offsets.first else { return nil }
        let last = max(0, offsets.prefixEnd { $0 <= (p.y < first ? first : p.y) } - 1)
        let (section, header) = gridSectionStart(last)
        if header { return last }
        let start = last - (last - section) % g.columns
        let pitch = g.cellWidth + g.spacing
        guard pitch != 0, !p.x.isNaN else { return start }
        let col = Int(min(CGFloat(g.columns - 1), max(0, (p.x + g.spacing / 2) / pitch)))
        return min(start + col, last)
    }
}

struct GridAnchor {
    let scrollID: ObjectIdentifier
    let offset: CGFloat
    var candidates: [(row: Element?, key: Value?, index: Int, y: CGFloat)] = []

    static func contentTop(_ e: Element) -> (scroll: Element, y: CGFloat, depth: Int)? {
        var y: CGFloat = 0
        var depth = 0
        var node = e
        while let p = node.layoutParent {
            y += node.frame.minY
            if p.kind == .scroll { return (p, y, depth) }
            if p.kind == .hscroll { return nil }
            node = p
            depth += 1
        }
        return nil
    }
}

extension Element {
    func captureGridAnchor(editing: Bool) {
        let s = lazyState
        guard offsetsValid, s.rowsPlaced, rowCount > 0,
              s.rowOffsets.count == rowCount, s.rowHeights.count == rowCount,
              let grid = layoutParent, let (scroll, y, _) = GridAnchor.contentTop(grid),
              !scroll.sticksToBottom else { return }
        let offset = scroll.scrollOffset.y
        if let anchor = s.gridAnchor {
            guard anchor.offset != offset, s.reflowFrom == Int.max, s.placeFrom == Int.max,
                  !children.contains(where: { $0.subtreeNeedsLayout }) else { return }
            s.gridAnchor = nil
        }
        let top = offset - y - grid.storedStyle.padding.top
        guard offset > 0.5, offset <= scroll.maxScrollOffset, top >= 0, top < totalHeight else { return }
        var anchor = GridAnchor(scrollID: ObjectIdentifier(scroll), offset: offset)
        let first = gridRowStart(max(0, s.rowOffsets.prefixEnd { $0 <= top } - 1))
        let end = top + scroll.frame.height
        var i = first
        while i < rowCount && s.rowOffsets[i] < end {
            let h = s.rowHeights[i]
            let height = LoomRowGeometry.measured(h) ? h : rowHeightEstimate
            if height > 0.5, s.rowOffsets[i] + height > top + 0.5, !gridSectionStart(i).header {
                let row = s.lazyRows?[i]
                if row != nil || !editing {
                    anchor.candidates.append((row, row?.key, i, s.rowOffsets[i] - top))
                    if !editing { break }
                }
            }
            i += 1
        }
        guard !anchor.candidates.isEmpty else { return }
        s.gridAnchor = anchor
    }
}
