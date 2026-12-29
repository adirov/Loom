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

    internal static func purgeImages() {
        stillLock.lock()
        stills.removeAll()
        stillLock.unlock()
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

    internal static func image(size: CGSize, colors: [[Float]], positions: [CGPoint], flipVertical: Bool = false) -> LoomPixelImage? {
        guard let (width, height) = LoomRuntimeLimits.bitmap(width: max(1, size.width), height: max(1, size.height), scale: 1, rounding: .towardZero) else { return nil }
        let rowBytes = LoomBitmapPlan.rowBytes(width)
        let bytes = pixels(width: width, height: height, rowBytes: rowBytes, colors: colors, positions: positions, flipVertical: flipVertical)
        return LoomBitmap.image(bytes, width: width, height: height, bytesPerRow: rowBytes, space: LoomRasterSpace.sRGB)
    }
}
