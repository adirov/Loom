import CLoomBridge
import Foundation
import LoomGeometry

public struct VectorShadow: Hashable {
    public var dx: Float = 0
    public var dy: Float = 0
    public var blur: Float = 0
    public var color: UInt32 = 0x0000_00ff
    public var isInner = false
    public var isSolid = false
    public var isCutOut = false

    public init() {}

    var kind: Int { (isInner ? 1 : 0) + (isSolid ? 2 : 0) + (isCutOut ? 4 : 0) }

    func offset(at place: CGAffineTransform) -> SIMD2<Float> {
        let across = SIMD2(Float(place.a), Float(place.b)) * dx
        return across + SIMD2(Float(place.c), Float(place.d)) * dy
    }
}

public struct VectorEffect: Hashable {
    public static let maxShadows = 8
    public static let maxBlur: Float = 1e4

    public var blur: Float = 0
    public var isLinear = false
    public var drawsSource = true
    public var shadows: [VectorShadow] = []

    public init() {}

    static let maxDeviation: Float = 256

    var kind: Int { (isLinear ? 1 : 0) + (drawsSource ? 2 : 0) }

    public static func scale(of place: CGAffineTransform) -> Float {
        let scale = Float(abs(place.a * place.d - place.b * place.c).squareRoot())
        return scale.isFinite ? scale : 0
    }

    public func reach(at place: CGAffineTransform) -> Float {
        let scale = Self.scale(of: place)
        func spread(_ blur: Float) -> Float { 3 * min(blur * scale, Self.maxDeviation) }
        let far = shadows.map { shadow -> Float in
            let offset = shadow.offset(at: place)
            return max(abs(offset.x), abs(offset.y)) + spread(shadow.blur)
        }
        return (far.max() ?? 0) + spread(blur)
    }
}

public struct VectorEffectBudget {
    public static let whole = 1 << 24
    public static let largestGroup = 3_145_728

    static func work(_ effect: VectorEffect) -> Int { 1 + effect.shadows.count + (effect.blur > 0 ? 3 : 0) }
    public static func largestArea(of effect: VectorEffect) -> Int { min(largestGroup, whole / work(effect)) }

    public private(set) var left: Int

    public init(left: Int = whole) { self.left = left }

    public mutating func spend(_ effect: VectorEffect, width: Int, height: Int, picture: Int = 0) -> Bool {
        let share = max(0, picture) / 16
        let (area, isTooLarge) = width.multipliedReportingOverflow(by: height)
        let work = Self.work(effect)
        guard width > 0, height > 0, !isTooLarge, area <= Self.largestGroup, share <= left, area <= (left - share) / work else { return false }
        left -= area * work + share
        return true
    }
}

public struct VectorEffectPixels {
    public var bgra: [UInt8]
    public let width: Int
    public let height: Int

    public init?(bgra: [UInt8], width: Int, height: Int) {
        guard width > 0, height > 0, width <= 1 << 14, height <= 1 << 14, bgra.count == width * height * 4 else { return nil }
        (self.bgra, self.width, self.height) = (bgra, width, height)
    }

    public mutating func apply(_ effect: VectorEffect, at place: CGAffineTransform) {
        var numbers = [Double(width), Double(height), place.a, place.b, place.c, place.d, Double(effect.blur), Double(effect.kind)]
        for shadow in effect.shadows { numbers += [Double(shadow.dx), Double(shadow.dy), Double(shadow.blur), Double(shadow.color), Double(shadow.kind)] }
        var drawn = [UInt8](repeating: 0, count: bgra.count)
        guard loom_vector_effect(bgra, bgra.count, numbers, numbers.count, &drawn, drawn.count) == LOOM_BRIDGE_DONE else { return }
        bgra = drawn
    }
}
