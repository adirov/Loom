import Foundation
import LoomCore

final class LoomRaisedAnchor {
    weak var element: Element?, scroll: Element?
    weak var source: CALayer?, space: CALayer?
    var offset = CGPoint.zero, origin = CGPoint.zero, clip = CGRect.zero
    var fade: Double = 0, inScroll = false
    let layer: CALayer

    init(_ e: Element, scroll: Element? = nil) {
        element = e
        self.scroll = scroll
        layer = scroll == nil ? CALayer() : LoomScrollRaisedLayer()
        layer.anchorPoint = .zero
        layer.masksToBounds = true
        layer.actions = ["bounds": NSNull(), "position": NSNull(), "sublayers": NSNull(), "cornerRadius": NSNull(), "opacity": NSNull()]
    }

    func isHit(_ p: CGPoint) -> Bool {
        guard let e = element, e.rendered, clip.contains(p) else { return false }
        return LoomView.paintedHit(e, CGPoint(x: p.x - origin.x, y: p.y - origin.y))
    }
}

final class LoomScrollRaisedLayer: CALayer {}

extension LoomView: LoomRaisedOwner {
    package func takesRaisedPress(at point: CGPoint, in content: CALayer) -> Bool { rustPage?.hitsForeground(point) ?? renderer.raisedHit(point, in: content) }
    package func takesRaisedPress(at point: CGPoint, over scroll: Element) -> Bool { renderer.scrollRaisedHit(point, scroll: scroll) }
}

private struct PlaneTarget {
    let plane: LoomRaisedPlane, host: CALayer, anchor: LoomRaisedAnchor?
    var space: CALayer?, scroll: Element?
}

protocol LoomRaisedLayerHost: LoomEffectHost {
    var raised: [ObjectIdentifier: LoomRaisedAnchor] { get set }
    var lowered: [ObjectIdentifier: LoomRaisedAnchor] { get set }
    var scrollRaised: [ObjectIdentifier: LoomRaisedAnchor] { get set }
    var raisedHost: (() -> CALayer?)? { get set }
    var loweredHost: (() -> CALayer?)? { get }
    var raisedScrollHost: ((Element) -> CALayer?)? { get }
    var scrollRaisedHost: ((Element) -> CALayer?)? { get }
    var overMedia: LoomOverMediaMarks { get set }
    var liftsOverMedia: Bool { get }
    var followsMedia: Bool { get }
    var raisedClipsToRoot: Bool { get set }
    var placements: Int { get set }
}

protocol LoomRaisedWalk: LoomRaisedLayerHost {
    var walkingLifted: Bool { get }
    func detach(_ e: Element, preserveBlendingGlassContext: Bool)
    func walk(_ e: Element, host: CALayer, offset: CGPoint, forced: Bool, visible: CGRect?, revisit: Bool, shallow: Bool, cull: Bool)
}

extension LoomRaisedWalk {
    func routeRaised(_ e: Element, host: CALayer, offset: CGPoint, forced: Bool, visible: CGRect?, revisit: Bool, shallow: Bool = false) -> Bool {
        let id = ObjectIdentifier(e)
        let previous = raised[id] ?? lowered[id] ?? scrollRaised[id]
        if previous?.layer === host { return false }
        let target = walkingLifted ? nil : planeTarget(e, id: id)
        let existing = target?.anchor
        if let previous, previous !== existing {
            detach(e, preserveBlendingGlassContext: false)
            previous.layer.removeFromSuperlayer()
            (raised[id], lowered[id], scrollRaised[id]) = (nil, nil, nil)
        }
        guard let target else {
            guard previous != nil else { return false }
            walk(e, host: host, offset: offset, forced: true, visible: visible, revisit: revisit, shallow: false, cull: false)
            return true
        }
        let anchor = existing ?? LoomRaisedAnchor(e, scroll: target.scroll)
        if existing == nil {
            if e.rendered || e.renderObject != nil { detach(e, preserveBlendingGlassContext: false) }
            switch target.plane {
            case .above: raised[id] = anchor
            case .below: lowered[id] = anchor
            case .overMedia: scrollRaised[id] = anchor
            }
        }
        if anchor.layer.superlayer !== target.host { target.host.addSublayer(anchor.layer) }
        (anchor.inScroll, anchor.space, anchor.source, anchor.offset) = (target.space != nil, target.space, host, offset)
        anchor.fade = e.style.ownFade?.duration ?? 0
        if target.plane != .overMedia { placeRaised(anchor) }
        else if existing == nil { placeScrollRaised(anchor, animation: 0) }
        walk(e, host: anchor.layer, offset: .zero, forced: forced || existing == nil, visible: nil, revisit: revisit, shallow: shallow && existing != nil, cull: false)
        return true
    }
}

