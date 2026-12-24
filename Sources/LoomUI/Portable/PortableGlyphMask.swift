#if LOOM_PORTABLE
import Foundation
import LoomCore

extension LoomGlyphMask {
    static func render(_ text: String, font: LoomFont, scale: CGFloat) -> LoomGlyphMask? {
        let advance = LoomCoreTextBackend.Label(text, font: font).line.metrics.width, edge = 2
        guard let ink = LoomTextShapers.current.mask(of: text, font: font, scale: scale, x: -advance / 2) else { return nil }
        let width = ink.width + 2 * edge + 1, height = ink.height + 2 * edge + 1
        guard width <= 4096, height <= 4096 else { return nil }
        var bytes = [UInt8](repeating: 0, count: width * height)
        for row in 0..<ink.height {
            let start = (row + edge) * width + edge
            bytes.replaceSubrange(start..<start + ink.width, with: ink.bytes[row * ink.width..<(row + 1) * ink.width])
        }
        return LoomGlyphMask(text: text, scale: scale, width: width, height: height, bytes: bytes,
                             rect: CGRect(x: CGFloat(ink.x - edge) / scale, y: CGFloat(ink.y - edge) / scale, width: CGFloat(width) / scale, height: CGFloat(height) / scale))
    }
}
#endif
