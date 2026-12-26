import Foundation
import LoomCore

struct LoomWallpaperGradientKey: Hashable {
    let width: Int
    let height: Int
    let colors: [[Float]]
    let from: Int
    let to: Int
    let duration: Double
    var flipVertical = false
}

enum LoomWallpaperGradientUpdate: Equatable {
    case ignore
    case animate(size: CGSize, from: Int, to: Int, duration: Double)
    case still(size: CGSize, phase: Int)
}

enum LoomWallpaperGradientPlan {
    static let morphCacheLimit = 8

    static func update(bounds: CGSize, rgb: [[Float]], phase: Int, duration: Double,
                       currentColors: [[Float]], currentSize: CGSize, currentPhase: Int?, reducesMotion: Bool = false) -> LoomWallpaperGradientUpdate {
        let size = LoomWallpaperGradient.imageSize(bounds)
        guard size.width > 0, size.height > 0 else { return .ignore }
        let sameColors = rgb == currentColors
        let sameSize = size == currentSize
        if sameColors, sameSize, currentPhase == phase { return .ignore }
        if let previous = currentPhase, sameColors, sameSize, LoomWallpaperGradient.canAnimate(duration: duration, reducesMotion: reducesMotion) {
            return .animate(size: size, from: previous, to: phase, duration: duration)
        }
        return .still(size: size, phase: phase)
    }

    static func morphFrames<Image>(from start: [CGPoint], to end: [CGPoint], duration: Double,
                                   make: ([CGPoint]) -> Image?) -> [Image] {
        let steps = LoomWallpaperGradient.morphSteps(duration: duration)
        var images: [Image] = []
        images.reserveCapacity(steps.count)
        var previousStep: CGFloat?
        for stepT in steps {
            if stepT == previousStep, let previous = images.last {
                images.append(previous)
                continue
            }
            let morphed = LoomWallpaperGradient.morphedPositions(from: start, to: end, step: stepT)
            if let image = make(morphed) {
                images.append(image)
                previousStep = stepT
            }
        }
        return images
    }
}

final class LoomWallpaperMorphCache<Image> {
    private var entries: [LoomWallpaperGradientKey: [Image]] = [:]
    let limit: Int

    init(limit: Int = LoomWallpaperGradientPlan.morphCacheLimit) {
        self.limit = max(1, limit)
    }

    var count: Int { entries.count }

    func get(_ key: LoomWallpaperGradientKey, make: () -> [Image]) -> [Image] {
        if let hit = entries[key] { return hit }
        let made = make()
        if entries.count >= limit { entries.removeAll() }
        entries[key] = made
        return made
    }

    func removeAll() {
        entries.removeAll()
    }
}

public extension LoomWallpaperGradient {
    static func preview(size: CGSize, colors: [LoomColor], flipVertical: Bool = false) -> LoomPixelImage {
        let values = colors.prefix(4).map { rgb($0).map { min(1, max(0, $0)) } }
        return still(size: size, colors: values, phase: 0, flipVertical: flipVertical)
            ?? image(size: CGSize(width: 1, height: 1), colors: values, positions: positions(0))!
    }

    internal static func rgb(_ color: LoomColor) -> [Float] {
        guard let c = color.srgbComponents else { return [0, 0, 0] }
        return [Float(c.x), Float(c.y), Float(c.z)]
    }

    private static let stillLock = NSLock()
    private static let stills = LoomImageCache<LoomWallpaperGradientKey>(byteLimit: 16 << 20, countLimit: 16)
    private static let morphs = LoomWallpaperMorphCache<LoomPixelImage>()

    internal static func purgeImages() {
        stillLock.lock()
        stills.removeAll()
        stillLock.unlock()
        morphs.removeAll()
    }

    internal static func still(size: CGSize, colors: [[Float]], phase: Int, flipVertical: Bool = false) -> LoomPixelImage? {
        guard let (width, height) = LoomRuntimeLimits.bitmap(width: max(1, size.width), height: max(1, size.height), scale: 1, rounding: .towardZero) else { return nil }
        let key = LoomWallpaperGradientKey(width: width, height: height, colors: colors, from: phase, to: phase, duration: 0, flipVertical: flipVertical)
        stillLock.lock()
        let hit = stills.get(key)
        stillLock.unlock()
        if let hit { return hit }
        guard let made = image(size: size, colors: colors, positions: positions(phase), flipVertical: flipVertical) else { return nil }
        stillLock.lock()
        stills.set(key, made)
        stillLock.unlock()
        return made
    }

    internal static func morph(size: CGSize, colors: [[Float]], from: Int, to: Int, duration: Double) -> [LoomPixelImage] {
        let key = LoomWallpaperGradientKey(width: Int(size.width), height: Int(size.height), colors: colors, from: from, to: to, duration: duration)
        return morphs.get(key) { frames(size: size, colors: colors, from: from, to: to, duration: duration) }
    }

    internal static func image(size: CGSize, colors: [[Float]], positions: [CGPoint], flipVertical: Bool = false) -> LoomPixelImage? {
        guard let (width, height) = LoomRuntimeLimits.bitmap(width: max(1, size.width), height: max(1, size.height), scale: 1, rounding: .towardZero) else { return nil }
        let rowBytes = LoomBitmapPlan.rowBytes(width)
        let bytes = pixels(width: width, height: height, rowBytes: rowBytes, colors: colors, positions: positions, flipVertical: flipVertical)
        return LoomBitmap.image(bytes, width: width, height: height, bytesPerRow: rowBytes, space: LoomRasterSpace.sRGB)
    }

    internal static func frames(size: CGSize, colors: [[Float]], from: Int, to: Int, duration: Double) -> [LoomPixelImage] {
        LoomWallpaperGradientPlan.morphFrames(from: positions(from), to: positions(to), duration: duration) {
            image(size: size, colors: colors, positions: $0)
        }
    }
}
