#if LOOM_PORTABLE
import Foundation
import LoomCore
#if canImport(CoreText)
import CoreText
#endif

#if canImport(CoreText)
public struct LoomHostTextStyle {
    public let font: LoomFont
    public let color: LoomColor?
    public let kern: CGFloat
    public let strikethrough: Bool
    public let underline: Bool
}

public extension FontSpec {
    init(_ font: LoomFont) {
        let name = font.postScriptName, weight = LoomFontWeight(rawValue: font.weight.rawValue + 0.01)
        let design = ["Rounded": "rounded", "NewYork": "serif"].first { name.contains($0.key) }?.value ?? "default"
        self.init(size: font.pointSize, weight: weight.name, monospaced: font.isMonospaced ? true : nil, digits: font.hasFixedDigits ? true : nil,
                  design: Self.designCode(.string(design)), features: font.openTypeFeatures)
    }
}

private extension LoomFont {
    var settings: [[CFString: Any]] { CTFontCopyFeatureSettings(self) as? [[CFString: Any]] ?? [] }

    var hasFixedDigits: Bool {
        settings.contains { $0[kCTFontFeatureTypeIdentifierKey] as? Int == kNumberSpacingType && $0[kCTFontFeatureSelectorIdentifierKey] as? Int == kMonospacedNumbersSelector }
    }

    var openTypeFeatures: String? {
        let tags = settings.compactMap { ($0[kCTFontOpenTypeFeatureValue] as? Int ?? 0) != 0 ? $0[kCTFontOpenTypeFeatureTag] as? String : nil }
        return tags.isEmpty ? nil : tags.joined(separator: ",")
    }
}
#else
public typealias LoomHostTextStyle = LoomClusterStyle

public extension FontSpec {
    init(_ font: LoomFont) {
        self.init(size: font.pointSize, weight: font.face.weight.name, monospaced: font.face.isMonospaced ? true : nil, digits: font.face.hasFixedDigits ? true : nil,
                  design: Self.designCode(.string(font.face.design)), features: font.face.features.isEmpty ? nil : font.face.features)
        if font.face.name != LoomFontFace.systemName { family = font.face.name }
    }
}
#endif

public struct LoomHostTextPiece {
    public let text: String
    public let range: NSRange
    public let line: Int
    public let style: LoomHostTextStyle
    public let isMark: Bool
    public let isRightToLeft: Bool
    public let frame: CGRect
    public let baseline: CGFloat
}

public enum LoomHostTextStep {
    case fill(CGRect, LoomColor)
    case letters([LoomHostTextPiece])
}

public extension LoomHostTextLayout {
    var steps: [LoomHostTextStep] {
        var steps: [LoomHostTextStep] = []
        plan.walk(fill: { steps.append(.fill($0.rect, $0.color)) }, letters: { steps.append(.letters(pieces(in: $0))) })
        return steps
    }

    var pieces: [LoomHostTextPiece] { pieces(in: 0 ..< plan.lines) }
}

#if canImport(CoreText)
public extension LoomHostTextLayout {
    private func pieces(in shown: Range<Int>) -> [LoomHostTextPiece] {
        shown.flatMap { index -> [LoomHostTextPiece] in
            let origin = origins[index]
            return lines[index].glyphRuns.flatMap { run -> [LoomHostTextPiece] in
                guard let style = Self.style(run.attributes, font: run.font) else { return [] }
                let font = style.font, glyphs = run.glyphs, isMark = run.isToken, end = NSMaxRange(run.characterRange)
                let parts = isMark ? [glyphs[...]] : glyphs.split { glyph in spoilers.contains { NSLocationInRange(glyph.index, $0.range) } }
                return parts.compactMap { part in
                    guard let minX = part.map(\.x).min(), let maxX = part.map({ $0.x + $0.advance }).max(), let first = part.map(\.index).min(), let last = part.map(\.index).max() else { return nil }
                    let next = glyphs.lazy.map(\.index).filter { $0 > last }.min() ?? end, range = NSRange(location: first, length: next - first)
                    guard isMark || next <= string.length else { return nil }
                    return LoomHostTextPiece(text: isMark ? "\u{2026}" : string.substring(with: range), range: range, line: index, style: style, isMark: isMark, isRightToLeft: CTRunGetStatus(run).contains(.rightToLeft),
                                             frame: CGRect(x: origin.x + minX, y: origin.y - font.ascender, width: maxX - minX, height: font.ascender - font.descender), baseline: origin.y)
                }
            }
        }
    }

    var textStyles: [LoomSurfaceTextStyle] {
        lines.flatMap(\.glyphRuns).filter { !$0.isToken }.compactMap { run in
            Self.style(run.attributes, font: run.font).map { LoomSurfaceTextStyle(run.characterRange, font: $0.font, underline: $0.underline, strikethrough: $0.strikethrough) }
        } + links.map { LoomSurfaceTextStyle($0.range, link: $0.target) }
    }

