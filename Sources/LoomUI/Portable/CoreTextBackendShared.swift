import Foundation
import LoomCore
import LoomGeometry

public final class LoomCoreTextLayout {
    public let host: LoomHostTextLayout
    public let lineGeometry: [LoomTextLine]
    public let truncated: Bool
    fileprivate let selection: LoomSpanSnapshot?
    #if LOOM_PORTABLE && !canImport(CoreText)
    public var selectionText: NSAttributedString? { selection?.bridged }
    #else
    public var selectionText: NSAttributedString? { selection }
    #endif
    public let paragraph: TextSystem.AttributedParagraphShape?

    init(host: LoomHostTextLayout, truncated: Bool, selectionText: LoomSpanSnapshot?, paragraph: TextSystem.AttributedParagraphShape? = nil) {
        (self.host, self.truncated, self.selection, self.paragraph) = (host, truncated, selectionText, paragraph)
        lineGeometry = zip(host.lines, host.origins).map { line, origin in
            LoomTextLine(range: line.characterRange, origin: origin, width: LoomTypesetter.lineWidth(line),
                         rightToLeft: line.containsRightToLeft, glyphCount: line.glyphCount)
        }
    }

    public var size: CGSize { host.size }
    public var lineHeight: CGFloat { host.lineHeight }

    public func characterIndex(at point: CGPoint) -> Int? {
        guard !lineGeometry.isEmpty else { return nil }
        let index = (0 ..< lineGeometry.count - 1).first { point.y < (lineGeometry[$0].origin.y + lineGeometry[$0 + 1].origin.y) / 2 } ?? lineGeometry.count - 1
        let found = host.lines[index].character(at: CGPoint(x: point.x - lineGeometry[index].origin.x, y: 0))
        return found < 0 ? nil : found
    }

    public func offset(ofCharacter index: Int) -> CGPoint? {
        guard index >= 0, index <= host.string.length else { return nil }
        let inside = lineGeometry.firstIndex { NSLocationInRange(index, $0.range) }
        guard let line = inside ?? lineGeometry.lastIndex(where: { NSMaxRange($0.range) == index }) else { return nil }
        let origin = lineGeometry[line].origin
        return CGPoint(x: origin.x + host.lines[line].caret(at: index).primary, y: origin.y)
    }
}

public final class LoomCoreTextBackend {
    struct LayoutKey: Hashable {
        let request: LoomTextRequest
        let nativeFont: LoomFont?
        let nativeInk: LoomColor?
        let nativeFaces: NativeFaces?
        let palette: Int
        let fonts: Int
        let shaper: Int

        static func == (lhs: Self, rhs: Self) -> Bool {
            lhs.palette == rhs.palette && lhs.fonts == rhs.fonts && lhs.shaper == rhs.shaper && lhs.nativeFont == rhs.nativeFont && lhs.nativeInk == rhs.nativeInk
                && lhs.nativeFaces == rhs.nativeFaces && lhs.request == rhs.request
                && (lhs.request.text === rhs.request.text || lhs.request.text.string.utf8.elementsEqual(rhs.request.text.string.utf8))
        }
    }

    private struct WidthKey: Hashable {
        let text: String
        let font: FontSpec
        let trailingWhitespace: Bool
        let palette: Int
        let fonts: Int
        let shaper: Int
    }

    public static let shared = LoomCoreTextBackend()

    static let inkKey = NSAttributedString.Key("LoomInk")
    static let underlineKey = NSAttributedString.Key("LoomUnderline")
    static let legacyStrikeKey = NSAttributedString.Key("LoomLegacyStrike")
    static let truncationTokenKey = NSAttributedString.Key("LoomTruncationToken")

    struct Shaped {
        let lines: [LoomShapedLine]
        let origins: [CGPoint]
        let size: CGSize
        let lineHeight: CGFloat
        let truncated: Bool
        var paragraph: TextSystem.AttributedParagraphShape? = nil
    }

    private let lock = NSLock()
    private var layouts: [LayoutKey: LoomCoreTextLayout] = [:]
    private var previousLayouts: [LayoutKey: LoomCoreTextLayout] = [:]
    private var layoutCost = 0
    private var widths: [WidthKey: CGFloat] = [:]
    private var previousWidths: [WidthKey: CGFloat] = [:]
    private let layoutLimit: Int
    private let costLimit: Int
    private let widthLimit: Int
    private var shapes = 0

