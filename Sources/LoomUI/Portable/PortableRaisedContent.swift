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

    @_spi(LoomDesktop) public var raisesInForeground: Bool { (documentLayer as? LoomLayerHostRootLayer)?.host?.foreground.superlayer != nil }

    private func wantedSpace(of e: Element) -> LoomRaisedSpace? {
        if e.style.aboveNatives { return LoomRaisedSpace.aboveNatives(e, inScrolls: raisesInScrolls, liftsOverMedia: liftsOverMedia, scrollsDown: Self.scrollsDown) }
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
        (scrollRaises, viewsInRaisedParts) = ([], [])
        let raisesNatives = raisesInScrolls && runtime.document.uses(.aboveNatives)
        let hasRaised = pageSlots.mounts.values.contains(where: \.isRaised)
        guard raisesNatives || liftsOverMedia || !overMedia.isEmpty || hasRaised else { return }
        var sources: [ObjectIdentifier: Element] = [:], scrolls: [Element] = []
        let nodes = Set(pageSlots.mounts.values.map { $0.element.node })
        runtime.root.forEachDescendant { e in
            if nodes.contains(e.node), let mount = self.pageSlot(e) { sources[ObjectIdentifier(mount)] = e }
            if raisesNatives, e.style.aboveNatives, let scroll = wantedSpace(of: e)?.host, !scrolls.contains(where: { $0 === scroll }) { scrolls.append(scroll) }
        }
        func source(_ slot: Element) -> Element { sources[ObjectIdentifier(slot)] ?? slot }
        if liftsOverMedia {
            for slot in media { overMedia.markContent(over: source(slot)) { LoomRaisedSpace.overMedia(source(slot), scrollsDown: Self.scrollsDown) != nil } }
        }
        let hosted = views().map { (element: source($0.element), view: $0.view) }
        guard !hosted.isEmpty else { return }
        var lifted: [(element: Element, part: Element, view: LoomHostView)] = []
        for (element, view) in hosted {
            if hasRaised {
                var part: Element?
                for x in sequence(first: element, next: \.parent) where x.style.aboveNatives {
                    if case .root? = wantedSpace(of: x) { part = x }
                }
                if let part { lifted.append((element, part, view)) }
            }
            guard let scroll = LoomMediaScrollPolicy.container(for: element, mediaFollowsScroll: mediaFollowsScroll, hostedViewsFollowScroll: hostedViewsFollowScroll, layer: { ($0, false, true) })?.0 else { continue }
            if let index = scrollRaises.firstIndex(where: { $0.scroll === scroll }) { scrollRaises[index].views.insert(ObjectIdentifier(view)) }
            else { scrollRaises.append(LoomScrollRaise(scroll: scroll, views: [ObjectIdentifier(view)])) }
        }
        scrolls.removeAll { scroll in scrollRaises.contains { $0.scroll === scroll } }
        defer { viewsInRaisedParts = lifted.map { ($0.part, $0.view) } }
        guard !scrolls.isEmpty || lifted.count > 1 else { return }
        let hosts = Set(hosted.map { ObjectIdentifier($0.element) })
        let ranks = HostedPaintOrder(from: runtime.root, hosts: { $0.kind == .scroll || hosts.contains(ObjectIdentifier($0)) }, isDrawn: { _ in false }).ranks
        if lifted.count > 1 {
            lifted.sort { ranks[ObjectIdentifier($0.element), default: 0] < ranks[ObjectIdentifier($1.element), default: 0] }
        }
        for scroll in scrolls {
            guard let rank = ranks[ObjectIdentifier(scroll)] else { continue }
            let behind = hosted.filter { ranks[ObjectIdentifier($0.element)].map { $0 < rank } == true }
            if !behind.isEmpty { scrollRaises.append(LoomScrollRaise(scroll: scroll, views: Set(behind.map { ObjectIdentifier($0.view) }))) }
        }
    }
}
#endif
