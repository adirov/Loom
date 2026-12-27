import CLoomBridge
import Foundation
import LoomCore

enum ReorderLiftMath {
    static func displacement(from position: CGPoint, to target: CGPoint) -> CGPoint {
        if loomRustControls {
            let shift = loom_lift_shift(position.x, position.y, target.x, target.y)
            return CGPoint(x: shift.x, y: shift.y)
        }
        return CGPoint(x: position.x - target.x, y: position.y - target.y)
    }

    static func shiftedOrigin(_ origin: CGPoint, by offset: CGPoint) -> CGPoint {
        if loomRustControls { return displacement(from: origin, to: offset) }
        return CGPoint(x: origin.x - offset.x, y: origin.y - offset.y)
    }

    static func unionSlotRect(_ frames: [CGRect]) -> CGRect? {
        if loomRustControls {
            guard !frames.isEmpty else { return nil }
            let r = loom_lift_extent(frames.map(LoomControlRect.init), frames.count)
            return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
        }
        var result: CGRect?
        for frame in frames {
            result = result.map { $0.union(frame) } ?? frame
        }
        return result
    }
}
