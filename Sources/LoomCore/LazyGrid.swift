import LoomGeometry

extension GridGeometry {
    public static func of(_ e: Element, width: CGFloat) -> GridGeometry {
        let s = e.storedStyle
        let spacing = s.spacing ?? 8
        let rowSpacing = s.rowSpacing ?? spacing
        var w = width.isFinite ? width : CGFloat(s.columns) * 80 + spacing * CGFloat(s.columns - 1)
        if let fixed = s.width, fixed.isFinite { w = min(w, max(0, fixed - s.padding.horizontal)) }
        var n = s.columns
        if s.minCellWidth > 0 {
            let pitch = s.minCellWidth + spacing
            let columns = pitch == 0 ? 1 : (w + spacing) / pitch
            n = Int(min(64, max(1, columns)))
        }
        let cell = max(0, (w - spacing * CGFloat(n - 1)) / CGFloat(n))
        return GridGeometry(columns: n, cellWidth: cell, spacing: spacing, rowSpacing: rowSpacing, width: w, cellHeight: s.cellHeight)
    }
}

struct GridSectionCursor {
    private let headers: [Int]
    private var start = 0
    private var end: Int

    init(_ headers: [Int]) {
        self.headers = headers
        end = headers.first ?? Int.max
    }

    mutating func isHeader(_ index: Int) -> Bool {
        if index == end { return true }
        if index < start || index > end {
            let next = headers.prefixEnd { $0 <= index }
            start = next == 0 ? 0 : headers[next - 1] + 1
            end = next == headers.count ? Int.max : headers[next]
        }
        return index < start
    }

    mutating func column(_ index: Int, columns: Int) -> Int? {
        isHeader(index) ? nil : (index - start) % columns
    }

    mutating func hasSibling(atLeast height: CGFloat, for index: Int, columns: Int, heights: [CGFloat]) -> Bool {
        guard let column = column(index, columns: columns) else { return false }
        let first = index - column
        let limit = min(first + columns, end, heights.count)
        for i in first..<limit where i != index && heights[i] >= height { return true }
        return false
    }
}

extension Element {
    func restoreGridAnchor() {
        let s = lazyState
        guard let anchor = s.gridAnchor else { return }
        s.gridAnchor = nil
        guard let grid = layoutParent, let (scroll, y, _) = GridAnchor.contentTop(grid),
              ObjectIdentifier(scroll) == anchor.scrollID, scroll.scrollOffset.y == anchor.offset,
              !scroll.sticksToBottom else { return }
        guard let first = anchor.candidates.first, !s.rowOffsets.isEmpty else { return }
        var index = min(first.index, s.rowOffsets.count - 1)
        var screenY = first.y
        for candidate in anchor.candidates {
            let i = candidate.row?.locals.last?.asInt ?? candidate.index
            guard s.rowOffsets.indices.contains(i), candidate.row == nil || (s.lazyRows?[i] === candidate.row && candidate.row?.key == candidate.key) else { continue }
            index = i
            screenY = candidate.y
            break
        }
        let target = y + grid.storedStyle.padding.top + s.rowOffsets[index] - screenY
        if target != anchor.offset {
            scroll.scrollOffset.y = target
            scroll.touched = true
        }
    }
}

extension Element {
    func unsettledChildren() -> [Element] {
        let rows = storedChildren
        var found: [Element] = []
        for i in rows.indices where rows[i].subtreeNeedsLayout { found.append(rows[i]) }
        return found
    }
}

extension LayoutEngine {
    func gridHeight(_ c: Element, _ i: Int, estimate: CGFloat) -> CGFloat {
        let h = c.lazyState.rowHeights[i]
        return LoomRowGeometry.measured(h) ? h : estimate
    }