extension LoomRaisedLayerHost {
    func raisedPlace(of e: Element) -> (host: CALayer, offset: CGPoint) {
        guard let view = hostView as? LoomView, let bar = Array(sequence(first: e, next: { $0.parent })).last(where: { $0.style.aboveNatives }), let top = raisedHost?() else { return (root, .zero) }
        let id = ObjectIdentifier(bar), anchor = raised[id] ?? LoomRaisedAnchor(bar), frame = view.drawnFrameInRoot(bar)
        if anchor.layer.superlayer == nil { top.addSublayer(anchor.layer) }
        (raised[id], anchor.source, anchor.offset, bar.rendered) = (anchor, root, CGPoint(x: frame.minX - bar.frame.minX, y: frame.minY - bar.frame.minY), true)
        placeRaised(anchor)
        return (anchor.layer, anchor.offset)
    }

    fileprivate func planeTarget(_ e: Element, id: ObjectIdentifier) -> PlaneTarget? {
        if e.style.aboveNatives {
            let anchor = raised[id]
            guard let (host, space) = raisedTarget(e, anchor) else { return nil }
            return PlaneTarget(plane: .above, host: host, anchor: anchor, space: space)
        }
        if e.style.belowNatives, let host = loweredTarget(e, lowered[id]) {
            return PlaneTarget(plane: .below, host: host, anchor: lowered[id])
        }
        guard let mark = overMedia[id], mark.element === e else { return nil }
        mark.suspended = !LoomOverMediaMarks.staysOverMedia(e)
        guard !mark.suspended, let scroll = Self.raisingScroll(e) else { return nil }
        let anchor = scrollRaised[id].flatMap { $0.scroll === scroll ? $0 : nil }
        guard let host = anchor?.layer.superlayer ?? scrollRaisedHost?(scroll) else { return nil }
        return PlaneTarget(plane: .overMedia, host: host, anchor: anchor, scroll: scroll)
    }

    private func loweredTarget(_ e: Element, _ existing: LoomRaisedAnchor?) -> CALayer? {
        guard !sequence(first: e, next: { $0.parent }).dropFirst().contains(where: { LoomOverMediaMarks.liftStops($0) || $0.style.aboveNatives || $0.style.belowNatives }) else { return nil }
        return existing?.layer.superlayer ?? loweredHost?()
    }

    private func raisedTarget(_ e: Element, _ existing: LoomRaisedAnchor?) -> (CALayer, CALayer?)? {
        guard let space = LoomRaisedSpace.aboveNatives(e, inScrolls: raisedScrollHost != nil, liftsOverMedia: liftsOverMedia && followsMedia, scrollsDown: Self.scrollsDown) else { return nil }
        guard case let .scroll(x) = space else {
            guard existing?.inScroll != true, let top = existing?.layer.superlayer ?? raisedHost?() else { return nil }
            return (top, nil)
        }
        guard let host = raisedScrollHost, let s = x.renderObject as? ScrollLayer else { return nil }
        if let a = existing, a.inScroll, a.space === s.content, let top = a.layer.superlayer { return (top, s.content) }
        return host(x).map { ($0, s.content) }
    }

    static func raisingScroll(_ e: Element) -> Element? { LoomRaisedSpace.overMedia(e, scrollsDown: scrollsDown) }

    private static func scrollsDown(_ e: Element) -> Bool { (e.renderObject as? ScrollLayer)?.horizontal == false }

    func markOverMedia(_ media: Element) { overMedia.markContent(over: media) { Self.raisingScroll(media) != nil } }

    static func raisedScrollBounds(_ content: CALayer) -> CGRect {
        guard let viewport = content.superlayer else { return content.bounds }
        return LoomMediaScrollGeometry.raisedBounds(documentBounds: content.bounds, containerBounds: viewport.bounds)
    }

