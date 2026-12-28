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
    private(set) var spans: [(start: Int, fields: Fields)]

    init(string: String, attributes: Fields) {
        self.string = string
        length = string.utf16.count
        spans = string.isEmpty ? [] : [(0, attributes)]
    }

    init(parts: [(String, Fields)]) {
        self.init(string: parts.map(\.0).joined(), attributes: [:])
        spans = []
        var start = 0
        for (text, fields) in parts where !text.isEmpty {
            spans.append((start, fields))
            start += text.utf16.count
        }
    }

    init(_ input: NSAttributedString) {
        self.init(string: input.string, attributes: [:])
        spans = []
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

    private mutating func split(at offset: Int) -> Int {
        let low = spans.prefixEnd { $0.start < offset }
        if offset < length && (low == spans.count || spans[low].start != offset) {
            spans.insert((offset, spans[low - 1].fields), at: low)
        }
        return low
    }

    mutating func addAttribute(_ key: NSAttributedString.Key, value: Any, range: NSRange) {
        guard range.length > 0, range.location >= 0, range.length <= length - range.location else { return }
        let start = split(at: range.location)
        let end = split(at: NSMaxRange(range))
        for i in start..<end { spans[i].fields[key] = value }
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

    static func attributed(_ rich: LoomRichText, font spec: FontSpec, color: ColorRef?, theme: LoomTheme, resolvesInk: Bool,
                           nativeFont: LoomFont? = nil, nativeInk: LoomColor? = nil, nativeFaces: LoomCoreTextBackend.NativeFaces? = nil, allowsQuotes: Bool = false) -> Attributed? {
        let length = rich.string.utf16.count
        let baseFont = nativeFont ?? LoomTextMetrics.font(spec, theme: theme)
        var base: [NSAttributedString.Key: Any] = [.font: baseFont]
        if resolvesInk { base[.foregroundColor] = LoomTextInk.value(nativeInk ?? theme.color(color, default: "text")) }
        if rich.runs.isEmpty || (rich.runs.count == 1 && rich.runs[0].isPlain) {
            return Attributed(source: LoomSpanStorage(string: rich.string, attributes: base), links: [], emojis: [])
        }
        #if LOOM_PORTABLE && !canImport(CoreText)
        var out = LoomSpanStorage(string: rich.string, attributes: base)
        #else
        let out = NSMutableAttributedString(string: rich.string, attributes: base)
        #endif
        var links: [(range: NSRange, target: String)] = []
        var emojis: [(range: NSRange, id: String)] = []
        for run in rich.runs {
            guard supports(run, native: nativeFaces != nil, allowsQuotes: allowsQuotes) else { return nil }
            guard run.location >= 0, run.length > 0, run.length <= length - run.location else { continue }
            let range = run.range
            if let face = nativeFaces?.face(for: run) {
                out.addAttribute(.font, value: face, range: range)
            } else if run.weight != nil || run.mono || run.size != nil || run.code || run.rounded || run.italic || run.fontName != nil {
                let variant = spec.applying(run) { $0.size ?? baseFont.pointSize }
                var font = LoomTextMetrics.font(variant, theme: theme)
                if let name = run.fontName, let named = LoomFont.named(name, size: font.pointSize) {
                    font = named
                }
                if run.rounded, #available(macOS 10.15, *), let rounded = font.loomRounded(size: font.pointSize) {
                    font = rounded
                }
                if run.italic {
                    font = font.italicized()
                }
                if font !== baseFont { out.addAttribute(.font, value: font, range: range) }
            }
            if let kern = run.kern { out.addAttribute(.kern, value: Double(kern), range: range) }
            if let id = run.emoji {
                emojis.append((range, id))
                if resolvesInk { out.addAttribute(.foregroundColor, value: LoomTextInk.value(.clear), range: range) }
            } else if let target = run.link {
                LoomMarkdown.appendLink(target, range: range, to: &links)
                if resolvesInk, let ink = nativeFaces?.ink(run.color ?? .token("link")) {
                    out.addAttribute(.foregroundColor, value: LoomTextInk.value(ink), range: range)
                } else if resolvesInk {
                    let ink = run.color.map { theme.color($0, default: "accent") } ?? theme.color(.token("link"), default: "accent")
                    out.addAttribute(.foregroundColor, value: LoomTextInk.value(ink), range: range)
                }
            } else if resolvesInk, let ink = nativeFaces?.ink(run.color) {
                out.addAttribute(.foregroundColor, value: LoomTextInk.value(ink), range: range)
            } else if let ink = run.color, resolvesInk {
                out.addAttribute(.foregroundColor, value: LoomTextInk.value(theme.color(ink, default: "text")), range: range)
            }
            if run.strike, nativeFaces == nil { out.addAttribute(.strikethroughStyle, value: LoomTextInk.singleLine, range: range) }
            if run.underline { out.addAttribute(.underlineStyle, value: LoomTextInk.singleLine, range: range) }
        }
        return Attributed(source: out, links: links, emojis: emojis)
    }
}
