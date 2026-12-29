import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

enum LoomTextInk {
    static let singleLine = 1

    #if !LOOM_PORTABLE
    static func value(_ color: LoomColor) -> Any { LoomNativeTextInk.value(color) }
    #else
    static func value(_ color: LoomColor) -> Any { color }
    #endif
}

extension LoomCoreTextBackend {
    public struct NativeFaces: Hashable {
        public let bold: LoomFont
        public let italic: LoomFont
        public let boldItalic: LoomFont
        public let mono: LoomFont
        public let inks: [String: LoomColor]
        public let named: [String: LoomFont]

        public init(bold: LoomFont, italic: LoomFont, boldItalic: LoomFont, mono: LoomFont, inks: [String: LoomColor] = [:], named: [String: LoomFont] = [:]) {
            self.bold = bold
            self.italic = italic
            self.boldItalic = boldItalic
            self.mono = mono
            self.inks = inks
            self.named = named
        }

        func ink(_ color: ColorRef?) -> LoomColor? {
            guard case let .token(name)? = color else { return nil }
            return inks[name]
        }

        func face(for run: LoomRun) -> LoomFont? {
            if let name = run.fontName, let face = named[name] { return face }
            if run.mono || run.code { return mono }
            if run.weight != nil { return run.italic ? boldItalic : bold }
            return run.italic ? italic : nil
        }
    }
}

#if LOOM_PORTABLE && !canImport(CoreText)
final class LoomSpanSnapshot {
    let source: LoomSpanStorage
    private let lock = NSLock()
    private var cached: NSAttributedString?

    init(_ source: LoomSpanStorage) { self.source = source }

    init(storage: NSAttributedString) {
        source = LoomSpanStorage(storage)
        if !(storage is NSMutableAttributedString) { cached = storage }
    }

    var bridged: NSAttributedString {
        lock.withLock {
            if let cached { return cached }
            let text = source.bridged
            cached = text
            return text
        }
    }
}

struct LoomSpanStorage: Equatable {
    typealias Fields = [NSAttributedString.Key: Any]
    let string: String
    let length: Int
    fileprivate(set) var spans: [(start: Int, fields: Fields)] = []

    init(string: String, attributes: Fields? = nil) {
        self.string = string
        length = string.utf16.count
        if let attributes, length > 0 { spans = [(0, attributes)] }
    }

    init(parts: [(String, Fields)]) {
        self.init(string: parts.map(\.0).joined())
        var start = 0
        for (text, fields) in parts where !text.isEmpty {
            spans.append((start, fields))
            start += text.utf16.count
        }
    }

    init(_ input: NSAttributedString) {
        string = input.string
        length = input.length
        input.enumerateAttributes(in: NSRange(location: 0, length: length)) { fields, range, _ in
            spans.append((range.location, fields))
        }
    }

    func attribute(_ key: NSAttributedString.Key, at index: Int, effectiveRange: NSRangePointer?) -> Any? {
        guard let i = spans.lastIndex(where: { $0.start <= index }) else { return nil }
        let end = i + 1 < spans.count ? spans[i + 1].start : length
        effectiveRange?.pointee = NSRange(location: spans[i].start, length: end - spans[i].start)
        return spans[i].fields[key]
    }

    mutating func removeStrike() {
        for i in spans.indices { spans[i].fields.removeValue(forKey: .strikethroughStyle) }
    }

    private static func matches(_ a: Fields, _ b: Fields) -> Bool {
        a.count == b.count && a.allSatisfy { key, value in
            guard let other = b[key] else { return false }
            if let value = value as? LoomAttributeValue, let other = other as? LoomAttributeValue { return other.isEqual(value) }
            return ([key: value] as NSDictionary).isEqual([key: other] as NSDictionary)
        }
    }

    private func endOfRun(_ i: inout Int) -> Int {
        let fields = spans[i].fields
        i += 1
        while i < spans.count && Self.matches(fields, spans[i].fields) { i += 1 }
        return i < spans.count ? spans[i].start : length
    }

    static func == (a: Self, b: Self) -> Bool {
        guard a.string.utf16.elementsEqual(b.string.utf16) else { return false }
        var i = 0, j = 0
        while i < a.spans.count && j < b.spans.count {
            guard matches(a.spans[i].fields, b.spans[j].fields), a.endOfRun(&i) == b.endOfRun(&j) else { return false }
        }
        return i == a.spans.count && j == b.spans.count
    }

    func enumerate(_ body: (Fields, NSRange) -> Void) {
        var i = 0
        while i < spans.count {
            let span = spans[i]
            let end = endOfRun(&i)
            body(span.fields, NSRange(location: span.start, length: end - span.start))
        }
    }

    var bridged: NSAttributedString {
        let result = NSMutableAttributedString(string: string)
        enumerate { result.setAttributes($0, range: $1) }
        return result
    }
}
#else
typealias LoomSpanStorage = NSAttributedString
typealias LoomSpanSnapshot = NSAttributedString
#endif

enum LoomSpanShaper {
    struct Attributed {
        let source: LoomSpanStorage
        #if LOOM_PORTABLE && !canImport(CoreText)
        var text: NSAttributedString { source.bridged }
        #else
        var text: NSAttributedString { source }
        #endif
        let links: [(range: NSRange, target: String)]
        let emojis: [(range: NSRange, id: String)]
    }

    static func supports(_ run: LoomRun, native: Bool, allowsQuotes: Bool) -> Bool {
        run.background == nil && run.image == nil && (allowsQuotes || run.quote == nil) && (native || !run.spoiler) && (native || !run.underline) && !run.badge && !run.block
    }