    public var shapedCount: Int { lock.withLock { shapes } }
    public var cachedLayouts: Int { lock.withLock { layouts.count + previousLayouts.count } }

    public init(layoutLimit: Int = 1024, costLimit: Int = 4 * 1024 * 1024, widthLimit: Int = 2048) {
        self.layoutLimit = layoutLimit
        self.costLimit = costLimit
        self.widthLimit = widthLimit
    }

    public func removeAll() {
        lock.withLock {
            layouts.removeAll()
            previousLayouts.removeAll()
            widths.removeAll()
            previousWidths.removeAll()
            layoutCost = 0
        }
    }

    public func width(_ text: String, font: FontSpec, trailingWhitespace: Bool, palette: LoomTheme) -> CGFloat {
        guard !text.isEmpty else { return 0 }
        let key = WidthKey(text: text, font: font, trailingWhitespace: trailingWhitespace, palette: palette.identity,
                           fonts: LoomTextMetrics.fontsRevision, shaper: LoomTextShapers.revision)
        if let cached = lock.withLock({ widths[key] ?? previousWidths[key] }) { return cached }
        let metrics = Self.line(text, font: LoomTextMetrics.font(font, theme: palette)).metrics
        let result = trailingWhitespace ? metrics.width : metrics.inkWidth
        lock.withLock {
            guard widthLimit > 0, text.utf8.count <= 4096 else { return }
            if widths.count >= widthLimit {
                previousWidths = widths
                widths.removeAll(keepingCapacity: true)
            }
            widths[key] = result
        }
        return result
    }

    public func coreLayout(_ request: LoomTextRequest, theme: LoomTheme, nativeFont: LoomFont? = nil, nativeInk: LoomColor? = nil,
                           nativeFaces: NativeFaces? = nil) -> LoomCoreTextLayout? {
        guard !request.text.string.isEmpty, request.maxWidth.isFinite, request.maxWidth > 0 else { return nil }
        let key = LayoutKey(request: request, nativeFont: nativeFont, nativeInk: nativeInk, nativeFaces: nativeFaces,
                            palette: theme.identity, fonts: LoomTextMetrics.fontsRevision, shaper: LoomTextShapers.revision)
        if let cached = lock.withLock({ () -> LoomCoreTextLayout? in
            if let cached = layouts[key] { return cached }
            if let previous = previousLayouts.removeValue(forKey: key) {
                store(previous, for: key)
                return previous
            }
            return nil
        }) { return cached }
        guard let made = make(key, theme: theme) else { return nil }
        return lock.withLock {
            shapes += 1
            if let cached = layouts[key] ?? previousLayouts[key] { return cached }
            store(made, for: key)
            return made
        }
    }

    private func store(_ layout: LoomCoreTextLayout, for key: LayoutKey) {
        let cost = layout.host.estimatedCost + (layout.selection == nil ? 0 : layout.host.string.length) * 2 + layout.lineGeometry.count * MemoryLayout<LoomTextLine>.stride
        guard layoutLimit > 0, cost <= costLimit else { return }
        if layouts.count >= layoutLimit || layoutCost > costLimit - cost {
            previousLayouts = layouts
            layouts.removeAll(keepingCapacity: true)
            layoutCost = 0
        }
        layouts[key] = layout
        layoutCost += cost
    }

