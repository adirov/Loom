import Foundation
import LoomCore

struct HostedText {
    struct Piece {
        let span: Span
        let ink: Ink?
        let x: Double
        let baseline: Double
    }

    struct Placed: SelectableText {
        let hosted: HostedText
        let origin: CGPoint

        var text: String { hosted.text }
        var area: CGRect { CGRect(origin: origin, size: hosted.size) }
        private func local(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x - origin.x, y: p.y - origin.y) }
        func covers(_ p: CGPoint) -> Bool { hosted.character(local(p)).isInside }
        func offset(_ p: CGPoint, under: Bool) -> Int {
            let found = hosted.character(local(p))
            return text.bytes(NSRange(location: 0, length: under ? found.under : found.nearest))?.upperBound ?? 0
        }

        func selectionRects(_ range: Range<Int>) -> [CGRect] { hosted.frames(text.units(range)).map { $0.offsetBy(dx: origin.x, dy: origin.y) } }
        func span(of link: Mark) -> Range<Int> { link.start..<link.end }
    }

    struct Action {
        let id: String
        let payload: Value
        let cursor: String
        let isArea: Bool
        let frames: [CGRect]
    }

    func action(at p: CGPoint) -> (index: Int, frame: CGRect)? {
        for areas in [true, false] {
            for (index, action) in actions.enumerated() where action.isArea == areas {
                if let frame = action.frames.first(where: { $0.contains(p) }) { return (index, frame) }
            }
        }
        return nil
    }

    let generation: UInt64
    let text: String
    let character: (CGPoint) -> (nearest: Int, under: Int, isInside: Bool)
    let frames: (NSRange) -> [CGRect]
    let size: CGSize
    let baseline: CGFloat?
    let lines: Int
    let fills: [(rect: CGRect, ink: Ink)]
    let pieces: [Piece]
    let links: [(text: String, target: String, range: Range<Int>, frames: [CGRect])]
    let actions: [Action]
    let spoilers: [CGRect]
    let spoilerInk: Ink?
    let reveal: (() -> Void)?

    static func origin(of size: CGSize, _ e: Element, in inner: CGRect) -> CGPoint {
        let room = max(0, inner.width - size.width)
        let lead = e.style.textAlign == .center ? room / 2 : e.style.textAlign == .end ? room : 0
        return CGPoint(x: inner.minX + lead.rounded(), y: inner.minY + max(0, ((inner.height - size.height) / 2).rounded()))
    }

    func origin(in e: Element) -> CGPoint {
        let s = e.style
        return Self.origin(of: size, e, in: CGRect(x: s.padding.leading, y: s.padding.top, width: e.frame.width - s.padding.horizontal,
                                                   height: e.frame.height - s.padding.top - s.padding.bottom))
    }

    func marks(at point: CGPoint, slop: CGFloat) -> [Mark] {
        func holds(_ rect: CGRect) -> Bool { rect.insetBy(dx: 0, dy: -slop).contains(point) }
        return links.filter { $0.frames.contains(where: holds) }.map { Mark(start: $0.range.lowerBound, end: $0.range.upperBound, link: $0.target) }
            + (spoilers.contains(where: holds) ? [Mark(start: 0, end: 0, spoiler: true, shown: 0)] : [])
    }
}

extension HostedText {
    func draw(on c: Canvas, at origin: CGPoint, type: Typesetter, current: Ink) {
        for fill in fills { c.fill(fill.rect.offsetBy(dx: origin.x, dy: origin.y), fill.ink) }
        for piece in pieces {
            var span = piece.span
            span.ink = piece.ink ?? current
            let block = type.block(Typesetter.Key(spans: [span], width: .infinity, limit: 1))
            c.struckText(block, x: Double(origin.x) + piece.x, y: Double(origin.y) + piece.baseline - (block.baselines.first ?? 0), width: Double(block.size.width), align: .start, tint: nil)
        }
    }
}

extension Painter {
    func draw(_ text: HostedText, _ e: Element, _ c: Canvas, _ inner: CGRect) {
        let origin = HostedText.origin(of: text.size, e, in: inner), base = palette.ink(e.effectiveForeground, "text")
        text.draw(on: c, at: origin, type: type, current: base)
        cover(text.spoilers.map { $0.offsetBy(dx: origin.x, dy: origin.y) }, c, text.spoilerInk ?? base)
    }
}

#if os(Linux) || os(Windows)
import LoomUI

final class LabelShaper: LoomTextShaper {
    private let shaper = HostTextShaper()
    private let estimate = LoomEstimatedTextShaper()
    private let palette: Palette

    init(_ palette: Palette) { self.palette = palette }

    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        guard Thread.isMainThread else { return estimate.clusters(of: text, style: style) }
        return shaper.clusters(of: text, style: shaper.style(palette.face(FontSpec(style.font)), italic: style.font.face.isItalic, kern: Double(style.kern)))
    }

    func lineBreaks(in text: String) -> [Int]? { Thread.isMainThread ? shaper.lineBreaks(in: text) : nil }

    func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask? {
        let face = palette.face(FontSpec(font))
        guard Thread.isMainThread, (0.5...8).contains(scale), face.size == Double(font.pointSize) else { return nil }
        return shaper.mask(of: text, face, italic: font.face.isItalic, scale: Float(scale), x: Float(x))
    }
}

extension HostedText {
    init(_ layout: LoomHostTextLayout, generation: UInt64, palette: Palette) {
        self.generation = generation
        let string = layout.string as String
        text = string
        character = layout.character
        frames = layout.frames
        size = layout.size
        baseline = layout.origins.first?.y
        lines = layout.lines.count
        fills = (layout.backgroundFills + layout.fills + layout.lineFills.flatMap { $0 }).compactMap { fill in Ink(fill.color).map { (fill.rect, $0) } }
        pieces = layout.pieces.map { piece in
            var span = Span(text: piece.text, face: palette.face(FontSpec(piece.style.font)), kern: Double(piece.style.kern))
            if piece.style.font.face.isItalic { span.flags |= 1 }
            if piece.style.underline { span.flags |= 2 }
            if piece.style.strikethrough { span.flags |= 4 }
            return Piece(span: span, ink: piece.style.color.flatMap(Ink.init), x: Double(piece.frame.minX), baseline: Double(piece.baseline))
        }
        links = layout.links.compactMap { link in
            guard let range = string.bytes(link.range) else { return nil }
            return (layout.string.substring(with: link.range), link.target, range, layout.frames(of: link.range))
        }
        actions = layout.actions.map { action in
            switch action.area {
            case let .rect(frame): return Action(id: action.id, payload: action.payload, cursor: action.cursor, isArea: true, frames: [frame])
            case let .range(range): return Action(id: action.id, payload: action.payload, cursor: action.cursor, isArea: false, frames: layout.frames(of: range))
            }
        }
        spoilers = layout.spoilers.map(\.rect)
        spoilerInk = layout.spoilerColor.flatMap(Ink.init)
        reveal = layout.onSpoilerReveal
    }
}
#endif
