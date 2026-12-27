import CLoomHost
import Foundation
import PlatformServices

package enum HostWindowIcon {
    private static let side: CGFloat = 256

    package static var fallback: PlatformApplicationIcon?

    package static func chosen(_ icon: PlatformApplicationIcon?) -> (width: Int, height: Int, rgba: [UInt8])? {
        (icon ?? fallback).flatMap(picture)
    }

    package static func show(_ icon: PlatformApplicationIcon?) {
        let (width, height, rgba) = chosen(icon) ?? (0, 0, [])
        #if os(Linux) || os(Windows)
        loom_window_icon(UInt32(width), UInt32(height), rgba, rgba.count)
        #endif
    }

    package static func picture(_ icon: PlatformApplicationIcon) -> (width: Int, height: Int, rgba: [UInt8])? {
        let size = icon.size, long = max(size.width, size.height)
        guard long.isFinite, size.width > 0, size.height > 0 else { return nil }
        let fitted = CGSize(width: max(1, (size.width / long * side).rounded()), height: max(1, (size.height / long * side).rounded()))
        guard let image = icon.bitmap(pixelSize: fitted), let pixels = image.pixels(width: image.width, height: image.height, colorSpace: .sRGB) else { return nil }
        return (image.width, image.height, [UInt8](pixels.premultipliedRGBA))
    }
}
