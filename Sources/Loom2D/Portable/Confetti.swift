import CLoomBridge
import LoomCore
import LoomUI

enum P2Confetti {
    static let burstCount = loom_confetti_count(.nan, true)
    static let confettiCount = loom_confetti_count(.nan, false)
    static let maxCount = loom_confetti_limit(LoomTrust.app.rawValue)
    static let defaultBurstPower = loom_confetti_power(.nan)
    static let maxPower = loom_confetti_power(.greatestFiniteMagnitude)
    static let maxPalette = 8

    static func count(_ args: [Value], at index: Int, fallback: Int) -> Int {
        loom_confetti_count(args.indices.contains(index) ? args[index].asDouble ?? .nan : .nan, fallback == burstCount)
    }

    static func point(_ args: [Value], at index: Int) -> Float? {
        guard args.indices.contains(index), let value = args[index].asDouble else { return nil }
        let p = loom_confetti_point(value)
        return p.isFinite ? p : nil
    }

    static func burstPower(_ args: [Value]) -> Float {
        loom_confetti_power(args.count > 3 ? args[3].asDouble ?? .nan : .nan)
    }

    static func burst(x: Float, y: Float, power: Float, random: () -> Float) -> (x: Float, y: Float, vx: Float, vy: Float) {
        let p = loom_confetti_start(.init(x: x, y: y, power: power, burst: 1), .init(x: random(), y: random(), z: 0, w: 0))
        return (p.x, p.y, p.z, p.w)
    }

    static func confetti(width: Float, random: () -> Float) -> (x: Float, y: Float, vx: Float, vy: Float) {
        let p = loom_confetti_start(.init(x: width, y: 0, power: 0, burst: 0), .init(x: random(), y: random(), z: random(), w: random()))
        return (p.x, p.y, p.z, p.w)
    }

    static func palette(_ value: Value, theme: LoomTheme) -> [UInt32] {
        guard let list = value.asList else { return [] }
        return list.prefix(maxPalette).compactMap { item in
            guard let ref = ColorRef(item), let color = theme.colorOrNil(ref),
                  let rgb = LoomTheme.srgbComponents(color) else { return nil }
            func byte(_ c: Double) -> UInt32 { UInt32(max(0, min(255, (c * 255).rounded()))) }
            return byte(rgb[0]) << 16 | byte(rgb[1]) << 8 | byte(rgb[2])
        }
    }
}
