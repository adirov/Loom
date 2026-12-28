import Foundation
import LoomGeometry

public final class LoomHeaderPins {
    private let loops, lists, headers: Set<Int32>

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

    #if !LOOM_NO_SWIFT_ENGINE
    var headerPin: (index: Int, dy: CGFloat)? {
        guard let headers = stickyRows, !headers.isEmpty, !isConcealed, let list = layoutParent,
              let window = RowWindow(self, in: .zero), window.scroll != nil, !window.horizontal, window.length.isFinite else { return nil }
        let loopEnd = totalHeight, end = stickyFixed ? max(loopEnd, list.frame.height - list.style.padding.vertical) : loopEnd
        guard window.top < end, let (index, y) = stickyHeader(top: window.top + stickyTopInset) else { return nil }
        return (index, max(0, min(y, end - headerSpan(at: index).end) - rowOffsets[index]))
    }

    #endif
    public func headerShift(of child: Element) -> CGFloat? { shift(of: child) { $0.pinnedHeader } }
}

#if !LOOM_NO_SWIFT_ENGINE
struct RowWindow {
    let rows: Element
    let scroll: Element?
    let horizontal: Bool
    let translation, top, length: CGFloat

    init?(_ rows: Element, in viewport: CGSize) {
        guard let list = rows.layoutParent, rows.rowCount > 0, rows.rowOffsets.count == rows.rowCount else { return nil }
        let horizontal = list.kind == .hlist
        let leading = list.style.logicalPadding.leading
        var origin = horizontal ? leading : list.style.padding.top
        var node = list
        var scroll: Element?
        var translation: CGFloat = 0
        var distorted = false
        while true {
            let style = node.style
            origin += horizontal ? node.frame.minX : node.frame.minY
            translation += horizontal ? style.offsetX : style.offsetY
            distorted = distorted || style.rotation != 0 || style.scale != 1 || style.scaleX != 1 || style.scaleY != 1 || style.flipsForRightToLeft
            guard let parent = node.layoutParent else { break }
            if parent.kind == (horizontal ? .hscroll : .scroll) {
                scroll = parent
                break
            }
            node = parent
        }
        let frame = scroll?.frame.size ?? viewport
        let offset = scroll?.scrollPosition ?? 0
        (self.rows, self.scroll) = (rows, scroll)
        (self.horizontal, self.translation) = (horizontal, translation)
        let mirroredExtent = horizontal && list.rightToLeft ? list.frame.width - 2 * leading : nil
        length = distorted ? .infinity : horizontal ? frame.width : frame.height
        if distorted { top = 0 } else if let mirroredExtent { top = mirroredExtent - offset + origin + translation - length } else { top = offset - origin - translation }
    }

    var shownRows: Range<Int> {
        let first = firstBuiltRow(from: top)
        return first..<max(first, rows.rowOffsets.prefixEnd { $0 < top + length })
    }

    func firstRow(from position: CGFloat) -> Int {
        let row = max(0, rows.rowOffsets.prefixEnd { $0 <= position } - 1)
        return rows.isLazyGrid ? rows.gridRowStart(row) : row
    }

    func firstBuiltRow(from position: CGFloat) -> Int { position >= rows.totalHeight && rows.totalHeight > 0 ? rows.rowCount : firstRow(from: position) }
}
#endif
