import LoomCore
import LoomGeometry

extension LoomPixelGrid {
    init?(_ image: LoomPixelImage, space: LoomColorSpace = LoomRasterSpace.sRGB) {
        guard LoomBitmapPlan(width: image.width, height: image.height) != nil, let bytes = image.bgraPixels(space: space) else { return nil }
        self.init(width: image.width, height: image.height, bytesPerRow: bytes.bytesPerRow, pixels: bytes.pixels)
    }

    var image: LoomPixelImage? {
        guard holdsItsRows else { return nil }
        return .bgra(width: width, height: height, bytesPerRow: bytesPerRow, pixels: pixels, space: LoomRasterSpace.sRGB)
    }
}
