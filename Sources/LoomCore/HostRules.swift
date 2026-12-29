import Foundation

public struct LoomHostRules {
    public var rowPadding: CGFloat = 0.25
    public var rowKeep: CGFloat?
    public var buildsRowsAheadLater = false
    public var rigidRows = false
    public var suppressesRowMotion = false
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

package struct LoomNotedListMoves {
    private struct Noted {
        let row: LoomLazyRowMove
        let place: (move: LoomListMove, scroll: Element)?
        let parts: [(element: Element, frame: CGRect)]
        let isDrawn: Bool
    }

    private struct Key: Hashable {
        let list: ObjectIdentifier
        let row: Value
    }

    private var noted: [Noted] = []
    private var known: Set<Key> = []

    package init() {}

    @discardableResult
    package mutating func note(_ moves: [LoomLazyRowMove], isDrawn: (Element) -> Bool = { _ in true }) -> [Element] {
        var shown: [Element] = []
        for move in moves where known.insert(Key(list: ObjectIdentifier(move.list), row: move.key)).inserted {
            let place = move.list.verticalListPlace.map { (move: LoomListMove(move, in: $0.scroll, top: $0.top), scroll: $0.scroll) }
            let parts = move.row?.drawnParts.map { (element: $0, frame: $0.frame) } ?? []
            noted.append(Noted(row: move, place: place, parts: parts, isDrawn: move.row.map(isDrawn) ?? false))
            if let (made, scroll) = place, made.oldY < scroll.frame.height, made.oldY + made.oldHeight > 0 { shown += parts.map(\.element) }
        }
        return shown
    }

    private func crossfade(_ entry: Noted, in runtime: LoomRustSession, whenSeenThroughout: Bool) -> LoomListRowCrossfade? {
        let rows = entry.row.list
        guard let (move, old) = entry.place, let (scroll, top) = rows.verticalListPlace, scroll === old,
              let index = runtime.lazyIndex(of: move.key, in: rows, hint: move.oldRow?.locals.last?.asInt),
              let travel = move.travel(to: index, in: scroll, top: top), travel.crossfades(whenSeenThroughout: whenSeenThroughout) else { return nil }
        return LoomListRowCrossfade(outgoing: move.oldRow, incoming: travel.endsOnScreen ? rows.lazyRows?[index] : nil,
                                    visibleOrigin: travel.startsOnScreen, scrollShift: scroll.scrollOffset.y - move.oldScrollOffset)
    }

    package func crossfades(in runtime: LoomRustSession, whenSeenThroughout: Bool) -> [LoomListRowCrossfade] {
        noted.compactMap { crossfade($0, in: runtime, whenSeenThroughout: whenSeenThroughout) }
    }

    func fades(in runtime: LoomRustSession) -> [LoomListFade] {
        noted.compactMap { entry in
            guard let host = entry.row.list.layoutParent, let fade = crossfade(entry, in: runtime, whenSeenThroughout: false) else { return nil }
            let leaving = fade.visibleOrigin ? entry.parts.map { (element: $0.element, frame: $0.frame.offsetBy(dx: 0, dy: fade.scrollShift)) } : []
            return LoomListFade(host: host, leaving: leaving, coming: fade.incoming?.drawnParts ?? [])
        }
    }

    package func entrances(in runtime: LoomRustSession) -> [(row: Element, shift: CGFloat)] {
        noted.compactMap { entry in
            let rows = entry.row.list
            guard !entry.isDrawn, let move = entry.place?.move, let (scroll, top) = rows.verticalListPlace,
                  let row = rows.children.first(where: { runtime.rowKey(of: $0) == move.key }), let index = row.locals.last?.asInt,
                  move.travel(to: index, in: scroll, top: top)?.endsOnScreen == true else { return nil }
            let y = top + rows.rowOffsets[index] - scroll.scrollOffset.y
            return (row, min(max(-rows.rowHeightList[index], move.oldY), scroll.frame.height) - y)
        }
    }

    package func rows(in runtime: LoomRustSession) -> [Element] {
        noted.flatMap { entry in
            let (list, key) = (entry.row.list, entry.row.key)
            let stays = entry.row.row.flatMap { $0.parent === list && runtime.rowKey(of: $0) == key ? $0 : nil }
            return (stays ?? list.children.first { runtime.rowKey(of: $0) == key })?.drawnParts ?? []
        }
    }
}
