import Foundation
import LoomCore

extension LoomHeldRow {
    init?(firstShownIn scroll: Element, of runtime: LoomRuntime) {
        for rows in runtime.lazyForEaches {
            guard let (owner, top) = rows.verticalListPlace, owner === scroll,
                  let (key, offset) = LoomRowSearch.firstShown(in: rows, from: scroll.scrollOffset.y - top, height: scroll.frame.height, key: { runtime.rowKey(of: $0) }) else { continue }
            self.init(key: key, offset: top + offset - scroll.scrollOffset.y)
            return
        }
        return nil
    }
}

public extension LoomView {
    struct LoomScrollPosition: Equatable {
        public var key: Value
        public var offset: CGFloat
        public init(key: Value, offset: CGFloat) { (self.key, self.offset) = (key, offset) }
        fileprivate var row: LoomHeldRow { LoomHeldRow(key: key, offset: offset) }
    }
    func scrollElement(id: String) -> Element? { scrollIndex.scroll(id: id, in: runtime, committed: committed) }
    func scrollPosition() -> LoomScrollPosition? { firstScroll().flatMap { scrollPosition(of: $0) } }
    func scrollPosition(id: String) -> LoomScrollPosition? { scrollElement(id: id).flatMap { scrollPosition(of: $0) } }
    func scrollPosition(of scroll: Element) -> LoomScrollPosition? {
        if let rowPage { return rowPage.heldPosition(scroll) }
        return LoomHeldRow(firstShownIn: scroll, of: runtime).map { LoomScrollPosition(key: $0.key, offset: $0.offset) }
    }
    func setScrollPosition(_ position: LoomScrollPosition?, in scroll: Element? = nil, updateImmediately: Bool = true) {
        if let rowPage { return rowPage.holdPosition(position, scroll ?? firstScroll(), updateImmediately, false) }
        #if DEBUG
        if LoomView.anchorLog { NSLog("loom.anchor hold %@ offset %.1f", position.map { "\($0)" } ?? "release", (scroll ?? firstScroll())?.scrollOffset.y ?? -1) }
        #endif
        if let scroll { heldRows.set(position?.row, in: scroll) } else { heldRows.first = position?.row }
        if updateImmediately, position != nil, committed { forceUpdate() }
    }
    @discardableResult
    func setScrollPosition(_ position: LoomScrollPosition?, inScrollWithID id: String, updateImmediately: Bool = true) -> Bool {
        guard let scroll = scrollElement(id: id) else { return false }
        setScrollPosition(position, in: scroll, updateImmediately: updateImmediately); return true
    }
    func anchorNextUpdate(_ position: LoomScrollPosition, in scroll: Element) {
        if let rowPage { return rowPage.holdPosition(position, scroll, false, true) }
        heldRows.set(position.row, in: scroll, once: true)
    }
}

extension LoomView {
    #if DEBUG
    static let anchorLog = ProcessInfo.processInfo.environment["TG_LOOM_ANCHOR_LOG"] == "1"
    #endif
    func releaseHeldPositionForNavigation(_ scroll: Element? = nil) {
        if let rowPage { return rowPage.holdPosition(nil, scroll, false, false) }
        heldRows.release(scroll, firstScroll: scrollIndex.first(in: runtime))
    }
    func land(_ position: LoomScrollPosition, in scroll: Element) -> CGFloat {
        if let rowPage { rowPage.holdPosition(position, scroll, true, true) }
        else { anchorNextUpdate(position, in: scroll); forceUpdate() }
        return scroll.scrollPosition
    }
    private func visitHeldRows(_ visit: (Element, LoomHeldRow, ObjectIdentifier?) -> Void) {
        if let row = heldRows.first, let scroll = scrollIndex.first(in: runtime) { visit(scroll, row, nil) }
        for (id, held) in heldRows.lists {
            if let scroll = held.scroll { visit(scroll, held.row, id) } else { heldRows.lists[id] = nil }
        }
    }
    func rebaseHeldRows() {
        visitHeldRows { scroll, row, id in
            let source = runtime
            if let offset = row.settledOffset(in: scroll, of: source), runtime === source, heldRows[id] == row { heldRows[id]?.offset = offset }
        }
    }
    func placeHeldRows() -> Bool {
        var moved = false
        visitHeldRows { scroll, row, id in
            let source = runtime
            guard let place = row.place(in: scroll, of: source), runtime === source, heldRows[id] == row else { return }
            if row.index != place.index { heldRows[id]?.index = place.index }
            guard let target = place.target else { return }
            setAnchoredOffset(scroll, target)
            moved = true
        }
        return moved
    }
}
