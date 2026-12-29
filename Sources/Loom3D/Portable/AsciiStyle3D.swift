import Foundation
import CLoomBridge
import LoomCore
import LoomSIMD

public enum AsciiNodeStyle: UInt8, CaseIterable {
    case standard = 0, water = 1, grass = 2, glow = 3, plain = 4, hero = 5, heroDetail = 6, standardDetail = 7

    public static let names: [String: AsciiNodeStyle] = ["standard": .standard, "none": .standard, "water": .water, "grass": .grass, "foliage": .grass, "glow": .glow, "plain": .plain, "hero": .hero]

    static func parse(_ v: Value?) -> UInt8 {
        guard let s = v?.asString else { return 0 }
        return names[s]?.rawValue ?? 0
    }
}

enum AsciiColor {
    static func displayByte(_ value: Float) -> UInt8 { loom_ascii_3d_display(value) }

    @inline(__always)
    static func byte(_ value: Float) -> UInt8 {
        UInt8(truncatingIfNeeded: ((value > 0 ? min(value, 1) : 0) * 255 + 0x1p23).bitPattern)
    }

    static func oklab(_ rgb: F3) -> F3 { lab(rgb, false) }
    static func fromLinear(_ rgb: F3) -> F3 { lab(rgb, true) }

    private static func lab(_ rgb: F3, _ linear: Bool) -> F3 {
        let value = loom_ascii_3d_lab(rgb.x, rgb.y, rgb.z, linear)
        return F3(value.l, value.a, value.b)
    }
}
