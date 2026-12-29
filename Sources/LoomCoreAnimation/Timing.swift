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

    public static let maximumResponse = 3600.0

    public static func spring(response: Double, bounce: Double, delay: Double = 0) -> LoomAnimationTiming {
        let r = min(maximumResponse, max(0.05, response))
        let stiffness = pow(2 * Double.pi / r, 2)
        let ratio = 1 - min(0.95, max(-1, bounce))
        let damping = 2 * ratio * sqrt(stiffness)
        let duration = settling(mass: 1, stiffness: stiffness, damping: damping)
        var timing = LoomAnimationTiming(kind: .spring(mass: 1, stiffness: stiffness, damping: damping),
                                         duration: duration, delay: max(0, delay))
        timing.hasFiniteParameters = response.isFinite && bounce.isFinite && delay.isFinite
        return timing
    }

    public static func settling(mass: Double, stiffness: Double, damping: Double) -> Double {
        let omega = sqrt(stiffness / mass)
        let zeta = damping / (2 * sqrt(stiffness * mass))
        let decay = zeta < 1 ? zeta * omega : omega / (zeta + sqrt(max(0, zeta * zeta - 1)))
        guard decay > 0 else { return 2 }
        return min(4, max(0.1, log(1000) / decay))
    }

    public static func settlingDuration(mass: Double, stiffness: Double, damping: Double) -> Double {
        let natural = sqrt(stiffness / mass), ratio = damping / (2 * sqrt(stiffness * mass)), rest = 0.001
        guard ratio > 0 else { return Double(Float.greatestFiniteMagnitude) }
        if ratio < 1 { return log((1 + ratio / sqrt(1 - ratio * ratio)) / rest) / (ratio * natural) }
        let steps = settledCriticalPhase / (natural * settlingStep)
        return steps.rounded(.up) * settlingStep
    }

    private static let settlingStep = 0.1
    private static let settledCriticalPhase = 9.233413476451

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
        let x = t / duration
        switch kind {
        case let .timing(name):
            let preset = Preset(rawValue: name) ?? .default
            if preset == .linear { return x }
            let (a, b, c, d) = preset.controlPoints
            return Self.bezier(a, b, c, d, x)
        case let .bezier(a, b, c, d):
            return LoomAnimationTiming.bezier(a, b, c, d, x)
        case let .spring(mass, stiffness, damping, springDuration):
            let time = springDuration > 0 ? x * springDuration : t
            let m = max(0.001, mass)
            let w0 = sqrt(max(0, stiffness) / m)
            let zeta = damping / (2 * sqrt(max(0.0001, stiffness * m)))
            return 1 - LoomResidualCurve.remaining(omega: w0, damping: zeta, at: time)
        }
    }

    package enum Preset: String {
        case linear, easeIn, easeOut, easeInOut, `default`

        package var controlPoints: (Double, Double, Double, Double) {
            switch self {
            case .linear: return (0, 0, 1, 1)
            case .easeIn: return (0.42, 0, 1, 1)
            case .easeOut: return (0, 0, 0.58, 1)
            case .easeInOut: return (0.42, 0, 0.58, 1)
            case .default: return (0.25, 0.1, 0.25, 1)
            }
        }
    }

    public static func bezier(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double, _ x: Double) -> Double {
        guard x > 0 else { return 0 }
        guard x < 1 else { return 1 }
        func coord(_ t: Double, _ a: Double, _ b: Double) -> Double {
            let u = 1 - t
            return 3 * u * u * t * a + 3 * u * t * t * b + t * t * t
        }
        var lo = 0.0, hi = 1.0, t = x
        for _ in 0..<24 {
            let error = coord(t, x1, x2) - x
            if error == 0 { break }
            if error < 0 { lo = t } else { hi = t }
            let u = 1 - t
            let slope = 3 * u * u * x1 + 6 * u * t * (x2 - x1) + 3 * t * t * (1 - x2)
            let next = t - error / slope
            if next > lo && next < hi {
                let step = abs(next - t)
                t = next
                if step < 1e-8 { break }
            } else {
                t = (lo + hi) / 2
            }
        }
        return coord(t, y1, y2)
    }

    package static func snappingBezier(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double, _ x: Double) -> Double {
        func coord(_ t: Double, _ a: Double, _ b: Double) -> Double { (((1 - 3 * b + 3 * a) * t + (3 * b - 6 * a)) * t + 3 * a) * t }
        var t = x
        for _ in 0..<4 {
            let slope = 3 * (1 - 3 * x2 + 3 * x1) * t * t + 2 * (3 * x2 - 6 * x1) * t + 3 * x1
            if slope == 0 { break }
            t -= (coord(t, x1, x2) - x) / slope
        }
        let value = coord(t, y1, y2)
        return value >= 0.997 ? 1 : value
    }

    public var isLinear: Bool {
        if case .timing("linear") = kind { return true }
        return false
    }
}
