import Foundation

public enum LoomWallpaperMode: Equatable {
    case color(LoomColor)
    case gradient([LoomColor], rotation: CGFloat)
    case pattern(LoomPixelImage, size: CGSize, colors: [LoomColor], intensity: CGFloat, rotation: CGFloat)

    package static func packet(_ shown: (mode: LoomWallpaperMode?, phase: Int)) -> Value {
        let parts: (kind: Int, colors: [LoomColor], intensity: CGFloat, rotation: CGFloat, size: CGSize)
        switch shown.mode {
        case nil: return .null
        case let .color(color): parts = (0, [color], 50, 0, .zero)
        case let .gradient(colors, rotation): parts = (1, colors, 50, rotation, .zero)
        case let .pattern(_, size, colors, intensity, rotation): parts = (2, colors, intensity, rotation, size)
        }
        let colors = parts.colors.map { color in Value.list((color.srgbComponents.map { [$0.x, $0.y, $0.z, $0.w] } ?? [0, 0, 0, 1]).map { .double(min(1, max(0, $0))) }) }
        return .list([.int(parts.kind), .int(shown.phase), .double(Double(parts.rotation)), .double(Double(parts.intensity)),
                      .double(Double(parts.size.width)), .double(Double(parts.size.height)), .list(colors)])
    }
}

public struct LoomWallpaperPlan {
    public let themeColors: [LoomColor]?
    public let themePicture: LoomPixelImage?
    public let items: [Value]
    public let fallback: String
    public let patternName: String
    public let pattern: LoomWallpaperPatternArgs
    public let phase: Int
    public let duration: Double
    public let rotation: CGFloat
    public let canvas: Value?
    public var hasPattern: Bool { themePicture != nil || !patternName.isEmpty }

    public init?(_ record: LoomRecord, isDark: Bool, maxDuration: Double = LoomMotionLimits.trusted.duration, theme: () -> (mode: LoomWallpaperMode?, phase: Int)) {
        guard record["type"]?.text == "wallpaper" else { return nil }
        var colors: [LoomColor]?, picture: LoomPixelImage?, size: CGSize?, themePhase = 0
        var items: [Value] = [], fallback = "clear", name = record["pattern"]?.text ?? ""
        var rotation = record["rotation"]?.asCoordinate ?? 0, intensity = record["intensity"]?.asCoordinate ?? 50
        switch record["colors"] {
        case let .list(list)?:
            items = list
        case nil, .null?:
            let current = theme()
            (themePhase, name) = (current.phase, "")
            switch current.mode {
            case nil: (items, fallback) = (["card"], "background")
            case let .color(c)?: colors = [c]
            case let .gradient(c, r)?: (colors, rotation) = (c, r)
            case let .pattern(i, s, c, n, r)?: (picture, size, colors, intensity, rotation) = (i, s, c, n, r)
            }
        default:
            break
        }
        guard colors != nil || !items.isEmpty || !name.isEmpty else { return nil }
        (themeColors, themePicture, self.items, self.fallback, patternName) = (colors, picture, items, fallback, name)
        pattern = LoomWallpaperPatternArgs(record, size: size, colorCount: colors?.count ?? items.count, intensityValue: intensity, isDark: isDark)
        phase = record["phase"]?.asInt ?? themePhase
        duration = min(record["duration"]?.asDouble ?? 0.5, maxDuration)
        self.rotation = rotation
        canvas = record["canvas"]
    }
}
