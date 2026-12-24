#if os(Linux) || os(Windows)
import CLoomHost
import Foundation
import LoomCore
import LoomUI

final class PicturePixels: LoomPictureBackend {
    private lazy var palette = try? Palette(file: nil, name: "Day")

    static func show(_ image: LoomPixelImage, as id: UInt32) -> Bool {
        var pixels: [UInt8] = []
        pixels.reserveCapacity(image.width * image.height * 4)
        for row in 0..<image.height {
            for at in stride(from: row * image.bytesPerRow, to: row * image.bytesPerRow + image.width * 4, by: 4) {
                pixels.append(image.pixels[at + 2])
                pixels.append(image.pixels[at + 1])
                pixels.append(image.pixels[at])
                pixels.append(image.pixels[at + 3])
            }
        }
        return loom_image_show(id, UInt32(image.width), UInt32(image.height), pixels, pixels.count)
    }

    func image(of picture: LoomVectorPicture) -> LoomPixelImage? {
        let width = picture.size.width * picture.scale, height = picture.size.height * picture.scale
        guard width > 0, height > 0, width.isFinite, height.isFinite, max(width, height) <= 4096 else { return nil }
        let columns = max(1, Int(width.rounded())), rows = max(1, Int(height.rounded()))
        guard let pixels = picture.vector.pixels(width: columns, height: rows, current: Ink(0, 0, 0, 1)),
              let image = LoomPixelImage(width: columns, height: rows, bytesPerRow: columns * 4, pixels: pixels) else { return nil }
        return LoomImage(image).image(scale: 1, tint: picture.tint)
    }
}

extension PicturePixels: LoomTextPictureBackend {
    func image(of texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat) -> LoomPixelImage? {
        guard Thread.isMainThread, let palette, let type = try? Typesetter(palette: palette, images: Images(icons: nil, media: nil)) else { return nil }
        let image = PictureSheet.image(CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale), scale: scale) { canvas in
            for text in texts { HostedText(text.layout, generation: 0, palette: palette).draw(on: canvas, at: text.origin, type: type, current: Ink(0, 0, 0)) }
        }
        return image.flatMap { $0.width == width && $0.height == height ? $0 : nil }
    }
}

extension PictureSheet {
    static func image(_ size: CGSize, scale: CGFloat, with painter: Painter? = nil, _ paint: (Canvas) -> Void) -> LoomPixelImage? {
        guard case let .drawn(width, height, texels) = PictureSheet().draw(size, scale: Double(scale), with: painter, paint) else { return nil }
        return LoomBitmap.image(texels.flatMap { [$0.z, $0.y, $0.x, $0.w] }, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }
}
#endif
