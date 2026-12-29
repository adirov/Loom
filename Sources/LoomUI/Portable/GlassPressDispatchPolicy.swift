import Foundation
import LoomCore

extension LoomGlassPlacementScanPolicy {
    static func geometry<Animation, Basic>(_ animation: Animation, children: [Animation]?, basic: (Animation) -> Basic?, path: (Basic) -> String?) -> Basic? {
        let child: Animation
        if let children {
            guard children.count == 1 else { return nil }
            child = children[0]
        } else {
            child = animation
        }
        guard let value = basic(child), let key = path(value), LoomGlassPlacementCurve.isGeometryPath(key) else { return nil }
        return value
    }

    static func remainingTiming<T>(_ timing: T, progress: Double, adjusted: @autoclosure () -> T) -> T {
        progress > 0 ? adjusted() : timing
    }
}

enum GlassPressDispatchPolicy {
    static let spring = LoomGlassPressSpringParameters(
        mass: CGFloat(LoomPressFeedback.spring.mass), stiffness: CGFloat(LoomPressFeedback.spring.stiffness), damping: CGFloat(LoomPressFeedback.spring.damping)
    )
    static let duration = LoomPressFeedback.springDuration

    static func playback(settlingDuration: Double, pressed: Bool) -> (speed: Float, remove: Bool) {
        (Float(settlingDuration / duration), !pressed)
    }

    static func endpoints<T>(pressed: Bool, identity: T, target: T) -> (from: T, to: T) {
        pressed ? (identity, target) : (target, identity)
    }
}
