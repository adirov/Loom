import Foundation
import LoomCore
import CLoomBridge
import LoomBridge

#if LOOM_NO_SWIFT_ENGINE
package final class LoomVectorSource {
    let data: [UInt8]
    init(_ content: VectorContent) { data = LoomVector.encodedBytes(content) }
}
package typealias VectorPrepared = LoomVectorSource
#endif

typealias VectorRasterKey = LoomVectorLayerKey

enum LoomVectorRender {
    static let cache = LoomImageCache<VectorRasterKey>(byteLimit: 32 << 20, countLimit: 512)
    static let srgb = LoomRasterSpace.sRGB

    static func prepared(_ v: LoomVector) -> VectorPrepared {
        if let p = v.renderCache as? VectorPrepared { return p }
        let p = VectorPrepared(v.content)
        v.renderCache = p
        return p
    }

    static func carryPreparation(from previous: [LoomVector], to next: [LoomVector]) {
        guard !next.isEmpty, !previous.isEmpty else { return }
        var preparedByVector: [LoomVector: VectorPrepared] = [:]
        for vector in previous {
            if let prepared = vector.renderCache as? VectorPrepared { preparedByVector[vector] = prepared }
        }
        guard !preparedByVector.isEmpty else { return }
        for vector in next where vector.renderCache == nil {
            if let prepared = preparedByVector[vector] { vector.renderCache = prepared }
        }
    }

    static func color(_ rgba: UInt32, alpha: CGFloat = 1) -> CGColor {
        CGColor.loomSRGB(red: CGFloat(rgba >> 24) / 255, green: CGFloat((rgba >> 16) & 0xff) / 255, blue: CGFloat((rgba >> 8) & 0xff) / 255, alpha: CGFloat(rgba & 0xff) / 255 * alpha)
    }

    static func rgba(_ c: CGColor?) -> UInt32 {
        guard let c = c, let s = c.converted(to: srgb, intent: .defaultIntent, options: nil), let comps = s.components, comps.count >= 4 else { return 0 }
        func b(_ v: CGFloat) -> UInt32 { UInt32(max(0, min(255, (v * 255).rounded()))) }
        return b(comps[0]) << 24 | b(comps[1]) << 16 | b(comps[2]) << 8 | b(comps[3])
    }

    static func raster(_ v: LoomVector, size: CGSize, scale: CGFloat, current: CGColor, tint: CGColor?) -> CGImage? {
        let pw = Int((size.width * scale).rounded(.up)), ph = Int((size.height * scale).rounded(.up))
        guard pw > 0, ph > 0, pw <= 8192, ph <= 8192 else { return nil }
        let key = VectorRasterKey(digest: v.digest, width: pw, height: ph, current: rgba(current), tint: tint.map(rgba) ?? 1)
        if let hit = cache.get(key) { return hit }
        let image = render(v, prepared(v), width: pw, height: ph, size: size, current: current, tint: tint)
        cache.set(key, image)
        return image
    }

    #if LOOM_NO_SWIFT_ENGINE
    static func render(_ v: LoomVector, _ p: VectorPrepared, width pw: Int, height ph: Int, size: CGSize, current: CGColor, tint: CGColor?) -> CGImage? {
        guard let pixels = try? loom_picture_vector(pw, ph, rgba(current), tint.map { UInt64(rgba($0)) } ?? .max, p.data, p.data.count).bytes() else { return nil }
        return LoomBitmap.image(pixels, width: pw, height: ph, bytesPerRow: pw * 4, space: srgb)
    }

    static func draw(_ v: LoomVector, _ p: VectorPrepared, in ctx: CGContext, rect: CGRect, current: CGColor, tint: CGColor?) {
        let t = ctx.ctm, scale = max(hypot(t.a, t.b), hypot(t.c, t.d))
        guard let (w, h) = LoomRuntimeLimits.bitmap(width: rect.width, height: rect.height, scale: scale),
              let image = render(v, p, width: w, height: h, size: rect.size, current: current, tint: tint) else { return }
        ctx.saveGState()
        ctx.translateBy(x: 0, y: rect.minY + rect.maxY)
        ctx.scaleBy(x: 1, y: -1)
        ctx.draw(image, in: rect)
        ctx.restoreGState()
    }
    #endif
}

extension LoomVectorLayer {
    var drawn: VectorDrawnState<VectorRasterKey> {
        get { VectorDrawnState(key: drawnKey, strokeStyle: drawnStrokeStyle) }
        set { (drawnKey, drawnStrokeStyle) = (newValue.key, newValue.strokeStyle) }
    }
}