    private func make(_ key: LayoutKey, theme: LoomTheme) -> LoomCoreTextLayout? {
        let request = key.request
        guard let attributed = LoomSpanShaper.attributed(request.text.rich, font: request.font, color: request.color, theme: theme, resolvesInk: true,
                                                         nativeFont: key.nativeFont, nativeInk: key.nativeInk, nativeFaces: key.nativeFaces,
                                                         allowsQuotes: request.lineMode == .standard),
              let result = Self.shapeRequest(key, attributed: attributed, theme: theme) else { return nil }
        let shaped = result.shaped, length = attributed.source.length
        let placed = attributed.emojis.filter { $0.range.location >= 0 && $0.range.length > 0 && NSMaxRange($0.range) <= length }
        let emojis: [(range: NSRange, id: String, rect: CGRect)]
        if let paragraph = shaped.paragraph, result.hasParagraphEmojis {
            emojis = paragraph.embeddedItems.compactMap { item in
                attributed.emojis.indices.contains(item.index) ? (range: item.range, id: attributed.emojis[item.index].id, rect: item.rect) : nil
            }
        } else {
            let rects = placed.isEmpty ? [] : LoomEmbeddedText.rects(placed.map(\.range), lines: shaped.lines, origins: shaped.origins)
            emojis = zip(placed, rects).compactMap { emoji, rect in rect.map { (range: emoji.range, id: emoji.id, rect: $0) } }
        }
        guard var host = LoomHostTextLayout(lines: shaped.lines, origins: shaped.origins, size: shaped.size, lineHeight: shaped.lineHeight,
                                            string: attributed.source.string, paletteIdentity: theme.identity, supported: true,
                                            emojis: emojis, trusted: true) else { return nil }
        if !request.text.isPlain {
            host.attach(request.text, quotes: result.boxes, scale: theme.resolvedImageScale(fallback: request.pixelScale ?? 2))
        }
        if !attributed.links.isEmpty { host = host.withLinks(attributed.links, paletteIdentity: theme.identity) }
        #if LOOM_PORTABLE && !canImport(CoreText)
        let selection = key.nativeFont == nil ? nil : LoomSpanSnapshot(attributed.source)
        #else
        let selection = key.nativeFont == nil ? nil : NSAttributedString(attributedString: attributed.text)
        #endif
        return LoomCoreTextLayout(host: host, truncated: shaped.truncated, selectionText: selection,
                                  paragraph: shaped.paragraph)
    }

    static func applyDecorations(_ key: TextKey, font: LoomFont, set: (NSAttributedString.Key, Any) -> Void) {
        if key.kern != 0 { set(.kern, Double(key.kern)) }
        if key.strike, key.legacyStrike {
            set(legacyStrikeKey, LoomLegacyStrike.cap(font))
        } else if key.strike {
            set(.strikethroughStyle, 1)
        }
        if key.underline { set(underlineKey, true) }
    }

    static func shapeRequest(_ key: LayoutKey, attributed: LoomSpanShaper.Attributed, theme: LoomTheme) -> (shaped: Shaped, boxes: [TextQuote], hasParagraphEmojis: Bool)? {
        let request = key.request, label = Self.label(from: attributed.source), lineLimit = request.lineLimit == 0 ? nil : request.lineLimit
        if !request.text.rich.quotes.isEmpty { return shapeQuotes(key, label: label, theme: theme) }
        let truncation = Self.truncation(request.truncation)
        if request.lineMode == .textView {
            let embedded = key.nativeFaces == nil ? [] : attributed.emojis.map(\.range)
            guard let shaped = shapeTextView(label, width: request.maxWidth, lineLimit: lineLimit, alignment: request.alignment,
                                             truncation: truncation, embedded: embedded, pixelScale: request.pixelScale) else { return nil }
            return (shaped, [], shaped.paragraph != nil && key.nativeFaces != nil)
        }
        guard let shaped = label.stacked(width: request.maxWidth, lineLimit: lineLimit, alignment: request.alignment, truncation: truncation,
                                         mode: request.lineMode, wrapsBeforeTruncating: request.wrapsBeforeTruncating,
                                         alignsToSystemBaseline: request.alignsToSystemBaseline) else { return nil }
        return (shaped, [], false)
    }

    static func stacked(_ text: LoomSpanStorage, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment, truncation: LoomLineTruncation, mode: LoomTextLineMode, wrapsBeforeTruncating: Bool = false, alignsToSystemBaseline: Bool = true) -> Shaped? {
        Label.stacked(text, width: width, lineLimit: lineLimit, alignment: alignment, truncation: truncation, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating, alignsToSystemBaseline: alignsToSystemBaseline)
    }

