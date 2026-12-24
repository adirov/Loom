#if LOOM_PORTABLE
import Foundation
import LoomCore

#if canImport(CoreText)
import CoreGraphics

extension LoomCoreTextBackend {
    static func color(_ value: Any?) -> LoomColor? {
        guard let value, CFGetTypeID(value as CFTypeRef) == CGColor.typeID else { return nil }
        return (value as! CGColor)
    }

    static func shaped(_ input: NSAttributedString) -> NSAttributedString {
        let result = NSMutableAttributedString(attributedString: input)
        input.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: input.length)) { value, range, _ in
            guard let color = color(value) else { return }
            result.removeAttribute(.foregroundColor, range: range)
            result.addAttribute(colorKey, value: color, range: range)
        }
        return result
    }

    static func truncation(_ truncation: LoomTextTruncation) -> LoomLineTruncation {
        switch truncation {
        case .end: return .end
        case .middle: return .middle
        case .start: return .start
        }
    }

    static func stacked(_ text: NSAttributedString, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment, truncation: LoomLineTruncation, mode: LoomTextLineMode) -> Shaped? {
        let bounded = min(width, 1_000_000)
        guard let shaped = LoomTypesetter.lines(text, maxWidth: bounded, lineLimit: lineLimit, truncation: truncation, mode: mode, token: { site in
            let index: Int
            switch site {
            case let .attributes(at): index = at
            case let .lastLine(start, breaker): index = min(text.length - 1, breaker.clusterEnd(at: start, width: bounded))
            }
            return LoomTypesetter.line(NSAttributedString(string: "…", attributes: text.attributes(at: index, effectiveRange: nil)))
        }) else { return nil }
        let advance = shaped.lineHeight + shaped.spacing
        let origins = shaped.lines.enumerated().map { index, line in
            CGPoint(x: line.pen(flush: alignment.flush(startsRightToLeft: line.startsRightToLeft), width: shaped.width), y: CGFloat(index) * advance + shaped.lineHeight - shaped.spacing * 2)
        }
        return Shaped(lines: shaped.lines, origins: origins, size: CGSize(width: shaped.width, height: CGFloat(shaped.lines.count) * advance),
                      lineHeight: shaped.lineHeight, truncated: shaped.truncated)
    }
}
#else
extension LoomCoreTextBackend {
    static func color(_ value: Any?) -> LoomColor? { value as? LoomColor }

    static func shaped(_ input: NSAttributedString) -> NSAttributedString { NSAttributedString(attributedString: input) }

    static func truncation(_ truncation: LoomTextTruncation) -> LoomLineTruncation { truncation }

    static func stacked(_ text: NSAttributedString, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment, truncation: LoomLineTruncation, mode: LoomTextLineMode) -> Shaped? {
        LoomStackedLines(LoomTypesetter.clusters(text), maxWidth: width, alignment: alignment, lineLimit: lineLimit, truncation: truncation, mode: mode).map {
            Shaped(lines: $0.lines, origins: $0.origins, size: $0.size, lineHeight: $0.lineHeight, truncated: $0.truncated)
        }
    }
}

extension LoomTypesetter {
    static func line(_ text: NSAttributedString) -> LoomShapedLine { clusters(text).breaker().rest(at: 0) }

    static func clusters(_ text: NSAttributedString) -> LoomClusterText {
        var runs: [LoomClusterText.Run] = []
        let source = text.string as NSString
        var font: LoomFont?
        text.enumerateAttributes(in: NSRange(location: 0, length: text.length)) { fields, range, _ in
            let current = LoomFont.attribute(fields[.font]) ?? font ?? .systemFont(ofSize: 12)
            font = current
            var style = LoomClusterStyle(font: current, color: LoomCoreTextBackend.color(fields[LoomCoreTextBackend.colorKey]), kern: number(fields[.kern]),
                                         strikethrough: number(fields[.strikethroughStyle]) != 0, underline: number(fields[.underlineStyle]) != 0)
            style.attachment = fields[spacerKey].map(number)
            runs.append(.init(source.substring(with: range), style: style))
        }
        return LoomClusterText(runs, shaper: LoomTextShapers.current)
    }

    private static func number(_ value: Any?) -> CGFloat {
        switch value {
        case let value as CGFloat: return value
        case let value as Double: return CGFloat(value)
        case let value as Int: return CGFloat(value)
        case let value as NSNumber: return CGFloat(value.doubleValue)
        default: return 0
        }
    }
}
#endif

extension LoomCoreTextBackend {
    struct Style {
        private var fields: [NSAttributedString.Key: Any]
        private(set) var plain = true

        init(font: LoomFont) { fields = [.font: font] }

        var font: LoomFont? { LoomFont.attribute(fields[.font]) }

        mutating func apply(_ key: TextKey, font: LoomFont) {
            guard key.kern != 0 || key.strike || key.underline else { return }
            plain = false
            if key.kern != 0 { fields[.kern] = Double(key.kern) }
            if key.strike, key.legacyStrike {
                fields[LoomCoreTextBackend.legacyStrikeKey] = LoomLegacyStrike.cap(font)
            } else if key.strike {
                fields[.strikethroughStyle] = 1
            }
            if key.underline { fields[LoomCoreTextBackend.underlineKey] = true }
        }

        mutating func setInk(_ index: Int?, color: LoomColor?) {
            plain = false
            fields[LoomCoreTextBackend.colorKey] = color
            fields[LoomCoreTextBackend.inkKey] = index
        }

        func label(_ text: String) -> Label { Label(storage: NSAttributedString(string: text, attributes: fields)) }

        func text(_ string: String) -> NSMutableAttributedString { NSMutableAttributedString(string: string, attributes: fields) }

