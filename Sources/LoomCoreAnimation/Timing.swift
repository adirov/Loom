import CLoomBridge
import Foundation

public struct LoomAnimationTiming: Hashable {
    public enum Kind: Hashable {
        case timing(String)
        case spring(mass: Double, stiffness: Double, damping: Double, springDuration: Double = 0)
        case bezier(Double, Double, Double, Double)
    }

    public var kind: Kind
    public var duration: Double
    public var delay: Double
    private(set) var hasFiniteParameters = true

    public init(kind: Kind, duration: Double, delay: Double) {
        self.kind = kind
        self.duration = duration
        self.delay = delay
    }

    public static func spring(response: Double, bounce: Double, delay: Double = 0) -> LoomAnimationTiming {
        let spring = loom_clock_spring(response, bounce, delay)
        var timing = LoomAnimationTiming(kind: .spring(mass: 1, stiffness: spring.stiffness, damping: spring.damping),
                                         duration: spring.duration, delay: spring.delay)
        timing.hasFiniteParameters = response.isFinite && bounce.isFinite && delay.isFinite
        return timing
    }

    public static func settling(mass: Double, stiffness: Double, damping: Double) -> Double {
        loom_clock_settling(mass, stiffness, damping)
    }

    public static func settlingDuration(mass: Double, stiffness: Double, damping: Double) -> Double {
        loom_clock_settling_duration(mass, stiffness, damping)
    }

    public var playingDuration: Double {
        guard case let .spring(mass, stiffness, damping, 0) = kind, duration > 0 else { return duration }
        return Self.settlingDuration(mass: mass, stiffness: stiffness, damping: damping)
    }

    package var isPlayable: Bool {
        guard hasFiniteParameters, duration.isFinite, delay.isFinite, delay >= 0, (delay + duration).isFinite else { return false }
        switch kind {
        case .timing: return true
        case let .bezier(a, b, c, d): return (0...1).contains(a) && b.isFinite && (0...1).contains(c) && d.isFinite
        case let .spring(m, k, d, t): return m.isFinite && k.isFinite && d.isFinite && t.isFinite && m > 0 && k > 0 && d >= 0 && t >= 0
        }
    }

    public func progress(at elapsed: Double) -> Double {
        let t = elapsed - delay
        guard t > 0 else { return 0 }
        guard duration > 0, t < duration else { return 1 }
        switch kind {
        case let .timing(name):
            return loom_clock_preset(Self.presetIndex(name), duration, t)
        case let .bezier(a, b, c, d):
            return loom_clock_bezier(a, b, c, d, t / duration)
        case let .spring(mass, stiffness, damping, span):
            return loom_clock_spring_progress(mass, stiffness, damping, span, duration, t)
        }
    }

    package enum Preset: String {
        case linear, easeIn, easeOut, easeInOut, `default`
    }

    static func presetIndex(_ name: String) -> UInt8 {
        switch name {
        case "linear": return 0
        case "easeIn": return 1
        case "easeOut": return 2
        case "easeInOut": return 3
        default: return 4
        }
    }

    public static func bezier(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double, _ x: Double) -> Double {
        loom_clock_bezier(x1, y1, x2, y2, x)
    }

    package static func snappingBezier(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double, _ x: Double) -> Double {
        loom_clock_snap(x1, y1, x2, y2, x)
    }

    public var isLinear: Bool {
        if case .timing("linear") = kind { return true }
        return false
    }
}