    static func shapeQuotes(_ key: LayoutKey, label: Label, theme: LoomTheme) -> (shaped: Shaped, boxes: [TextQuote], hasParagraphEmojis: Bool) {
        let request = key.request, font = key.nativeFont ?? LoomTextMetrics.font(request.font, theme: theme), height = LoomTextBaseline.lineHeight(font)
        let result = TextSystem.quotedLines(label.breaker, text: label, width: request.maxWidth, limit: request.lineLimit > 0 ? request.lineLimit : .max,
                                            quotes: request.text.rich.quotes, lineHeight: height, spacing: LoomTextBaseline.spacing(lineHeight: height),
                                            truncation: Int(request.truncation.rawValue), attrs: Style(font: font), font: request.font, theme: theme)
        return (Shaped(lines: result.lines, origins: result.origins, size: CGSize(width: result.width, height: result.height),
                       lineHeight: height, truncated: result.truncated), result.boxes, false)
    }

    static func shapeTextView(_ label: Label, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment,
                              truncation: LoomLineTruncation, embedded: [NSRange] = [], pixelScale: CGFloat? = nil) -> Shaped? {
        var options = TextSystem.AttributedParagraphOptions()
        options.rules = .textView
        options.lineLimit = lineLimit
        options.truncation = truncation
        options.penFlush = alignment == .center ? 0.5 : alignment == .trailing ? 1 : 0
        options.embeddedPixelScale = pixelScale
        let paragraph = TextSystem.AttributedParagraph(label, embeddedRanges: embedded, undecoratedRanges: embedded).shape(width: width, options: options)
        guard !paragraph.lines.isEmpty else { return nil }
        return Shaped(lines: paragraph.lines.map(\.line), origins: paragraph.glyphOrigins(), size: paragraph.size,
                      lineHeight: paragraph.lineHeight, truncated: paragraph.truncated, paragraph: paragraph)
    }

    public static func truncation(_ truncation: LoomTextTruncation) -> LoomLineTruncation {
        switch truncation {
        case .end: return .end
        case .middle: return .middle
        case .start: return .start
        }
    }

    static func truncation(_ key: UInt8) -> LoomLineTruncation {
        key == 1 ? .middle : key == 2 ? .start : .end
    }

    static func truncated(_ line: LoomShapedLine, width: CGFloat, _ key: UInt8, token: LoomShapedLine) -> LoomShapedLine? {
        LoomTypesetter.truncated(line, width: width, truncation: truncation(key), token: token)
    }

    static func ellipsis(font: LoomFont, color: LoomColor) -> LoomShapedLine {
        line("…", font: font, ink: color)
    }

    public struct Label: Hashable {
        public typealias Spacer = LoomTextSpacer

        public struct Span {
            public var text: String
            public var font: LoomFont?
            public var color: LoomColor?
            public var background: LoomColor?
            public var underline = false
            public var strikethrough = false
            public var baseline: Double?
            public var link: String?
            public var linkValue: Any?
            public var attachment: LoomLabelAttachment?
            public var spacer: Spacer?
            public var alignment: LoomLabelAlignment?
            var lineBreak: LoomLabelLineBreak?
            public var underlineStyle: Int?
            public var strikeStyle: Int?
            public var inkFromContext = false
            public var identity: Int?
            public var kern: CGFloat?

            public init(_ text: String, font: LoomFont?, color: LoomColor? = nil, underline: Bool = false) {
                self.color = color
                self.underline = underline
                self.text = text
                self.font = font
            }
        }

        static let directionChanges = CharacterSet(charactersIn: "\u{0B}\u{0C}\u{0D}\u{85}\u{2028}\u{2029}\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}")
        static let paragraphChanges = directionChanges.union(.newlines)

        #if LOOM_PORTABLE && !canImport(CoreText)
        private let snapshot: LoomSpanSnapshot
        var source: LoomSpanStorage { snapshot.source }
        var storage: NSAttributedString { snapshot.bridged }
        private var hostString: String { string }
        var paragraphSource: NSString { string as NSString }
        var paragraphText: LoomClusterText { LoomTypesetter.clusters(source) }
        init(storage: NSAttributedString) { snapshot = LoomSpanSnapshot(storage: storage) }
        init(input: LoomSpanStorage) { snapshot = LoomSpanSnapshot(input) }
        init(source: LoomSpanStorage) { snapshot = LoomSpanSnapshot(source) }

