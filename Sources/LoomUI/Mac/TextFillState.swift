import CLoomBridge
import LoomBridge
import LoomCore
import LoomGeometry

final class LoomTextFills {
    static let trackedLimit = LoomTextFillTracker.trackedLimit
    var tracker: LoomTextFillTracker
    init(onEmptyCanvas: Bool = false) { tracker = LoomTextFillTracker(onEmptyCanvas: onEmptyCanvas) }
    func note(_ rect: CGRect) { tracker.note(LoomRect(rect)) }

    #if LOOM_NO_SWIFT_ENGINE
    func roundedRect(_ rect: CGRect, radius: CGFloat, in ctx: CGContext) {
        let t = ctx.ctm, scale = max(hypot(t.a, t.b), hypot(t.c, t.d))
        guard LoomRuntimeLimits.bitmap(width: rect.width, height: rect.height, scale: scale) != nil else { return }
        var mask = LoomPictureDrawing(size: rect.size, scale: scale)
        mask.clip(to: mask.bounds, cornerRadius: radius)
        mask.fill(mask.bounds, LoomTheme.rgb(0))
        guard let image = mask.image() else { return }
        ctx.saveGState()
        ctx.clip(to: rect, mask: image)
        ctx.fill(rect)
        ctx.restoreGState()
    }
    #endif
}

#if LOOM_NO_SWIFT_ENGINE
extension CGContext {
    func placeRaster(in rect: CGRect, _ raster: (Int, Int) -> CGImage?) {
        let t = ctm, scale = max(hypot(t.a, t.b), hypot(t.c, t.d))
        guard let (w, h) = LoomRuntimeLimits.bitmap(width: rect.width, height: rect.height, scale: scale), let image = raster(w, h) else { return }
        saveGState()
        concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: rect.minY + rect.maxY))
        draw(image, in: rect)
        restoreGState()
    }
    func placeQuote(_ rect: CGRect, radius: CGFloat, line: CGFloat, tint: CGColor, secondary: CGColor?, tertiary: CGColor?, body: TextQuote? = nil) {
        let rgba = LoomVectorRender.rgba, visible = rect.intersection(boundingBoxOfClipPath)
        func optional(_ color: CGColor?) -> UInt64 { color.map { UInt64(rgba($0)) } ?? .max }
        placeRaster(in: visible) { w, h in
            guard let pixels = try? loom_picture_quote_slice(w, h, rect.width, rect.height, radius, line, Double(body?.headerFrame?.height ?? 0), rgba(body?.fill), rgba(body?.headerFill), rgba(tint), optional(secondary), optional(tertiary), visible.minX - rect.minX, visible.minY - rect.minY, visible.width, visible.height).bytes() else { return nil }
            return LoomBitmap.image(pixels, width: w, height: h, bytesPerRow: w * 4, space: LoomRasterSpace.sRGB)
        }
    }
}
extension TextQuote {
    func drawBar(in ctx: CGContext) { ctx.placeQuote(bar, radius: TextQuoteMetrics.radius, line: bar.width, tint: color, secondary: secondary, tertiary: tertiary) }
    func drawIcon(_ icon: LoomPixelImage, at rect: CGRect, in ctx: CGContext) {
        ctx.placeRaster(in: rect) { w, h in
            var picture = LoomPictureDrawing(size: CGSize(width: w, height: h), scale: 1)
            picture.clip(to: picture.bounds, mask: icon)
            picture.fill(picture.bounds, color)
            return picture.image()
        }
    }
}
extension TextBox {
    func drawQuotes(in ctx: CGContext, fills: LoomTextFills = LoomTextFills()) {
        for q in quotes {
            ctx.placeQuote(q.frame, radius: TextQuoteMetrics.radius, line: q.bar.width, tint: q.color, secondary: q.secondary, tertiary: q.tertiary, body: q)
            q.header?.draw(in: ctx, at: q.headerOrigin)
            if let icon = q.icon { q.drawIcon(icon, at: iconFrame(icon, of: q), in: ctx) }
        }
    }
}
public extension LoomHostTextLayout {
    static func drawQuoteBar(_ ctx: CGContext, frame: CGRect, radius: CGFloat, lineWidth: CGFloat, tint: CGColor, secondary: CGColor?, tertiary: CGColor?) {
        ctx.placeQuote(TextQuoteMetrics.barFrame(in: frame, width: lineWidth), radius: radius, line: lineWidth, tint: tint, secondary: secondary, tertiary: tertiary)
    }
}
#endif
