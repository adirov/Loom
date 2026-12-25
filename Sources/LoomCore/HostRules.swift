import Foundation

public struct LoomHostRules {
    public var rowPadding: CGFloat = 0.25
    public var rowKeep: CGFloat?
    public var buildsRowsAheadLater = false
    public var rigidRows = false
    public var fadesOffscreenMoves = false
    public var moveBackdrop: String?
    public var fractionalFrameIDs: Set<String> = []

    public init() {}

    var followsListMoves: Bool { fadesOffscreenMoves || moveBackdrop != nil }
}

public struct LoomListFade {
    public let host: Element
    public let leaving: [(element: Element, frame: CGRect)]
    public let coming: [Element]
}

extension Element {
    var drawnParts: [Element] { kind.isTransparent ? children.flatMap(\.drawnParts) : [self] }
}

struct LoomNotedListMoves {
    struct Noted {
        let move: LoomListMove
        let scroll: Element
        let parts: [(element: Element, frame: CGRect)]
    }

    private struct Key: Hashable {
        let list: ObjectIdentifier
        let row: Value
    }

    private(set) var noted: [Noted] = []
    private var known: Set<Key> = []

    mutating func note(_ moves: [LoomLazyRowMove]) -> [Element] {
        var shown: [Element] = []
        for move in moves where known.insert(Key(list: ObjectIdentifier(move.list), row: move.key)).inserted {
            guard let (scroll, top) = move.list.verticalListPlace else { continue }
            let made = LoomListMove(move, in: scroll, top: top)
            let parts = move.row?.drawnParts.map { (element: $0, frame: $0.frame) } ?? []
            noted.append(Noted(move: made, scroll: scroll, parts: parts))
            if made.oldY < scroll.frame.height, made.oldY + made.oldHeight > 0 { shown += parts.map(\.element) }
        }
        return shown
    }

    private func shows(_ row: Element, _ entry: Noted, in runtime: LoomRuntime) -> Bool {
        row.parent === entry.move.list && runtime.rowKey(of: row) == entry.move.key
    }

    func fades(in runtime: LoomRuntime) -> [LoomListFade] {
        noted.compactMap { entry in
            let rows = entry.move.list
            guard let host = rows.layoutParent, let (scroll, top) = rows.verticalListPlace, scroll === entry.scroll,
                  let index = runtime.lazyIndex(of: entry.move.key, in: rows, hint: entry.move.oldRow?.locals.last?.asInt),
                  let travel = entry.move.travel(to: index, in: scroll, top: top), travel.crossfades(whenSeenThroughout: false) else { return nil }
            let shift = scroll.scrollOffset.y - entry.move.oldScrollOffset
            let leaving = travel.startsOnScreen ? entry.parts.map { (element: $0.element, frame: $0.frame.offsetBy(dx: 0, dy: shift)) } : []
            let coming = travel.endsOnScreen ? rows.lazyRows?[index]?.drawnParts ?? [] : []
            return LoomListFade(host: host, leaving: leaving, coming: coming)
        }
    }

    func rows(in runtime: LoomRuntime) -> [Element] {
        noted.flatMap { entry in
            let list = entry.move.list
            let row = entry.move.oldRow.flatMap { shows($0, entry, in: runtime) ? $0 : nil } ?? list.children.first { runtime.rowKey(of: $0) == entry.move.key }
            return row?.drawnParts ?? []
        }
    }
}
