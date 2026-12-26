import Foundation

public enum LoomKeyframeMirrorSampling {
    public static let keyPrefix = "loom.mirror."
    public static let maskName = "loom.mirror.mask"
    public static let transformTracks = ["x", "y", "scale", "scaleX", "scaleY", "rotation"]
    public static let keys = [
        keyPrefix + "transform",
        keyPrefix + "opacity",
        keyPrefix + "cornerRadius",
        keyPrefix + "blur"
    ] + LoomKeyframes.maskTracks.map { keyPrefix + $0 }

    public struct TransformSample: Equatable {
        public let x: Double
        public let y: Double
        public let scaleX: Double
        public let scaleY: Double
        public let angleRadians: Double

        func blended(_ to: TransformSample, _ t: Double) -> TransformSample {
            func mix(_ a: Double, _ b: Double) -> Double { a + (b - a) * t }
            return TransformSample(x: mix(x, to.x), y: mix(y, to.y), scaleX: mix(scaleX, to.scaleX), scaleY: mix(scaleY, to.scaleY), angleRadians: mix(angleRadians, to.angleRadians))
        }
    }

    public struct TransformPlan: Equatable {
        public let samples: [TransformSample]
        public let track: String?
        public let times: [Double]?
        fileprivate let segments: LoomKeyframeSegments

        public func sample(at progress: Double) -> TransformSample? {
            segments.sample(at: progress).map { samples[$0.from].blended(samples[$0.to], $0.fraction) }
        }
    }

    public static func sample(_ values: [Double], times: [Double]?, at fraction: Double) -> Double {
        guard values.count > 1 else { return values.first ?? 0 }
        let hasTimes = times?.count == values.count, span = Double(values.count - 1)
        guard let part = LoomParticles.sampleSegment(count: values.count, at: fraction, time: { hasTimes ? times![$0] : Double($0) / span }) else { return values[0] }
        return part.from == part.to ? values[part.from] : values[part.from] + (values[part.to] - values[part.from]) * part.fraction
    }

    public static func clampedDuration(_ duration: Double, maximum: Double) -> Double {
        min(duration, maximum)
    }

    public static func clampedRepeats(_ repeatCount: Float, maximum: Float) -> Float {
        min(repeatCount, maximum)
    }

    package static func limited(_ track: String, _ value: Double) -> Double {
        switch track {
        case "opacity": return min(1, max(0, value))
        case "cornerRadius": return max(0, value)
        default: return value
        }
    }

    public static func clampedDelay(_ delay: Double, maximum: Double) -> Double {
        min(delay, maximum)
    }

    public static func transformPlan(for k: LoomKeyframes, flippedSuperview: Bool) -> TransformPlan? {
        let present = transformTracks.filter { k.values[$0] != nil }
        guard !present.isEmpty else { return nil }
        let ySign: Double = flippedSuperview ? 1 : -1
        let counts = present.compactMap { k.values[$0]?.count }
        let count = counts.max() ?? 2
        let uniform = counts.allSatisfy { $0 == count }
        let times = uniform ? k.times(for: count) : nil
        let fractions = (0..<count).map { times?[$0] ?? Double($0) / Double(max(1, count - 1)) }
        func value(_ track: String, _ i: Int, _ fallback: Double) -> Double {
            guard let values = k.values[track] else { return fallback }
            return uniform ? values[i] : sample(values, times: k.times(for: values.count), at: fractions[i])
        }
        let samples: [TransformSample] = (0..<count).map { i in
            let scale = value("scale", i, 1)
            let sx = scale * value("scaleX", i, 1)
            let sy = scale * value("scaleY", i, 1)
            let angle = value("rotation", i, 0) * .pi / 180 * ySign
            return TransformSample(
                x: value("x", i, 0),
                y: value("y", i, 0) * ySign,
                scaleX: sx,
                scaleY: sy,
                angleRadians: angle
            )
        }
        let track = present.count == 1 ? present[0] : nil
        var paced = k
        paced.times = times
        return TransformPlan(samples: samples, track: track, times: times, segments: LoomKeyframeSegments(count: count, in: paced, named: track))
    }

    public static func maskYSign(flippedSuperview: Bool, down: Double) -> Double {
        let ySign: Double = flippedSuperview ? 1 : -1
        return ySign * (down < 0 ? -1 : 1)
    }
}
