import CLoomBridge
import LoomBridge
import Foundation
import LoomGeometry

public struct LoomRun: Hashable {
    @usableFromInline final class QuoteBox: Hashable {
        @usableFromInline var value: LoomQuote
        @usableFromInline init(_ value: LoomQuote) { self.value = value }
        @usableFromInline static func == (a: QuoteBox, b: QuoteBox) -> Bool { a === b || a.value == b.value }
        @usableFromInline func hash(into h: inout Hasher) { h.combine(value) }
    }

    @usableFromInline final class Rare: Hashable {
        @usableFromInline var customWeight: String? = nil
        @usableFromInline var color: ColorRef? = nil
        @usableFromInline var background: ColorRef? = nil
        @usableFromInline var link: String? = nil
        @usableFromInline var emoji: String? = nil
        @usableFromInline var image: String? = nil
        @usableFromInline var quote: QuoteBox? = nil
        @usableFromInline var backgroundPadding: Double? = nil
        @usableFromInline var style: String? = nil
        @usableFromInline var fontName: String? = nil
        @usableFromInline var kern: Double? = nil

        @usableFromInline init() {}
        @usableFromInline init(copy o: Rare) {
            customWeight = o.customWeight
            color = o.color
            background = o.background
            link = o.link
            emoji = o.emoji
            image = o.image
            quote = o.quote
            backgroundPadding = o.backgroundPadding
            style = o.style
            fontName = o.fontName
            kern = o.kern
        }

        @usableFromInline var isDefault: Bool {
            customWeight == nil && color == nil && background == nil && link == nil && emoji == nil && image == nil && quote == nil && backgroundPadding == nil && style == nil && fontName == nil && kern == nil
        }

        private static func sameLink(_ a: String?, _ b: String?) -> Bool {
            switch (a, b) {
            case let (a?, b?): return LoomText.identical(a, b)
            case (nil, nil): return true
            default: return false
            }
        }

        @usableFromInline static func == (a: Rare, b: Rare) -> Bool {
            a === b || (a.customWeight == b.customWeight && a.color == b.color && a.background == b.background && sameLink(a.link, b.link) && a.emoji == b.emoji && a.image == b.image && a.quote == b.quote && a.backgroundPadding == b.backgroundPadding && a.style == b.style && a.fontName == b.fontName && a.kern == b.kern)
        }

        @usableFromInline func hash(into h: inout Hasher) {
            h.combine(customWeight)
            h.combine(color)
            h.combine(background)
            h.combine(link?.utf8.count)
            if let link { for byte in link.utf8 { h.combine(byte) } }
            h.combine(emoji)
            h.combine(image)
            h.combine(quote)
            h.combine(backgroundPadding)
            h.combine(style)
            h.combine(fontName)
            h.combine(kern)
        }
    }

    private static let bitItalic: UInt32 = 1 << 0
    private static let bitMono: UInt32 = 1 << 1
    private static let bitRounded: UInt32 = 1 << 2
    private static let bitBadge: UInt32 = 1 << 3
    private static let bitBlock: UInt32 = 1 << 4
    private static let bitStrike: UInt32 = 1 << 5
    private static let bitUnderline: UInt32 = 1 << 6
    private static let bitCode: UInt32 = 1 << 7
    private static let bitSpoiler: UInt32 = 1 << 8
    private static let bitRGBAColor: UInt32 = 1 << 9
    private static let bitHasSize: UInt32 = 1 << 10
    private static let bitPill: UInt32 = 1 << 11
    private static let weightShift: UInt32 = 12
    private static let weightMask: UInt32 = 0xF << 12

    private var _location: Int32
    private var _length: Int32
    @usableFromInline var flags: UInt32 = 0
    @usableFromInline var rgbaColor: UInt32 = 0
    @usableFromInline var sizeRaw: Double = 0
    @usableFromInline var rare: Rare? = nil

    public var location: Int {
        get { Int(_location) }
        set { _location = Int32(clamping: newValue) }
    }

    public var length: Int {
        get { Int(_length) }
        set { _length = Int32(clamping: newValue) }
    }

    @inline(__always)
    private mutating func mutateRare(_ f: (Rare) -> Void) {
        guard rare != nil else {
            let fresh = Rare()
            rare = fresh
            f(fresh)
            return
        }
        if !isKnownUniquelyReferenced(&rare), let existing = rare {
            let copy = Rare(copy: existing)
            rare = copy
            f(copy)
            return
        }
        if let existing = rare {
            f(existing)
        }
    }

