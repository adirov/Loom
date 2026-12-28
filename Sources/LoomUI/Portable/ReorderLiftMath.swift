import CLoomBridge
import Foundation
import LoomCore

enum ReorderLiftMath {
    static func displacement(from position: CGPoint, to target: CGPoint) -> CGPoint {
        let shift = loom_lift_shift(position.x, position.y, target.x, target.y)
        return CGPoint(x: shift.x, y: shift.y)
    }

    static func shiftedOrigin(_ origin: CGPoint, by offset: CGPoint) -> CGPoint {
        return displacement(from: origin, to: offset)
    }

    static func unionSlotRect(_ frames: [CGRect]) -> CGRect? {
        guard !frames.isEmpty else { return nil }
        let r = loom_lift_extent(frames.map(LoomControlRect.init), frames.count)
        return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
    }
}
