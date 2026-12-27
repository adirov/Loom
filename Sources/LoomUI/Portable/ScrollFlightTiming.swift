import Foundation
import LoomCore

enum LoomScrollFlightTiming {
    static let counterKeyPruneThreshold = 32
    static let glidePinHoldDuration: TimeInterval = 3600

    struct CriticalSpring: Equatable {
        let mass: CGFloat
        let stiffness: CGFloat
        let damping: CGFloat
        let initialVelocity: CGFloat
    }

    struct GlideKeyframes: Equatable {
        let span: TimeInterval
        let offsets: [CGFloat]
        let keyTimes: [Double]
    }

    static func pinTrack(from: CGFloat, begin: TimeInterval, end: TimeInterval, progress: (TimeInterval) -> Double) -> (times: [TimeInterval], offsets: [CGFloat]) {
        let span = end - begin
        let steps = span.isFinite && span > 0 ? Int(max(1, min(12_000, (span * 120).rounded(.up)))) : 1
        let times = (0 ... steps).map { begin + span * Double($0) / Double(steps) }
        return (times, times.map { -from * CGFloat(1 - progress($0 - begin)) })
    }

    static func criticalSpring(duration: Double, settle: Double = LoomLayerScrolling.scrollSettle) -> CriticalSpring {
        guard case let .spring(mass, stiffness, damping, _) = LoomScrollNavigationPlan.spring(duration: duration, settle: settle).kind else {
            return CriticalSpring(mass: 1, stiffness: 0, damping: 0, initialVelocity: 0)
        }
        return CriticalSpring(mass: CGFloat(mass), stiffness: CGFloat(stiffness), damping: CGFloat(damping), initialVelocity: 0)
    }

    static func glideKeyframes(_ track: LoomGlideTrack, hold: TimeInterval = LoomGlidePlan.hold) -> GlideKeyframes? {
        guard let first = track.times.first, let last = track.times.last else { return nil }
        let span = max(last - first, 0) + hold
        let offsets = track.offsets.map { -$0 - track.position }
        let keyTimes = track.times.map { ($0 - first) / span } + [1]
        return GlideKeyframes(span: span, offsets: offsets, keyTimes: keyTimes)
    }

    static func trackingBlendFrom(moved: CGFloat, existing: LoomTrackingBlend?, at start: TimeInterval) -> CGFloat {
        moved + (existing?.remaining(at: start) ?? 0)
    }

    static func shouldPruneCounterKeys(count: Int) -> Bool {
        count > counterKeyPruneThreshold
    }

    static func revealDisplacement(from p0: CGFloat, target: CGFloat, scale: CGFloat) -> CGFloat {
        LoomScrollNavigationPlan.displacement(from: p0, to: -target, contentsScale: scale)
    }
}