    private static func frame(of element: Element, in space: CALayer) -> CGRect? {
        guard let layer = element.renderObject as? CALayer, LoomLayerOrder.reaches(layer, space) else { return nil }
        return layer.convert(layer.bounds, to: space)
    }

    @discardableResult
    func placeScrollRaised(_ a: LoomRaisedAnchor, animation: Double) -> Bool {
        guard let e = a.element, let scroll = a.scroll, let space = (scroll.renderObject as? ScrollLayer)?.content,
              let source = a.source, LoomLayerOrder.reaches(source, space), a.layer.superlayer != nil else { return false }
        let placement = LoomRaisedPlacement(of: e, at: space.convert(a.offset, from: source), area: Self.raisedScrollBounds(space),
                                            limit: nil, inScroll: true, until: scroll) { Self.frame(of: $0, in: space) }
        (a.origin, a.clip) = (placement.origin, placement.visible)
        let bounds = placement.bounds, position = placement.clip.origin
        let l = a.layer
        if l.bounds != bounds { l.bounds = bounds }
        if l.cornerRadius != placement.cornerRadius { l.cornerRadius = placement.cornerRadius }
        if l.position != position {
            let from = l.presentation()?.position ?? l.position
            l.position = position
            if animation > 0 {
                let move = CABasicAnimation("position", from: NSValue(point: from), to: NSValue(point: position), seconds: animation, curve: .init(name: .easeOut))
                l.add(move, forKey: "position")
            }
        }
        return true
    }

    func syncScrollRaised(animation: Double) {
        guard !scrollRaised.isEmpty else { return }
        LoomLayerTransaction.begin(animated: false)
        for (id, a) in scrollRaised {
            if let e = a.element, e.rendered, placeScrollRaised(a, animation: animation) { continue }
            scrollRaised[id] = nil
            Self.dropRaised(a.layer, animation: animation, fade: a.fade)
        }
        LoomLayerTransaction.commit()
    }

    func scrollRaisedHit(_ p: CGPoint, scroll: Element) -> Bool { scrollRaised.values.contains { $0.scroll === scroll && $0.isHit(p) } }

    func scrollRaisedFrame(_ l: CALayer, frame: CGRect) -> CGRect? {
        var x: CALayer? = l
        while let y = x {
            if y === root { return nil }
            if y is LoomScrollRaisedLayer, let a = scrollRaised.values.first(where: { $0.layer === y }) {
                guard let space = (a.scroll?.renderObject as? ScrollLayer)?.content else { return nil }
                let r = l.convert(frame, to: a.layer).offsetBy(dx: a.origin.x, dy: a.origin.y)
                return space.convert(r, to: root)
            }
            x = y.superlayer
        }
        return nil
    }

    @discardableResult
    func placeRaised(_ a: LoomRaisedAnchor) -> Bool {
        var open = true
        return placeRaised(a, transaction: &open)
    }

    func placeRaised(_ a: LoomRaisedAnchor, transaction open: inout Bool) -> Bool {
        guard let e = a.element, let source = a.source else { return false }
        let space: CALayer
        if a.inScroll {
            guard let s = a.space else { return false }
            space = s
        } else {
            space = root
        }
        guard LoomLayerOrder.reaches(source, space) else { return false }
        let area = a.inScroll ? Self.raisedScrollBounds(space) : space.bounds
        let placement = LoomRaisedPlacement(of: e, at: space.convert(a.offset, from: source), area: area,
                                            limit: space.bounds, inScroll: a.inScroll) { Self.frame(of: $0, in: space) }
        (a.origin, a.clip) = (placement.origin, placement.visible)
        let bounds = placement.bounds, position = placement.clip.origin, radius = placement.cornerRadius, maskFrame = placement.maskFrame
        let l = a.layer
        let masks = placement.clipped || a.inScroll || raisedClipsToRoot
        if l.masksToBounds != masks {
            openPlacement(&open)
            l.masksToBounds = masks
        }
        guard l.bounds != bounds || l.position != position || l.cornerRadius != radius || l.mask?.frame != maskFrame else { return true }
        openPlacement(&open)
        if l.bounds != bounds { l.bounds = bounds }
        if l.position != position { l.position = position }
        if l.cornerRadius != radius { l.cornerRadius = radius }
        if let maskFrame {
            let mask = l.mask ?? CALayer()
            if l.mask == nil { mask.backgroundColor = CGColor(gray: 0, alpha: 1); l.mask = mask }
            mask.frame = maskFrame
        } else if l.mask != nil { l.mask = nil }
        return true
    }