    @inline(__always)
    private mutating func setFlag(_ bit: UInt32, _ value: Bool) {
        if value { flags |= bit } else { flags &= ~bit }
    }

    public var weight: String? {
        get {
            switch (flags & Self.weightMask) >> Self.weightShift {
            case 0: return nil
            case 1: return "regular"
            case 2: return "medium"
            case 3: return "semibold"
            case 4: return "bold"
            case 5: return "heavy"
            case 6: return "black"
            case 7: return "light"
            case 8: return "thin"
            case 9: return "ultralight"
            default: return rare?.customWeight
            }
        }
        set {
            guard let v = newValue else {
                flags &= ~Self.weightMask
                if rare?.customWeight != nil { mutateRare { $0.customWeight = nil } }
                return
            }
            let code: UInt32
            switch v {
            case "regular": code = 1
            case "medium": code = 2
            case "semibold": code = 3
            case "bold": code = 4
            case "heavy": code = 5
            case "black": code = 6
            case "light": code = 7
            case "thin": code = 8
            case "ultralight": code = 9
            default: code = 15
            }
            flags = (flags & ~Self.weightMask) | (code << Self.weightShift)
            if code == 15 {
                mutateRare { $0.customWeight = v }
            } else if rare?.customWeight != nil {
                mutateRare { $0.customWeight = nil }
            }
        }
    }
    public var italic: Bool {
        get { flags & Self.bitItalic != 0 }
        set { setFlag(Self.bitItalic, newValue) }
    }
    public var mono: Bool {
        get { flags & Self.bitMono != 0 }
        set { setFlag(Self.bitMono, newValue) }
    }
    public var rounded: Bool {
        get { flags & Self.bitRounded != 0 }
        set { setFlag(Self.bitRounded, newValue) }
    }
    public var size: Double? {
        get { flags & Self.bitHasSize != 0 ? sizeRaw : nil }
        set {
            if let v = newValue {
                sizeRaw = v == 0 ? 0 : v
                flags |= Self.bitHasSize
            } else {
                sizeRaw = 0
                flags &= ~Self.bitHasSize
            }
        }
    }
    public var color: ColorRef? {
        get {
            if flags & Self.bitRGBAColor != 0 { return .rgba(rgbaColor) }
            return rare?.color
        }
        set {
            if case let .rgba(v)? = newValue {
                flags |= Self.bitRGBAColor
                rgbaColor = v
                if rare?.color != nil { mutateRare { $0.color = nil } }
            } else {
                flags &= ~Self.bitRGBAColor
                rgbaColor = 0
                if newValue == nil && rare == nil { return }
                mutateRare { $0.color = newValue }
            }
        }
    }
    public var background: ColorRef? {
        get { rare?.background }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.background = newValue } }
    }
    public var backgroundPadding: Double? {
        get { rare?.backgroundPadding }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.backgroundPadding = newValue } }
    }
    public var fontName: String? {
        get { rare?.fontName }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.fontName = newValue } }
    }
    public var kern: Double? {
        get { rare?.kern }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.kern = newValue } }
    }
    public var badge: Bool {
        get { flags & Self.bitBadge != 0 }
        set { setFlag(Self.bitBadge, newValue) }
    }
    public var block: Bool {
        get { flags & Self.bitBlock != 0 }
        set { setFlag(Self.bitBlock, newValue) }
    }
    public var pill: Bool {
        get { flags & Self.bitPill != 0 }
        set { setFlag(Self.bitPill, newValue) }
    }
    public var strike: Bool {
        get { flags & Self.bitStrike != 0 }
        set { setFlag(Self.bitStrike, newValue) }
    }
    public var underline: Bool {
        get { flags & Self.bitUnderline != 0 }
        set { setFlag(Self.bitUnderline, newValue) }
    }
    public var link: String? {
        get { rare?.link }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.link = newValue } }
    }
    public var code: Bool {
        get { flags & Self.bitCode != 0 }
        set { setFlag(Self.bitCode, newValue) }
    }
    public var spoiler: Bool {
        get { flags & Self.bitSpoiler != 0 }
        set { setFlag(Self.bitSpoiler, newValue) }
    }
    public var emoji: String? {
        get { rare?.emoji }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.emoji = newValue } }
    }
    public var image: String? {
        get { rare?.image }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.image = newValue } }
    }
    public var style: String? {
        get { rare?.style }
        set { if newValue == nil && rare == nil { return }; mutateRare { $0.style = newValue } }
    }
    public var quote: LoomQuote? {
        get { rare?.quote?.value }
        set {
            if newValue == nil && rare == nil { return }
            mutateRare { $0.quote = newValue.map(QuoteBox.init) }
        }
    }

    public init(location: Int, length: Int) {
        self._location = Int32(clamping: location)
        self._length = Int32(clamping: length)
    }

    public var range: NSRange { NSRange(location: Int(_location), length: Int(_length)) }

    public var isPlain: Bool {
        flags == 0 && (rare?.isDefault ?? true)
    }

    private static func sameRare(_ a: Rare?, _ b: Rare?) -> Bool {
        if a === b { return true }
        switch (a, b) {
        case let (x?, y?): return x == y
        case let (x?, nil): return x.isDefault
        case let (nil, y?): return y.isDefault
        case (nil, nil): return true
        }
    }

    var attributeBytes: Int {
        guard let rare else { return 0 }
        var bytes = 0
        func add(_ text: String?) { bytes += text?.utf8.count ?? 0 }
        add(rare.customWeight)
        add(rare.link)
        add(rare.emoji)
        add(rare.image)
        add(rare.style)
        add(rare.fontName)
        if let quote = rare.quote?.value {
            add(quote.id)
            add(quote.icon)
            add(quote.header)
            add(quote.link)
        }
        return bytes
    }

    func sameStyle(_ o: LoomRun) -> Bool {
        flags == o.flags && sizeRaw == o.sizeRaw && rgbaColor == o.rgbaColor && LoomRun.sameRare(rare, o.rare)
    }

    public static func == (a: LoomRun, b: LoomRun) -> Bool {
        a._location == b._location && a._length == b._length && a.flags == b.flags && a.sizeRaw == b.sizeRaw && a.rgbaColor == b.rgbaColor && LoomRun.sameRare(a.rare, b.rare)
    }

    public func hash(into h: inout Hasher) {
        h.combine(_location)
        h.combine(_length)
        h.combine(flags)
        h.combine(sizeRaw)
        h.combine(rgbaColor)
        if let r = rare, !r.isDefault { h.combine(r) }
    }
}

