#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomUI

final class PicturePixels: LoomPictureBackend {
    private lazy var palette = try? Palette(file: nil, name: "Day")

    static func show(_ image: LoomPixelImage, as id: UInt32) -> Bool {
        #if os(macOS)
        guard let pixels = LoomBitmap.packedRows(image) else { return false }
        return loom_image_show_rows(id, UInt32(image.width), UInt32(image.height), UInt32(image.width * 4), pixels, pixels.count)
        #else
        return loom_image_show_rows(id, UInt32(image.width), UInt32(image.height), UInt32(image.bytesPerRow), image.pixels, image.pixels.count)
        #endif
    }

    func image(of picture: LoomVectorPicture) -> LoomPixelImage? {
        let width = picture.size.width * picture.scale, height = picture.size.height * picture.scale
        guard width > 0, height > 0, width.isFinite, height.isFinite, max(width, height) <= 4096 else { return nil }
        let columns = max(1, Int(width.rounded())), rows = max(1, Int(height.rounded()))
        guard let pixels = picture.vector.pixels(width: columns, height: rows, current: Ink(0, 0, 0, 1)),
              let image = LoomBitmap.image(pixels, width: columns, height: rows, bytesPerRow: columns * 4, space: LoomRasterSpace.sRGB) else { return nil }
        return LoomImage(image).image(scale: 1, tint: picture.tint)
    }

    func image(of symbol: LoomSymbolPicture) -> LoomImage? {
        guard Images.isSymbol(symbol.name), symbol.name.utf8.count <= 128,
              let made = SystemSymbol(.init(name: symbol.name, points: Double(symbol.size), weight: symbol.weight.number, scale: Double(min(symbol.scale, 8)))) else { return nil }
        defer { loom_image_symbol_close(made.id) }
        let width = Int(loom_image_width(made.id)), height = Int(loom_image_height(made.id))
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        guard loom_image_copy(made.id, &pixels, pixels.count) else { return nil }
        return LoomPixelImage(width: width, height: height, bytesPerRow: width * 4, pixels: pixels).map { LoomImage($0, size: made.size) }
    }
}

extension LoomPixelImage {
    public static func of(rgba: [UInt8], width: Int, height: Int) -> LoomPixelImage? {
        var pixels = rgba
        for start in stride(from: 0, to: pixels.count - 3, by: 4) { pixels.swapAt(start, start + 2) }
        return LoomPixelImage(width: width, height: height, bytesPerRow: width * 4, pixels: pixels)
    }
}

extension PicturePixels: LoomTextPictureBackend {
    func image(of texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat) -> LoomPixelImage? {
        guard Thread.isMainThread, let palette, let type = try? Typesetter(palette: palette, images: Images(icons: nil, media: nil)) else { return nil }
        let drawn = PictureSheet().draw(CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale), scale: Double(scale)) { canvas in
            for text in texts { HostedText(text.layout, generation: 0, palette: palette).draw(on: canvas, at: text.origin, type: type, current: Ink(text.color) ?? Ink(0, 0, 0)) }
        }
        guard case let .drawn(columns, rows, texels) = drawn else { return nil }
        return Self.picture(texels, columns: columns, rows: rows, width: width, height: height, over: nil, space: nil)
    }
}

extension PictureSheet {
    static func image(_ size: CGSize, scale: CGFloat, with painter: Painter? = nil, _ paint: (Canvas) -> Void) -> LoomPixelImage? {
        PictureSheet().draw(size, scale: Double(scale), with: painter, paint).image
    }
}

extension PictureSheet.Result {
    var image: LoomPixelImage? {
        guard case let .drawn(width, height, texels) = self else { return nil }
        return LoomBitmap.image(PictureSheet.bgra(texels), width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }
}

extension PicturePixels: LoomInkBackend {
    private func releasePaint(_ element: Element) {
        element.renderObject = nil
        element.textLayout = nil
        element.children.forEach(releasePaint)
    }

    func draw(_ scene: LoomInkScene, in context: LoomDrawingContext, dirtyRect: CGRect) -> Bool { false }

