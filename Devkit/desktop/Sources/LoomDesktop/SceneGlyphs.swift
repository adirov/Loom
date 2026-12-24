import CLoomHost
import Foundation

enum SceneGlyphs {
    static func mask(_ text: String, _ width: Int, _ height: Int, _ bold: Bool) -> [UInt8]? {
        guard (2...256).contains(width), (2...256).contains(height),
              text.utf16.prefix(2).count == 1, let scalar = text.unicodeScalars.first else { return nil }
        if scalar == " " { return [UInt8](repeating: 0, count: width * height) }
        switch scalar.properties.generalCategory {
        case .control, .format, .unassigned, .privateUse, .lineSeparator, .paragraphSeparator, .spaceSeparator: return nil
        default: break
        }
        let family = Palette.monospaced, weight = Float(Palette.weight(bold ? "semibold" : "medium"))
        let probe = loom_text_face(family, 10, weight, 0)
        guard probe.ascent > 0, loom_text_shape("M", family, 10, weight, 0, 0) == 1 else { return nil }
        let advance = max(0.4, loom_text_cluster(0).advance / 10)
        let line = max(0.8, (probe.ascent + probe.descent) / 10)
        let size = max(1, min(Float(width) / advance, Float(height) / line))
        let face = loom_text_face(family, size, weight, 0)
        let baseline = Float(height) - ((Float(height) - face.ascent + face.descent) / 2).rounded()
        return paint(text, width, height, size, weight, baseline)
    }

    static func surfaceMask(_ text: String, _ width: Int, _ height: Int, _ weight: Int) -> [UInt8]? {
        guard (2...256).contains(width), (2...256).contains(height),
              let scalar = text.unicodeScalars.first, text.unicodeScalars.count == 1 else { return nil }
        let family = Palette.monospaced
        let face: Float = weight == 0 ? 500 : (weight == 1 ? 700 : 900)
        let probe = loom_text_face(family, 10, face, 0)
        guard probe.ascent > 0, probe.descent >= 0, loom_text_shape("M", family, 10, face, 0, 0) > 0 else { return nil }
        let advance = loom_text_cluster(0).advance
        var size = min(Float(width) * 0.86 / max(0.4, advance / 10), Float(height) * 0.94 / max(0.8, (probe.ascent + probe.descent) / 10))
        let metrics = loom_text_face(family, size, face, 0)
        let capitals = metrics.cap_height > 0 ? metrics.cap_height : metrics.ascent - metrics.descent
        let baseline = ((Float(height) + capitals) / 2).rounded()
        if scalar.value >= 128, loom_text_shape(text, family, size, face, 0, 0) > 0 {
            let actual = loom_text_cluster(0).advance, limit = Float(width) * 0.96
            if actual > limit { size *= limit / actual }
        }
        return paint(text, width, height, size, face, baseline)
    }

    private static func paint(_ text: String, _ width: Int, _ height: Int, _ size: Float, _ weight: Float, _ baseline: Float) -> [UInt8]? {
        let made = loom_label_mask(text, Palette.monospaced, size, weight, 0, 1, 0, baseline, true)
        let w = Int(made.width), h = Int(made.height)
        guard (1...512).contains(w), (1...512).contains(h), (0...512).contains(made.advance) else { return nil }
        let x = Int(made.x) + Int(((Float(width) - made.advance) / 2).rounded()), y = Int(made.y)
        let left = max(0, x), right = min(width, x + w), top = max(0, y), bottom = min(height, y + h)
        guard left < right, top < bottom else { return nil }
        var pixels = [UInt8](repeating: 0, count: w * h)
        guard loom_label_mask_copy(&pixels, w * h) else { return nil }
        var cell = [UInt8](repeating: 0, count: width * height)
        for row in top..<bottom {
            let from = (row - y) * w + left - x, to = row * width + left
            cell.replaceSubrange(to..<(to + right - left), with: pixels[from..<(from + right - left)])
        }
        return cell
    }
}
