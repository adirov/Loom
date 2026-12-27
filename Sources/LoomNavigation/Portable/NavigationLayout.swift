import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomLayoutPlans

enum NavigationLayout {
    private static let planner = LoomTokenPlan(LoomPlans.navigation)

    static func install(_ tokens: [String: Int]) { planner.install(tokens) }
    static var metrics: LoomRecord { planner.metrics }
    static func evaluate(_ name: String, _ arguments: [Value]) -> LoomRecord { planner.evaluate(name, arguments) }

    static var depth: CGFloat { metrics.dimension("depth") }

    static func pageX(_ x: CGFloat, width: CGFloat, in containerWidth: CGFloat, rightToLeft: Bool) -> CGFloat {
        if loomRustControls { return loom_route_x(x, width, containerWidth, rightToLeft) }
        return evaluate("axis", [.double(x), .double(width), .double(containerWidth), .bool(rightToLeft)]).dimension("x")
    }

    static func retreat(width: CGFloat, fullSlide: Bool, shift: CGFloat?) -> CGFloat {
        if loomRustControls { return loom_route_retreat(width, depth, fullSlide, shift ?? .nan) }
        return evaluate("retreat", [.double(width), .bool(fullSlide), shift.map { .double($0) } ?? .null]).dimension("x")
    }

    static func swipePosition(delta: CGFloat, width: CGFloat, activeX: CGFloat, previousX: CGFloat, fullSlide: Bool) -> (position: CGFloat, previous: CGFloat, opacity: Float) {
        if loomRustControls {
            let frame = loom_route_swipe(width, depth, delta, activeX, previousX, fullSlide)
            return (frame.active, frame.previous, frame.opacity)
        }
        let frame = evaluate("swipe", [.double(delta), .double(width), .double(activeX), .double(previousX), .bool(fullSlide)])
        return (frame.dimension("position"), frame.dimension("previous"), Float(frame.dimension("opacity")))
    }

    static func spring(duration: TimeInterval) -> (mass: CGFloat, stiffness: CGFloat, damping: CGFloat, duration: TimeInterval, speed: Float, curve: String) {
        let style = metrics
        let base = Double(style.dimension("duration"))
        return (3, style.dimension("stiffness"), style.dimension("damping"), base, Float(base / duration), style.layoutName("springCurve"))
    }

    static func timing(duration: TimeInterval) -> LoomAnimationTiming {
        let spring = spring(duration: duration)
        return LoomAnimationTiming(kind: .spring(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping, springDuration: spring.duration), duration: duration, delay: 0)
    }
}
