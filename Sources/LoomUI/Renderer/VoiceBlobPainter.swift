import CLoomHost
import Foundation
import LoomCore

extension Painter {
    private func model(_ e: Element) -> VoiceBlob {
        if let blob = e.renderObject as? VoiceBlob { return blob }
        voiceBlobs += 1
        let blob = VoiceBlob(serial: voiceBlobs)
        e.renderObject = blob
        return blob
    }

    func voiceBlob(_ e: Element, _ c: Canvas, _ bounds: CGRect, _ visible: Area) {
        let s = e.style, blob = model(e)
        guard blob.update(level: s.value, max: s.maxValue, animated: s.animated, ranges: s.blobs, size: bounds.size, reduceMotion: reducesMotion, at: time) else { return }
        let reach = CGFloat(blob.reach)
        guard reach.isFinite, c.t.area(bounds.insetBy(dx: bounds.width * (1 - reach) / 2, dy: bounds.height * (1 - reach) / 2)).touches(visible) else { return }
        let ink = palette.ink(s.foreground ?? s.tint, "accent")
        func placed(_ scale: Double) -> Canvas {
            var canvas = c
            canvas.t = Affine.scale(scale, scale).then(.translation(Double(bounds.midX), Double(bounds.midY))).then(c.t)
            return canvas
        }
        blob.waves { scale, opacity, points in
            let canvas = placed(scale)
            loom_path_begin()
            canvas.move(points[points.endIndex - 2], points[points.endIndex - 1])
            for i in stride(from: points.startIndex, to: points.endIndex, by: 6) {
                canvas.cubic(points[i], points[i + 1], points[i + 2], points[i + 3], points[i + 4], points[i + 5])
            }
            loom_path_close()
            loom_path_fill(ink.faded(opacity * c.alpha).packed, false)
        }
        if blob.circle > 0 {
            placed(blob.circle).fill(CGRect(x: -bounds.width / 2, y: -bounds.width / 2, width: bounds.width, height: bounds.height), Radii(Double(bounds.width) / 2).clamped(bounds.size), ink)
        }
        if blob.wake > 0 { again(blob.wake) }
    }
}
