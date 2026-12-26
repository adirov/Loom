import Foundation

public struct LoomMotionLimits: Equatable {
    public let duration: Double
    public let repeats: Float

    public init(duration: Double, repeats: Float) {
        self.duration = duration
        self.repeats = repeats
    }

    public static let untrusted = LoomMotionLimits(duration: 10, repeats: 100)
    public static let trusted = LoomMotionLimits(duration: 600, repeats: .infinity)

    public static func of(_ trust: LoomTrust) -> LoomMotionLimits { trust == .untrusted ? untrusted : trusted }

    public var blurLimit: CGFloat { self == .untrusted ? LoomTrust.untrusted.blurLimit : LoomTrust.app.blurLimit }

    public func seconds(_ seconds: Double) -> Double { LoomKeyframeMirrorSampling.clampedDuration(seconds, maximum: duration) }

    public func begin(_ seconds: Double) -> Double { min(max(0, seconds), duration) }

    public func limited(_ frames: LoomKeyframes) -> LoomKeyframes {
        var limited = frames
        limited.duration = LoomKeyframeMirrorSampling.clampedDuration(frames.duration, maximum: duration)
        limited.delay = LoomKeyframeMirrorSampling.clampedDelay(frames.delay, maximum: duration)
        limited.settle = min(frames.settle, duration)
        limited.repeatCount = LoomKeyframeMirrorSampling.clampedRepeats(frames.repeatCount, maximum: repeats)
        return limited
    }

    public func limited(_ curve: LoomCurve) -> LoomCurve {
        guard case let .spring(mass, stiffness, damping, 0) = curve.kind, curve.playingDuration > duration, curve.playingDuration < Double(Float.greatestFiniteMagnitude) else { return curve }
        var cut = curve
        cut.kind = .spring(mass: mass, stiffness: stiffness, damping: damping, springDuration: duration)
        cut.duration = duration
        return cut
    }
}

public struct LoomLimits: Equatable {
    public let particles: Float
    public let replicas: Int
    public let blur: CGFloat
    public let duration: Double
    public let repeats: Float

    public var motion: LoomMotionLimits { LoomMotionLimits(duration: duration, repeats: repeats) }

    public static let untrusted = of(.untrusted)
    public static let trusted = of(.app)

    public static func of(_ trust: LoomTrust) -> LoomLimits {
        let motion = LoomMotionLimits.of(trust)
        return LoomLimits(particles: trust == .untrusted ? 300 : 5000, replicas: LoomReplicas.limit(trust),
                          blur: trust.blurLimit, duration: motion.duration, repeats: motion.repeats)
    }
}
