#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

public let deviceColorSpace = LoomRasterSpace.sRGB

public func currentDisplayColorSpace(_ target: DisplayColorTarget = .window) -> LoomColorSpace? { nil }
public func displayIconImage(_ image: LoomPixelImage) -> LoomPixelImage { image }
public func makeDisplayImage(_ image: LoomPixelImage) -> LoomPixelImage { image }

public extension LoomRasterSpace {
    static func context(width: Int, height: Int, space: LoomColorSpace = sRGB) -> LoomDrawingContext? { LoomBitmapContext(width: width, height: height) }

    static let sRGB = LoomColorSpace(name: LoomColorSpace.sRGB)!
    static var device: LoomColorSpace { sRGB }
}

public final class LoomPicture {
    private let pixels: LoomSoftwarePicture
    private let scale: CGFloat
    public let isHighQuality: Bool

    init(_ pixels: LoomSoftwarePicture, scale: CGFloat, isHighQuality: Bool) {
        (self.pixels, self.scale, self.isHighQuality) = (pixels, scale, isHighQuality)
    }

    public func makeImage() -> LoomPixelImage? {
        pixels.grid.image
    }

    public func displayImage(target: DisplayColorTarget = .window, content: Bool = false) -> LoomPixelImage? { makeImage() }

    public func colorAt(_ point: CGPoint) -> LoomColor {
        guard let offset = LoomBitmapPlan.offset(of: point, scale: scale, width: pixels.width, height: pixels.height, bytesPerRow: pixels.bytesPerRow) else { return .clear }
        func channel(_ index: Int) -> CGFloat { CGFloat(pixels.pixels[offset + index]) / 255 }
        return LoomColor(red: channel(2), green: channel(1), blue: channel(0), alpha: 1)
    }
}

public extension LoomPictureDrawing {
    func render() -> LoomPicture? {
        LoomSoftwarePicture(self, grid: { LoomPixelGrid($0) }).map { LoomPicture($0, scale: scale, isHighQuality: isHighQuality) }
    }

    func image() -> LoomPixelImage? { render()?.makeImage() }

    func image(adjusting pixels: (_ pixels: inout [UInt8], _ width: Int, _ height: Int, _ bytesPerRow: Int) -> Void) -> LoomPixelImage? {
        guard let picture = LoomSoftwarePicture(self, packedRows: LoomPixelImage.packsBGRARows, grid: { LoomPixelGrid($0) }) else { return nil }
        return picture.adjusted(pixels).image
    }

    internal func pixelsOrBlank() -> LoomPixelImage {
        image() ?? LoomPixelGrid(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 0, 0]).image!
    }
}

public extension LoomImageTransform {
    static func tinted(_ image: LoomPixelImage, color: LoomColor, space: LoomColorSpace) -> LoomPixelImage {
        var drawing = LoomPictureDrawing(size: image.pixelSize, space: space)
        drawing.clip(to: drawing.bounds, mask: image)
        drawing.fill(drawing.bounds, color)
        return drawing.pixelsOrBlank()
    }
}

public extension LoomWallpaperGradient {
    static func preview(size: CGSize, colors: [LoomColor], flipVertical: Bool = false) -> LoomPixelImage {
        let values = colors.prefix(4).map { (LoomTheme.srgbComponents($0) ?? [0, 0, 0]).prefix(3).map { Float($0) } }
        func mesh(_ size: CGSize) -> LoomPixelImage? {
            guard let (width, height) = LoomRuntimeLimits.bitmap(width: max(1, size.width), height: max(1, size.height), scale: 1, rounding: .towardZero) else { return nil }
            let rowBytes = LoomBitmapPlan.rowBytes(width)
            return LoomPixelGrid(width: width, height: height, bytesPerRow: rowBytes,
                                 pixels: pixels(width: width, height: height, rowBytes: rowBytes, colors: values, positions: positions(0), flipVertical: flipVertical)).image
        }
        return mesh(size) ?? mesh(CGSize(width: 1, height: 1))!
    }
}
#endif
