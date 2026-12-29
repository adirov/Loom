import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

package struct LoomTokenMotion: Equatable {
    enum Move: UInt8 { case jump, slide, spring }

    package static let ease = LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0)
    package static let shrink = LoomCurve(kind: .timing("easeIn"), duration: 0.2, delay: 0)
    static let spring = LoomCurve(kind: .spring(mass: 1, stiffness: 420, damping: 30), duration: 0, delay: 0)

    let move: Move
    package let fadesIn: Bool
    package let pops: Bool

    package init(isNew: Bool, animated: Bool, reducesMotion: Bool) {
        self.init(loom_token_transition(isNew, animated, reducesMotion))
    }

    init(_ motion: LoomTokenTransition) {
        (move, fadesIn, pops) = (Move(rawValue: motion.movement) ?? .jump, motion.fades, motion.pops)
    }

    package static let small = 0.6
    package static let bounce: LoomCurve = {
        var curve = spring
        if case let .spring(mass, stiffness, damping, _) = curve.kind {
            curve.duration = LoomCurve.settlingDuration(mass: mass, stiffness: stiffness, damping: damping)
        }
        return curve
    }()

    package var travel: LoomCurve? { move == .spring ? Self.bounce : move == .slide ? Self.ease : nil }

    static func popped(_ size: CGSize) -> LoomTransform3D {
        .scale(CGFloat(small), about: CGPoint(x: size.width / 2, y: size.height / 2))
    }
}