        var hidden: [NSAttributedString.Key: Any] {
            var style = self
            style.setInk(nil, color: .clear)
            return style.fields
        }

        var truncationToken: LoomShapedLine {
            var token = fields
            token[LoomCoreTextBackend.truncationTokenKey] = true
            return LoomTypesetter.line(NSAttributedString(string: "…", attributes: token))
        }
    }

    static func truncation(_ key: UInt8) -> LoomLineTruncation { key == 1 ? .middle : key == 2 ? .start : .end }

    static func truncated(_ line: LoomShapedLine, width: CGFloat, _ key: UInt8, token: LoomShapedLine) -> LoomShapedLine? {
        LoomTypesetter.truncated(line, width: width, truncation: truncation(key), token: token)
    }

    static func foregroundColor(_ fields: [NSAttributedString.Key: Any]) -> LoomColor? { color(fields[colorKey]) }

    static func wordRange(_ text: String, at index: Int) -> NSRange {
        let unit = (text as NSString).rangeOfComposedCharacterSequence(at: index)
        guard var word = Range(unit, in: text) else { return unit }
        func kind(_ at: String.Index) -> Int {
            LoomTextEdit.isWord(text, at) ? 1 : text[at].isWhitespace && !text[at].isNewline ? 2 : 0
        }
        let found = kind(word.lowerBound)
        guard found > 2 else { return unit }
        while word.lowerBound > text.startIndex, case let before = text.index(before: word.lowerBound), kind(before) == found { word = before ..< word.upperBound }
        while word.upperBound < text.endIndex, kind(word.upperBound) == found { word = word.lowerBound ..< text.index(after: word.upperBound) }
        return NSRange(word, in: text)
    }

    static func ellipsis(font: LoomFont, color: LoomColor) -> LoomShapedLine { line("…", font: font, ink: color) }
}

extension NSMutableAttributedString {
    func replaceFields(_ fields: [NSAttributedString.Key: Any], _ range: NSRange) { setAttributes(fields, range: range) }
    func useNativeColors() {}
}

extension LoomCoreTextBackend.Label {
    private static let directionChanges = CharacterSet.newlines.union(CharacterSet(charactersIn: "\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}"))

    var startsWithLetter: Bool { string.first?.isLetter == true }
    var containsNewline: Bool { string.rangeOfCharacter(from: .newlines) != nil }
    var isSingleParagraph: Bool { string.rangeOfCharacter(from: Self.directionChanges) == nil }
    var breaker: LoomTypesetter.Breaker { LoomTypesetter.breaker(storage) }

    func tailBreaker(at start: Int) -> LoomTypesetter.Breaker? { nil }

    func matches(_ previous: Self, from start: Int, to end: Int) -> Bool {
        guard start < end, end < length, end < previous.length else { return false }
        let range = NSRange(location: start, length: end - start)
        return storage.attributedSubstring(from: range).isEqual(to: previous.storage.attributedSubstring(from: range))
    }

    func collectInks(_ used: inout Set<Int>, limit: Int) {
        var range = NSRange()
        while NSMaxRange(range) < length {
            if let index = storage.attribute(LoomCoreTextBackend.inkKey, at: NSMaxRange(range), effectiveRange: &range) as? Int, index < limit { used.insert(index) }
        }
    }

    func hidingGlyphs(in ranges: [NSRange]) -> Self {
        guard !ranges.isEmpty else { return self }
        let text = NSMutableAttributedString(attributedString: storage)
        for range in ranges { text.addAttribute(LoomCoreTextBackend.colorKey, value: LoomColor.clear, range: range) }
        return Self(storage: text)
    }

    func removingStrikethrough() -> Self {
        let result = NSMutableAttributedString(attributedString: storage)
        result.removeAttribute(.strikethroughStyle, range: NSRange(location: 0, length: result.length))
        return Self(storage: result)
    }

    var decorationFlags: (strikethrough: Bool, underline: Bool) {
        func marks(_ key: NSAttributedString.Key) -> Bool {
            var range = NSRange()
            while NSMaxRange(range) < length {
                if storage.attribute(key, at: NSMaxRange(range), effectiveRange: &range) != nil { return true }
            }
            return false
        }
        return (marks(.strikethroughStyle), marks(.underlineStyle))
    }
}

extension LoomCoreTextBackend.Label: LoomParagraphText {
    public func lineBreaker(offset: Double) -> LoomLineBreaking { LoomTypesetter.breaker(storage, offset: offset) }

    public func ellipsis(font: LoomFont, color: LoomColor) -> LoomShapedLine { LoomCoreTextBackend.ellipsis(font: font, color: color) }

    public func foregroundColor(at location: Int, effectiveRange: inout NSRange) -> LoomColor? {
        LoomCoreTextBackend.color(storage.attribute(LoomCoreTextBackend.colorKey, at: location, effectiveRange: &effectiveRange))
    }

    public func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void) {
        storage.enumerateAttributes(in: range, options: []) { fields, range, _ in
            body(range, LoomDecorationRun(font: LoomFont.attribute(fields[.font]), color: LoomCoreTextBackend.foregroundColor(fields),
                                          strikethrough: fields[.strikethroughStyle] != nil, underline: fields[.underlineStyle] != nil))
        }
    }
}

extension LoomCoreTextBackend.Label {
    #if canImport(CoreText)
    var paragraphText: Self { self }
    #else
    var paragraphText: LoomClusterText { LoomTypesetter.clusters(storage) }
    #endif
}

extension LoomTypesetter {
    #if canImport(CoreText)
    static func breaker(_ text: NSAttributedString, offset: Double = 0) -> Breaker { Breaker(text, offset: offset) }
    #else
    static func breaker(_ text: NSAttributedString, offset: Double = 0) -> Breaker { clusters(text).breaker() }
    #endif
}
#endif
