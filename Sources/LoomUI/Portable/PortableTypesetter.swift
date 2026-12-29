import Foundation
import LoomCore

#if LOOM_PORTABLE
#if canImport(CoreText)
extension LoomCoreTextBackend {
    static func shaped(_ input: NSAttributedString) -> NSAttributedString {
        let result = NSMutableAttributedString(attributedString: input)
        input.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: input.length)) { value, range, _ in
            guard let color = LoomColor.attribute(value) else { return }
            result.removeAttribute(.foregroundColor, range: range)
            result.addAttribute(colorKey, value: color, range: range)
        }
        return result
    }
}
#else
extension LoomCoreTextBackend {
    static func shaped(_ input: NSAttributedString) -> NSAttributedString { input }

    static func stacked(_ text: NSAttributedString, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment, truncation: LoomLineTruncation, mode: LoomTextLineMode, wrapsBeforeTruncating: Bool = false, alignsToSystemBaseline: Bool = true) -> Shaped? {
        stacked(LoomSpanStorage(text), width: width, lineLimit: lineLimit, alignment: alignment, truncation: truncation, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating, alignsToSystemBaseline: alignsToSystemBaseline)
    }
}

extension LoomTypesetter {
    static func line(_ text: NSAttributedString) -> LoomShapedLine { line(LoomSpanStorage(text)) }
    static func line(_ text: LoomSpanStorage) -> LoomShapedLine { clusters(text).breaker().rest(at: 0) }
    static func breaker(_ text: LoomSpanStorage) -> Breaker { clusters(text).breaker() }
    static func breaker(_ text: NSAttributedString, offset: Double = 0) -> Breaker { clusters(text).breaker() }

    static func clusters(_ text: NSAttributedString) -> LoomClusterText { clusters(LoomSpanStorage(text)) }

    static func clusters(_ text: LoomSpanStorage) -> LoomClusterText {
        var runs: [LoomClusterText.Run] = []
        let source = text.string as NSString
        var font: LoomFont?
        text.enumerate { fields, range in
            let current = LoomFont.attribute(fields[.font]) ?? font ?? .systemFont(ofSize: 12)
            font = current
            var style = LoomClusterStyle(font: current, color: LoomColor.attribute(fields[LoomCoreTextBackend.colorKey]), kern: number(fields[.kern]),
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

#endif

extension LoomCoreTextBackend {
    struct Style {
        private var fields: [NSAttributedString.Key: Any]
        private(set) var plain = true

        init(font: LoomFont) {
            fields = [.font: font]
            #if !LOOM_PORTABLE
            fields[LoomCoreTextBackend.fromContextKey] = true
            #endif
        }

        var font: LoomFont? { LoomFont.attribute(fields[.font]) }

        mutating func apply(_ key: TextKey, font: LoomFont) {
            guard key.kern != 0 || key.strike || key.underline else { return }
            plain = false
            LoomCoreTextBackend.applyDecorations(key, font: font) { fields[$0] = $1 }
        }

        mutating func setInk(_ index: Int?, color: LoomColor?) {
            plain = false
            #if !LOOM_PORTABLE
            fields.removeValue(forKey: LoomCoreTextBackend.fromContextKey)
            #endif
            fields[LoomCoreTextBackend.colorKey] = color
            fields[LoomCoreTextBackend.inkKey] = index
        }

        func label(_ text: String) -> Label {
            Label(source: LoomSpanStorage(string: text, attributes: fields))
        }

        func text(_ string: String) -> NSMutableAttributedString { NSMutableAttributedString(string: string, attributes: fields) }

        var hidden: [NSAttributedString.Key: Any] {
            var style = self
            style.setInk(nil, color: .clear)
            return style.fields
        }

        var truncationToken: LoomShapedLine {
            var token = fields
            token[LoomCoreTextBackend.truncationTokenKey] = true
            return LoomTypesetter.line(LoomSpanStorage(string: "…", attributes: token))
        }
    }
}

extension NSMutableAttributedString {
    func replaceFields(_ fields: [NSAttributedString.Key: Any], _ range: NSRange) { setAttributes(fields, range: range) }
}

#if LOOM_PORTABLE
extension LoomCoreTextBackend {
    static func foregroundColor(_ fields: [NSAttributedString.Key: Any]) -> LoomColor? { LoomColor.attribute(fields[colorKey]) }

    static func wordRange(_ text: String, at index: Int) -> NSRange {
        let text = text as NSString, unit = text.rangeOfComposedCharacterSequence(at: index), paragraph = text.paragraphRange(for: unit)
        guard let word = LoomTextEdit(text.substring(with: paragraph)).doubleClicked(at: index - paragraph.location) else { return unit }
        return NSUnionRange(unit, NSRange(location: paragraph.location + word.lowerBound, length: word.count))
    }
}

extension NSMutableAttributedString {
    func applyForeground(_ color: LoomColor, in range: NSRange) {
        addAttribute(LoomCoreTextBackend.colorKey, value: color, range: range)
    }

    func useNativeColors() {}
}

extension LoomCoreTextBackend.Label {
    var containsNewline: Bool { string.rangeOfCharacter(from: .newlines) != nil }
    var isSingleParagraph: Bool { string.rangeOfCharacter(from: Self.paragraphChanges) == nil }
    var keepsDirection: Bool { string.rangeOfCharacter(from: Self.directionChanges) == nil }

    func tailBreaker(at start: Int, paragraphStart: (Int) -> Int) -> LoomTypesetter.Breaker? { nil }

    func matches(_ previous: Self, from start: Int, to end: Int) -> Bool {
        guard start < end, end < length, end < previous.length else { return false }
        let range = NSRange(location: start, length: end - start)
        return storage.attributedSubstring(from: range).isEqual(to: previous.storage.attributedSubstring(from: range))
    }
}
#endif

extension LoomCoreTextBackend.Label {
    func collectInks(_ used: inout Set<Int>, limit: Int) {
        var range = NSRange()
        while NSMaxRange(range) < length {
            if let index = source.attribute(LoomCoreTextBackend.inkKey, at: NSMaxRange(range), effectiveRange: &range) as? Int, index < limit { used.insert(index) }
        }
    }

    var decorationFlags: (strikethrough: Bool, underline: Bool) {
        func marks(_ key: NSAttributedString.Key) -> Bool {
            #if !LOOM_PORTABLE || canImport(CoreText)
            var range = NSRange()
            while NSMaxRange(range) < length {
                if storage.attribute(key, at: NSMaxRange(range), effectiveRange: &range) != nil { return true }
            }
            return false
            #else
            return source.spans.contains { $0.fields[key] != nil }
            #endif
        }
        return (marks(.strikethroughStyle), marks(.underlineStyle))
    }
}
