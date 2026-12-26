import Foundation
import LoomGeometry

public final class LoomHeaderPins {
    private let loops: Set<Int32>
    private let lists: Set<Int32>
    private let headers: Set<Int32>

    public init(_ document: Document) {
        (loops, lists, headers) = document.uses(.sticky) ? document.memoized("headerPins") { Self.pins(in: document.nodes) } : ([], [], [])
    }

    private static func pins(in nodes: [Node]) -> (Set<Int32>, Set<Int32>, Set<Int32>) {
        var loops: Set<Int32> = [], lists: Set<Int32> = []
        func sticks(_ index: Int32) -> Bool {
            let node = nodes[Int(index)]
            return node.prop(.sticky) != nil || node.kind.isTransparent && node.children.contains(where: sticks)
        }
        for index in nodes.indices where nodes[index].kind == .forEach && nodes[index].children.contains(where: sticks) { loops.insert(Int32(index)) }
        func holds(_ index: Int32) -> Bool {
            let node = nodes[Int(index)]
            return loops.contains(index) || node.kind.isTransparent && node.kind != .forEach && node.children.contains(where: holds)
        }
        for index in nodes.indices where [.list, .grid].contains(nodes[index].kind) && nodes[index].children.contains(where: holds) { lists.insert(Int32(index)) }
        let headers = nodes.indices.map(Int32.init).filter { nodes[Int($0)].prop(.sticky) != nil }
        return (loops, lists, Set(headers))
    }

    public func mayPin(in list: Element) -> Bool { !lists.isEmpty && (list.kind == .list || list.kind == .grid) && lists.contains(list.node) }

    public func pinnedHeader(of loop: Element) -> (row: Element, dy: CGFloat)? {
        guard mayStick(loop) else { return nil }
        return loop.pinnedHeader
    }

    public func mayHoldHeader(_ e: Element) -> Bool {
        if e.kind == .forEach { return mayStick(e) }
        return !headers.isEmpty && e.kind.isTransparent && e.children.contains { headers.contains($0.node) }
    }

    func headerIndex(of loop: Element) -> Int? {
        guard mayStick(loop) else { return nil }
        return loop.headerPin?.index
    }

    func mayStick(_ loop: Element) -> Bool { !loops.isEmpty && loops.contains(loop.node) }
}

extension Element {
    public var pinnedHeader: (row: Element, dy: CGFloat)? {
        guard let pin = headerPin, pin.dy > 0, let row = lazyRows?[pin.index] else { return nil }
        return (row, pin.dy)
    }

    var headerPin: (index: Int, dy: CGFloat)? {
        guard let headers = stickyRows, !headers.isEmpty, !isConcealed, let list = layoutParent,
              let window = RowWindow(self, in: .zero), window.scroll != nil, !window.horizontal, window.length.isFinite else { return nil }
        let loopEnd = totalHeight, end = stickyFixed ? max(loopEnd, list.frame.height - list.style.padding.vertical) : loopEnd
        guard window.top < end, let (index, y) = stickyHeader(top: window.top + stickyTopInset) else { return nil }
        return (index, max(0, min(y, end - headerSpan(at: index).end) - rowOffsets[index]))
    }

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
        guard LayoutEngine.measured(rowHeights[index]), let rows = lazyRows, index < rows.count, let row = rows[index] else { return whole }
        let views = stickyViews(in: row)
        guard let header = views.first, header !== row, let first = row.layoutChildren.first else { return whole }
        let top = first.frame.minY - (first.style.margin?.top ?? 0)
        let end = views.reduce(top) { max($0, $1.frame.maxY + ($1.style.margin?.bottom ?? 0)) } - top
        guard end > 0, end <= whole.end else { return whole }
        return (max(0, header.frame.minY - (header.style.margin?.top ?? 0) - top), end)
    }

    private func shift(of child: Element, by pin: (Element) -> (row: Element, dy: CGFloat)?) -> CGFloat? {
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

    public func headerShift(of child: Element) -> CGFloat? { shift(of: child) { $0.pinnedHeader } }
}