    private func draw(_ scene: LoomInkScene, size: CGSize, scale: Double, transform: Affine) -> PictureSheet.Result {
        guard let palette = try? Palette(scene.theme), let images = try? Images(icons: nil, media: nil) else { return .failed }
        images.wear(scene.theme)
        let borrowsFonts = loom_ink_begin()
        defer {
            releasePaint(scene.root)
            if borrowsFonts { loom_ink_end() }
        }
        let painter = Painter(type: Typesetter(palette: palette, images: images), images: images, document: scene.document)
        painter.inkScene = scene
        painter.isFixture = true
        painter.scale = CGFloat(scale)
        return PictureSheet().draw(size, scale: scale, with: painter) { canvas in
            var canvas = canvas
            canvas.t = transform.then(canvas.t)
            _ = painter.paint(scene.root, size: scene.frame.size, background: Ink(0, 0, 0, 0), on: canvas)
        }
    }

    func image(of scene: LoomInkScene, width: Int, height: Int, space: LoomColorSpace?, over previous: LoomPixelImage?) -> LoomPixelImage? {
        guard scene.frame.width > 0, scene.frame.height > 0 else { return nil }
        let scale = Double(width) / Double(scene.frame.width), stretch = Double(height) / Double(scene.frame.height) / scale
        let sheet = CGSize(width: scene.frame.width, height: scene.frame.height * CGFloat(stretch))
        guard case let .drawn(columns, rows, texels) = draw(scene, size: sheet, scale: scale, transform: .scale(1, stretch)) else { return nil }
        let under = previous.flatMap { LoomBitmap.packedRows($0) }
        return Self.picture(texels, columns: columns, rows: rows, width: width, height: height, over: under, space: space)
    }

    private static func picture(_ texels: [SIMD4<UInt8>], columns: Int, rows: Int, width: Int, height: Int, over previous: [UInt8]?, space: LoomColorSpace?) -> LoomPixelImage? {
        var pixels = previous ?? [UInt8](repeating: 0, count: width * height * 4)
        for y in 0 ..< min(rows, height) {
            for x in 0 ..< min(columns, width) {
                let texel = texels[y * columns + x], start = (y * width + x) * 4, under = 255 - Int(texel.w)
                for (offset, level) in [texel.z, texel.y, texel.x, texel.w].enumerated() {
                    pixels[start + offset] = under == 255 ? pixels[start + offset] : UInt8(min(255, Int(level) + (Int(pixels[start + offset]) * under + 127) / 255))
                }
            }
        }
        return LoomBitmap.image(pixels, width: width, height: height, bytesPerRow: width * 4, space: space ?? LoomRasterSpace.sRGB)
    }
}

extension PicturePixels: LoomContextPictureBackend {
    func image(of text: LoomHostTextLayout, in frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
        let width = Int((frame.width * scale).rounded()), height = Int((frame.height * scale).rounded())
        guard width > 0, height > 0, let palette = try? Palette(.light), let images = try? Images(icons: nil, media: nil) else { return nil }
        let borrowsFonts = loom_ink_begin()
        defer { if borrowsFonts { loom_ink_end() } }
        let painter = Painter(type: Typesetter(palette: palette, images: images), images: images, document: Document(nodes: []))
        painter.isFixture = true
        painter.scale = scale
        let hosted = HostedText(text, generation: 0, palette: palette)
        let drawn = PictureSheet().draw(frame.size, scale: Double(scale), with: painter) { canvas in
            painter.draw(hosted, at: CGPoint(x: -frame.minX, y: -frame.minY), ink: Ink(0, 0, 0, 1), canvas)
        }
        guard case let .drawn(columns, rows, texels) = drawn else { return nil }
        return Self.picture(texels, columns: columns, rows: rows, width: width, height: height, over: nil, space: nil)
    }

    func image(of ink: LoomInkScene, region: CGRect, scale: CGFloat) -> LoomPixelImage? {
        let width = Int((region.width * scale).rounded()), height = Int((region.height * scale).rounded())
        guard width > 0, height > 0 else { return nil }
        let drawn = draw(ink, size: region.size, scale: Double(scale), transform: .translation(-Double(region.minX), -Double(region.minY)))
        guard case let .drawn(columns, rows, texels) = drawn else { return nil }
        return Self.picture(texels, columns: columns, rows: rows, width: width, height: height, over: nil, space: nil)
    }
}
#endif
