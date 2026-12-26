import Foundation

public enum LoomMaterialKind: String, CaseIterable, Equatable, Sendable {
    case window
    case hudWindow
    case titlebar
    case popover
    case light
    case dark
    case ultraDark
    case menu
    case selection

    public var isFull: Bool {
        switch self {
        case .light, .dark, .ultraDark, .menu, .selection: return true
        case .window, .hudWindow, .titlebar, .popover: return false
        }
    }

    public var isDarkMaterial: Bool {
        self == .dark || self == .ultraDark
    }
}

public struct LoomMaterialBackdrop: Equatable, Sendable {
    public let blur: Double
    public let saturation: Double
    public let toneRGB: UInt32?
    public let toneAlpha: Double
    public let darkenRGB: UInt32?
    public let plainAlpha: Double
    public let solidRGB: UInt32?

    public init(blur: Double, saturation: Double, toneRGB: UInt32? = nil, toneAlpha: Double = 0, darkenRGB: UInt32? = nil, plainAlpha: Double = 0, solidRGB: UInt32? = nil) {
        self.blur = blur
        self.saturation = saturation
        self.toneRGB = toneRGB
        self.toneAlpha = toneAlpha
        self.darkenRGB = darkenRGB
        self.plainAlpha = plainAlpha
        self.solidRGB = solidRGB
    }
}

public enum LoomMaterialRule {
    public static let standardTintAlpha: CGFloat = 0.2
    public static let materialBlurRadius: Double = 30
    public static let maxBlurRadius: Double = 200

    public static func isDark(_ appearance: String?, themeDark: Bool) -> Bool {
        switch appearance {
        case "dark": return true
        case "light": return false
        default: return themeDark
        }
    }

    public static func clampedBlur(_ value: Double?, fallback: Double, limit: Double = maxBlurRadius) -> Double {
        min(limit, max(0, value ?? fallback))
    }

    public static func blurSaturation(for material: LoomMaterialKind, isDark: Bool) -> Double {
        isDark || material.isDarkMaterial ? 2.4 : 2.2
    }

    public static func backdrop(for material: LoomMaterialKind, isDark: Bool) -> LoomMaterialBackdrop {
        let saturation = blurSaturation(for: material, isDark: isDark)
        switch material {
        case .window, .hudWindow, .titlebar, .popover:
            return LoomMaterialBackdrop(blur: materialBlurRadius, saturation: saturation, plainAlpha: Double(standardTintAlpha))
        case .light:
            return LoomMaterialBackdrop(blur: materialBlurRadius, saturation: saturation, toneRGB: 0xffffff, toneAlpha: 0.3, darkenRGB: 0xf0f0f0, solidRGB: 0xf0f0f0)
        case .dark:
            return LoomMaterialBackdrop(blur: materialBlurRadius, saturation: saturation, toneRGB: 0x1e1e1e, toneAlpha: 0.6, solidRGB: 0x1e1e1e)
        case .ultraDark:
            return LoomMaterialBackdrop(blur: materialBlurRadius, saturation: saturation, toneRGB: 0x0d0d0d, toneAlpha: 0.7, solidRGB: 0x0d0d0d)
        case .menu, .selection:
            let solid: UInt32 = isDark ? 0x282828 : 0xf6f6f6
            return LoomMaterialBackdrop(blur: materialBlurRadius, saturation: saturation, toneRGB: solid, toneAlpha: 0.6, solidRGB: solid)
        }
    }

    public static func variableBlurLevels(stops: [(location: CGFloat, alpha: CGFloat)], count: Int = 32) -> [Float] {
        guard count > 0 else { return [] }
        let divisor = CGFloat(max(1, count - 1))
        return (0..<count).map { i in
            let at = CGFloat(i) / divisor
            guard let next = stops.firstIndex(where: { $0.location >= at }), next > 0 else { return Float(stops.first?.alpha ?? 1) }
            let low = stops[next - 1], high = stops[next]
            return Float(low.alpha + (high.alpha - low.alpha) * (at - low.location) / max(high.location - low.location, 1e-6))
        }
    }
}

package enum LoomNativeMaterial: Equatable {
    case blur(withinWindow: Bool)
    case glass(cornerRadius: CGFloat)
}

package struct LoomBackdropFilters: Equatable {
    package private(set) var blur: Float = 0
    package private(set) var saturation: Float = 1
    package private(set) var brightness: Float = 0

    package init?<Filter>(_ filters: [Filter], name: (Filter) -> String?, value: (Filter, String) -> Float?) {
        guard !filters.isEmpty else { return nil }
        for filter in filters {
            switch name(filter) {
            case "CIGaussianBlur":
                blur = value(filter, "inputRadius") ?? 0
            case "CIColorControls":
                saturation = value(filter, "inputSaturation") ?? 0
                brightness = value(filter, "inputBrightness") ?? 0
            default:
                continue
            }
        }
    }
}

public struct LoomBackdropPlan: Equatable {
    public let blur: CGFloat
    public let saturation: CGFloat
    public let brightness: CGFloat

    public init?(_ value: Value, limit: CGFloat) {
        guard value != .null else { return nil }
        if case let .record(fields) = value {
            guard fields["material"] == nil else { return nil }
            blur = CGFloat(LoomMaterialRule.clampedBlur(fields["blur"]?.asFiniteDouble ?? fields["value"]?.asFiniteDouble, fallback: 20, limit: Double(limit)))
            saturation = CGFloat(fields["saturation"]?.asFiniteDouble ?? 1)
            brightness = CGFloat(fields["brightness"]?.asFiniteDouble ?? 0)
        } else {
            blur = CGFloat(LoomMaterialRule.clampedBlur(value.asFiniteDouble, fallback: 20, limit: Double(limit)))
            saturation = 1
            brightness = 0
        }
    }

    public var adjustsColor: Bool { saturation != 1 || brightness != 0 }
}
