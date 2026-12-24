import Foundation
import LoomCore
import LoomGeometry

extension LoomGlyphMask {
    public static func outline(_ text: String, font: LoomFont, scale: CGFloat) -> (path: CGPath, rect: CGRect)? {
        LoomTextMeasure.outline(text, font: font, scale: scale)
    }

    static func render(_ text: String, font: LoomFont, scale: CGFloat) -> LoomGlyphMask? {
        guard let (path, rect) = outline(text, font: font, scale: scale) else { return nil }
        let width = max(1, Int((rect.width * scale).rounded()))
        let height = max(1, Int((rect.height * scale).rounded()))
        guard width <= 4096, height <= 4096,
              let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return nil }
        context.translateBy(x: 0, y: CGFloat(height))
        context.scaleBy(x: 1, y: -1)
        context.setFillColor(gray: 1, alpha: 1)
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: -rect.minX, y: -rect.minY)
        context.addPath(path)
        context.fillPath()
        guard let image = context.makeImage(), image.bytesPerRow == width, let data = image.dataProvider?.data as Data? else { return nil }
        let bytes = [UInt8](data)
        guard bytes.count >= width * height else { return nil }
        return LoomGlyphMask(text: text, scale: scale, width: width, height: height, bytes: Array(bytes.prefix(width * height)), rect: rect)
    }
}