    private static func plan(_ length: Int, _ marks: [LoomSpanFields]) -> ArraySlice<LoomSpanFields> {
        var spans = Array(repeating: LoomSpanFields(), count: 2 * marks.count + 1)
        let count = loom_span_plan(length, marks, marks.count, &spans, spans.count)
        return spans.prefix(count)
    }

    static func hiding(_ ranges: [NSRange], in source: LoomSpanStorage) -> LoomSpanStorage {
        var marks = ranges.map { LoomSpanFields(start: $0.location, length: $0.length, base: 0, font: 0, kern: 0, ink: 1, strike: 0, underline: 0) }
        #if LOOM_PORTABLE && !canImport(CoreText)
        for (i, span) in source.spans.enumerated().dropFirst() {
            let end = i + 1 < source.spans.count ? source.spans[i + 1].start : source.length
            marks.append(LoomSpanFields(start: span.start, length: end - span.start, base: i, font: 0, kern: 0, ink: 0, strike: 0, underline: 0))
        }
        var result = source
        result.spans = plan(source.length, marks).map { span in
            var fields = source.spans[span.base].fields
            if span.ink != 0 { fields[.foregroundColor] = LoomColor.clear }
            return (span.start, fields)
        }
        #else
        let result = NSMutableAttributedString(attributedString: source)
        for span in plan(source.length, marks) where span.ink != 0 {
            result.applyForeground(.clear, in: NSRange(location: span.start, length: span.length))
        }
        #endif
        return result
    }

    static func attributed(_ rich: LoomRichText, font spec: FontSpec, color: ColorRef?, theme: LoomTheme, resolvesInk: Bool,
                           nativeFont: LoomFont? = nil, nativeInk: LoomColor? = nil, nativeFaces: LoomCoreTextBackend.NativeFaces? = nil, allowsQuotes: Bool = false,
                           quoteStrikes: Bool = false) -> Attributed? {
        let length = rich.string.utf16.count
        let baseFont = nativeFont ?? LoomTextMetrics.font(spec, theme: theme)
        var base: [NSAttributedString.Key: Any] = [.font: baseFont]
        if resolvesInk { base[.foregroundColor] = LoomTextInk.value(nativeInk ?? theme.color(color, default: "text")) }
        if rich.runs.isEmpty || (rich.runs.count == 1 && rich.runs[0].isPlain) {
            return Attributed(source: LoomSpanStorage(string: rich.string, attributes: base), links: [], emojis: [])
        }
        var marks: [LoomSpanFields] = [], values: [Any] = []
        marks.reserveCapacity(rich.runs.count)
        func slot(_ value: Any) -> Int {
            values.append(value)
            return values.count
        }
        var links: [(range: NSRange, target: String)] = []
        var emojis: [(range: NSRange, id: String)] = []
        for run in rich.runs {
            guard supports(run, native: nativeFaces != nil, allowsQuotes: allowsQuotes) else { return nil }
            guard run.location >= 0, run.length > 0, run.length <= length - run.location else { continue }
            var mark = LoomSpanFields(start: run.location, length: run.length, base: 0, font: 0, kern: 0, ink: 0,
                                      strike: run.strike && (quoteStrikes ? run.emoji == nil : nativeFaces == nil) ? 1 : 0, underline: run.underline ? 1 : 0)
            if let face = nativeFaces?.face(for: run) {
                mark.font = slot(face)
            } else if run.weight != nil || run.mono || run.size != nil || run.code || run.rounded || run.italic || run.fontName != nil {
                let variant = spec.applying(run) { $0.size ?? baseFont.pointSize }
                var font = LoomTextMetrics.font(variant, theme: theme)
                if let name = run.fontName { font = LoomFont.named(name, size: font.pointSize) ?? font }
                if run.rounded, #available(macOS 10.15, *) { font = font.loomRounded(size: font.pointSize) ?? font }
                if run.italic { font = font.italicized() }
                if font !== baseFont { mark.font = slot(font) }
            }
            if let kern = run.kern { mark.kern = slot(Double(kern)) }
            if let id = run.emoji {
                emojis.append((run.range, id))
                if resolvesInk { mark.ink = slot(LoomTextInk.value(.clear)) }
            } else {
                if let target = run.link { LoomMarkdown.appendLink(target, range: run.range, to: &links) }
                if resolvesInk, let ref = run.color ?? (run.link == nil ? nil : .token("link")) {
                    let ink = nativeFaces?.ink(ref) ?? theme.color(ref, default: run.link == nil ? "text" : "accent")
                    mark.ink = slot(LoomTextInk.value(ink))
                }
            }
            marks.append(mark)
        }
        if marks.isEmpty {
            return Attributed(source: LoomSpanStorage(string: rich.string, attributes: base), links: links, emojis: emojis)
        }
        let spans = plan(length, marks)
        guard !spans.isEmpty else { return nil }
        func fields(_ span: LoomSpanFields) -> [NSAttributedString.Key: Any] {
            var fields = base
            if span.font != 0 { fields[.font] = values[span.font - 1] }
            if span.kern != 0 { fields[.kern] = values[span.kern - 1] }
            if span.ink != 0 { fields[.foregroundColor] = values[span.ink - 1] }
            if span.strike != 0 { fields[.strikethroughStyle] = quoteStrikes ? true : LoomTextInk.singleLine as Any }
            if span.underline != 0 { fields[.underlineStyle] = LoomTextInk.singleLine }
            return fields
        }
        #if LOOM_PORTABLE && !canImport(CoreText)
        var out = LoomSpanStorage(string: rich.string)
        out.spans = spans.map { ($0.start, fields($0)) }
        #else
        let out = NSMutableAttributedString(string: rich.string)
        for span in spans { out.setAttributes(fields(span), range: NSRange(location: span.start, length: span.length)) }
        #endif
        return Attributed(source: out, links: links, emojis: emojis)
    }
}
