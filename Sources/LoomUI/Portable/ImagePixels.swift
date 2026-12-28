import Foundation
import LoomCore

public extension LoomImage {
    struct Pixels {
        public let width: Int
        public let height: Int
        public let scale: CGFloat
        public let premultipliedRGBA: Data
    }

    var pixels: Pixels? {
        guard size.width > 0, let source = cgImage, let drawn = LoomPixelGrid(source) else { return nil }
        let width = source.width, height = source.height, bytes = drawn.pixels
        var result: [UInt8] = []
        result.reserveCapacity(width * height * 4)
        for row in 0 ..< height {
            for start in stride(from: row * drawn.bytesPerRow, to: row * drawn.bytesPerRow + width * 4, by: 4) {
                result += [bytes[start + 2], bytes[start + 1], bytes[start], bytes[start + 3]]
            }
        }
        return Pixels(width: width, height: height, scale: CGFloat(width) / size.width, premultipliedRGBA: Data(result))
    }
}
