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
