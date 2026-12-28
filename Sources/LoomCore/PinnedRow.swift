import LoomGeometry

extension Element {
    public var mayHoldHeader: Bool {
        guard kind.isTransparent else { return false }
        var loop = self
        while loop.kind != .forEach {
            guard let parent = loop.parent, parent.kind.isTransparent else { return false }
            loop = parent
        }
        return loop.hasPinnedHeaders && (loop === self || children.contains { loop.stickyNodes.contains($0.node) })
    }

    public var hasPinnedHeaders: Bool {
        if kind == .forEach { return isLazy && lazyState.pinsHeaders }
        return (kind == .list || kind == .grid || kind.isTransparent) && children.contains { $0.kind.isTransparent && $0.hasPinnedHeaders }
    }

    public var pinnedHeader: (row: Element, dy: CGFloat)? {
        guard let pin = headerPin, pin.dy > 0, let row = lazyRows?[pin.index] else { return nil }
        return (row, pin.dy)
    }

    public func headerShift(of child: Element) -> CGFloat? { shift(of: child) { $0.pinnedHeader } }

    public func stickyViews(in row: Element) -> [Element] {
        guard !stickyNodes.isEmpty else { return [row] }
        var views: [Element] = [], isMixed = false
        func visit(_ e: Element) {
            for child in e.children where !child.style.hidden {
                if child.kind.isTransparent, child.kind != .forEach {
                    visit(child)
                } else if stickyNodes.contains(child.node) {
                    views.append(child)
                } else {
                    isMixed = true
                }
            }
        }
        visit(row)
        return isMixed && !views.isEmpty ? views : [row]
    }

    public var pinnedViews: [Element] { pinnedRow.map { stickyViews(in: $0.row) } ?? [] }

    func headerSpan(at index: Int) -> (lead: CGFloat, end: CGFloat) {
        let whole: (lead: CGFloat, end: CGFloat) = (0, headerHeight(at: index))
        guard LoomRowGeometry.measured(rowHeights[index]), let rows = lazyRows, index < rows.count, let row = rows[index] else { return whole }
        let views = stickyViews(in: row)
        guard let header = views.first, header !== row, let first = row.layoutChildren.first else { return whole }
        let top = first.frame.minY - (first.style.margin?.top ?? 0)
        let end = views.reduce(top) { max($0, $1.frame.maxY + ($1.style.margin?.bottom ?? 0)) } - top
        guard end > 0, end <= whole.end else { return whole }
        return (max(0, header.frame.minY - (header.style.margin?.top ?? 0) - top), end)
    }

    func shift(of child: Element, by pin: (Element) -> (row: Element, dy: CGFloat)?) -> CGFloat? {
        var loop = self, row = child
        while loop.kind != .forEach {
            guard loop.kind.isTransparent, let parent = loop.parent else { return nil }
            row = loop
            loop = parent
        }
        guard let pin = pin(loop), pin.row === row, loop.stickyViews(in: row).contains(where: { $0 === child }) else { return nil }
        return pin.dy
    }

    public func pinnedShift(of child: Element) -> CGFloat? { shift(of: child) { $0.pinnedRow } }
}