    func openPlacement(_ open: inout Bool) {
        guard !open else { return }
        open = true; placements += 1
        LoomLayerTransaction.begin(animated: false)
    }

    func syncRaised(animation: Double, below: Bool = false) {
        var open = false
        for (id, a) in below ? lowered : raised {
            if let e = a.element, e.rendered, placeRaised(a, transaction: &open) { continue }
            openPlacement(&open)
            if below { lowered[id] = nil } else { raised[id] = nil }
            Self.dropRaised(a.layer, animation: animation, fade: a.fade)
        }
        if open { LoomLayerTransaction.commit() }
    }

    static func dropRaised(_ l: CALayer, animation: Double, fade: Double) {
        let sublayers = l.sublayers ?? [], retiring = sublayers.compactMap { $0.animation(forKey: "retire")?.duration }
        switch LoomRaisedRetirement(animation: animation, fade: fade, retiring: retiring, empty: sublayers.isEmpty) {
        case let .remove(delay): DispatchQueue.main.asyncAfter(deadline: .now() + delay) { l.removeFromSuperlayer() }
        case .removeNow: l.removeFromSuperlayer()
        case let .fadeOut(duration):
            let fade = CABasicAnimation("opacity", from: l.presentation()?.opacity ?? l.opacity, to: 0, seconds: duration)
            LoomLayerTransaction.begin()
            CATransaction.setCompletionBlock { l.removeFromSuperlayer() }
            l.opacity = 0
            l.add(fade, forKey: "retire")
            LoomLayerTransaction.commit()
        }
    }

    func raisedFrame(_ l: CALayer, frame: CGRect) -> CGRect? {
        var x: CALayer? = l
        while let y = x {
            if y === root { return nil }
            for a in raised.values where a.layer === y {
                let r = l.convert(frame, to: a.layer).offsetBy(dx: a.origin.x, dy: a.origin.y)
                guard a.inScroll else { return r }
                return a.space?.convert(r, to: root)
            }
            if let a = lowered.values.first(where: { $0.layer === y }) { return l.convert(frame, to: a.layer).offsetBy(dx: a.origin.x, dy: a.origin.y) }
            x = y.superlayer
        }
        return nil
    }

    func raisedHit(_ p: CGPoint, in top: CALayer) -> Bool { raised.values.contains { $0.layer.superlayer === top && $0.isHit(p) } }
}

extension LoomView {
    static let belowPlaneZ = LoomRaisedPlane.belowZ

    public func mountedMediaDocument(for scroll: Element) -> LoomMediaDocumentView? {
        guard let container = mediaContainers[ObjectIdentifier(scroll)], container.superview === self else { return nil }
        return container.document
    }

    func raisedLayerHost(forLift: Bool = false, below: Bool = false) -> LoomRaisedView {
        if !forLift, let view = below ? belowView : raisedView { return view }
        let v = LoomRaisedView(frame: bounds, plane: below ? .below : .above)
        if forLift { return v }
        v.owner = self
        if rustPage?.isLive == true { v.content.opacity = 0 }
        v.fit(bounds)
        if below {
            belowView = v
            addSubview(v, positioned: .below, relativeTo: nil)
        } else {
            raisedView = v
            addSubview(v)
        }
        return v
    }

    func syncRaisedView(animation: Double, below: Bool = false) {
        renderer.syncRaised(animation: animation, below: below)
        if !below, !scrollRaisedViews.isEmpty { pruneScrollRaisedViews(retry: true) }
        guard let view = below ? belowView : raisedView else { return }
        if prunePlane(below: below, delay: animation) { return }
        view.fit(bounds)
        if !below { raiseAboveNatives() }
    }