public struct LoomQuote: Hashable {
    public var id: String
    public var color: ColorRef
    public var secondary: ColorRef? = nil
    public var tertiary: ColorRef? = nil
    public var icon: String? = nil
    public var space: Double = 4
    public var code = false
    public var header: String? = nil
    public var link: String? = nil
    public var collapsible = false

    public init(id: String, color: ColorRef) {
        self.id = id
        self.color = color
    }

    public static func parse(_ v: Value?) -> LoomQuote? {
        guard let v else { return nil }
        let data = LoomRustPacket(v, compact: true).bytes
        var reply = LoomRustReader((try? loom_spans_parse(1, data, data.count).bytes()) ?? [])
        return decoded(reply.value())
    }

    fileprivate static func decoded(_ value: Value?) -> LoomQuote? {
        guard case let .record(r)? = value, let id = r["id"]?.asString, let color = r["color"].flatMap({ ColorRef($0) }),
              let space = r["space"]?.asDouble else { return nil }
        var q = LoomQuote(id: id, color: color)
        q.secondary = r["secondary"].flatMap { ColorRef($0) }
        q.tertiary = r["tertiary"].flatMap { ColorRef($0) }
        (q.icon, q.header, q.link) = (r["icon"]?.asString, r["header"]?.asString, r["link"]?.asString)
        (q.space, q.code, q.collapsible) = (space, r["code"] == .bool(true), r["collapsible"] == .bool(true))
        return q
    }
}

public struct LoomRichText: Hashable {
    public var string: String
    public var runs: [LoomRun]

    public init(string: String, runs: [LoomRun]) {
        self.string = string
        self.runs = runs
    }

    public func slice(_ range: NSRange) -> LoomRichText? {
        let source = string as NSString
        guard range.location >= 0, range.location <= source.length, range.length > 0,
              range.length <= source.length - range.location, source.rangeOfComposedCharacterSequences(for: range) == range else { return nil }
        var selected: [LoomRun] = []
        selected.reserveCapacity(min(64, runs.count, range.length))
        for run in runs {
            let slice = loom_span_clip(range.location, range.length, run.location, run.length)
            guard slice.length != 0 else { continue }
            var part = run
            (part.location, part.length) = (slice.start, slice.length)
            selected.append(part)
        }
        return LoomRichText(string: source.substring(with: range), runs: selected)
    }

