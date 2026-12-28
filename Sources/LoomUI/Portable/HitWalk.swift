import Foundation
import LoomCore

protocol LoomHitWalkHost: LoomHitPoseHost {
    static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool
    static func lazyHitWindow(_ e: Element, _ p: CGPoint) -> Range<Int>?
    static func pinnedRow(of rows: Element) -> (row: Element, dy: CGFloat)?
    static func pinnedShift(of child: Element, in parent: Element) -> CGFloat?
    func hasMovedChild(_ e: Element) -> Bool
    func visibleOffsetY(_ e: Element) -> CGFloat
    func hitChildren(_ e: Element) -> [Element]
    func pluginContentPose(_ e: Element) -> CGAffineTransform?
    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)?
}

extension LoomHitWalkHost {
    static func pinnedRow(of rows: Element) -> (row: Element, dy: CGFloat)? { rows.pinnedRow }
    static func pinnedShift(of child: Element, in parent: Element) -> CGFloat? { parent.pinnedShift(of: child) }
    func hasMovedChild(_ e: Element) -> Bool { e.hitFlags & Self.hitMovedChild != 0 }
    func visibleOffsetY(_ e: Element) -> CGFloat { e.scrollOffset.y }
    func hitChildren(_ e: Element) -> [Element] { Self.shownChildren(e) }
    func pluginContentPose(_ e: Element) -> CGAffineTransform? { nil }

    static func shownChildren(_ e: Element) -> [Element] {
        e.isPager ? e.layoutChildren.filter { e.pageAttached($0) } : e.kind == .fits ? e.children.filter { e.hostsChosenAlternative($0) } : e.children
    }

    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? { walkPosingHit(e, p, true) { x, _ in match(x) } }

    func walkHit(_ e: Element, _ p: CGPoint, _ match: (Element, CGPoint) -> Bool) -> (Element, CGPoint)? {
        if e.style.hidden { return nil }
        if e.kind.isTransparent {
            let pin = e.isLazy ? e.pinnedRow : nil
            if let pin {
                for view in e.pinnedViews.reversed() { if let r = walkHit(view, CGPoint(x: p.x, y: p.y - pin.dy), match) { return r } }
            }
            if e.isLazy, let window = Self.lazyHitWindow(e, p), let rows = e.lazyRows {
                for i in window.reversed() { if let c = rows[i], pin == nil || e.pinnedShift(of: c) == nil, let r = walkHit(c, p, match) { return r } }
                return nil
            }
            for c in e.children.reversed() where e.pinnedShift(of: c) == nil { if let r = walkHit(c, p, match) { return r } }
            return nil
        }
        guard e.frame.contains(p) else { return nil }
        let own = CGPoint(x: p.x - e.frame.minX, y: p.y - e.frame.minY)
        var local = own
        if e.kind.isScroll { local.x += e.scrollOffset.x; local.y += visibleOffsetY(e) }
        for c in hitChildren(e).reversed() { if let r = walkHit(c, local, match) { return r } }
        return Self.inHitShape(e, own) && match(e, own) ? (e, own) : nil
    }

    func walkPosingHit(_ e: Element, _ p: CGPoint, _ careful: Bool, _ match: (Element, CGPoint) -> Bool) -> (Element, CGPoint)? {
        if e.style.hidden { return nil }
        var p = p
        if let t = pluginPose(e) {
            p = Self.untransform(p, t, e.frame)
        } else if careful, !e.kind.isTransparent, Self.isPosed(e) {
            guard let q = Self.unpose(e, p) else { return nil }
            p = q
        }
        if e.kind.isTransparent {
            let pin = e.isLazy ? Self.pinnedRow(of: e) : nil
            if let pin {
                for view in e.stickyViews(in: pin.row).reversed() { if let r = walkPosingHit(view, CGPoint(x: p.x, y: p.y - pin.dy), careful, match) { return r } }
            }
            if e.isLazy, let window = Self.lazyHitWindow(e, p), let rows = e.lazyRows {
                for i in window.reversed() { if let c = rows[i], pin == nil || Self.pinnedShift(of: c, in: e) == nil, let r = walkPosingHit(c, p, careful, match) { return r } }
                return nil
            }
            for c in e.children.reversed() where Self.pinnedShift(of: c, in: e) == nil { if let r = walkPosingHit(c, p, careful, match) { return r } }
            return nil
        }
        let inside = e.frame.contains(p)
        guard inside || careful && Self.escapesFrame(e) else { return nil }
        let own = CGPoint(x: p.x - e.frame.minX, y: p.y - e.frame.minY)
        var local = own
        if e.kind.isScroll { local.x += e.scrollOffset.x; local.y += visibleOffsetY(e) }
        if let t = pluginContentPose(e) { local = local.applying(t) }
        let kids = hasMovedChild(e)
        for c in hitChildren(e).reversed() { if let r = walkPosingHit(c, local, kids, match) { return r } }
        return inside && Self.inHitShape(e, own) && match(e, own) ? (e, own) : nil
    }
}

public extension LoomView {
    func deepestElement(at point: CGPoint, where match: (Element) -> Bool) -> Element? {
        if runtime.lazyForEaches.isEmpty { prepareInput() }
        return hit(runtime.root, point, match)?.0
    }
    func interactiveElement(at point: CGPoint) -> Element? { deepestElement(at: point, where: isInteractive) }
    func takesClick(at point: CGPoint) -> Bool { paintsBackground || pageTakesClick(at: point) ?? (deepestElement(at: point) { $0.stopsClick(interactive: isInteractive) } != nil) }
}
