import CLoomHost
import Foundation
import LoomCore

struct LayerPart {
    var picture: UInt32?
    var leaving: UInt32?
    var arrival = 1.0
    var fill: Ink?
    var tint: Ink?
    var shape: CGRect
    var ground: CGRect?
    var pictureFrame: CGRect
    var radii = Radii()
    var opacity = 1.0
    var turn = 0.0
    var blend: Blend?
    var dust: ((Canvas, CGRect) -> Bool)?
    var blink: Range<Double>?
    var cuts: [(rect: CGRect, radii: Radii)] = []
    var document: (name: String, frame: CGRect, scale: CGSize)?
    var step: ((Double) -> Double?)?

    typealias Embed = (String, Canvas, CGRect) -> Void

    static func picture(of parts: [LayerPart], filling size: CGSize) -> UInt32? {
        let shown = parts.filter { $0.picture != nil || $0.leaving != nil || ($0.fill?.a ?? 0) > 0 || $0.dust != nil || $0.document != nil }
        guard let part = shown.first else { return nil }
        let frame = part.pictureFrame, isWhole = abs(frame.minX) + abs(frame.minY) + abs(frame.width - size.width) + abs(frame.height - size.height) < 0.5
        let isPlain = part.leaving == nil && (part.fill?.a ?? 0) == 0 && part.dust == nil && part.document == nil && part.tint == nil && part.blend == nil
        return shown.count == 1 && isWhole && isPlain && part.radii == Radii() && part.cuts.isEmpty && part.opacity == 1 && part.arrival == 1 && part.turn == 0 ? part.picture : nil
    }

    var told: Value {
        func box(_ rect: CGRect, _ radii: Radii) -> Value { .list([.list(rect.told), .list([radii.tl, radii.tr, radii.br, radii.bl].map(Value.double)), .bool(radii.isSmooth)]) }
        let pictures = [picture, leaving].map { $0.map { Value.list([.int(Int($0)), .int(Int(loom_image_stamp($0)))]) } ?? .null }, inks = [fill, tint].map { $0?.told ?? .null }
        let mix = blend.map { Value.list([.int(Int($0.mode)), .bool($0.linear)]) } ?? .null, area = ground.map { Value.list($0.told) } ?? .null
        return .list(pictures + [.double(arrival)] + inks + [box(shape, radii), area, .list(pictureFrame.told), .double(opacity), .double(turn), mix, .list(cuts.map { box($0.rect, $0.radii) })])
    }

    func draw(on canvas: Canvas, at origin: CGPoint, in window: CGRect, time: Double, embed: Embed) -> Bool {
        let c = canvas.moved(Double(origin.x), Double(origin.y), opacity: opacity)
        return draw(on: c, inside: cuts[...], in: window, time: time, embed: embed)
    }

    private func draw(on canvas: Canvas, inside cuts: ArraySlice<(rect: CGRect, radii: Radii)>, in window: CGRect, time: Double, embed: Embed) -> Bool {
        var moves = false
        if let cut = cuts.first {
            canvas.clipping(cut.rect, cut.radii, mixes: blend != nil) { moves = draw(on: $0, inside: cuts.dropFirst(), in: window, time: time, embed: embed) }
            return moves
        }
        var c = canvas
        if turn != 0 {
            let x = Double(shape.midX), y = Double(shape.midY)
            c.t = Affine.translation(-x, -y).then(.rotation(turn * .pi / 180)).then(.translation(x, y)).then(c.t)
        }
        if let blend, c.mixed(nil, blend, { moves = paint(on: $0, in: window, time: time, embed: embed); return true }) { return moves }
        return paint(on: c, in: window, time: time, embed: embed)
    }

    private func paint(on canvas: Canvas, in window: CGRect, time: Double, embed: Embed) -> Bool {
        var c = canvas, moves = false
        if let ground { c.clipping(shape, radii) { $0.fill(ground, fill) } } else { c.fill(shape, radii, fill) }
        if let leaving { _ = c.image(leaving, shape, picture: pictureFrame, radii, time: time, tint: nil) }
        if let dust { c.clipping(shape, radii) { moves = dust($0, window) } }
        if let document {
            c.clipping(shape, radii) { inner in
                let placement = Affine.scale(document.scale.width, document.scale.height).then(.translation(Double(document.frame.minX), Double(document.frame.minY)))
                embed(document.name, inner.moved(placement), CGRect(origin: .zero, size: document.frame.size))
            }
        }
        guard let picture else { return moves }
        c.alpha *= arrival
        _ = c.image(picture, shape, picture: pictureFrame, radii, time: time, tint: tint)
        return moves
    }
}

extension CGRect {
    var told: [Value] { [minX, minY, width, height].map { .double(Double($0)) } }
}

extension Ink {
    var told: Value { .list([r, g, b, a].map(Value.double)) }
}
