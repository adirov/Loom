import Foundation
import LoomCore

public final class LoomPicture {
    let context: CGContext
    public let isHighQuality: Bool

    public init(_ context: CGContext, isHighQuality: Bool = true) { (self.context, self.isHighQuality) = (context, isHighQuality) }

    public func makeImage() -> LoomPixelImage? { context.makeImage() }
    public func displayImage(target: DisplayColorTarget = .window, content: Bool = false) -> LoomPixelImage? { context.displayImage(target: target, content: content) }
    public func colorAt(_ point: CGPoint) -> LoomColor { context.colorAt(point) }

    func rasterBytes() -> (bytes: [UInt8], width: Int, height: Int, bytesPerRow: Int)? {
        guard let image = makeImage(), let data = image.dataProvider?.data else { return nil }
        return ([UInt8](data as Data), image.width, image.height, image.bytesPerRow)
    }
}

public extension LoomPictureDrawing {
    func render() -> LoomPicture? {
        let format = isOpaque ? CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue : LoomBitmap.bgra
        guard let context = CGContext(data: nil, width: pixelWidth, height: pixelHeight, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(pixelWidth),
                                      space: space ?? deviceColorSpace, bitmapInfo: format) else { return nil }
        context.scaleBy(x: scale, y: scale)
        guard draw(in: context) else { return nil }
        return LoomPicture(context, isHighQuality: isHighQuality)
    }

    #if LOOM_NO_SWIFT_ENGINE
    @discardableResult
    internal func draw(in context: CGContext) -> Bool {
        guard !steps.isEmpty else { return true }
        let space = context.colorSpace ?? deviceColorSpace
        guard let pixels = LoomSoftwarePicture(self, grid: { LoomPixelGrid($0, space: space) }),
              let image = LoomBitmap.image(pixels.pixels, width: pixels.width, height: pixels.height, bytesPerRow: pixels.bytesPerRow, space: space) else { return false }
        context.draw(image, in: CGRect(x: 0, y: 0, width: CGFloat(pixels.width) / scale, height: CGFloat(pixels.height) / scale))
        return true
    }
    #endif

    func image(adjusting pixels: (_ pixels: inout [UInt8], _ width: Int, _ height: Int, _ bytesPerRow: Int) -> Void) -> LoomPixelImage? {
        guard let image = image(), let space = image.colorSpace, let data = image.dataProvider?.data else { return nil }
        var bytes = [UInt8](data as Data)
        pixels(&bytes, image.width, image.height, image.bytesPerRow)
        return LoomBitmap.image(bytes, width: image.width, height: image.height, bytesPerRow: image.bytesPerRow, space: space)
    }
}

extension LoomPictureDrawing.Quality {
    var native: CGInterpolationQuality {
        switch self {
        case .automatic: return .default
        case .none: return .none
        case .low: return .low
        case .medium: return .medium
        case .high: return .high
        }
    }
}
