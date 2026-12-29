import CLoomBridge
import Foundation
import LoomCore

enum LoomScrollFlightTiming {
    static let glidePinHoldDuration: TimeInterval = 3600

    struct CriticalSpring: Equatable {
        let mass: CGFloat, stiffness: CGFloat, damping: CGFloat, initialVelocity: CGFloat
    }

    struct GlideKeyframes: Equatable {
        let span: TimeInterval, offsets: [CGFloat], keyTimes: [Double]
    }

    static func pinTrack(from: CGFloat, begin: TimeInterval, end: TimeInterval, progress: (TimeInterval) -> Double) -> (times: [TimeInterval], offsets: [CGFloat]) {
        let span = end - begin
        let steps = loom_pin_steps(span)
        let times = (0 ... steps).map { loom_pin_time(begin, span, $0, steps) }
        return (times, times.map { CGFloat(loom_pin_offset(from, progress($0 - begin))) })
    }

    static func criticalSpring(duration: Double, settle: Double = LoomLayerScrolling.scrollSettle) -> CriticalSpring {
        guard case let .spring(mass, stiffness, damping, _) = LoomScrollNavigationPlan.spring(duration: duration, settle: settle).kind else {
            return CriticalSpring(mass: 1, stiffness: 0, damping: 0, initialVelocity: 0)
        }
        return CriticalSpring(mass: CGFloat(mass), stiffness: CGFloat(stiffness), damping: CGFloat(damping), initialVelocity: 0)
    }

    static func glideKeyframes(_ track: LoomGlideTrack, hold: TimeInterval = LoomGlidePlan.hold) -> GlideKeyframes? {
        var times = track.times + [1], offsets = track.offsets.map { Double($0) }
        let count = times.count, length = offsets.count
        let span = loom_glide_project(&times, count, &offsets, length, track.position, hold)
        return span.isNaN ? nil : GlideKeyframes(span: span, offsets: offsets.map { CGFloat($0) }, keyTimes: times)
    }

    static func trackingBlendFrom(moved: CGFloat, existing: LoomTrackingBlend?, at start: TimeInterval) -> CGFloat {
        loom_glide_blend_from(moved, Double(existing?.from ?? 0), existing?.begin ?? 0, existing?.duration ?? 0, start)
    }

    static func shouldPruneCounterKeys(count: Int) -> Bool {
        loom_flight_prune(count)
    }

    static func revealDisplacement(from p0: CGFloat, target: CGFloat, scale: CGFloat) -> CGFloat {
        LoomScrollNavigationPlan.displacement(from: p0, to: -target, contentsScale: scale)
    }
}