    func fillGrid(_ c: Element, from: Int, _ g: GridGeometry) {
        let s = c.lazyState
        let n = s.rowHeights.count
        if s.rowOffsets.count != n { s.rowOffsets = [CGFloat](repeating: 0, count: n) }
        guard n > 0 else {
            c.totalHeight = 0
            return
        }
        let estimate = g.cellHeight > 0 ? g.cellHeight : c.rowHeightEstimate
        let headerEstimate = s.estimatedHeaderHeight > 0 ? s.estimatedHeaderHeight : estimate
        let rowStart = from <= 0 ? 0 : c.gridRowStart(min(from, n - 1))
        var y: CGFloat = 0
        if rowStart > 0 {
            let prevStart = c.gridRowStart(rowStart - 1)
            let prevHeader = prevStart == rowStart - 1 && c.gridSectionStart(prevStart).header
            var h: CGFloat = 0
            for k in prevStart..<rowStart {
                h = max(h, gridHeight(c, k, estimate: prevHeader ? headerEstimate : estimate))
            }
            y = s.rowOffsets[prevStart] + h + g.rowSpacing
        }
        let sections = s.sectionRows ?? []
        let firstSection = sections.prefixEnd { $0 < rowStart }
        let cols = g.columns
        let uniform = g.cellHeight > 0
        do {
            let hs = s.rowHeights
            var os: [CGFloat] = []
            swap(&os, &s.rowOffsets)
            defer { swap(&os, &s.rowOffsets) }
            var i = rowStart
            for section in firstSection...sections.count {
                let end = section == sections.count ? n : sections[section]
                if uniform && end == n {
                    let pitch = g.cellHeight + g.rowSpacing
                    let rows = (n - i + cols - 1) / cols
                    var start = i
                    for row in 0..<rows {
                        let stop = min(start + cols, n)
                        let offset = i == 0 ? CGFloat(row) * pitch : y + CGFloat(row) * pitch
                        for k in start..<stop { os[k] = offset }
                        start = stop
                    }
                    y += CGFloat(rows) * pitch
                    break
                }
                while i < end {
                    let stop = min(i + cols, end)
                    if uniform {
                        for k in i..<stop { os[k] = y }
                        y += g.cellHeight + g.rowSpacing
                        i = stop
                        continue
                    }
                    var rowH: CGFloat = 0
                    while i < stop {
                        os[i] = y
                        let h = hs[i]
                        rowH = max(rowH, LoomRowGeometry.measured(h) ? h : estimate)
                        i += 1
                    }
                    y += rowH + g.rowSpacing
                }
                if i < n {
                    os[i] = y
                    let h = hs[i]
                    y += (LoomRowGeometry.measured(h) ? h : headerEstimate) + g.rowSpacing
                    i += 1
                }
            }
        }
        c.totalHeight = max(0, y - g.rowSpacing)
        s.hasFullGridOffsets = uniform && rowStart == 0 && !sections.isEmpty
    }

    private func resizeGridCells(_ s: ScrollState, height: CGFloat) {
        updateGridCells(s) { _, old in LoomRowGeometry.measured(old) ? height : 0 }
    }

    private func clearUnrealizedGridCells(_ s: ScrollState) {
        guard let rows = s.lazyRows else { return }
        updateGridCells(s) { i, old in rows[i] == nil ? 0 : old }
    }

    @inline(__always)
    private func updateGridCells(_ s: ScrollState, _ height: (Int, CGFloat) -> CGFloat) {
        var heights: [CGFloat] = []
        swap(&heights, &s.rowHeights)
        let sections = s.sectionRows ?? []
        var start = 0
        for section in 0...sections.count {
            let end = section == sections.count ? heights.count : sections[section]
            for i in start..<end { heights[i] = height(i, heights[i]) }
            start = end + 1
        }
        swap(&heights, &s.rowHeights)
    }

