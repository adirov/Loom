import Foundation
import LoomCore

enum LoomWallpaperBackground {
    static func centered(_ size: CGSize, in bounds: CGSize) -> CGRect {
        CGRect(x: floor((bounds.width - size.width) / 2), y: floor((bounds.height - size.height) / 2), width: size.width, height: size.height)
    }

    static func filling(_ bounds: CGSize, with source: CGSize) -> CGSize {
        guard source.width > 0, source.height > 0 else { return bounds }
        return scaled(source, by: max(bounds.width / source.width, bounds.height / source.height))
    }

    static func fitting(_ source: CGSize, in bounds: CGSize) -> CGSize {
        guard source.width > 0, source.height > 0 else { return .zero }
        return scaled(source, by: min(bounds.width / source.width, bounds.height / source.height))
    }

    private static func scaled(_ size: CGSize, by scale: CGFloat) -> CGSize {
        CGSize(width: floor(size.width * scale), height: floor(size.height * scale))
    }
}
