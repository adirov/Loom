import CLoomBridge
import LoomCore
import Foundation

struct FindClipLayer {
    struct Placement {
        var zero = CGPoint.zero, x = CGPoint(x: 1, y: 0), y = CGPoint(x: 0, y: 1)
        var bounds: CGRect

        var isUpright: Bool { loom_find_upright(zero.x, zero.y, x.y, y.x) }
    }

    var isRoot = false, isPlain = true, clips = false, scrolls = false, cornerRadius: CGFloat = 0
    var placement: () -> Placement
}

enum FindClip {
    static func rect<Layers: Sequence>(_ source: CGRect, through layers: Layers, viewport: Bool) -> CGRect? where Layers.Element == FindClipLayer {
        var clip = source, scrolled = false
        for layer in layers {
            let policy = loom_find_clip(layer.isPlain, layer.isRoot, layer.clips, layer.scrolls, scrolled, viewport, layer.cornerRadius)
            guard policy.action != 0 else { return nil }
            scrolled = policy.scrolled
            if policy.action == 2 {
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
        shifted(.zero, clip, glyph: false)
    }
}

extension LoomFindGlyph {
    func moved(by offset: CGPoint, visibleIn clip: CGRect) -> LoomFindGlyph? {
        rect.shifted(offset, clip, glyph: true).map { LoomFindGlyph(range: range, rect: $0, line: line) }
    }
}
