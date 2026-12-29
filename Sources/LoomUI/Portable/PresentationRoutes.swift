import Foundation
import LoomCore

class LoomPresentationRoute {
    weak var element: Element?
    weak var host: LoomPresentationHost?
    fileprivate var mounted: (page: UInt64, key: Int)?

    init(element: Element, host: LoomPresentationHost) {
        (self.element, self.host) = (element, host)
    }
}

extension LoomPresentationPlan {
    static func route<Route: LoomPresentationRoute>(around element: Element, in routes: [ObjectIdentifier: Route], outermost: Bool) -> Route? {
        guard !routes.isEmpty else { return nil }
        var found: Route?, current: Element? = element
        while let ancestor = current {
            if let route = routes[ObjectIdentifier(ancestor)], route.element === ancestor, !outermost || route.host != nil {
                guard outermost else { return route }
                found = route
            }
            current = ancestor.parent
        }
        return found
    }
}

extension LoomPresentationHost {
    func foreground(at point: CGPoint) -> Bool? {
        guard let owner, let element, let page = owner.presentedPage,
              let route = owner.presentationRoutes[ObjectIdentifier(element)], route.host === self, route.element === element else { return nil }
        #if !LOOM_PORTABLE
        guard owner.rustPage?.presents(self) == true else { return nil }
        #endif
        var paths = [ObjectIdentifier: [Value]]()
        let target: Value
        if let mounted = route.mounted {
            guard mounted.page == page.id else { return nil }
            target = .int(mounted.key)
        } else if let path = owner.runtime.pagePath(to: element, &paths) { target = .list(path) }
        else { return nil }
        guard var r = page.observe([.string("presentation"), target, .double(point.x), .double(point.y)]),
              let key = r.integer(8), let hit = r.byte() else { return nil }
        route.mounted = (page.id, Int(truncatingIfNeeded: key))
        return hit != 0
    }

    var presentedElement: (key: Int, element: Element)? {
        guard foreground(at: .zero) != nil, let element, let key = owner?.presentationRoutes[ObjectIdentifier(element)]?.mounted?.key else { return nil }
        return (key, element)
    }

    func presentedHit(at local: CGPoint, native: (LoomView) -> LoomPlatformView?) -> LoomPlatformView? {
        guard !isHidden, bounds.contains(local) else { return nil }
        let barrier: LoomPlatformView? = blocksMisses ? self : nil
        guard let owner, let above = foreground(at: local) else { return barrier }
        if above { return owner }
        guard let hit = native(owner), hit !== self else { return barrier }
        return hit
    }
}

extension LoomView {
    public func setPresentationHosts(_ hosts: [(element: Element, host: LoomPresentationHost)]) {
        for (element, host) in hosts { (host.owner, host.element) = (self, element) }
        let (routes, changed) = LoomPresentationPlan.routes(hosts, previous: presentationRoutes, shown: { ($0.element, $0.host) }, make: LoomHostedPresentation.init)
        presentationRoutes = routes
        guard !changed.isEmpty else { return }
        for route in changed { if let element = route.element { LoomPresentationPlan.markForRender(element) } }
        showPresentationRoutes()
    }

    func syncPresentationHostFrames(animation: Double, curve: LoomCurve?) {
        for route in presentationRoutes.values {
            guard let element = route.element, let host = route.host, host.followsElementFrame, host.superview === self else { continue }
            let frame = layoutFrame(of: element)
            switch LoomPresentationPlan.move(from: host.frame, to: frame, animation: animation, curve: curve) {
            case .none: continue
            case .jump: host.frame = frame
            case let .animate(curve): host.follow(to: frame, curve)
            }
        }
    }

    public func layoutFrame(of element: Element) -> CGRect { element.layoutFrameInRoot }
}
