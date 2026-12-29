import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomTextShapers {
    private static let lock = NSLock()
    private static let estimated = LoomEstimatedTextShaper()
    private static var installed: LoomTextShaper?
    private static var changes = 0

    package static var revision: Int { lock.withLock { changes } }

    public static var current: LoomTextShaper {
        get { lock.withLock { installed } ?? estimated }
        set {
            lock.withLock {
                installed = newValue
                changes += 1
            }
        }
    }

    public static func reset() {
        lock.withLock {
            installed = nil
            changes += 1
        }
    }
}

public final class LoomEstimatedTextShaper: LoomTextShaper {
    public init() {}

    public func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        var location = 0
        return text.map { character in
            let range = NSRange(location: location, length: character.utf16.count)
            location += range.length
            return LoomGlyphCluster(range: range, advance: Self.advance(character, font: style.font) + style.kern)
        }
    }

    static func readingParts(of text: String) -> [LoomReadingPart] {
        guard LoomTextDirection.containsRightToLeft(text) else { return [] }
        var parts: [LoomReadingPart] = [], end = 0
        for line in text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline) {
            let paragraph = LoomTextDirection.startsRightToLeft(String(line)) ? 1 : 0
            for character in line + text[line.endIndex...].prefix(1) {
                end += character.utf16.count
                parts.append(LoomReadingPart(end: end, level: isRightToLeft(character) ? 1 : character.isWhitespace ? paragraph : paragraph * 2, paragraph: paragraph))
            }
        }
        return parts
    }

    private static func advance(_ character: Character, font: LoomFont) -> CGFloat {
        guard let scalar = character.unicodeScalars.first, !character.isNewline else { return 0 }
        if scalar.properties.isDefaultIgnorableCodePoint, character.unicodeScalars.allSatisfy(\.properties.isDefaultIgnorableCodePoint) { return 0 }
        if scalar.properties.isEmojiPresentation || isWide(scalar.value) { return font.pointSize }
        if font.isMonospaced { return font.pointSize * 0.62 }
        if character.isWhitespace { return font.pointSize * 0.28 }
        if character.isUppercase { return font.pointSize * 0.68 }
        return font.pointSize * ("ijlt.,:;'|!".contains(character) ? 0.29 : 0.56)
    }

    private static func isWide(_ scalar: UInt32) -> Bool {
        (0x1100...0x115F).contains(scalar) || (0x2E80...0xA4CF).contains(scalar) || (0xAC00...0xD7A3).contains(scalar)
            || (0xF900...0xFAFF).contains(scalar) || (0xFF00...0xFF60).contains(scalar) || (0x20000...0x3FFFD).contains(scalar)
    }

    private static func isRightToLeft(_ character: Character) -> Bool {
        guard let scalar = character.unicodeScalars.first?.value else { return false }
        return (0x0590...0x08FF).contains(scalar) || (0xFB1D...0xFDFF).contains(scalar) || (0xFE70...0xFEFF).contains(scalar)
    }
}

public struct LoomStackedLines {
    public let lines: [LoomClusterLine]
    public let origins: [CGPoint]
    public let size: CGSize
    public let lineHeight: CGFloat
    public let truncated: Bool

    package struct Stacked<Line> {
        package let lines: [Line]
        package let width: CGFloat
        package let lineHeight: CGFloat
        package let spacing: CGFloat
        package let truncated: Bool
    }

    package static func stack<Breaker: LoomFlowBreaking>(
        _ breaker: Breaker, text: NSString, font: LoomFont, maxWidth: CGFloat, lineLimit: Int?,
        mode: LoomTextLineMode, wrapsBeforeTruncating: Bool, exact: Bool = false,
        singleLine: () -> Breaker.Line,
        token: (_ at: Int) -> Breaker.Line,
        cut: (_ line: Breaker.Line, _ width: CGFloat, _ mark: Breaker.Line) -> Breaker.Line?,
        last: (_ start: Int) -> (line: Breaker.Line, truncated: Bool)
    ) -> Stacked<Breaker.Line>? where Breaker.Line: LoomLineGeometry {
        guard breaker.length > 0, maxWidth.isFinite, maxWidth > 0 else { return nil }
        let height = LoomTextBaseline.lineHeight(font), spacing = LoomTextBaseline.spacing(lineHeight: height)
        var lines: [Breaker.Line] = [], truncated = false, start = 0
        let stack = LoomLabelStack(limit: lineLimit ?? 0, mode: mode.rawValue, wraps: wrapsBeforeTruncating)
        while start < breaker.length {
            func step(_ count: Int) -> UInt32 { loom_label_step(stack, lines.count + 1, breaker.length - start, count) }
            var count = 0, action = step(-1)
            if action == LOOM_LABEL_MEASURE {
                count = max(0, breaker.suggestedCount(at: start, width: maxWidth))
                action = step(count)
                if action == LOOM_LABEL_COMPOSED {
                    count = text.rangeOfComposedCharacterSequence(at: start).length
                    action = step(count)
                }
            }
            switch action {
            case LOOM_LABEL_WHOLE:
                let line = singleLine()
                truncated = line.flowWidth > maxWidth
                if truncated {
                    let mark = token(0)
                    lines.append(cut(line, maxWidth, mark) ?? mark)
                } else {
                    lines.append(line)
                }
            case LOOM_LABEL_LAST:
                let result = last(start)
                lines.append(result.line)
                truncated = result.truncated
            case LOOM_LABEL_FIT:
                let rest = breaker.rest(at: start), mark = token(start + count - 1)
                var result = rest, limit = Double(maxWidth), attempt = 0
                while true {
                    limit = loom_label_cut_width(Double(maxWidth), limit, Double(result.metrics.width), attempt)
                    guard limit > 0 else { break }
                    guard let narrower = cut(rest, CGFloat(limit), mark) else {
                        if attempt == 0 { return nil }
                        break
                    }
                    result = narrower
                    attempt += 1
                }
                lines.append(result)
                truncated = true
            case LOOM_LABEL_WRAP:
                lines.append(breaker.line(at: start, count: count))
                start += count
                continue
            default: break
            }
            break
        }
        guard !lines.isEmpty else { return nil }
        let width = lines.reduce(0) { max($0, exact ? $1.flowWidth : ceil($1.flowWidth)) }
        return Stacked(lines: lines, width: width, lineHeight: height, spacing: spacing, truncated: truncated)
    }

