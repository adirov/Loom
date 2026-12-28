#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

typealias LoomHostedPresentation = LoomPresentationRoute

public final class LoomPresentationHost: LoomHostView {
    var blocksMisses = false
    public var followsElementFrame = false
    weak var owner: LoomView?
    weak var element: Element?

    required public init(frame: CGRect) {
        super.init(frame: frame)
        isEventLess = true
        masksToBounds = false
    }

    deinit { owner?.needsLayout = true }

    @_spi(LoomDesktop) public var presented: (view: LoomView, element: Element)? {
        guard let owner, let element, owner.renders(element, in: self) else { return nil }
        return (owner, element)
    }

    @_spi(LoomDesktop) public func takesForeground(at point: CGPoint) -> Bool {
        presented.map { reachedHit(at: point) === $0.view } ?? false
    }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? {
        guard owner != nil else { return super.hitTest(point) }
        guard alphaValue > 0, userInteractionEnabled, viewport?.contains(point) != false else { return nil }
        return presentedHit(at: CGPoint(x: point.x - frame.minX, y: point.y - frame.minY)) { view in hitTest(point) { view.acceptsNativeHit($0, $1, in: self) } }
    }

    func follow(to frame: CGRect, _ curve: LoomCurve) {
        let shown = shownFrame.origin
        self.frame = frame
        if shown != frame.origin { slide(from: CGPoint(x: shown.x - frame.minX, y: shown.y - frame.minY), curve, completion: nil) }
    }
}

extension LoomView {
    @_spi(LoomDesktop) public var presentedElements: [Element] { presentationRoutes.values.compactMap { $0.host == nil ? nil : $0.element } }

    public func unprojectedFrame(of element: Element) -> CGRect? {
        guard let host = presentationRoutes[ObjectIdentifier(element)]?.host, renders(element, in: host) else { return nil }
        return hosted.placedFrame(of: element)
    }

    func showPresentationRoutes() {
        if isUpdating { needsLayout = true } else { updateNow() }
    }

    func presentation(of element: Element) -> LoomPresentationRoute? {
        LoomPresentationPlan.route(around: element, in: presentationRoutes, outermost: true)
    }

    func renders(_ element: Element, in host: LoomPresentationHost) -> Bool {
        guard let route = presentationRoutes[ObjectIdentifier(element)], route.element === element, route.host === host else { return false }
        return route.foreground(self, .zero) != nil
    }

    func place(of element: Element) -> CGRect {
        presentation(of: element)?.element.map { hosted.posedLayerFrame(of: element, in: $0) } ?? hosted.posedLayerFrame(of: element)
    }

    func posedLayer(of element: Element) -> LoomPosedLayer { hosted.posedLayer(of: element, in: presentation(of: element)?.element) }

    func hostedPath(of element: Element) -> [Element] {
        let root = presentation(of: element)?.element
        var path = [element]
        while let last = path.last, last !== root, let parent = last.parent { path.append(parent) }
        return path
    }

    func isPresented(_ view: LoomHostView) -> Bool {
        !presentationRoutes.isEmpty && sequence(first: view, next: \.superview).contains { ($0 as? LoomPresentationHost)?.presented?.view === self }
    }

    func showsPresented(_ view: LoomHostView) -> Bool {
        guard let host = view.superview as? LoomPresentationHost, host.owner === self else { return false }
        return host.window != nil && windowIsVisible(ignoringOcclusion: LoomFrameClock.assumeVisible) && !host.isHiddenOrHasHiddenAncestor
    }

    func house(_ view: LoomHostView, of element: Element) -> Bool {
        guard !presentationRoutes.isEmpty || !housed.isEmpty else { return false }
        let id = ObjectIdentifier(element)
        if let host = presentation(of: element)?.host {
            housed.insert(id)
            guard view.superview !== host else { return false }
            host.takeSubview(view)
        } else {
            guard housed.remove(id) != nil, view.superview == nil || view.superview is LoomPresentationHost else { return false }
            takeSubview(view)
        }
        return true
    }
}
#endif
