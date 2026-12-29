import CLoomBridge
import Foundation
import LoomCore
@_exported import enum LoomCore.LoomGlideFollow
@_exported import struct LoomCore.LoomRowMotionPlan
@_exported import struct LoomCore.LoomRowMotionPolicy
@_exported import enum LoomCore.LoomRowMotionRuntimePlan

public enum LoomScrollElasticity { case automatic, none }

public enum LoomLayerScrolling {
    static let liveEndDelay: Double = 0.05
    static let scrollSettle = LoomScrollNavigationPlan.settle
    static let logsMomentum = ProcessInfo.processInfo.environment["LOOM_MOMENTUM_LOG"] == "1"
    public static var glideLookahead: CGFloat = 0.25
    static var projectionInterval: TimeInterval { loom_course_interval(glideLookahead) }
    static let glideRampStart: Double = 0.1, glideRampStep: Double = 0.1

    @_spi(LoomTools) public static func wheelDistance(_ event: LoomInputEvent, strip: Element? = nil) -> CGFloat {
        loom_wheel_distance(event.scrollingDeltaX, event.scrollingDeltaY, event.hasPreciseScrollingDeltas, strip != nil,
                            Double(strip?.scrollPosition ?? 0), Double(strip?.furthestScrollOffset ?? 0), strip?.style.stripWheel ?? false,
                            strip?.style.stripPassesWheel ?? false, strip?.rightToLeft ?? false, strip?.isPager ?? false)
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
        switch self {
        case let .drag(from, velocity): return loom_course_time(0, from, velocity, top, bottom, clipHeight, now)
        case let .glide(plan): return plan.stay(top, bottom, clipHeight, now) ?? .infinity
        }
    }
}

struct LoomTrackingBlend {
    let from: CGFloat, begin: TimeInterval, duration: TimeInterval

    var end: TimeInterval { begin + duration }

    func remaining(at t: TimeInterval) -> CGFloat {
        loom_tracking_blend(from, begin, duration, t)
    }
}

struct LoomGlideTrack {
    var times: [TimeInterval], offsets: [CGFloat], position: CGFloat, translation: CGFloat = 0

    func offset(at t: TimeInterval) -> CGFloat { residualPositionY(at: t, lead: .nan) }

    func residualPositionY(at t: TimeInterval, lead: CGFloat) -> CGFloat {
        let i = loom_glide_index(times, times.count, offsets.count, t)
        return loom_glide_value(i < 0 ? .nan : Double(offsets[i]), translation, position, lead)
    }
}

final class LoomLayerGlide {
    weak var element: Element?
    var owned = false, settingModel = false, based = false, plan: LoomGlidePlan?
    var base: CGFloat = 0, lastModel: CGFloat = 0, lastMaxY: CGFloat = 0
    var issued = false, reason = "release", projectsLazyRows = false
    var reachFraction: Double = 1
    var projectedUntil: TimeInterval?, releaseAfterImpact = false, issuedEnd: CGFloat?
    var now: (() -> TimeInterval)?
    private(set) var issues = 0, shifted: CGFloat = 0

    var wantsFrame: Bool { owned }

    func noteIssue() { issues += 1 }

    func noteShift(_ d: CGFloat) { shifted += d }

    func release() {
        (owned, based, issued, releaseAfterImpact) = (false, false, false, false)
        (plan, issuedEnd, projectedUntil, reachFraction) = (nil, nil, nil, 1)
        LoomTraceClock.glideActive = false
    }
}
