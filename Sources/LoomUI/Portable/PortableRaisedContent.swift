#if LOOM_PORTABLE
import Foundation
import LoomCore

@_spi(LoomDesktop) public struct LoomScrollRaise {
    public let scroll: Element
    public internal(set) var views: Set<ObjectIdentifier>
}

extension LoomView {
    private var liftsOverMedia: Bool { liftsContentOverMedia && mediaFollowsScroll && LoomOverMediaMark.enabled }

    private var raisesInScrolls: Bool {
        aboveNativesInScrolls && LoomMediaScrollContainerPolicy.allowsRaisedHost(
            isVerticalScroll: true, attached: true, mediaFollowsScroll: mediaFollowsScroll, hostedViewsFollowScroll: hostedViewsFollowScroll
        )
    }

    private static func scrollsDown(_ e: Element) -> Bool { e.kind == .scroll }

    @_spi(LoomDesktop) public var contentOverMedia: [Element] { overMedia.elements }

    @_spi(LoomDesktop) public func raisedSpace(of e: Element) -> LoomRaisedSpace? {
        guard let space = wantedSpace(of: e) else { return nil }
        if case let .scroll(x) = space, !scrollRaises.contains(where: { $0.scroll === x }) { return nil }
        return space
    }

    @_spi(LoomDesktop) public func raises(_ element: Element) -> Bool { wantedSpace(of: element) != nil }

    @_spi(LoomDesktop) public var raisesOverViews: Bool {
        let views = subviews.filter { !$0.isHidden }.map(\.shownFrame)
        func lies(_ e: Element) -> Bool { !e.style.hidden && (raises(e) && views.contains { !$0.intersection(rect(of: e)).isEmpty } || e.children.contains(where: lies)) }
        return (runtime.document.uses(.aboveNatives) || !overMedia.isEmpty) && lies(runtime.root)
    }

    private func wantedSpace(of e: Element) -> LoomRaisedSpace? {
        if e.style.aboveNatives {
            return LoomRaisedSpace.aboveNatives(e, inScrolls: raisesInScrolls, liftsOverMedia: liftsOverMedia, scrollsDown: Self.scrollsDown)
        }
        guard overMedia[ObjectIdentifier(e)]?.element === e, LoomOverMediaMarks.staysOverMedia(e) else { return nil }
        return LoomRaisedSpace.overMedia(e, scrollsDown: Self.scrollsDown).map { .scroll($0) }
    }

    @_spi(LoomDesktop) public func takesRaisedPress(at p: CGPoint, over scroll: ObjectIdentifier) -> Bool {
        guard let raise = scrollRaises.first(where: { ObjectIdentifier($0.scroll) == scroll }), rect(of: raise.scroll).contains(p) else { return false }
        return LoomStillPoses.foregroundHit(runtime.root, p, shape: inHitShape) { raisedSpace(of: $0)?.host === raise.scroll }
    }

    func liesUnderRaisedContent(_ view: LoomHostView, at p: CGPoint) -> Bool {
        guard !scrollRaises.isEmpty else { return false }
        let views = paintedSubviews
        guard let index = views.firstIndex(where: view.isDescendant) else { return false }
        return scrollRaises.contains { raise in
            views[index...].contains { raise.views.contains(ObjectIdentifier($0)) } && takesRaisedPress(at: p, over: ObjectIdentifier(raise.scroll))
        }
    }

    func syncRaisedContent(over media: some Sequence<Element>, hosted views: @autoclosure () -> [(element: Element, view: LoomHostView)]) {
        scrollRaises = []
        if liftsOverMedia {
            for e in media { overMedia.markContent(over: e) { LoomRaisedSpace.overMedia(e, scrollsDown: Self.scrollsDown) != nil } }
        }
        let raisesNatives = raisesInScrolls && runtime.document.uses(.aboveNatives)
        guard raisesNatives || !overMedia.isEmpty else { return }
        let hosted = views()
        guard !hosted.isEmpty else { return }
        for (element, view) in hosted {
            let container = LoomMediaScrollPolicy.container(for: element, mediaFollowsScroll: mediaFollowsScroll, hostedViewsFollowScroll: hostedViewsFollowScroll) { ($0, false, true) }
            guard let scroll = container?.0 else { continue }
            if let index = scrollRaises.firstIndex(where: { $0.scroll === scroll }) {
                scrollRaises[index].views.insert(ObjectIdentifier(view))
            } else {
                scrollRaises.append(LoomScrollRaise(scroll: scroll, views: [ObjectIdentifier(view)]))
            }
        }
        if raisesNatives { raiseOverViewsBehind(hosted) }
    }

    private func raiseOverViewsBehind(_ hosted: [(element: Element, view: LoomHostView)]) {
        var scrolls: [Element] = []
        runtime.root.forEachDescendant { e in
            guard e.style.aboveNatives, let scroll = wantedSpace(of: e)?.host, !scrolls.contains(where: { $0 === scroll }), !scrollRaises.contains(where: { $0.scroll === scroll }) else { return }
            scrolls.append(scroll)
        }
        guard !scrolls.isEmpty else { return }
        let hosts = Set(hosted.map { ObjectIdentifier($0.element) })
        let ranks = HostedPaintOrder(from: runtime.root, hosts: { $0.kind == .scroll || hosts.contains(ObjectIdentifier($0)) }, isDrawn: { _ in false }).ranks
        for scroll in scrolls {
            guard let rank = ranks[ObjectIdentifier(scroll)] else { continue }
            let behind = hosted.filter { ranks[ObjectIdentifier($0.element)].map { $0 < rank } == true }
            if !behind.isEmpty { scrollRaises.append(LoomScrollRaise(scroll: scroll, views: Set(behind.map { ObjectIdentifier($0.view) }))) }
        }
    }
}
#endif
