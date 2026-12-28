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
