import Foundation

public enum LoomUniformScale {
    public static func isUniform(from old: LoomSize, to new: LoomSize, tolerance: CGFloat = 0.02) -> Bool {
        guard old.width > 0.5, old.height > 0.5, new.width > 0.5, new.height > 0.5 else { return false }
        let sx = old.width / new.width
        let sy = old.height / new.height
        guard sx.isFinite, sy.isFinite, sx > 0, sy > 0 else { return false }
        return abs(sx - sy) <= tolerance * max(sx, sy)
    }

    public static func flip(from old: LoomRect, to new: LoomRect, anchor: LoomPoint = LoomPoint(x: 0.5, y: 0.5)) -> LoomTransform? {
        guard old.width > 0.5, old.height > 0.5, new.width > 0.5, new.height > 0.5 else { return nil }
        let sx = old.width / new.width
        let sy = old.height / new.height
        guard sx.isFinite, sy.isFinite, sx > 0, sy > 0 else { return nil }
        let oldAnchor = LoomPoint(x: old.minX + old.width * anchor.x, y: old.minY + old.height * anchor.y)
        let newAnchor = LoomPoint(x: new.minX + new.width * anchor.x, y: new.minY + new.height * anchor.y)
        return LoomTransform(a: sx, b: 0, c: 0, d: sy, tx: oldAnchor.x - newAnchor.x, ty: oldAnchor.y - newAnchor.y)
    }

    public static func maps(_ point: LoomPoint, from new: LoomRect, to old: LoomRect, anchor: LoomPoint = LoomPoint(x: 0.5, y: 0.5)) -> LoomPoint? {
        guard flip(from: old, to: new, anchor: anchor) != nil else { return nil }
        let sx = old.width / new.width
        let sy = old.height / new.height
        let oldAnchor = LoomPoint(x: old.minX + old.width * anchor.x, y: old.minY + old.height * anchor.y)
        let newAnchor = LoomPoint(x: new.minX + new.width * anchor.x, y: new.minY + new.height * anchor.y)
        return LoomPoint(x: oldAnchor.x + (point.x - newAnchor.x) * sx, y: oldAnchor.y + (point.y - newAnchor.y) * sy)
    }

    public static func modelRadius(visual: CGFloat, scale: CGFloat) -> CGFloat {
        guard scale > 0.0001, scale.isFinite else { return visual }
        return visual / scale
    }

    public static func framesMatch(_ a: LoomRect, _ b: LoomRect, tolerance: CGFloat = 0.51) -> Bool {
        abs(a.minX - b.minX) <= tolerance && abs(a.minY - b.minY) <= tolerance && abs(a.width - b.width) <= tolerance && abs(a.height - b.height) <= tolerance
    }
}