        static func stacked(_ text: LoomSpanStorage, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment, truncation: LoomLineTruncation, mode: LoomTextLineMode, wrapsBeforeTruncating: Bool = false, alignsToSystemBaseline: Bool = true) -> LoomCoreTextBackend.Shaped? {
            LoomStackedLines(LoomTypesetter.clusters(text), maxWidth: width, alignment: alignment, lineLimit: lineLimit, truncation: truncation, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating, alignsToSystemBaseline: alignsToSystemBaseline).map {
                LoomCoreTextBackend.Shaped(lines: $0.lines, origins: $0.origins, size: $0.size, lineHeight: $0.lineHeight, truncated: $0.truncated)
            }
        }
        #else
        let storage: NSAttributedString
        var source: NSAttributedString { storage }
        private var hostString: NSAttributedString { storage }
        var paragraphSource: NSAttributedString { storage }
        var paragraphText: Self { self }
        init(storage: NSAttributedString) { self.storage = storage }
        init(source: NSAttributedString) { self.storage = source }

        static func stacked(_ text: NSAttributedString, width: CGFloat, lineLimit: Int?, alignment: LoomTextAlignment, truncation: LoomLineTruncation, mode: LoomTextLineMode, wrapsBeforeTruncating: Bool = false, alignsToSystemBaseline: Bool = true) -> LoomCoreTextBackend.Shaped? {
            guard let shaped = LoomTypesetter.lines(text, maxWidth: width, lineLimit: lineLimit, truncation: truncation, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating, token: { site in
                switch site {
                case let .attributes(at):
                    let fields = text.attributes(at: at, effectiveRange: nil).merging([LoomCoreTextBackend.truncationTokenKey: true]) { $1 }
                    return LoomTypesetter.line(NSAttributedString(string: "…", attributes: fields))
                case let .lastLine(start, breaker):
                    let colorIndex = min(text.length - 1, breaker.clusterEnd(at: start, width: width))
                    let color = text.attribute(LoomCoreTextBackend.storedColorKey, at: colorIndex, effectiveRange: nil) ?? LoomTextInk.value(.black)
                    let font = LoomFont.attribute(text.attribute(.font, at: 0, effectiveRange: nil)) ?? .systemFont(ofSize: LoomFont.systemFontSize)
                    return LoomTypesetter.line(NSAttributedString(string: "…", attributes: [.font: font, LoomCoreTextBackend.storedColorKey: color, LoomCoreTextBackend.truncationTokenKey: true]))
                }
            }) else { return nil }
            let lift = LoomStackedLines.lift(for: shaped.font, mode: mode, alignsToSystemBaseline: alignsToSystemBaseline, height: shaped.lineHeight, spacing: shaped.spacing)
            let origins = LoomStackedLines.origins(shaped.lines, width: shaped.width, height: shaped.lineHeight, spacing: shaped.spacing, alignment: alignment, mode: mode,
                                                   lineLimit: lineLimit, wrapsBeforeTruncating: wrapsBeforeTruncating, lift: lift)
            return LoomCoreTextBackend.Shaped(lines: shaped.lines, origins: origins, size: CGSize(width: shaped.width, height: CGFloat(shaped.lines.count) * (shaped.lineHeight + shaped.spacing)),
                                              lineHeight: shaped.lineHeight, truncated: shaped.truncated)
        }
        #endif

        public init(_ text: String, font: LoomFont, color: LoomColor? = nil, alignment: LoomLabelAlignment? = nil, lineBreak: LoomLabelLineBreak? = nil, kern: CGFloat? = nil) {
            var span = Span(text, font: font, color: color)
            span.alignment = alignment
            span.lineBreak = lineBreak
            span.kern = kern
            self.init(spans: [span], color: nil)
        }

        public init(input: NSAttributedString) {
            self.init(storage: LoomCoreTextBackend.shaped(input))
        }

        public init(spans: [Span]) {
            self.init(spans: spans, fallback: nil, usesDefault: true)
        }

        public init(spans: [Span], color: LoomColor?) {
            self.init(spans: spans, fallback: color, usesDefault: false)
        }

