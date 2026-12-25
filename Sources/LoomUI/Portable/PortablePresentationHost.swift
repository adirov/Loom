#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

typealias LoomHostedPresentation = LoomPresentationRoute

public final class LoomPresentationHost: LoomHostView {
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
        guard let superview, let view = presented?.view else { return false }
        return hitTest(superview.convert(point, from: nil)) === view
    }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? {
        guard presented != nil else { return super.hitTest(point) }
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

    static func foregroundHit(_ element: Element, _ point: CGPoint) -> Bool { LoomStillPoses.foregroundHit(element, point) }

    func renders(_ element: Element, in host: LoomPresentationHost) -> Bool {
        guard let route = presentation(of: element), route.element === element, route.host === host else { return false }
        return LoomLazyAnchor.isAttached(element, in: runtime) && !element.isInactiveAlternative && !sequence(first: element, next: \.parent).contains { $0.style.hidden }
    }

    func place(of element: Element) -> CGRect {
        presentation(of: element)?.element.map { hosted.posedFrame(of: element, in: $0) } ?? hosted.posedFrame(of: element)
    }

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
        return host.window?.isVisible == true && !host.isHiddenOrHasHiddenAncestor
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

public protocol InteractionContentViewProtocol: AnyObject {
    func contentInteractionView(for stableId: AnyHashable, animateIn: Bool) -> LoomHostView?
    func contentInteractionAnchor(for stableId: AnyHashable, animateIn: Bool) -> InteractionContentAnchor?
    func interactionControllerDidFinishAnimation(interactive: Bool, for stableId: AnyHashable)
    func addAccesoryOnCopiedView(for stableId: AnyHashable, view: LoomHostView)
}

public extension InteractionContentViewProtocol {
    func contentInteractionView(for stableId: AnyHashable, animateIn: Bool) -> LoomHostView? { nil }
    func addAccesoryOnCopiedView(for stableId: AnyHashable, view: LoomHostView) {}

    func contentInteractionAnchor(for stableId: AnyHashable, animateIn: Bool) -> InteractionContentAnchor? {
        contentInteractionView(for: stableId, animateIn: animateIn).map(InteractionContentAnchor.init(view:))
    }
}
#endif
