import CLoomBridge
import Foundation

package struct LoomRustScroll {
    package struct Row { package let node: Int32, index: Int, place: CGFloat }
    package let instance: Int, node: Int32, offset: CGPoint, content: CGSize, size: CGSize
    package private(set) var row: Row?

    package static func read(motion bytes: [UInt8]) -> (flags: UInt8, deadline: Double, scrolls: [LoomRustScroll])? {
        var reader = LoomRustReader(bytes)
        guard let flags = reader.byte(), let deadline = reader.double() else { return nil }
        var scrolls: [LoomRustScroll] = []
        while !reader.isAtEnd {
            guard let instance = reader.count(), let node = reader.integer(4).map({ Int32(truncatingIfNeeded: $0) }) else { return nil }
            if instance == UInt32.max {
                guard !scrolls.isEmpty, let index = reader.count(), let place = reader.double() else { return nil }
                scrolls[scrolls.count - 1].row = Row(node: node, index: index, place: place)
            } else {
                guard let x = reader.double(), let y = reader.double(), let content = reader.size(), let size = reader.size() else { return nil }
                scrolls.append(LoomRustScroll(instance: instance, node: node, offset: CGPoint(x: x, y: y), content: content, size: size))
            }
        }
        return (flags, deadline, scrolls)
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

    package init(_ element: Element, _ scroll: LoomRustScroll, lists: @autoclosure () -> [Element]) {
        let lists = scroll.row.map { row in lists().filter { $0.node == row.node && $0.verticalListPlace?.scroll === element } } ?? []
        (self.element, rows, count) = (element, lists.count == 1 ? lists[0] : nil, lists.first?.rowCount ?? 0)
        (instance, offset, row, content, size) = (scroll.instance, scroll.offset, scroll.row, scroll.content, scroll.size)
    }

    package func distance(deferred: Bool) -> CGFloat? {
        guard let element, element.rendered else { return nil }
        if !deferred, shift == 0, let rows, let row, rows.offsetsLaidOut, let place = rows.verticalListPlace, place.scroll === element, row.index <= rows.rowOffsets.count {
            let top = row.index < rows.rowOffsets.count ? rows.rowOffsets[row.index] : rows.totalHeight
            if loomRustControls { return loom_slide_delta(element.scrollPosition, offset.x, offset.y, false, row.place, top, place.top) }
            return row.place - (top + place.top - element.scrollPosition)
        }
        if loomRustControls { return loom_slide_delta(element.scrollPosition - shift, offset.x, offset.y, element.kind == .hscroll, .nan, 0, 0) }
        return element.kind == .hscroll ? element.scrollOffset.x - offset.x : element.scrollPosition - offset.y
    }

    package func request(deferred: Bool, holdsPull: Bool = false) -> Value? {
        let bounce = holdsPull ? 0 : bounce
        guard let distance = distance(deferred: deferred).map({ loomRustControls ? CGFloat(loom_slide_request($0, bounce)) : $0 - bounce }), distance != 0, loomRustControls || abs(distance) > 0.01 else { return nil }
        return .list([.int(instance), .double(Double(distance))])
    }

    package mutating func align(to lists: @autoclosure () -> [Element], shift: CGFloat, settled: () -> Void) -> Bool {
        guard let element, element.rendered else { return false }
        rows = row.flatMap { row in lists().first { $0.node == row.node && $0.verticalListPlace?.scroll === element } }
        var moved = false
        for _ in 0 ..< (loomRustControls ? 1 : 4) {
            guard let distance = distance(deferred: false) else { break }
            let target = loomRustControls ? CGFloat(loom_slide_wake(element.scrollPosition, element.furthestScrollOffset, distance, shift)) : element.clampedScrollOffset(element.scrollPosition - distance + shift)
            if loomRustControls ? target.isNaN : abs(element.scrollPosition - target) <= 0.01 { break }
            element.settleScroll(at: target); element.touchToRoot(); moved = true
            if !loomRustControls { settled() }
        }
        return moved
    }

    package mutating func hold(shown: CGFloat) {
        guard loomRustControls, row != nil, let element, element.rendered else { return }
        shift = element.scrollPosition - offset.y - shown
    }

    package mutating func adopt() {
        guard let element, element.rendered, element.kind != .hscroll else { return }
        let target = element.scrollPosition - shift
        _ = element.adoptRustScroll(content: content, size: size, offset: offset)
        element.settleScroll(at: target)
        shift = 0
    }
}
