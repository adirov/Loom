import Foundation

enum GlassInteractionPlan {
    struct SpringParameters: Equatable {
        let mass: Double
        let stiffness: Double
        let damping: Double
    }

    static func hasUnitLayerSpeed<Layer>(from layer: Layer, speed: (Layer) -> Float, superlayer: (Layer) -> Layer?) -> Bool {
        var current: Layer? = layer
        while let candidate = current {
            guard speed(candidate) == 1 else { return false }
            current = superlayer(candidate)
        }
        return true
    }

    static func picksLongestEnding(currentEnd: Double?, candidateStart: Double, candidateDuration: Double) -> Bool {
        guard let currentEnd else { return true }
        return currentEnd < candidateStart + candidateDuration
    }

    static func pressOffset(origin: CGPoint, moved: CGPoint) -> CGPoint {
        CGPoint(x: moved.x - origin.x, y: moved.y - origin.y)
    }

    static func scaledPressSpring(mass: Double, stiffness: Double, damping: Double, settlingDuration: Double, targetDuration: Double = 0.3) -> SpringParameters {
        let rate = settlingDuration / targetDuration
        return SpringParameters(mass: mass, stiffness: stiffness * rate * rate, damping: damping * rate)
    }
}
