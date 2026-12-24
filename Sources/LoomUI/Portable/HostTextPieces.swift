#if LOOM_PORTABLE && !canImport(CoreText)
import Foundation
import LoomCore

extension LoomFontWeight {
    var name: String {
        let names: [(LoomFontWeight, String)] = [(.black, "black"), (.heavy, "heavy"), (.bold, "bold"), (.semibold, "semibold"), (.medium, "medium"), (.regular, "regular"),
                                                 (.light, "light"), (.thin, "thin")]
        return names.first { self >= $0.0 }?.1 ?? "ultraLight"
    }
}

public extension FontSpec {
    init(_ font: LoomFont) {
        self.init(size: font.pointSize, weight: font.face.weight.name, monospaced: font.face.isMonospaced ? true : nil, digits: font.face.hasFixedDigits ? true : nil,
                  design: UInt8(Self.designNames.firstIndex(of: font.face.design) ?? 0), features: font.face.features.isEmpty ? nil : font.face.features)
    }
}

public struct LoomHostTextPiece {
    public let text: String
    public let range: NSRange
    public let style: LoomClusterStyle
    public let isMark: Bool
    public let frame: CGRect
    public let baseline: CGFloat
}

public extension LoomHostTextLayout {
    var pieces: [LoomHostTextPiece] {
        zip(lines, origins).flatMap { line, origin -> [LoomHostTextPiece] in
            var runs: [(first: LoomClusterLine.Glyphs, range: NSRange, minX: CGFloat, maxX: CGFloat)] = []
            for glyph in line.glyphs where glyph.style.attachment == nil && (glyph.isToken || !spoilers.contains { NSLocationInRange(glyph.range.location, $0.range) }) {
                if let last = runs.last, last.first.isToken == glyph.isToken, last.first.isRightToLeft == glyph.isRightToLeft, last.first.style.draws(like: glyph.style),
                   glyph.isRightToLeft ? NSMaxRange(glyph.range) == last.range.location : NSMaxRange(last.range) == glyph.range.location {
                    runs[runs.count - 1] = (last.first, NSUnionRange(last.range, glyph.range), min(last.minX, glyph.x), max(last.maxX, glyph.x + glyph.advance))
                } else {
                    runs.append((glyph, glyph.range, glyph.x, glyph.x + glyph.advance))
                }
            }
            return runs.compactMap { run in
                let ascent = run.first.style.font.ascender, descent = -run.first.style.font.descender
                guard run.first.isToken || NSMaxRange(run.range) <= string.length else { return nil }
                return LoomHostTextPiece(text: run.first.isToken ? "\u{2026}" : string.substring(with: run.range), range: run.range, style: run.first.style, isMark: run.first.isToken,
                                         frame: CGRect(x: origin.x + run.minX, y: origin.y - ascent, width: run.maxX - run.minX, height: ascent + descent), baseline: origin.y)
            }
        }
    }

    var textStyles: [LoomSurfaceTextStyle] {
        lines.flatMap(\.glyphs).filter { !$0.isToken }.map { LoomSurfaceTextStyle($0.range, font: $0.style.font, underline: $0.style.underline, strikethrough: $0.style.strikethrough) }
            + links.map { LoomSurfaceTextStyle($0.range, link: $0.target) }
    }

    func character(at point: CGPoint) -> (nearest: Int, under: Int, isInside: Bool) {
        guard let index = lines.indices.first(where: { point.y <= origins[$0].y + lines[$0].metrics.descent }) ?? lines.indices.last else { return (0, 0, false) }
        let line = lines[index], origin = origins[index], x = point.x - origin.x
        let nearest = line.character(at: CGPoint(x: x, y: 0))
        let glyph = line.glyphs.first { !$0.isToken && x >= $0.x && x < $0.x + $0.advance }
        return (nearest, glyph?.range.location ?? nearest, glyph != nil && point.y >= origin.y - line.metrics.ascent && point.y <= origin.y + line.metrics.descent)
    }

    func frames(of range: NSRange) -> [CGRect] {
        zip(lines, origins).compactMap { line, origin in
            guard NSIntersectionRange(line.characterRange, range).length > 0, let extent = line.glyphExtent(of: range) else { return nil }
            let metrics = line.metrics
            return CGRect(x: origin.x + extent.minX, y: origin.y - metrics.ascent, width: extent.maxX - extent.minX, height: metrics.ascent + metrics.descent)
        }
    }
}

private extension LoomClusterStyle {
    func draws(like other: Self) -> Bool {
        font == other.font && color == other.color && kern == other.kern && strikethrough == other.strikethrough && underline == other.underline
    }
}
#endif