        private init(spans: [Span], fallback: LoomColor?, usesDefault: Bool) {
            #if LOOM_PORTABLE && !canImport(CoreText)
            self.init(input: LoomSpanStorage(parts: spans.map { ($0.text, $0.fields(fallback: fallback, usesDefault: usesDefault)) }))
            #else
            let result = NSMutableAttributedString(string: "")
            for span in spans where !span.text.isEmpty {
                result.append(NSAttributedString(string: span.text, attributes: span.fields(fallback: fallback, usesDefault: usesDefault)))
            }
            self.init(storage: result)
            #endif
        }

        public static func == (a: Self, b: Self) -> Bool { a.source == b.source }
        public func hash(into hasher: inout Hasher) { hasher.combine((string as NSString).hash) }

        public static let empty = Label(storage: NSAttributedString(string: ""))

        public static func spans(_ spans: Value, font: FontSpec, color: ColorRef? = nil, theme: LoomTheme) -> Self? {
            let rich = LoomSpans.parse(spans)
            guard !rich.string.isEmpty, let shaped = LoomSpanShaper.attributed(rich, font: font, color: color, theme: theme, resolvesInk: true) else { return nil }
            return Self(input: shaped.source)
        }

        public static func markdown(_ text: String, font: LoomFont, boldFont: LoomFont, color: LoomColor, linkColor: LoomColor) -> Self {
            let parsed = LoomMarkdown.parse(text)
            let result = NSMutableAttributedString(string: parsed.string, attributes: [.font: font, .foregroundColor: LoomTextInk.value(color)])
            for range in parsed.bold where NSMaxRange(range) <= result.length { result.addAttribute(.font, value: boldFont, range: range) }
            for link in parsed.links where NSMaxRange(link.range) <= result.length {
                result.addAttribute(.link, value: link.target, range: link.range)
                result.addAttribute(.foregroundColor, value: LoomTextInk.value(linkColor), range: link.range)
            }
            return Self(input: result)
        }

        public var string: String { source.string }
        public var length: Int { source.length }
        public var bridged: NSAttributedString { storage }
        public var firstFont: LoomFont? { length == 0 ? nil : LoomFont.attribute(source.attribute(.font, at: 0, effectiveRange: nil)) }
        public var firstColor: LoomColor? { foreground(at: 0) }
        public var line: LoomShapedLine { LoomTypesetter.line(source) }
        var breaker: LoomTypesetter.Breaker { LoomTypesetter.breaker(source) }

        func paragraphStart(at index: Int) -> Int {
            (string as NSString).paragraphRange(for: NSRange(location: index, length: 0)).location
        }

        func startsWithLetter(at index: Int) -> Bool {
            guard index < length else { return false }
            let text = string as NSString
            let first = text.character(at: index)
            if first < 0x80 { return (65...90).contains(first) || (97...122).contains(first) }
            return text.substring(with: text.rangeOfComposedCharacterSequence(at: index)).first?.isLetter == true
        }

        public func foreground(at index: Int) -> LoomColor? {
            index >= 0 && index < length ? LoomCoreTextBackend.storedColor(source.attribute(LoomCoreTextBackend.storedColorKey, at: index, effectiveRange: nil)) : nil
        }

        public func replacingForeground(_ color: LoomColor) -> Self {
            let result = NSMutableAttributedString(attributedString: storage)
            result.applyForeground(color, in: NSRange(location: 0, length: result.length))
            return Self(input: result)
        }

        func hidingGlyphs(in ranges: [NSRange]) -> Self {
            guard !ranges.isEmpty else { return self }
            #if LOOM_PORTABLE && !canImport(CoreText)
            var copy = source
            for range in ranges { copy.addAttribute(.foregroundColor, value: LoomColor.clear, range: range) }
            return Self(input: copy)
            #else
            let text = NSMutableAttributedString(attributedString: storage)
            for range in ranges { text.applyForeground(.clear, in: range) }
            return Self(storage: text)
            #endif
        }

        public func layout(width: CGFloat, lineLimit: Int? = nil, alignment: LoomTextAlignment = .leading, truncation: LoomLineTruncation = LoomCoreTextBackend.truncation(.end)) -> LoomHostTextLayout? {
            host(stacked(width: width, lineLimit: lineLimit, alignment: alignment, truncation: truncation))
        }

        public func singleLine(maxWidth: CGFloat) -> LoomHostTextLayout? {
            host(stacked(width: maxWidth, alignment: .center, mode: .singleLine))
        }

