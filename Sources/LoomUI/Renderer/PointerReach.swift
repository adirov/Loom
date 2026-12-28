import LoomCore
import LoomGeometry

extension Area {
    func joined(_ o: Area) -> Area {
        Area(left: min(left, o.left), top: min(top, o.top), right: max(right, o.right), bottom: max(bottom, o.bottom))
    }
}

extension Painter {
    private static let reachMargin = 0.01

    func childrenReach(_ p: CGPoint, in e: Element, _ look: Look) -> Bool {
        !swipes.isEmpty || reach(of: e, look).touches(Area(CGRect(origin: p, size: .zero)), within: Self.reachMargin)
    }

    private func reach(of e: Element, _ look: Look) -> Area {
        if !e.touched, let known = look.reach { return known }
        let reach = e.isLazy ? .everywhere : e.children.reduce(Area.nowhere) { $0.joined(outerReach(of: $1)) }
        look.reach = reach
        e.touched = false
        return reach
    }

    private func outerReach(of child: Element) -> Area {
        let look = look(child)
        if look.skipped { return .nowhere }
        let inner = !child.hasChildren || look.bounded ? Area.nowhere : reach(of: child, look)
        if child.kind.isTransparent { return inner }
        if look.holdsBody || look.scrollPath != nil || child.style.physics != .null || child.style.rowPin != .null || cubes.rest(child) != nil { return .everywhere }
        let frame = child.frame, own = Area(CGRect(origin: .zero, size: frame.size)).joined(inner)
        guard look.moves(child) else { return own.moved(frame.origin.x.native, frame.origin.y.native) }
        if let tilt = Self.tilt(child, look, nil) { return tilt.area(own) }
        let outer = Self.pose(child, nil).area(own.rect)
        return outer.width.isFinite && outer.height.isFinite ? outer : .everywhere
    }
}
