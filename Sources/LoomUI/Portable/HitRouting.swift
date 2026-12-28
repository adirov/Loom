import Foundation
import LoomCore

public enum LoomNativeHitPolicy {
    case view
    case subviews
    case none

    func passes(isHitItself: Bool, isClipped: @autoclosure () -> Bool) -> Bool {
        switch self {
        case .none: return true
        case .subviews: return isHitItself || isClipped()
        case .view: return isClipped()
        }
    }
}

protocol LoomHitRoutingHost: AnyObject {
    associatedtype HitView: AnyObject
    var ownHit: HitView { get }
    var isHosted: Bool { get }
    var isHidden: Bool { get }
    var isHiddenOrHasHiddenAncestor: Bool { get }
    var bounds: CGRect { get }
    var allowsHitTest: ((CGPoint) -> Bool)? { get }
    var hitTestRegions: [CGRect]? { get }
    var claimsHitBeforeSubviews: ((CGPoint) -> Bool)? { get }
    var claimsUnhandledHit: ((CGPoint) -> Bool)? { get }
    var passesThroughNonInteractive: Bool { get }
    var passesThroughUnpainted: Bool { get }
    func hitsControl(at p: CGPoint) -> Bool
    func takesClick(at p: CGPoint) -> Bool
}

extension LoomHitRoutingHost {
    func routeHit(at local: CGPoint, overflowing: () -> HitView?, native: () -> HitView?) -> HitView? {
        if let allowsHitTest, !allowsHitTest(local) { return nil }
        if let hitTestRegions {
            guard isHosted, !isHidden else { return nil }
            guard hitTestRegions.contains(where: { $0.contains(local) }) else { return unhandledHit(at: local) }
        }
        if let claimsHitBeforeSubviews, !isHiddenOrHasHiddenAncestor, bounds.contains(local), claimsHitBeforeSubviews(local) { return ownHit }
        if passesThroughNonInteractive {
            guard !isHiddenOrHasHiddenAncestor else { return nil }
            return bounds.contains(local) && hitsControl(at: local) ? ownHit : unhandledHit(at: local)
        }
        if let hit = overflowing() { return hit }
        let hit = native()
        if passesThroughUnpainted, hit === ownHit, !takesClick(at: local) { return unhandledHit(at: local) }
        return hit ?? unhandledHit(at: local)
    }

    private func unhandledHit(at local: CGPoint) -> HitView? {
        guard let claimsUnhandledHit, isHosted, !isHiddenOrHasHiddenAncestor else { return nil }
        return claimsUnhandledHit(local) ? ownHit : nil
    }
}

struct LoomNativeHitWalk<View: AnyObject> {
    let root: View
    let rootHit: View?
    let owner: View
    let parent: (View) -> View?
    let children: (View) -> [View]
    let passes: (_ native: View, _ isHitItself: Bool) -> Bool?
    let hit: (_ child: View, _ parent: View) -> View?
    let raisedHit: (View) -> View?

    func resolve(_ hit: View) -> View? {
        var current = hit
        for _ in 0 ..< 16 {
            guard let skipped = passingNative(owning: current) else { return current }
            guard let next = below(skipped) else { return rootHit }
            if next === root || next === rootHit || next === owner { return next }
            current = next
        }
        return passingNative(owning: current) == nil ? current : nil
    }

    private func passingNative(owning hit: View) -> View? {
        var candidate: View? = hit
        while let view = candidate, view !== root {
            if let passes = passes(view, view === hit) { return passes ? view : nil }
            candidate = parent(view)
        }
        return nil
    }

    private func below(_ skipped: View) -> View? {
        var child = skipped
        while let parent = parent(child) {
            let siblings = children(parent)
            if let index = siblings.firstIndex(where: { $0 === child }) {
                for sibling in siblings[..<index].reversed() {
                    if let found = hit(sibling, parent) { return found }
                }
            }
            if parent === root { return rootHit }
            if let raised = raisedHit(parent) { return raised }
            child = parent
        }
        return nil
    }
}

enum LoomHitClip {
    static func cuts(_ point: CGPoint, off e: Element, owners: [ObjectIdentifier], frame: (Element) -> CGRect?) -> Bool {
        guard !owners.isEmpty else { return false }
        var ancestor = e.parent
        while let candidate = ancestor {
            ancestor = candidate.parent
            guard owners.contains(ObjectIdentifier(candidate)), let rect = frame(candidate) else { continue }
            if !contains(point, in: rect, radius: candidate.style.cornerRadius) { return true }
        }
        return false
    }

    static func contains(_ point: CGPoint, in rect: CGRect, radius: CGFloat) -> Bool {
        guard rect.contains(point) else { return false }
        let radius = min(radius, min(rect.width, rect.height) / 2)
        guard radius > 0 else { return true }
        let x = max(rect.minX + radius - point.x, point.x - rect.maxX + radius, 0), y = max(rect.minY + radius - point.y, point.y - rect.maxY + radius, 0)
        return x * x + y * y <= radius * radius
    }
}
