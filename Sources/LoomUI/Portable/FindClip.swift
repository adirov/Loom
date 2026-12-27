import CLoomBridge
import LoomCore
import Foundation

struct FindClipLayer {
    struct Placement {
        var zero = CGPoint.zero, x = CGPoint(x: 1, y: 0), y = CGPoint(x: 0, y: 1)
        var bounds: CGRect

        var isUpright: Bool { loomRustControls ? loom_find_upright(zero.x, zero.y, x.y, y.x) : abs(x.y - zero.y) < 0.0001 && abs(y.x - zero.x) < 0.0001 }
    }

    var isRoot = false, isPlain = true, clips = false, scrolls = false, cornerRadius: CGFloat = 0
    var placement: () -> Placement
}

enum FindClip {
    static func rect<Layers: Sequence>(_ source: CGRect, through layers: Layers, viewport: Bool) -> CGRect? where Layers.Element == FindClipLayer {
        var clip = source, scrolled = false
        for layer in layers {
            let policy = loomRustControls ? loom_find_clip(layer.isPlain, layer.isRoot, layer.clips, layer.scrolls, scrolled, viewport, layer.cornerRadius) : nil
            guard policy.map({ $0.action != 0 }) ?? layer.isPlain else { return nil }
            scrolled = policy?.scrolled ?? (scrolled || layer.scrolls)
            if policy.map({ $0.action == 2 }) ?? (layer.clips && (viewport || (!layer.scrolls && !(layer.isRoot && scrolled)))) {
                guard policy != nil || layer.cornerRadius == 0 else { return nil }
                let placement = layer.placement()
                guard placement.isUpright else { return nil }
                clip = clip.intersection(placement.bounds)
            }
            if layer.isRoot { return clip }
        }
        return nil
    }
}

extension CGRect {
    fileprivate func shifted(_ by: CGPoint, _ clip: CGRect, glyph: Bool) -> CGRect? {
        guard !isNull, !clip.isNull else { return nil }
        let frame = loom_find_cut(.init(self), .init(clip), by.x, by.y, glyph)
        return frame.width < 0 ? nil : CGRect(x: frame.x, y: frame.y, width: frame.width, height: frame.height)
    }

    func cut(to clip: CGRect) -> CGRect? {
        if loomRustControls { return shifted(.zero, clip, glyph: false) }
        let rect = intersection(clip)
        return rect.isNull || rect.isEmpty ? nil : rect
    }
}

extension LoomFindGlyph {
    func moved(by offset: CGPoint, visibleIn clip: CGRect) -> LoomFindGlyph? {
        if loomRustControls { return rect.shifted(offset, clip, glyph: true).map { LoomFindGlyph(range: range, rect: $0, line: line) } }
        let moved = rect.offsetBy(dx: offset.x, dy: offset.y)
        guard moved.width == 0 else { return moved.cut(to: clip).map { LoomFindGlyph(range: range, rect: $0, line: line) } }
        return clip.contains(CGPoint(x: moved.minX, y: moved.midY)) ? LoomFindGlyph(range: range, rect: moved, line: line) : nil
    }
}