    func lazyGrid(_ e: Element, _ c: Element, _ inner: CGSize, place: Bool, origin: CGPoint) -> CGSize {
        let g = GridGeometry.of(e, width: inner.width)
        let s = c.lazyState
        let count = s.lazyRows?.count ?? 0
        if s.rowHeights.count != count { s.replaceRowHeights([CGFloat](repeating: 0, count: count)) }
        let prev = s.grid
        let geometryChanged = prev != g
        if geometryChanged {
            if prev != nil { c.captureGridAnchor(editing: false) }
            s.grid = g
        }
        let uniform = g.cellHeight > 0
        if uniform && geometryChanged { s.estimatedRowHeight = g.cellHeight }
        let fixedAxis = uniform && prev.map { $0.columns == g.columns && $0.rowSpacing == g.rowSpacing && $0.cellHeight == g.cellHeight } == true
        let headers = s.sectionRows ?? []
        let hasSections = !headers.isEmpty
        var sections = GridSectionCursor(headers)
        let axisUnchanged = fixedAxis && !hasSections
        let refillAll = (!axisUnchanged && geometryChanged) || !c.offsetsValid || s.rowOffsets.count != count
        let cellProposal = CGSize(width: g.cellWidth, height: uniform ? g.cellHeight : .infinity)
        let headerProposal = CGSize(width: g.width, height: .infinity)
        let cellsChanged = geometryChanged || !s.rowsPlaced || s.placedWidth != g.width || s.placedProposal != cellProposal
        let full = refillAll || cellsChanged || (place && s.placedOrigin != origin)
        if full { s.invalidateCreatedRange() }
        let measureAll = refillAll || !s.rowsPlaced
        var band = visibleBand(e, horizontal: false)
        let measureBand = (c.offsetsValid && s.rowOffsets.count == count && (prev?.columns ?? g.columns) == g.columns) ? band : nil
        var changedFrom = Int.max
        let estimate0 = c.estimatedRowHeight
        let headerEstimate0 = c.estimatedHeaderHeight
        let estimate = uniform ? g.cellHeight : (estimate0 > 0 ? estimate0 : 44)
        let headerEstimate = headerEstimate0 > 0 ? headerEstimate0 : estimate
        let widthChanged = !uniform && prev.map { $0.cellWidth != g.cellWidth } == true
        var firstCellHeight: CGFloat = 0
        var cellHeightChanged = false
        let unsettled = measureAll ? c.children : c.unsettledChildren()
        for row in unsettled {
            guard let i = row.locals.last?.asInt, i >= 0, i < count else { continue }
            let header = hasSections && sections.isHeader(i)
            let rowEstimate = header ? headerEstimate : estimate
            if let b = measureBand, row !== s.pinnedRow {
                let y0 = s.rowOffsets[i]
                let h0 = gridHeight(c, i, estimate: rowEstimate)
                if y0 + h0 < b.lo || y0 > b.hi {
                    if place {
                        row.needsLayout = true
                        row.subtreeNeedsLayout = true
                    }
                    markDeferred(c)
                    continue
                }
            }
            if place && !refillAll && !row.subtreeNeedsLayout && LoomRowGeometry.measured(s.rowHeights[i]) { continue }
            var h: CGFloat = 0
            if uniform && !header {
                h = g.cellHeight
            } else {
                for rc in row.layoutChildren { h += size(rc, header ? headerProposal : cellProposal).height }
            }
            if header {
                if c.estimatedHeaderHeight == 0 && h > 0 { c.estimatedHeaderHeight = h }
            } else {
                if firstCellHeight == 0 && h > 0 { firstCellHeight = h }
                if c.estimatedRowHeight == 0 && h > 0 { c.estimatedRowHeight = h }
            }
            let old = s.rowHeights[i]
            let measured = LoomRowGeometry.measured(old)
            if !measured || old != h {
                if measured {
                    rowsResized = true
                    if !header && widthChanged { cellHeightChanged = true }
                }
                s.setRowHeight(i, LoomRowGeometry.stored(h))
                if i < changedFrom, measured || h != rowEstimate {
                    if measured && !uniform && !refillAll && sections.hasSibling(atLeast: max(old, h), for: i, columns: g.columns, heights: s.rowHeights) { continue }
                    changedFrom = i
                }
            }
        }
        if widthChanged, firstCellHeight > 0 {
            if c.estimatedRowHeight != firstCellHeight {
                c.estimatedRowHeight = firstCellHeight
                changedFrom = 0
            }
            if cellHeightChanged {
                clearUnrealizedGridCells(s)
                changedFrom = 0
            }
        }
        if uniform, let prev, prev.cellHeight != g.cellHeight {
            resizeGridCells(s, height: g.cellHeight)
        }
        if (estimate0 == 0 && c.estimatedRowHeight != 0) || (headerEstimate0 == 0 && c.estimatedHeaderHeight != 0) { changedFrom = 0 }
        let forced = c.reflowFrom
        if forced != Int.max {
            changedFrom = min(changedFrom, forced)
            c.reflowFrom = Int.max
            c.reflowThrough = -1
        }
        let reuseOffsets = refillAll && fixedAxis && s.hasFullGridOffsets && c.offsetsValid
            && s.rowOffsets.count == count && changedFrom == Int.max
        if refillAll { changedFrom = 0 }
        if changedFrom != Int.max {
            s.invalidateCreatedRange()
            if !reuseOffsets {
                fillGrid(c, from: changedFrom, g)
                c.offsetsValid = true
                listWalks += 1
            }
            s.placeFrom = min(s.placeFrom, c.gridRowStart(min(changedFrom, max(0, count - 1))))
            if !place && !e.needsLayout {
                e.needsLayout = true
                var p = e.parent
                while let a = p, !a.subtreeNeedsLayout {
                    a.subtreeNeedsLayout = true
                    p = a.parent
                }
            }
        }
        if place {
            if s.gridAnchor != nil {
                c.restoreGridAnchor()
                band = visibleBand(e, horizontal: false)
            }
            let offsets = s.rowOffsets
            let start = full ? 0 : s.placeFrom
            let placeEstimate = uniform ? g.cellHeight : (c.estimatedRowHeight > 0 ? c.estimatedRowHeight : 44)
            let placeHeaderEstimate = c.estimatedHeaderHeight > 0 ? c.estimatedHeaderHeight : placeEstimate
            for row in full || start != Int.max ? c.children : unsettled {
                guard let i = row.locals.last?.asInt, i >= 0, i < count else { continue }
                guard full || i >= start || row.subtreeNeedsLayout else { continue }
                let col = hasSections ? sections.column(i, columns: g.columns) : i % g.columns
                if let b = band, row !== s.pinnedRow {
                    let y0 = offsets[i]
                    let h0 = gridHeight(c, i, estimate: col == nil ? placeHeaderEstimate : placeEstimate)
                    if y0 + h0 < b.lo || y0 > b.hi {
                        row.needsLayout = true
                        row.subtreeNeedsLayout = true
                        markDeferred(c)
                        continue
                    }
                }
                let x = origin.x + (col.map { g.x(column: $0) } ?? 0)
                let w = col == nil ? g.width : g.cellWidth
                var y = origin.y + offsets[i]
                let views = row.layoutChildren
                if col != nil, views.count == 1, uniform {
                    let rc = views[0]
                    let rs = rc.storedStyle
                    if LayoutEngine.fillsColumn(rc), rs.height == nil, rs.heightPercent == nil, rs.maxHeight?.isFinite != true,
                       rs.minWidth == nil, rs.minHeight == nil, rs.margin == nil, rs.layoutBox == nil {
                        let r = CGRect(x: x, y: y, width: w, height: g.cellHeight)
                        if !LayoutEngine.settled(rc, r) { self.place(rc, r) }
                        if !rc.bit(Element.measuredBit) { rc.remember(cellProposal, r.size, .exact) }
                        row.subtreeNeedsLayout = false
                        row.needsLayout = false
                        continue
                    }
                }
                for rc in views {
                    let sz = size(rc, col == nil ? headerProposal : cellProposal)
                    let h = col == nil || views.count > 1 ? sz.height : gridCellHeight(rc, sz.height, g)
                    let r = CGRect(x: x, y: y, width: LayoutEngine.fillsColumn(rc) ? w : min(sz.width, w), height: h)
                    if !LayoutEngine.settled(rc, r) { self.place(rc, r) }
                    y += sz.height
                }
                row.subtreeNeedsLayout = false
                row.needsLayout = false
            }
            s.rowsPlaced = true
            s.placeFrom = Int.max
            s.placedOrigin = origin
            s.placedWidth = g.width
            s.placedProposal = cellProposal
        }
        return CGSize(width: g.width, height: c.totalHeight)
    }