    @discardableResult
    private func prunePlane(below: Bool, delay: Double, tries: Int = LoomRaisedPrune.tries) -> Bool {
        guard let view = below ? belowView : raisedView else { return false }
        let used = below ? !renderer.lowered.isEmpty : !renderer.raised.isEmpty || rustPage?.hasUpperPlane == true
        switch LoomRaisedPrune(used: used, empty: view.subviews.isEmpty && view.content.sublayers?.isEmpty != false, delay: delay, tries: tries) {
        case .keep:
            return false
        case .remove:
            view.removeFromSuperview()
            if below { belowView = nil } else { raisedView = nil }
            return true
        case let .retry(wait, tries):
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
                self?.prunePlane(below: below, delay: LoomRaisedPrune.retryDelay, tries: tries)
            }
            return false
        }
    }

    func raiseAboveNatives() {
        guard let v = raisedView, v.superview === self else { return }
        let lift = reorder?.lift?.host ?? dropShield.flatMap { $0.superview === self ? $0 : nil }
        restack(v, below: lift)
    }

    func raisedParent(for e: Element) -> LoomRaisedView? {
        if let raisedView, rustPage?.raisesInput(e) == true { return raisedView }
        guard !renderer.raised.isEmpty, raisedView != nil || !scrollRaisedViews.isEmpty else { return nil }
        for x in sequence(first: e, next: { $0.parent }) where x.style.aboveNatives {
            guard let a = renderer.raised[ObjectIdentifier(x)] else { continue }
            let top = a.layer.superlayer
            if let v = raisedView, scrollRaisedViews.isEmpty || top === v.content { return v }
            return scrollRaisedViews.values.first { top === $0.content }
        }
        return nil
    }

    func raisedScrollLayerHost(for x: Element) -> CALayer? {
        guard mediaFollowsScroll || hostedViewsFollowScroll, x.kind == .scroll, let s = x.renderObject as? ScrollLayer, !s.horizontal else { return nil }
        let id = ObjectIdentifier(x)
        if let v = scrollRaisedViews[id], v.superview != nil, v.space === s.content { return v.content }
        let container = mediaContainer(scroll: x, layer: s)
        placeScrollContainer(container, scroll: x, layer: s)
        scrollRaisedViews[id]?.removeFromSuperview()
        let v = LoomRaisedView(frame: container.raisedBounds)
        v.owner = self
        v.scroll = x
        v.space = s.content
        v.fit(container.raisedBounds)
        if rustPage?.isLive == true { v.content.opacity = 0 }
        container.document.addSubview(v)
        scrollRaisedViews[id] = v
        return v.content
    }

    private func placeScrollContainer(_ c: LoomMediaScrollContainer, scroll x: Element, layer s: ScrollLayer) {
        if s.mirrorDocument !== c.document { s.mirrorDocument = c.document }
        c.place(frame: renderer.layerFrame(x, in: renderer.root) ?? .zero, content: s.content)
    }

    func placeScrollRaisedViews(_ placed: inout Set<ObjectIdentifier>) {
        for (id, v) in scrollRaisedViews {
            guard let c = mediaContainers[id], v.superview === c.document else { continue }
            if !placed.contains(id), let x = v.scroll, let s = x.renderObject as? ScrollLayer, s.superlayer != nil, s.content === v.space {
                placed.insert(id)
                placeScrollContainer(c, scroll: x, layer: s)
            }
            v.fit(c.raisedBounds)
            if c.document.subviews.last !== v { c.document.addSubview(v, positioned: .above, relativeTo: nil) }
            if c.superview === self { keepAboveNatives(c) }
        }
    }

    private func keepAboveNatives(_ c: LoomMediaScrollContainer) {
        restack(c, below: raisedView.flatMap { $0.superview === self ? $0 : nil } ?? reorder?.lift?.host)
    }

    func pruneScrollRaisedViews(retry: Bool) {
        var waiting = false
        for (id, v) in scrollRaisedViews {
            guard !renderer.raised.values.contains(where: { $0.layer.superlayer === v.content }) else { continue }
            guard v.subviews.isEmpty, (v.content.sublayers ?? []).isEmpty else {
                waiting = true
                continue
            }
            v.removeFromSuperview()
            scrollRaisedViews[id] = nil
        }
        guard waiting, retry else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            self?.pruneScrollRaisedViews(retry: false)
        }
    }
}
