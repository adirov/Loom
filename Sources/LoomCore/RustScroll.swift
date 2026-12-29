import CLoomBridge
import Foundation
import LoomBridge

package struct LoomRustScroll {
    package struct Row { package let node: Int32, index: Int, place: CGFloat }
    package let instance: Int, node: Int32, offset: CGPoint, content: CGSize, size: CGSize
    package private(set) var row: Row?
    package var isPulled: Bool {
        func beyond(_ offset: CGFloat, _ content: CGFloat, _ size: CGFloat) -> Bool { offset < 0 || offset > max(0, content - size) }
        return beyond(offset.x, content.width, size.width) || beyond(offset.y, content.height, size.height)
    }

    package static func read(motion bytes: [UInt8]) -> (flags: UInt8, deadline: Double, scrolls: [LoomRustScroll])? {
        readHostMotion(bytes).map { ($0.flags, $0.deadline, $0.scrolls) }
    }

    package static func readHostMotion(_ bytes: [UInt8]) -> (flags: UInt8, deadline: Double, scrolls: [LoomRustScroll], needsHostTexts: Bool)? {
        var reader = LoomRustReader(bytes)
        guard let flags = reader.byte(), let deadline = reader.double() else { return nil }
        var scrolls: [LoomRustScroll] = [], needsHostTexts = false
        while !reader.isAtEnd {
            guard let instance = reader.count() else { return nil }
            if instance == UInt32.max - 1 { needsHostTexts = true; continue }
            guard let node = reader.integer(4).map({ Int32(truncatingIfNeeded: $0) }) else { return nil }
            if instance == UInt32.max {
                guard !scrolls.isEmpty, let index = reader.count(), let place = reader.double() else { return nil }
                scrolls[scrolls.count - 1].row = Row(node: node, index: index, place: place)
            } else {
                guard let x = reader.double(), let y = reader.double(), let content = reader.size(), let size = reader.size() else { return nil }
                scrolls.append(LoomRustScroll(instance: instance, node: node, offset: CGPoint(x: x, y: y), content: content, size: size))
            }
        }
        return (flags, deadline, scrolls, needsHostTexts)
    }
}

package struct LoomRustPlace {
    package private(set) weak var element: Element?, rows: Element?
    package var instance: Int
    package let offset: CGPoint, row: LoomRustScroll.Row?, count: Int, content: CGSize, size: CGSize
    package var shift: CGFloat = 0
    package var isSameList: Bool { rows.map { $0.rowCount == count } ?? false }
    package var bounce: CGFloat { element.map { $0.rendered && $0.kind == .scroll ? $0.overscroll : 0 } ?? 0 }

    package var pull: CGFloat { offset.y - min(max(0, offset.y), max(0, content.height - size.height)) }

    private static let scrollStyle: Set<PropKey> = [.scrollIndicators, .contentInsets, .scrollerInsets]

    package init(_ element: Element, _ scroll: LoomRustScroll, in runtime: LoomRustSession, deferred: Bool = false) {
        let lists = deferred ? [] : scroll.row.map { row in runtime.lazyForEaches.filter { $0.node == row.node && $0.verticalListPlace?.scroll === element } } ?? []
        (self.element, rows, count) = (element, lists.count == 1 ? lists[0] : nil, lists.first?.rowCount ?? 0)
        (instance, offset, row, content, size) = (scroll.instance, scroll.offset, scroll.row, scroll.content, scroll.size)
        guard element.kind == .scroll, runtime.document.nodes.indices.contains(Int(scroll.node)), runtime.document.nodes[Int(scroll.node)].props.contains(where: {
            if case .expr = $0.value { return Self.scrollStyle.contains($0.key) }
            return false
        }), let page = runtime.pageSession?.handle, let bytes = try? page.use({ loom_page_element($0, UInt32(scroll.instance)) }).bytes() else { return }
        var reader = LoomRustReader(bytes)
        guard reader.byte() == NodeKind.scroll.rawValue, let props = reader.properties() else { return }
        element.updateStyle { style in for (key, value) in props where Self.scrollStyle.contains(key) { style.apply(key, value) } }
    }

    package func distance(deferred: Bool) -> CGFloat? {
        guard let element, element.rendered || element.scrollPosition != 0 else { return nil }
        if !deferred, shift == 0, let rows, let row, rows.offsetsLaidOut, let place = rows.verticalListPlace, place.scroll === element, row.index <= rows.rowOffsets.count {
            let top = row.index < rows.rowOffsets.count ? rows.rowOffsets[row.index] : rows.totalHeight
            return loom_slide_delta(element.scrollPosition, offset.x, offset.y, false, row.place, top, place.top)
        }
        return loom_slide_delta(element.scrollPosition - shift, offset.x, offset.y, element.kind == .hscroll, .nan, 0, 0)
    }

    package func request(deferred: Bool, holdsPull: Bool = false) -> Value? {
        let bounce = holdsPull ? 0 : bounce
        guard let distance = distance(deferred: deferred).map({ CGFloat(loom_slide_request($0, bounce)) }), distance != 0 else { return nil }
        return .list([.int(instance), .double(Double(distance))] + (holdsPull && element?.kind == .scroll ? [.double(Double(offset.y))] : []))
    }

    package mutating func align(to lists: @autoclosure () -> [Element], shift: CGFloat, settled _: () -> Void) -> Bool {
        guard let element, element.rendered else { return false }
        rows = row.flatMap { row in lists().first { $0.node == row.node && $0.verticalListPlace?.scroll === element } }
        guard let distance = distance(deferred: false) else { return false }
        let target = CGFloat(loom_slide_wake(element.scrollPosition, element.furthestScrollOffset, distance, shift))
        guard !target.isNaN else { return false }
        element.settleScroll(at: target); element.touchToRoot()
        return true
    }

    package mutating func adopt() {
        guard let element, element.rendered, element.kind != .hscroll else { return }
        let target = element.scrollPosition - shift
        _ = element.adoptRustScroll(content: content, size: size, offset: offset)
        element.settleScroll(at: target)
        shift = 0
    }
}

extension LoomRustSession {
    package static func branches(_ nodes: [Node], holding isWanted: (NodeKind) -> Bool) -> [Bool] {
        var known = [Bool?](repeating: nil, count: nodes.count)
        func holds(_ index: Int32) -> Bool {
            guard nodes.indices.contains(Int(index)) else { return true }
            if let known = known[Int(index)] { return known }
            let found = nodes[Int(index)].children.reduce(false) { holds($1) || nodes.indices.contains(Int($1)) && isWanted(nodes[Int($1)].kind) || $0 }
            known[Int(index)] = found
            return found
        }
        return nodes.indices.map { holds(Int32($0)) }
    }

    package func elements(_ isWanted: (Element) -> Bool, branches: [Bool] = []) -> [Int32: [Element]] {
        var result: [Int32: [Element]] = [:]
        func visit(_ e: Element) {
            if isWanted(e) { result[e.node, default: []].append(e) }
            if !branches.indices.contains(Int(e.node)) || branches[Int(e.node)] { e.children.forEach(visit) }
        }
        visit(root)
        return result
    }

    package func scrollElements(andTokenFields tokens: Bool = false) -> [Int32: [Element]] {
        let isWanted = { (kind: NodeKind) in kind.isScroll || tokens && kind == .tokenField }
        return elements({ isWanted($0.kind) }, branches: document.memoized(tokens ? "scroll and token branches" : "scroll branches") { Self.branches(document.nodes, holding: isWanted) })
    }
}
