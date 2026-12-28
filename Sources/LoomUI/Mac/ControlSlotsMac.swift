@_exported import LoomGlassHosting
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

public typealias LoomSlotViewProvider = LoomViewProvider
public typealias LoomSlotHostProvider = LoomNativeHostProvider
public typealias LoomSlotResponderProvider = LoomResponderProvider

public extension LoomNativeControl {
    var mountHost: LoomHost { view }
}

extension LoomHost {
    func moveSlotFrame(to frame: CGRect, curve: LoomCurve?) {
        guard let curve, curve.duration > 0, let layer = hostLayer else {
            self.frame = frame
            return
        }
        LoomCurve.update(layer, properties: [.position, .bounds], curve: curve) { self.frame = frame }
    }
}

extension LoomViewSlot: LoomNativeHostProvider {}
extension LoomHostedControl: LoomNativeHostSlot {}

extension LoomHostedArtwork {
    public func containsPointer(exposed: Bool = true) -> Bool {
        guard let host, let window = host.window, let root = host.layer, layer.superlayer != nil else { return false }
        let location = window.mouseLocationOutsideOfEventStream, point = host.convert(location, from: nil)
        guard host.visibleRect.contains(point), layer.convert(layer.bounds, to: root).contains(point) else { return false }
        return !exposed || window.contentView?.hitTest(location)?.isDescendant(of: host) == true
    }
}

extension LoomView {
    var ownHit: AnyObject { self }
    var isHosted: Bool { superview != nil }

    func routedHit(_ point: CGPoint, standard: () -> LoomHost?) -> LoomHost? {
        let hit = routeHit(at: convert(point, from: superview), overflowing: { overflowingChildHit(point) },
                           native: { resolveNativeHit(standard(), point: point, root: self, rootHit: self) })
        return hit as? LoomHost
    }

    private func overflowingChildHit(_ point: CGPoint) -> LoomHost? {
        guard !childDocuments.isEmpty else { return nil }
        for control in natives.values {
            if let child = control as? LoomChildDocumentControl, let hit = child.overflowingHit(at: point, from: superview) { return hit }
        }
        return nil
    }

    func resolveNativeHit(_ hit: LoomHost?, point: CGPoint, root: LoomHost, rootHit: LoomHost?) -> LoomHost? {
        guard let hit, hit !== root, !natives.isEmpty else { return hit }
        if root === self, !presentationRoutes.isEmpty, rustPage?.hitsForeground(projectedPoint(fromView: convert(point, from: superview))) == true { return rootHit }
        guard let hit = hit.appKitView, let root = root.appKitView else { return nil }
        let outer = root.superview, clippedAt = root === self && !clipOwners.isEmpty ? convert(point, from: superview) : nil
        return LoomNativeHitWalk(
            root: root, rootHit: rootHit?.appKitView, owner: self,
            parent: { $0.superview },
            children: { $0.subviews },
            passes: { view, isHitItself in
                self.natives.first { $0.value.view === view }.map { self.passesHits($0.key, $0.value.hitPolicy, isHitItself: isHitItself, clippedAt: clippedAt) }
            },
            hit: { $0.hitTest($1.convert(point, from: outer)) },
            raisedHit: { view in
                guard let raised = view as? LoomRaisedView, let owner = raised.owner as? LoomView, !raised.isHidden else { return nil }
                return owner.takesRaisedPress(at: raised.convert(point, from: outer), in: raised.content) ? owner : nil
            }
        ).resolve(hit)
    }
}