    public var links: [(range: NSRange, target: String)] {
        let length = string.utf16.count
        var links: [(range: NSRange, target: String)] = []
        for run in runs {
            guard let target = run.link else { continue }
            if links.isEmpty { links.reserveCapacity(min(32, runs.count)) }
            LoomMarkdown.appendLink(target, range: run.range, to: &links, limit: length)
        }
        return links
    }

    public var emojis: [(range: NSRange, id: String)] {
        runs.compactMap { r in r.emoji.map { (r.range, $0) } }
    }

    public var images: [(range: NSRange, name: String)] {
        runs.compactMap { r in r.image.map { (r.range, $0) } }
    }

    public var quotes: [(range: NSRange, quote: LoomQuote)] {
        var out: [(range: NSRange, quote: LoomQuote)] = []
        for r in runs {
            guard let q = r.quote else { continue }
            if out.isEmpty { out.reserveCapacity(min(32, runs.count)) }
            if let last = out.last, loom_span_region(r.location, r.length, last.range.upperBound, -1) == 2, last.quote == q { out[out.count - 1].range.length += r.length } else { out.append((r.range, q)) }
        }
        return out
    }

    public var spoilers: [NSRange] {
        var out: [NSRange] = []
        for r in runs where r.spoiler {
            if out.isEmpty { out.reserveCapacity(min(32, runs.count)) }
            if let last = out.last, loom_span_region(r.location, r.length, last.upperBound, -1) == 2 { out[out.count - 1].length += r.length } else { out.append(r.range) }
        }
        return out
    }
}

public final class LoomParsedSpans: Hashable {
    public let string: String
    private let storedRuns: [LoomRun]?
    private let flags: UInt8
    public let cachedHash: Int

    private static let flagEmoji: UInt8 = 1 << 0
    private static let flagSpoiler: UInt8 = 1 << 1
    private static let flagUnderline: UInt8 = 1 << 2
    private static let flagPlain: UInt8 = 1 << 3
    private static let flagEmpty: UInt8 = 1 << 4

    public static let empty = LoomParsedSpans(plain: "")

    public init(plain string: String) {
        self.string = string
        self.storedRuns = nil
        let empty = string.isEmpty
        self.flags = Self.flagPlain | (empty ? Self.flagEmpty : 0)
        var h = Hasher()
        h.combine(string)
        h.combine(empty ? 0 : 1)
        self.cachedHash = h.finalize()
    }

    public init(_ rich: LoomRichText) {
        self.string = rich.string
        let empty = rich.runs.isEmpty
        if empty || rich.runs.count == 1 && rich.runs[0].isPlain && rich.runs[0].location == 0 && rich.runs[0].length == rich.string.utf16.count {
            self.storedRuns = nil
            self.flags = Self.flagPlain | (empty ? Self.flagEmpty : 0)
            var h = Hasher()
            h.combine(rich.string)
            h.combine(empty ? 0 : 1)
            self.cachedHash = h.finalize()
            return
        }
        self.storedRuns = rich.runs
        var f: UInt8 = 0
        for r in rich.runs {
            if r.emoji != nil { f |= Self.flagEmoji }
            if r.spoiler { f |= Self.flagSpoiler }
            if r.underline { f |= Self.flagUnderline }
        }
        self.flags = f
        var h = Hasher()
        h.combine(rich.string)
        h.combine(rich.runs)
        self.cachedHash = h.finalize()
    }

    public var isPlain: Bool { flags & Self.flagPlain != 0 }
    public var isEmpty: Bool { flags & Self.flagEmpty != 0 }
    public var hasEmoji: Bool { flags & Self.flagEmoji != 0 }
    public var hasSpoiler: Bool { flags & Self.flagSpoiler != 0 }
    public var hasUnderline: Bool { flags & Self.flagUnderline != 0 }
    public var count: Int { storedRuns?.count ?? (isEmpty ? 0 : 1) }

    public var rich: LoomRichText {
        if let runs = storedRuns { return LoomRichText(string: string, runs: runs) }
        if isEmpty { return LoomRichText(string: string, runs: []) }
        return LoomRichText(string: string, runs: [LoomRun(location: 0, length: string.utf16.count)])
    }