    public init?(_ text: LoomClusterText, maxWidth: CGFloat, alignment: LoomTextAlignment = .leading, lineLimit: Int? = nil,
                 truncation: LoomTextTruncation = .end, mode: LoomTextLineMode = .standard, wrapsBeforeTruncating: Bool = false,
                 alignsToSystemBaseline: Bool = true) {
        guard let font = text.firstFont else { return nil }
        let breaker = text.breaker(), string = text.string as NSString
        func ellipsis(at index: Int, styled: Bool) -> LoomClusterLine {
            var range = NSRange()
            let style = text.style(at: index, effectiveRange: &range)
            if styled, let style { return text.mark("…", style: style) }
            return text.mark("…", font: mode == .standard ? font : style?.font ?? font, color: style?.color ?? .black)
        }
        guard let stacked = Self.stack(
            breaker, text: string, font: font, maxWidth: maxWidth, lineLimit: lineLimit, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating,
            singleLine: { breaker.rest(at: 0) },
            token: { ellipsis(at: $0, styled: true) },
            cut: { $0.cut(to: $1, truncation: truncation, mark: $2) },
            last: { start in
                let count = LoomTypesetter.lineBreakLength(breaker.suggestedCount(at: start, width: maxWidth), in: string, at: start)
                let last = breaker.lastLine(at: start, count: count, width: maxWidth, truncation: truncation) {
                    ellipsis(at: min(text.length - 1, breaker.clusterEnd(at: start, width: maxWidth)), styled: false)
                }
                return (last.line, last.line !== last.source)
            }
        ) else { return nil }
        var width = stacked.width
        if mode != .singleLine, width > 0 {
            width = breaker.size(width, width: maxWidth, keeping: stacked.lines.filter { $0.cut == nil }.map { line in
                (line.characterRange, 0, breaker.widths(keeping: [line.characterRange], at: maxWidth).map { min(maxWidth, ceil($0.lowerBound)) })
            })
        }
        lines = stacked.lines
        truncated = stacked.truncated
        lineHeight = stacked.lineHeight
        (size, origins) = Self.placement(lines, width: width, height: lineHeight, spacing: stacked.spacing, font: font,
                                         alignment: alignment, mode: mode, lineLimit: lineLimit, wraps: wrapsBeforeTruncating,
                                         alignsToSystemBaseline: alignsToSystemBaseline)
    }

    package static func placement<Line: LoomLineGeometry>(
        _ lines: [Line], width: CGFloat, height: CGFloat, spacing: CGFloat, font: LoomFont,
        alignment: LoomTextAlignment, mode: LoomTextLineMode, lineLimit: Int?, wraps: Bool, alignsToSystemBaseline: Bool
    ) -> (CGSize, [CGPoint]) {
        let stack = LoomLabelStack(limit: lineLimit ?? 0, mode: mode.rawValue, wraps: wraps)
        let lift = mode != .compact && alignsToSystemBaseline ? LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing) : 0
        let grid = loom_label_placement(stack, lines.count, alignment.rawValue, Double(height), Double(spacing), Double(lift))
        let origins = lines.enumerated().map { index, line in
            let rtl = grid.ltr != grid.rtl && (index + 1 == grid.containsAt ? line.containsRightToLeft : line.startsRightToLeft)
            let flush = CGFloat(rtl ? grid.rtl : grid.ltr)
            let x = grid.skipLeading && flush == 0 ? 0 : line.pen(flush: flush, width: width)
            return CGPoint(x: x, y: CGFloat(Double(index) * grid.advance + grid.first))
        }
        return (CGSize(width: width, height: CGFloat(grid.height)), origins)
    }
}