    private static func style(_ attributes: NSDictionary, font: LoomFont?) -> LoomHostTextStyle? {
        guard attributes[LoomTypesetter.spacerKey.rawValue] == nil, let font else { return nil }
        return LoomHostTextStyle(font: font, color: LoomColor.attribute(attributes[LoomCoreTextBackend.colorKey.rawValue]), kern: (attributes[kCTKernAttributeName] as? NSNumber).map { CGFloat($0.doubleValue) } ?? 0,
                                 strikethrough: marks(attributes, [.strikethroughStyle, LoomCoreTextBackend.legacyStrikeKey]), underline: marks(attributes, [.underlineStyle, LoomCoreTextBackend.underlineKey]))
    }

    private static func marks(_ attributes: NSDictionary, _ keys: [NSAttributedString.Key]) -> Bool {
        keys.contains { (attributes[$0.rawValue] as? NSNumber)?.doubleValue ?? 0 != 0 }
    }
}
#else
public extension LoomHostTextLayout {
    private func isBlank(_ glyph: LoomClusterLine.Glyphs) -> Bool {
        !glyph.isToken && NSMaxRange(glyph.range) <= string.length && string.substring(with: glyph.range).allSatisfy(\.isWhitespace)
    }

    private func pieces(in shown: Range<Int>) -> [LoomHostTextPiece] {
        shown.flatMap { index -> [LoomHostTextPiece] in
            let line = lines[index], origin = origins[index]
            var runs: [(first: LoomClusterLine.Glyphs, range: NSRange, minX: CGFloat, maxX: CGFloat)] = []
            for glyph in line.glyphs where glyph.style.attachment == nil && (glyph.isToken || !spoilers.contains { NSLocationInRange(glyph.range.location, $0.range) }) {
                if let last = runs.last, last.first.isToken == glyph.isToken, last.first.isRightToLeft == glyph.isRightToLeft, last.first.style.draws(like: glyph.style),
                   glyph.isRightToLeft ? NSMaxRange(glyph.range) == last.range.location : NSMaxRange(last.range) == glyph.range.location {
                    runs[runs.count - 1] = (last.first, NSUnionRange(last.range, glyph.range), min(last.minX, glyph.x), max(last.maxX, glyph.x + glyph.advance))
                } else if !glyph.isRightToLeft || !isBlank(glyph) {
                    runs.append((glyph, glyph.range, glyph.x, glyph.x + glyph.advance))
                }
            }
            return runs.compactMap { run in
                let ascent = run.first.style.font.ascender, descent = -run.first.style.font.descender
                guard run.first.isToken || NSMaxRange(run.range) <= string.length else { return nil }
                return LoomHostTextPiece(text: run.first.isToken ? "\u{2026}" : string.substring(with: run.range), range: run.range, line: index, style: run.first.style, isMark: run.first.isToken, isRightToLeft: run.first.isRightToLeft,
                                         frame: CGRect(x: origin.x + run.minX, y: origin.y - ascent, width: run.maxX - run.minX, height: ascent + descent), baseline: origin.y)
            }
        }
    }

    var textStyles: [LoomSurfaceTextStyle] {
        lines.flatMap(\.glyphs).filter { !$0.isToken }.map { LoomSurfaceTextStyle($0.range, font: $0.style.font, underline: $0.style.underline, strikethrough: $0.style.strikethrough) }
            + links.map { LoomSurfaceTextStyle($0.range, link: $0.target) }
    }
}

private extension LoomClusterStyle {
    func draws(like other: Self) -> Bool {
        font == other.font && color == other.color && kern == other.kern && strikethrough == other.strikethrough && underline == other.underline
    }
}
#endif

public extension LoomHostTextLayout {
    func character(at point: CGPoint) -> (nearest: Int, under: Int, isInside: Bool) {
        guard let index = lines.indices.first(where: { point.y <= origins[$0].y + lines[$0].metrics.descent }) ?? lines.indices.last else { return (0, 0, false) }
        let line = lines[index], origin = origins[index], x = point.x - origin.x, metrics = line.metrics
        let nearest = max(0, line.character(at: CGPoint(x: x, y: 0)))
        let under = line.glyphIndex(at: x)
        return (nearest, under ?? nearest, under != nil && point.y >= origin.y - metrics.ascent && point.y <= origin.y + metrics.descent)
    }

    func frames(of range: NSRange) -> [CGRect] {
        var frames: [CGRect] = []
        for (line, origin) in zip(lines, origins) where NSIntersectionRange(line.characterRange, range).length > 0 {
            let metrics = line.metrics
            func append(_ start: CGFloat, _ end: CGFloat) {
                frames.append(CGRect(x: origin.x + start, y: origin.y - metrics.ascent, width: end - start, height: metrics.ascent + metrics.descent))
            }
            if line.mixesDirections {
                let runs = line.directionRuns.map { run in
                    let part = NSIntersectionRange(range, run.range)
                    guard !run.isToken, part.length > 0, part != run.range else { return run }
                    return LoomLineRun(range: part, extent: line.glyphExtent(of: part), isRightToLeft: run.isRightToLeft)
                }
                for span in line.runSpans(range, skipsTokens: true, in: runs) { append(span.lowerBound, span.upperBound) }
            } else if let extent = line.glyphExtent(of: range) {
                append(extent.minX, extent.maxX)
            }
        }
        return frames
    }
}
#endif