    public func asValueList() -> Value {
        if isEmpty { return .list([]) }
        if storedRuns == nil { return .list([.record(["text": .string(string)])]) }
        let rich = self.rich
        let ns = rich.string as NSString
        var items: [Value] = []
        items.reserveCapacity(rich.runs.count)
        for run in rich.runs where NSMaxRange(run.range) <= ns.length {
            var d: [String: Value] = ["text": .string(ns.substring(with: run.range))]
            if let w = run.weight { d["weight"] = .string(w) }
            if run.italic { d["italic"] = .bool(true) }
            if run.mono { d["mono"] = .bool(true) }
            if run.rounded { d["rounded"] = .bool(true) }
            if run.code { d["code"] = .bool(true) }
            if let s = run.size { d["size"] = .double(s) }
            if let c = run.color { d["color"] = .string(c.string) }
            if let bg = run.background { d["background"] = .string(bg.string) }
            if let pad = run.backgroundPadding { d["backgroundPadding"] = .double(pad) }
            if let name = run.fontName { d["name"] = .string(name) }
            if let kern = run.kern { d["kern"] = .double(kern) }
            if run.badge { d["badge"] = .bool(true) }
            if run.block { d["block"] = .bool(true) }
            if run.pill { d["pill"] = .bool(true) }
            if run.strike { d["strike"] = .bool(true) }
            if run.underline { d["underline"] = .bool(true) }
            if let l = run.link { d["link"] = .string(l) }
            if run.spoiler { d["spoiler"] = .bool(true) }
            if let e = run.emoji { d["emoji"] = .string(e) }
            if let i = run.image { d["image"] = .string(i) }
            if let st = run.style { d["style"] = .string(st) }
            if let q = run.quote {
                var qr: [String: Value] = ["id": .string(q.id), "color": .string(q.color.string), "space": .double(q.space)]
                if let s = q.secondary { qr["secondary"] = .string(s.string) }
                if let t = q.tertiary { qr["tertiary"] = .string(t.string) }
                if let icon = q.icon { qr["icon"] = .string(icon) }
                if q.code { qr["code"] = .bool(true) }
                if q.collapsible { qr["collapsible"] = .bool(true) }
                if let header = q.header { qr["header"] = .string(header) }
                if let link = q.link { qr["link"] = .string(link) }
                d["quote"] = .record(qr)
            }
            items.append(.record(d))
        }
        return .list(items)
    }

    public static func == (a: LoomParsedSpans, b: LoomParsedSpans) -> Bool {
        if a === b { return true }
        guard a.cachedHash == b.cachedHash && a.flags == b.flags && a.string == b.string else { return false }
        return a.storedRuns == b.storedRuns
    }

    public func hash(into h: inout Hasher) {
        h.combine(cachedHash)
    }
}

private extension LoomRustReader {
    mutating func spanRun() -> LoomRun? {
        guard let location = count(), let length = count(), let fields = count() else { return nil }
        var run = LoomRun(location: location, length: length)
        run.flags = UInt32(fields & 0xfff)
        if fields & (1 << 12) != 0 { run.weight = utf8() }
        if fields & (1 << 13) != 0 { run.link = utf8() }
        if fields & (1 << 14) != 0 { run.fontName = utf8() }
        if fields & (1 << 15) != 0 { run.emoji = utf8() }
        if fields & (1 << 16) != 0 { run.image = utf8() }
        if fields & (1 << 17) != 0 { run.style = utf8() }
        if fields & (1 << 18) != 0 { run.color = utf8().flatMap(ColorRef.init(string:)) }
        if fields & (1 << 19) != 0 { run.background = utf8().flatMap(ColorRef.init(string:)) }
        if fields & (1 << 20) != 0 { run.size = double() }
        if fields & (1 << 21) != 0 { run.kern = double() }
        if fields & (1 << 22) != 0 { run.backgroundPadding = double() }
        if fields & (1 << 23) != 0 { run.quote = LoomQuote.decoded(value()) }
        return run
    }
}

public enum LoomSpans {
    public static let maxSpans = 512

    public static func hasSpoiler(_ v: Value) -> Bool {
        contains(v, { $0.hasSpoiler }, { $0["spoiler"]?.isTruthy == true })
    }

    public static func hasEmoji(_ v: Value) -> Bool {
        contains(v, { $0.hasEmoji }, { $0["emoji"]?.isNull == false })
    }

    public static func hasUnderline(_ v: Value) -> Bool {
        contains(v, { $0.hasUnderline }, { $0["underline"]?.isTruthy == true })
    }

