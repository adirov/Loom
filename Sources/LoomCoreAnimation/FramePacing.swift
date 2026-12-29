import CLoomBridge
import Foundation

public struct LoomFramePacer {
    public enum Reason: UInt8 {
        case none
        case projected
        case hot
        case late
        case probe
    }

    public static let lowest = 5
    static let warmup = 0.125
    static let dwell = 1.0
    static let recoverySeconds = loom_pacer_new().recovery_delay

    @usableFromInline var state = loom_pacer_new()

    public init() {}

    @inlinable public var divisor: Int { Int(state.divisor) }
    public var transitions: Int { Int(state.transitions) }
    public var reason: Reason { Reason(rawValue: state.reason) ?? .none }
    public var recoveryDelay: Double { state.recovery_delay }
    public var level: Double { state.level }
    public var trend: Double { state.trend }
    public var peak: Double { state.peak }
    public var halved: Bool { divisor > 1 }
    public var lateFrames: Int { state.late.nonzeroBitCount }
    public var missedFrames: Int { state.missed.nonzeroBitCount }
    public var overrunFrames: Int { state.overrun.nonzeroBitCount }
    public var overdueFrames: Int { state.overdue.nonzeroBitCount }
    public var hotFrames: Int { UInt32(truncatingIfNeeded: state.hot).nonzeroBitCount }
    public var observedFrames: Int { Int(state.observed) }
    public var probing: Bool { state.probe > 0 }

    public mutating func resume(at now: Double) {
        loom_pacer_resume(&state, now)
    }

    @inlinable public mutating func frame(timestamp: Double, period: Double, end: Double, work: Double, nativePeriod: Double) -> Bool {
        loom_pacer_step(&state, timestamp, period, end, work, nativePeriod)
    }

    public func fitting(_ demand: Double, nativePeriod: Double) -> Int {
        Int(loom_pacer_fitting(state, demand, nativePeriod))
    }
}

public enum LoomFrameRateMode: Equatable {
    case auto
    case native
    case fixed(Double)

    public init?(setting: String?) {
        guard let setting = setting?.lowercased() else { return nil }
        switch setting {
        case "auto": self = .auto
        case "native", "max": self = .native
        default:
            guard let rate = Double(setting), rate.isFinite, rate > 0 else { return nil }
            self = rate >= 120 ? .native : .fixed(rate)
        }
    }

    public func divisor(top: Double) -> Int? {
        switch self {
        case .auto: return nil
        case .native: return 1
        case .fixed(let rate): return Int(loom_clock_fixed_divisor(top, rate))
        }
    }
}

public struct LoomFrameSample {
    public let timestamp: Double
    public let target: Double
    public let start: Double
    public let end: Double
    public let nativeRate: Double
    public let divisor: Int
    public var reason = "none"
    public var missedFrames = 0
    public var overrunFrames = 0
    public var overdueFrames = 0
    public var hotFrames = 0
    public var paced = false
    public var capped = false

    public init(timestamp: Double, target: Double, start: Double, end: Double, nativeRate: Double, divisor: Int) {
        self.timestamp = timestamp
        self.target = target
        self.start = start
        self.end = end
        self.nativeRate = nativeRate
        self.divisor = divisor
    }
}
