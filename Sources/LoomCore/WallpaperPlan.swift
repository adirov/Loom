import Foundation

public enum LoomWallpaperMode: Equatable {
    case color(LoomColor)
    case gradient([LoomColor], rotation: CGFloat)
    case pattern(LoomPixelImage, size: CGSize, colors: [LoomColor], intensity: CGFloat, rotation: CGFloat)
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