    @inline(__always)
    private static func contains(_ v: Value, _ parsed: (LoomParsedSpans) -> Bool, _ record: (LoomRecord) -> Bool) -> Bool {
        if case let .spans(s) = v { return parsed(s) }
        guard case let .list(items) = v else { return false }
        for item in items.prefix(maxSpans) {
            if case let .record(r) = item, record(r) { return true }
        }
        return false
    }

    public static func plainText(_ v: Value) -> String {
        if case let .spans(s) = v { return s.string }
        guard case let .list(items) = v else { return "" }
        if items.count == 1 { return text(items[0]) }
        var out = ""
        for item in items.prefix(maxSpans) { out += text(item) }
        return out
    }

    public static func plainUTF16Count(_ v: Value) -> Int {
        if case let .spans(s) = v { return s.string.utf16.count }
        guard case let .list(items) = v else { return 0 }
        var total = 0
        for item in items.prefix(maxSpans) { total += text(item).utf16.count }
        return total
    }

    static func text(_ item: Value) -> String {
        switch item {
        case let .record(r): return r["text"]?.text ?? ""
        case .null: return ""
        default: return item.text
        }
    }

    public static func parse(_ spans: Value, markdown: String, boldInk: ColorRef?, linkWeight: String = "") -> LoomRichText {
        if case let .spans(parsed) = spans, markdown.isEmpty || !LoomMarkdown.mayHoldMarkers(parsed.string, rich: markdown == LoomRichMarkdown.mode, bold: markdown != LoomMarkdown.linksOnly) { return parsed.rich }
        let input = LoomRustPacket(.list([spans, .string(markdown), boldInk.map { .string($0.string) } ?? .null, .string(linkWeight)]), compact: true).bytes
        if let answer = try? loom_spans_parse(0, input, input.count).bytes() {
            var reader = LoomRustReader(answer)
            if let string = reader.utf8(), let runs = reader.items(minimum: 12, { $0.spanRun() }) {
                if runs.isEmpty && !string.isEmpty { return LoomParsedSpans(plain: string).rich }
                return LoomRichText(string: string, runs: runs)
            }
        }
        return LoomRichText(string: "", runs: [])
    }

    public static func parse(_ v: Value) -> LoomRichText {
        parse(v, markdown: "", boldInk: nil)
    }

    public static func isPaintOnlyHighlightChange(from old: Value, to new: Value) -> Bool {
        guard case .list = old, case .list = new else { return false }
        let input = LoomRustPacket(.list([old, new])).bytes
        return (try? loom_spans_highlight(0, input, input.count).bytes()) == [1]
    }
}

public enum LoomRichMarkdown {
    public static let mode = "rich"
    public static let codeFill = ColorRef.alpha(.token("secondary"), 0.12)

    public static func parse(_ text: String) -> LoomRichText {
        if hasMarker(text), let result = formatted(text) { return result }
        let runs = text.isEmpty ? [] : [LoomRun(location: 0, length: text.utf16.count)]
        return LoomRichText(string: text, runs: runs)
    }

    private static let markers = (UInt8.min...UInt8.max).map { loom_markdown_marker($0) }

    private static func hasMarker(_ text: String) -> Bool {
        let table = markers
        if #available(macOS 26, *) {
            let bytes = text.utf8.span
            for i in bytes.indices where table[Int(bytes[i])] { return true }
            return false
        }
        return text.utf8.contains { table[Int($0)] }
    }

    private static func formatted(_ text: String) -> LoomRichText? {
        if let reply = try? loom_markdown_rich(0, text, text.utf8.count).bytes() {
            var reader = LoomRustReader(reply)
            if let string = reader.text(), let links = reader.items(minimum: 4, { $0.text() }),
               let runs = reader.items(minimum: 13, { part -> LoomRun? in
                   guard let location = part.count(), let length = part.count(), let style = part.byte(),
                         let link = part.count(), link <= links.count else { return nil }
                   var run = LoomRun(location: location, length: length)
                   if style & 1 != 0 { run.weight = "bold" }
                   if style & 2 != 0 { run.italic = true }
                   if style & 4 != 0 { run.strike = true }
                   if style & 8 != 0 { run.spoiler = true }
                   if style & 16 != 0 { run.code = true; run.mono = true; run.background = codeFill }
                   if link > 0 { run.link = links[link - 1] }
                   return run
               }), reader.isAtEnd { return LoomRichText(string: string, runs: runs) }
        }
        return nil
    }
}
