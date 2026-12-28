import Foundation
import LoomCore

extension LoomGlyphInk {
    func bounds(_ line: LoomShapedLine, into b: inout Bounds) -> Bool {
        for run in line.glyphRuns where run.glyphCount > 0 {
            guard let font = run.font, !font.hasColorGlyphs else { return false }
            include(font: font, count: run.glyphCount, into: &b, read: run.read, boundsOf: font.bounds)
        }
        return true
    }
}

extension LoomEmbeddedText {
    static func inkBounds(lines: [LoomShapedLine], origins: [CGPoint]) -> CGRect {
        var out = CGRect.null
        for (line, origin) in zip(lines, origins) {
            for run in line.glyphRuns {
                let bounds = run.imageBounds
                if !bounds.isEmpty { out = out.union(CGRect(x: origin.x + bounds.minX, y: origin.y - bounds.maxY, width: bounds.width, height: bounds.height)) }
            }
        }
        return out
    }
}

extension TextBox {
    func planInk() -> CGRect? { backgrounds.isEmpty ? ink() : nil }

    func ink() -> CGRect? {
        guard key.host != nil || (images.isEmpty && spoilers.isEmpty && quotes.isEmpty && backgrounds.allSatisfy { $0.shape == .plain }) else { return nil }
        if let cached = Self.inkLock.withLock({ cachedInk }) { return cached }
        guard let ink = measureInk() else { return nil }
        Self.inkLock.withLock { cachedInk = ink }
        return ink
    }

    private func measureInk() -> CGRect? {
        if let piece { return pieceInk(piece) }
        if key.host != nil {
            var out = hostGlyphInk ?? LoomEmbeddedText.inkBounds(lines: lines, origins: origins)
            for fill in backgroundFills where !fill.rect.isEmpty { out = out.union(fill.rect) }
            for fill in fills where !fill.rect.isEmpty { out = out.union(fill.rect) }
            for line in hostLineFills {
                for fill in line where !fill.rect.isEmpty { out = out.union(fill.rect) }
            }
            if let bounds = hostDecoration?.bounds, !bounds.isEmpty { out = out.union(bounds) }
            return out.isNull ? .zero : out
        }
        var out: CGRect
        if let glyph = Self.inkLock.withLock({ cachedGlyphInk }) {
            out = glyph == .zero ? .null : glyph
        } else {
            let decorated = key.underline || key.strike || !key.spans.isNull || key.markdown == LoomRichMarkdown.mode
            out = CGRect.null
            for (line, o) in zip(lines, origins) {
                var b = (minX: CGFloat.infinity, minY: CGFloat.infinity, maxX: -CGFloat.infinity, maxY: -CGFloat.infinity)
                guard LoomGlyphInk.shared.bounds(line, into: &b) else { return nil }
                if decorated {
                    let t = line.typographicBounds
                    b = (min(b.minX, t.minX), min(b.minY, t.minY), max(b.maxX, t.maxX), max(b.maxY, t.maxY))
                }
                guard b.maxX > b.minX, b.maxY > b.minY else { continue }
                out = out.union(CGRect(x: o.x + b.minX, y: o.y - b.maxY, width: b.maxX - b.minX, height: b.maxY - b.minY))
            }
            let glyph = out.isNull ? .zero : out
            Self.inkLock.withLock { cachedGlyphInk = glyph }
        }
        if !backgrounds.isEmpty {
            for case let (.rounded(rect, _), _) in backgroundFigures() where !rect.isEmpty {
                out = out.union(rect)
            }
        }
        return out.isNull ? .zero : out
    }

    func inkSpan(_ line: LoomShapedLine, at origin: CGPoint) -> (top: CGFloat, bottom: CGFloat) {
        var ink = (minX: CGFloat.infinity, minY: CGFloat.infinity, maxX: -CGFloat.infinity, maxY: -CGFloat.infinity)
        guard LoomGlyphInk.shared.bounds(line, into: &ink) else {
            let bounds = LoomEmbeddedText.inkBounds(lines: [line], origins: [origin])
            return bounds.isNull ? (origin.y, origin.y) : (bounds.minY - CGFloat(TextBox.inkPad), bounds.maxY + CGFloat(TextBox.inkPad))
        }
        let typographic = line.typographicBounds
        return (origin.y - max(ink.maxY, typographic.maxY) - CGFloat(TextBox.inkPad), origin.y - min(ink.minY, typographic.minY) + CGFloat(TextBox.inkPad))
    }

    func selectionPath(_ range: NSRange) -> CGPath? {
        let rects = selectionRects(range)
        guard let height = rects.map(\.height).min() else { return nil }
        guard usesRectangularSelection else { return LoomSelectionShape.path(rects, radius: LoomSelectionShape.radius(lineHeight: height)) }
        let path = CGMutablePath()
        path.addRects(rects.map(\.standardized))
        return path
    }

    func underlines(_ line: LoomShapedLine) -> [(minX: CGFloat, maxX: CGFloat, attributes: NSDictionary, slabs: [TextPieceSlab]?)] {
        zip(line.glyphRuns, line.directionRuns).compactMap { run, place in
            let attributes = run.attributes
            guard attributes[LoomCoreTextBackend.underlineKey.rawValue as NSString] != nil, let extent = place.extent else { return nil }
            let slabs = piece.map { piece -> [TextPieceSlab] in
                if attributes[LoomCoreTextBackend.truncationTokenKey.rawValue as NSString] != nil {
                    return piece.holdsToken ? [.whole] : []
                }
                return piece.slabs(of: run)
            }
            return (floor(extent.minX), ceil(extent.maxX), attributes, slabs)
        }
    }

    func pieceInk(_ range: TextPieceRange) -> CGRect {
        var out = CGRect.null
        for (line, o) in zip(lines, origins) {
            for run in line.glyphRuns {
                let slabs = run.isRightToLeft ? range.slabs(of: run) : nil
                let parts = slabs == nil ? range.parts(of: run) : [run.glyphs.indices]
                guard !(slabs?.isEmpty ?? parts.isEmpty) else { continue }
                let ink = run.ink(of: parts)
                guard !ink.isNull else { continue }
                if let slabs {
                    for slab in slabs {
                        let minX = max(ink.minX, slab.minX) - 1, maxX = min(ink.maxX, slab.maxX) + 1
                        guard maxX > minX else { continue }
                        out = out.union(CGRect(x: o.x + minX, y: o.y - ink.maxY, width: maxX - minX, height: ink.height))
                    }
                } else {
                    out = out.union(CGRect(x: o.x + ink.minX, y: o.y - ink.maxY, width: ink.width, height: ink.height))
                }
            }
        }
        if underlined {
            for (line, o) in zip(lines, origins) {
                for underline in underlines(line) {
                    for slab in underline.slabs ?? [] {
                        let minX = max(underline.minX, slab.minX), maxX = min(underline.maxX, slab.maxX)
                        guard maxX > minX else { continue }
                        out = out.union(CGRect(x: o.x + minX, y: o.y + 1, width: maxX - minX, height: 1))
                    }
                }
            }
        }
        return out.isNull ? .zero : out
    }
}