        func stacked(width: CGFloat, lineLimit: Int? = nil, alignment: LoomTextAlignment = .leading, truncation: LoomLineTruncation = LoomCoreTextBackend.truncation(.end), mode: LoomTextLineMode = .standard, wrapsBeforeTruncating: Bool = false, alignsToSystemBaseline: Bool = true) -> LoomCoreTextBackend.Shaped? {
            LoomCoreTextBackend.stacked(source, width: width, lineLimit: lineLimit, alignment: alignment, truncation: truncation, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating, alignsToSystemBaseline: alignsToSystemBaseline)
        }

        private func host(_ stacked: LoomCoreTextBackend.Shaped?) -> LoomHostTextLayout? {
            stacked.flatMap {
                LoomHostTextLayout(lines: $0.lines, origins: $0.origins, size: $0.size, lineHeight: $0.lineHeight, string: hostString, paletteIdentity: 0, supported: true)
            }
        }

        public func fitting(width: CGFloat) -> (label: Self, truncated: Bool) {
            guard length > 0, width > 0 else { return (self, length > 0) }
            guard line.metrics.width > width else { return (self, false) }
            let tail = NSAttributedString(string: "\u{2026}", attributes: storage.attributes(at: length - 1, effectiveRange: nil))
            let remaining = width - LoomTypesetter.line(tail).metrics.width
            guard remaining > 0 else { return (Self(storage: tail), true) }
            let last = min(breaker.clusterEnd(at: 0, width: remaining), length - 1)
            let count = NSMaxRange((string as NSString).rangeOfComposedCharacterSequence(at: last))
            let result = NSMutableAttributedString(attributedString: storage.attributedSubstring(from: NSRange(location: 0, length: count)))
            guard LoomTypesetter.line(result).metrics.width <= remaining else { return (Self(storage: tail), true) }
            result.append(tail)
            return (Self(storage: result), true)
        }

        public func hostLayout(
            lines: [LoomShapedLine], origins: [CGPoint], size: CGSize, lineHeight: CGFloat, paletteIdentity: Int,
            fills: [(rect: CGRect, color: LoomColor)] = [], spoilers: [(range: NSRange, rect: CGRect)] = [],
            spoilerColor: LoomColor? = nil, emojis: [(range: NSRange, id: String, rect: CGRect)] = [],
            lineFills: [[(rect: CGRect, color: LoomColor)]] = [], onSpoilerReveal: (() -> Void)? = nil
        ) -> LoomHostTextLayout? {
            LoomHostTextLayout(lines: lines, origins: origins, size: size, lineHeight: lineHeight, string: hostString,
                               paletteIdentity: paletteIdentity, supported: lines.count == origins.count,
                               fills: fills, vouchedKeys: LoomCoreTextBackend.hostLayoutVouchedKeys, spoilers: spoilers,
                               spoilerColor: spoilerColor, emojis: emojis, lineFills: lineFills, onSpoilerReveal: onSpoilerReveal)
        }

        public func paragraph(width: CGFloat, lineLimit: Int? = nil, truncationReserve: CGFloat = 0, topLeadingCutout: CGSize? = nil) -> TextSystem.AttributedParagraphShape {
            TextSystem.shapeAttributedParagraph(self, width: width, lineLimit: lineLimit, truncationReserve: truncationReserve, topLeadingCutout: topLeadingCutout)
        }

        public func ellipsis(font: LoomFont, color: LoomColor) -> LoomShapedLine {
            LoomCoreTextBackend.ellipsis(font: font, color: color)
        }

        func removingStrikethrough() -> Self {
            #if LOOM_PORTABLE && !canImport(CoreText)
            var copy = source
            copy.removeStrike()
            return Self(input: copy)
            #else
            let result = NSMutableAttributedString(attributedString: storage)
            result.removeAttribute(.strikethroughStyle, range: NSRange(location: 0, length: result.length))
            return Self(storage: result)
            #endif
        }
    }

    public final class LabelLayout {
        public let label: Label
        public let lineLimit: Int
        public let truncation: LoomLineTruncation
        public let width: CGFloat
        public let alignment: LoomTextAlignment
        public let lines: [LoomShapedLine]
        public let origins: [CGPoint]
        public let size: CGSize
        public let lineHeight: CGFloat

