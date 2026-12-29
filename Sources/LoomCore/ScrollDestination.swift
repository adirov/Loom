import Foundation

public struct LoomScrollDestination {
    public let scroll: Element, offset: CGFloat, sticksToBottom: Bool
}

public extension LoomScrollRequest {
    func resolveTarget(target: Element? = nil, in runtime: LoomRustSession, find: (String) -> Element?, onRealized: (Element) -> Void) -> Element? {
        var found = target ?? find(id)
        var row: Element?
        while found == nil, let created = runtime.realizeRow(withId: id, in: row) {
            onRealized(created)
            found = find(id)
            row = created
        }
        guard let element = found, !sequence(first: element, next: { $0.parent }).contains(where: { $0.style.hidden }) else { return nil }
        return element
    }

    func destination(from element: Element, goal: CGFloat? = nil) -> LoomScrollDestination? {
        destination(from: element, goal: goal, frame: LoomFocusTraversal.absoluteFrame)
    }

    func destination(from element: Element, goal: CGFloat? = nil, frame: (Element) -> CGRect) -> LoomScrollDestination? {
        switch target {
        case let .offset(offset):
            guard element.kind.isScroll else { return nil }
            return .init(scroll: element, offset: element.leadingScrollOffset(offset), sticksToBottom: false)
        case let .by(delta):
            guard element.kind.isScroll else { return nil }
            let current = element.leadingScrollOffset(goal ?? element.scrollPosition)
            return .init(scroll: element, offset: element.leadingScrollOffset(current + delta), sticksToBottom: false)
        case let .anchor(anchor, _) where element.kind.isScroll:
            return edge(of: element, isEnd: LoomScrollTargeting.isEndAnchor(anchor))
        case let .anchor(anchor, offset):
            guard let scroll = nearest(to: element, where: { $0.kind.isScroll }),
                  let target = LoomScrollTargeting.elementTargetOffset(
                    elementFrame: frame(element), viewportFrame: frame(scroll), scrollOffset: scroll.scrollOffset,
                    viewportSize: scroll.frame.size, insetTop: scroll.contentInsetTop, insetBottom: scroll.contentInsetBottom,
                    horizontal: scroll.kind == .hscroll, rightToLeft: scroll.rightToLeft, isPager: scroll.isPager,
                    anchor: anchor, offset: offset) else { return nil }
            return .init(scroll: scroll, offset: target, sticksToBottom: false)
        case let .reveal(gap):
            guard let scroll = nearest(to: element, where: { $0.kind == .scroll }),
                  let target = LoomScrollTargeting.revealRowOffset(
                    rowFrame: frame(element), viewportFrame: frame(scroll), scrollOffsetY: scroll.scrollOffset.y,
                    insetTop: scroll.contentInsetTop, insetBottom: scroll.contentInsetBottom, gap: gap) else { return nil }
            return .init(scroll: scroll, offset: target, sticksToBottom: false)
        }
    }

    private func edge(of scroll: Element, isEnd: Bool) -> LoomScrollDestination {
        .init(scroll: scroll, offset: scroll.leadingScrollOffset(isEnd ? scroll.furthestScrollOffset : 0), sticksToBottom: isEnd && scroll.kind == .scroll)
    }

    private func nearest(to element: Element, where matches: (Element) -> Bool) -> Element? {
        var ancestor = element.layoutParent
        while let parent = ancestor, !matches(parent) { ancestor = parent.layoutParent }
        return ancestor
    }
}
