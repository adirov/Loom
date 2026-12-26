import Foundation
import LoomCore
@_exported import enum LoomCore.LoomGlideFollow
@_exported import struct LoomCore.LoomRowMotionPlan
@_exported import struct LoomCore.LoomRowMotionPolicy
@_exported import enum LoomCore.LoomRowMotionRuntimePlan

public enum LoomScrollElasticity { case automatic, none }

public enum LoomLayerScrolling {
    static let lineScroll: CGFloat = 24
    static let stripLineScroll: CGFloat = 12
    static let liveEndDelay: Double = 0.05
    static let scrollSettle = LoomScrollNavigationPlan.settle
    static let logsMomentum = ProcessInfo.processInfo.environment["LOOM_MOMENTUM_LOG"] == "1"
    public static var glideLookahead: CGFloat = 0.25
    static var projectionInterval: TimeInterval { max(1.0 / 60, glideLookahead.isFinite ? glideLookahead : 0.25) }
    static let glideRampStart: Double = 0.1
    static let glideRampStep: Double = 0.1

    @_spi(LoomTools) public static func wheelDistance(_ event: LoomInputEvent, strip: Element? = nil) -> CGFloat {
        var delta = event.scrollingDeltaY
        if let strip, !event.hasPreciseScrollingDeltas, abs(delta) >= abs(event.scrollingDeltaX), let distance = strip.passingWheelDistance(delta) {
            return distance * stripLineScroll
        }
        if let strip {
            if !strip.mapsVerticalWheelToStrip || delta == 0 {
                delta = event.scrollingDeltaX
            } else if !event.hasPreciseScrollingDeltas {
                return strip.plainWheelDistance(delta) * stripLineScroll
            }
        }
        return -(event.hasPreciseScrollingDeltas ? delta : delta * (strip == nil ? lineScroll : stripLineScroll))
    }
}

enum LoomScrollCourse {
    case drag(from: CGFloat, velocity: CGFloat)
    case glide(LoomGlidePlan)

    func speed(at now: TimeInterval) -> CGFloat {
        switch self {
        case let .drag(_, velocity): return abs(velocity)
        case let .glide(plan): return plan.speed(at: now)
        }
    }

    func stay(from top: CGFloat, to bottom: CGFloat, in clipHeight: CGFloat, at now: TimeInterval) -> TimeInterval {
        let above = top - clipHeight
        let enters = max(now, time(reaching: isForward ? above : bottom, at: now)), leaves = max(now, time(reaching: isForward ? bottom : above, at: now))
        return leaves.isFinite ? leaves - enters : .infinity
    }

    private var isForward: Bool {
        switch self {
        case let .drag(_, velocity): return velocity >= 0
        case let .glide(plan): return plan.rest >= plan.anchor
        }
    }

    private func time(reaching offset: CGFloat, at now: TimeInterval) -> TimeInterval {
        switch self {
        case let .drag(from, velocity):
            let distance = isForward ? offset - from : from - offset
            return distance <= 0 ? now : velocity == 0 ? .infinity : now + Double(distance / abs(velocity))
        case let .glide(plan):
            return plan.time(reaching: offset)
        }
    }
}

struct LoomTrackingBlend {
    let from: CGFloat
    let begin: TimeInterval
    let duration: TimeInterval

    var end: TimeInterval { begin + duration }

    func remaining(at t: TimeInterval) -> CGFloat {
        guard duration > 0 else { return 0 }
        return from * CGFloat(1 - min(max((t - begin) / duration, 0), 1))
    }
}

struct LoomGlideTrack {
    var times: [TimeInterval]
    var offsets: [CGFloat]
    var position: CGFloat
    var translation: CGFloat = 0

    func offset(at t: TimeInterval) -> CGFloat {
        guard let first = times.first, let last = offsets.last else { return -position }
        if t < first { return offsets[0] + translation }
        if t >= times[times.count - 1] { return last + translation }
        var lo = 0, hi = times.count - 1
        while hi - lo > 1 {
            let mid = (lo + hi) / 2
            if times[mid] <= t { lo = mid } else { hi = mid }
        }
        return translation + offsets[lo]
    }

    func residualPositionY(at t: TimeInterval, lead: CGFloat) -> CGFloat {
        lead - offset(at: t) - position
    }
}

final class LoomLayerGlide {
    weak var element: Element?
    var owned = false
    var settingModel = false
    var based = false
    var plan: LoomGlidePlan?
    var base: CGFloat = 0
    var lastModel: CGFloat = 0
    var lastMaxY: CGFloat = 0
    var issued = false
    var reason = "release"
    var projectsLazyRows = false
    var reachFraction: Double = 1
    var projectedUntil: TimeInterval?
    var releaseAfterImpact = false
    var issuedEnd: CGFloat?
    var now: (() -> TimeInterval)?
    private(set) var issues = 0
    private(set) var shifted: CGFloat = 0

    var wantsFrame: Bool { owned }

    func noteIssue() { issues += 1 }

    func noteShift(_ d: CGFloat) { shifted += d }

    func release() {
        owned = false
        based = false
        plan = nil
        issued = false
        issuedEnd = nil
        projectedUntil = nil
        reachFraction = 1
        releaseAfterImpact = false
        LoomTraceClock.glideActive = false
    }
}