        public init(_ label: Label, lineLimit: Int = 1, truncation: LoomLineTruncation = LoomCoreTextBackend.truncation(.end), width: CGFloat = .greatestFiniteMagnitude, alignment: LoomTextAlignment = .leading) {
            self.label = label
            self.lineLimit = lineLimit
            self.truncation = truncation
            self.width = width
            self.alignment = alignment
            let shaped = label.stacked(width: width, lineLimit: lineLimit, alignment: alignment, truncation: truncation, alignsToSystemBaseline: false)
            lines = shaped?.lines ?? []
            origins = shaped?.origins ?? []
            size = shaped?.size ?? .zero
            lineHeight = shaped?.lineHeight ?? 0
        }

        public static func reusing(_ previous: LabelLayout?, _ label: Label, lineLimit: Int = 1, truncation: LoomLineTruncation = LoomCoreTextBackend.truncation(.end), width: CGFloat = .greatestFiniteMagnitude, alignment: LoomTextAlignment = .leading) -> LabelLayout {
            if let previous, previous.lineLimit == lineLimit, previous.truncation == truncation, previous.width == width, previous.alignment == alignment, previous.label == label {
                return previous
            }
            return LabelLayout(label, lineLimit: lineLimit, truncation: truncation, width: width, alignment: alignment)
        }

        public var numberOfLines: Int { lines.count }

        public var firstLine: (line: LoomShapedLine, frame: CGRect)? {
            guard let line = lines.first, let origin = origins.first else { return nil }
            return (line, CGRect(x: 0, y: origin.y, width: ceil(LoomTypesetter.lineWidth(line)), height: lineHeight))
        }

        public var firstLineWidth: CGFloat { firstLine?.frame.width ?? 0 }

        public func penOffset(_ line: LoomShapedLine, width: CGFloat) -> CGFloat {
            line.pen(flush: alignment == .center ? 0.5 : 0, width: width)
        }
    }
}

extension LoomCoreTextBackend.Label: LoomParagraphText {
    public func lineBreaker(offset: Double) -> LoomLineBreaking {
        LoomTypesetter.breaker(storage, offset: offset)
    }

    public func foregroundColor(at location: Int, effectiveRange: inout NSRange) -> LoomColor? {
        LoomCoreTextBackend.storedColor(storage.attribute(LoomCoreTextBackend.storedColorKey, at: location, effectiveRange: &effectiveRange))
    }

    public func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void) {
        storage.enumerateAttributes(in: range, options: []) { fields, range, _ in
            body(range, LoomDecorationRun(font: LoomFont.attribute(fields[.font]), color: LoomCoreTextBackend.storedColor(fields[LoomCoreTextBackend.storedColorKey]),
                                          strikethrough: fields[.strikethroughStyle] != nil, underline: fields[.underlineStyle] != nil))
        }
    }
}

extension LoomCoreTextBackend.Label.Span {
    func fields(fallback: LoomColor?, usesDefault: Bool) -> [NSAttributedString.Key: Any] {
        var fields: [NSAttributedString.Key: Any] = [:]
        fields[.font] = font
        fields[.init("LoomSpanIdentity")] = identity
        fields[.underlineStyle] = underline ? 1 : underlineStyle
        fields[.strikethroughStyle] = strikethrough ? 1 : strikeStyle
        fields[.baselineOffset] = baseline
        fields[LoomTypesetter.spacerKey] = spacer.flatMap(LoomTypesetter.field)
        fields[.kern] = kern.map(Double.init)
        applyPlatformFields(into: &fields, fallback: fallback, usesDefault: usesDefault)
        return fields
    }

    public func replacingText(_ text: String, font: LoomFont? = nil) -> Self {
        var result = self
        result.text = text
        if let font { result.font = font }
        return result
    }
}

extension TextSystem {
    static func truncate(_ original: LoomShapedLine, maxWidth: CGFloat, truncation: LoomLineTruncation,
                         token: () -> LoomShapedLine) -> (line: LoomShapedLine, truncated: Bool, source: LoomShapedLine?) {
        let result = LoomTypesetter.truncate(original, maxWidth: maxWidth, truncation: truncation, token: token)
        return (result.line, result.truncated, result.truncated ? original : nil)
    }
}