    private func gridCellHeight(_ c: Element, _ measured: CGFloat, _ g: GridGeometry) -> CGFloat {
        let s = c.storedStyle
        let own = s.height != nil || s.heightPercent != nil || s.maxHeight?.isFinite == true
        return g.cellHeight > 0 && !own ? g.cellHeight : measured
    }

    func eagerGrid(_ e: Element, _ inner: CGSize, place: Bool, origin: CGPoint) -> CGSize {
        let g = GridGeometry.of(e, width: inner.width)
        let cells = e.layoutChildren
        let proposal = CGSize(width: g.cellWidth, height: g.cellHeight > 0 ? g.cellHeight : .infinity)
        var y: CGFloat = 0
        var k = 0
        while k < cells.count {
            let end = min(cells.count, k + g.columns)
            var h: CGFloat = 0
            for j in k..<end { h = max(h, g.cellHeight > 0 ? g.cellHeight : size(cells[j], proposal).height) }
            if place {
                for j in k..<end {
                    let sz = size(cells[j], proposal)
                    let c = cells[j]
                    let w = LayoutEngine.fillsColumn(c) ? g.cellWidth : min(sz.width, g.cellWidth)
                    self.place(c, CGRect(x: origin.x + g.x(column: j - k), y: origin.y + y, width: w, height: gridCellHeight(c, sz.height, g)))
                }
            }
            y += h + g.rowSpacing
            k = end
        }
        return CGSize(width: g.width, height: cells.isEmpty ? 0 : max(0, y - g.rowSpacing))
    }
}
