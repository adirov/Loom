import LoomCore
import LoomGeometry

extension TextBox {
    func emojiRun() -> PickerEmojiRaster.Run? {
        if let cached = Self.inkLock.withLock({ pickerRun }) { return cached }
        guard let line = lines.first, let run = PickerEmojiRaster.Run(line) else { return nil }
        Self.inkLock.withLock { pickerRun = run }
        return run
    }
}

enum PickerEmojiRaster {
    static let size = PickerEmojiPlan.size

    static func raster(_ box: TextBox, color: CGColor, scale: CGFloat, inset: Insets, width: Int, height: Int, space: CGColorSpace) -> CGImage? {
        guard box.key.font.size == 26, box.size == size,
              let trim = PickerEmojiPlan.trim(scale: scale), inset == Insets(), box.key.host == nil,
              box.key.spans.isNull, box.key.markdown.isEmpty, !box.key.underline, !box.key.strike,
              box.backgrounds.isEmpty, box.images.isEmpty, box.spoilers.isEmpty, box.quotes.isEmpty,
              box.legacyStrikes.isEmpty, box.inks.isEmpty, !box.key.smooth, box.lines.count == 1, box.origins.first == CGPoint(x: 0, y: 24),
              !box.truncated, box.key.text.count == 1, let run = box.emojiRun() else { return nil }

        let (dx, dy) = trim
        return LoomBitmap.draw(width: width - 2 * dx, height: height - 2 * dy, space: space) { ctx in
            let outset = box.outset
            ctx.translateBy(x: outset.width * scale - CGFloat(dx), y: CGFloat(height - dy) - outset.height * scale)
            ctx.scaleBy(x: scale, y: -scale)
            ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            ctx.textPosition = box.origins[0]
            ctx.setFillColor(color)
            if run.glyphs.count == 1 { ctx.setBlendMode(.copy) }
            run.draw(in: ctx)
        }
    }
}
