import Foundation
import LoomCore

class LoomPresentationRoute {
    weak var element: Element?
    weak var host: LoomPresentationHost?

    init(element: Element, host: LoomPresentationHost) {
        self.element = element
        self.host = host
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
    func presentedHit(at local: CGPoint, native: (LoomView) -> LoomPlatformView?) -> LoomPlatformView? {
        guard let owner, let element,
              let inParent = LoomPresentationHostPlan.hitTestParentPoint(local: local, bounds: bounds, elementFrame: element.frame, isHidden: isHidden, rendered: owner.renders(element, in: self)) else { return nil }
        if LoomView.foregroundHit(element, inParent) { return owner }
        let hit = native(owner)
        return hit === self ? nil : hit
    }
}

extension LoomView {
    public func setPresentationHosts(_ hosts: [(element: Element, host: LoomPresentationHost)]) {
        for (element, host) in hosts {
            host.owner = self
            host.element = element
        }
        let (routes, changed) = LoomPresentationPlan.routes(hosts, previous: presentationRoutes, shown: { ($0.element, $0.host) }, make: LoomHostedPresentation.init)
        presentationRoutes = routes
        guard !changed.isEmpty else { return }
        for route in changed {
            if let element = route.element { LoomPresentationPlan.markForRender(element) }
        }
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
