import AppKit
import LoomCore

public final class LoomCoreTextLayout: LoomTextLayout {
    public let host: LoomHostTextLayout
    public let lineGeometry: [LoomTextLine]
    public let truncated: Bool

    public let selectionText: NSAttributedString?
    public let paragraph: TextSystem.AttributedParagraphShape?

    init(host: LoomHostTextLayout, truncated: Bool, selectionText: NSAttributedString?, paragraph: TextSystem.AttributedParagraphShape? = nil) {
        self.selectionText = selectionText
        self.paragraph = paragraph
        self.host = host
        self.truncated = truncated
        lineGeometry = zip(host.lines, host.origins).map { line, origin in
            let range = CTLineGetStringRange(line)
            return LoomTextLine(range: NSRange(location: range.location, length: range.length), origin: origin,
                                width: TextSystem.attributedLineWidth(line),
                                rightToLeft: TextSystem.attributedLineContainsRightToLeftRuns(line), glyphCount: CTLineGetGlyphCount(line))
        }
    }

    public var size: CGSize { host.size }
    public var lineHeight: CGFloat { host.lineHeight }

    private func lineIndex(atY y: CGFloat) -> Int? {
        guard !lineGeometry.isEmpty else { return nil }
        for index in 0 ..< lineGeometry.count - 1 where y < (lineGeometry[index].origin.y + lineGeometry[index + 1].origin.y) / 2 {
            return index
        }
        return lineGeometry.count - 1
    }

    public func characterIndex(at point: CGPoint) -> Int? {
        guard let index = lineIndex(atY: point.y) else { return nil }
        let origin = lineGeometry[index].origin
        let found = CTLineGetStringIndexForPosition(host.lines[index], CGPoint(x: point.x - origin.x, y: 0))
        return found == kCFNotFound ? nil : found
    }

    public func offset(ofCharacter index: Int) -> CGPoint? {
        guard index >= 0, index <= host.string.length else { return nil }
        let inside = lineGeometry.firstIndex { NSLocationInRange(index, $0.range) }
        guard let line = inside ?? lineGeometry.lastIndex(where: { NSMaxRange($0.range) == index }) else { return nil }
        let origin = lineGeometry[line].origin
        return CGPoint(x: origin.x + CTLineGetOffsetForStringIndex(host.lines[line], index, nil), y: origin.y)
    }

    public func draw(in context: CGContext, at origin: CGPoint) {
        for (line, lineOrigin) in zip(host.lines, host.origins) {
            context.textPosition = CGPoint(x: origin.x + lineOrigin.x, y: origin.y + lineOrigin.y)
            CTLineDraw(line, context)
        }
    }
}

public final class LoomCoreTextBackend: LoomTextBackend {
    public static let shared = LoomCoreTextBackend()

    struct Shaped {
        let lines: [CTLine]
        let origins: [CGPoint]
        let size: CGSize
        let lineHeight: CGFloat
        let truncated: Bool
        var paragraph: TextSystem.AttributedParagraphShape? = nil
    }

    private struct LayoutKey: Hashable {
        let request: LoomTextRequest
        let nativeFont: LoomFont?
        let nativeInk: CGColor?
        let nativeFaces: NativeFaces?
        let palette: Int
        let fonts: Int

        static func == (lhs: Self, rhs: Self) -> Bool {
            lhs.palette == rhs.palette && lhs.fonts == rhs.fonts && lhs.nativeFont == rhs.nativeFont && lhs.nativeInk == rhs.nativeInk && lhs.nativeFaces == rhs.nativeFaces &&
                lhs.request == rhs.request && (lhs.request.text === rhs.request.text || lhs.request.text.string.utf8.elementsEqual(rhs.request.text.string.utf8))
        }
    }

    private struct WidthKey: Hashable {
        let text: String
        let font: FontSpec
        let trailingWhitespace: Bool
        let palette: Int
        let fonts: Int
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

    public var shapedCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return shapes
    }

    public init(layoutLimit: Int = 1024, costLimit: Int = 4 * 1024 * 1024, widthLimit: Int = 2048) {
        self.layoutLimit = layoutLimit
        self.costLimit = costLimit
        self.widthLimit = widthLimit
    }

    public var cachedLayouts: Int {
        lock.lock()
        defer { lock.unlock() }
        return layouts.count + previousLayouts.count
    }

    public func removeAll() {
        lock.lock()
        layouts.removeAll()
        previousLayouts.removeAll()
        widths.removeAll()
        previousWidths.removeAll()
        layoutCost = 0
        lock.unlock()
    }

    public func layout(_ request: LoomTextRequest, palette: LoomTextPalette) -> LoomTextLayout? {
        coreLayout(request, theme: palette as? LoomTheme ?? .light)
    }

    public func lineHeight(_ font: FontSpec, palette: LoomTextPalette) -> CGFloat {
        let resolved = LoomTextMetrics.font(font, theme: palette as? LoomTheme)
        return floor(CTFontGetAscent(resolved) + CTFontGetDescent(resolved))
    }

    public func width(_ text: String, font: FontSpec, trailingWhitespace: Bool, palette: LoomTextPalette) -> CGFloat {
        guard !text.isEmpty else { return 0 }
        let key = WidthKey(text: text, font: font, trailingWhitespace: trailingWhitespace, palette: palette.identity, fonts: LoomTextMetrics.fontsRevision)
        lock.lock()
        if let cached = widths[key] ?? previousWidths[key] {
            lock.unlock()
            return cached
        }
        lock.unlock()
        let line = Self.line(text, font: LoomTextMetrics.font(font, theme: palette as? LoomTheme))
        let width = CTLineGetTypographicBounds(line, nil, nil, nil)
        let result = CGFloat(trailingWhitespace ? width : width - CTLineGetTrailingWhitespaceWidth(line))
        lock.lock()
        guard widthLimit > 0, text.utf8.count <= 4096 else {
            lock.unlock()
            return result
        }
        if widths.count >= widthLimit {
            previousWidths = widths
            widths.removeAll(keepingCapacity: true)
        }
        widths[key] = result
        lock.unlock()
        return result
    }

    public func coreLayout(_ request: LoomTextRequest, theme: LoomTheme, nativeFont: LoomFont? = nil, nativeInk: CGColor? = nil,
                           nativeFaces: NativeFaces? = nil) -> LoomCoreTextLayout? {
        guard !request.text.string.isEmpty, request.maxWidth.isFinite, request.maxWidth > 0 else { return nil }
        let key = LayoutKey(request: request, nativeFont: nativeFont, nativeInk: nativeInk, nativeFaces: nativeFaces, palette: theme.identity, fonts: LoomTextMetrics.fontsRevision)
        lock.lock()
        if let cached = layouts[key] {
            lock.unlock()
            return cached
        }
        if let previous = previousLayouts.removeValue(forKey: key) {
            store(previous, for: key)
            lock.unlock()
            return previous
        }
        lock.unlock()
        guard let made = make(key, theme: theme) else { return nil }
        lock.lock()
        shapes += 1
        if let cached = layouts[key] ?? previousLayouts[key] {
            lock.unlock()
            return cached
        }
        store(made, for: key)
        lock.unlock()
        return made
    }

    private func store(_ layout: LoomCoreTextLayout, for key: LayoutKey) {
        let cost = layout.host.estimatedCost + (layout.selectionText?.length ?? 0) * 2 + layout.lineGeometry.count * MemoryLayout<LoomTextLine>.stride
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
        let rich = request.text.rich
        let quotes = rich.quotes
        guard let attributed = LoomSpanShaper.attributed(rich, font: request.font, color: request.color, theme: theme, resolvesInk: true,
                                                       nativeFont: key.nativeFont, nativeInk: key.nativeInk, nativeFaces: key.nativeFaces, allowsQuotes: request.lineMode == .standard) else { return nil }
        let shaped: Shaped
        var boxes: [TextQuote] = []
        if quotes.isEmpty {
            guard let result = Self.shape(attributed.text, maxWidth: request.maxWidth, alignment: request.alignment,
                                          lineLimit: request.lineLimit == 0 ? nil : request.lineLimit,
                                          truncation: Self.truncation(request.truncation), mode: request.lineMode, alignsToSystemBaseline: request.alignsToSystemBaseline,
                                          wrapsBeforeTruncating: request.wrapsBeforeTruncating,
                                          embedded: key.nativeFaces == nil ? [] : attributed.emojis.map(\.range), pixelScale: request.pixelScale) else { return nil }
            shaped = result
        } else {
            let font = key.nativeFont ?? LoomTextMetrics.font(request.font, theme: theme)
            let metrics = LoomTypesetter.lineHeight(font)
            let breaker = LoomTypesetter.Breaker(CTTypesetterCreateWithAttributedString(attributed.text), length: attributed.text.length)
            let result = TextSystem.quotedLines(breaker, text: attributed.text, width: request.maxWidth, limit: request.lineLimit > 0 ? request.lineLimit : Int.max,
                                                quotes: quotes, lineHeight: metrics.height, spacing: metrics.spacing, truncation: Int(request.truncation.rawValue),
                                                attrs: Style(font: font), font: request.font, theme: theme)
            boxes = result.boxes
            shaped = Shaped(lines: result.lines, origins: result.origins, size: CGSize(width: result.width, height: result.height),
                            lineHeight: metrics.height, truncated: result.truncated)
        }
        let length = attributed.text.length
        let placed = attributed.emojis.filter { $0.range.location >= 0 && $0.range.length > 0 && NSMaxRange($0.range) <= length }
        let emojis: [(range: NSRange, id: String, rect: CGRect)]
        if let paragraph = shaped.paragraph, key.nativeFaces != nil {
            emojis = paragraph.embeddedItems.compactMap { item in
                attributed.emojis.indices.contains(item.index) ? (range: item.range, id: attributed.emojis[item.index].id, rect: item.rect) : nil
            }
        } else {
            let rects = placed.isEmpty ? [] : LoomEmbeddedText.rects(placed.map(\.range), lines: shaped.lines, origins: shaped.origins)
            emojis = zip(placed, rects).compactMap { emoji, rect in rect.map { (range: emoji.range, id: emoji.id, rect: $0) } }
        }
        guard var host = LoomHostTextLayout(lines: shaped.lines, origins: shaped.origins, size: shaped.size, lineHeight: shaped.lineHeight,
                                            string: attributed.text.string, paletteIdentity: theme.identity, supported: true,
                                            emojis: emojis, trusted: true) else { return nil }
        if !request.text.isPlain {
            host.attach(request.text, quotes: boxes, scale: theme.resolvedImageScale(fallback: request.pixelScale ?? 2))
        }
        if !attributed.links.isEmpty { host = host.withLinks(attributed.links, paletteIdentity: theme.identity) }
        return LoomCoreTextLayout(host: host, truncated: shaped.truncated,
                                  selectionText: key.nativeFont == nil ? nil : attributed.text.copy() as? NSAttributedString,
                                  paragraph: shaped.paragraph)
    }

    static func truncation(_ key: UInt8) -> CTLineTruncationType {
        key == 1 ? .middle : key == 2 ? .start : .end
    }

    static func truncated(_ line: LoomShapedLine, width: CGFloat, _ key: UInt8, token: LoomShapedLine) -> LoomShapedLine? {
        LoomTypesetter.truncated(line, width: width, truncation: truncation(key), token: token)
    }

    static func truncation(_ truncation: LoomTextTruncation) -> CTLineTruncationType {
        switch truncation {
        case .end: return .end
        case .middle: return .middle
        case .start: return .start
        }
    }

    static func shape(_ text: NSAttributedString, maxWidth: CGFloat, alignment: LoomTextAlignment, lineLimit: Int?, truncation: CTLineTruncationType, mode: LoomTextLineMode = .standard,
                      alignsToSystemBaseline: Bool = true, wrapsBeforeTruncating: Bool = false, embedded: [NSRange] = [], pixelScale: CGFloat? = nil) -> Shaped? {
        guard text.length > 0, maxWidth.isFinite, maxWidth > 0,
              let font = LoomFont.attribute(text.attribute(.font, at: 0, effectiveRange: nil)) else { return nil }

        if mode == .textView {
            var options = TextSystem.AttributedParagraphOptions()
            options.rules = .textView
            options.lineLimit = lineLimit
            options.truncation = truncation
            options.penFlush = alignment == .center ? 0.5 : alignment == .trailing ? 1 : 0
            options.embeddedPixelScale = pixelScale
            let paragraph = TextSystem.AttributedParagraph(LoomCoreTextBackend.Label(storage: text), embeddedRanges: embedded, undecoratedRanges: embedded).shape(width: maxWidth, options: options)
            guard !paragraph.lines.isEmpty else { return nil }
            return Shaped(lines: paragraph.lines.map(\.line), origins: paragraph.glyphOrigins(), size: paragraph.size,
                          lineHeight: paragraph.lineHeight, truncated: paragraph.truncated, paragraph: paragraph)
        }
        guard let shaped = LoomTypesetter.lines(text, maxWidth: maxWidth, lineLimit: lineLimit, truncation: truncation, mode: mode, wrapsBeforeTruncating: wrapsBeforeTruncating, token: { site in
            switch site {
            case let .attributes(at):
                return CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: text.attributes(at: at, effectiveRange: nil)))
            case let .lastLine(start, breaker):
                let colorIndex = min(text.length - 1, breaker.clusterEnd(at: start, width: maxWidth))
                let color = text.attribute(.foregroundColor, at: colorIndex, effectiveRange: nil) ?? NSColor.black
                return CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: [.font: font, .foregroundColor: color, LoomCoreTextBackend.truncationTokenKey: true]))
            }
        }) else { return nil }
        let lines = shaped.lines, lineHeight = shaped.lineHeight, spacing = shaped.spacing, width = shaped.width, truncated = shaped.truncated
        let lift = mode != .compact && alignsToSystemBaseline ? LoomTextBaseline.lift(font, lineHeight: lineHeight, spacing: spacing) : 0
        let origins = lines.enumerated().map { index, line in
            let flush: Double
            switch alignment {
            case .leading:
                flush = 0
            case .center:
                flush = 0.5
            case .trailing:
                flush = 1
            case .natural, .naturalTrailing:
                let runs = CTLineGetGlyphRuns(line) as! [CTRun]
                let isRTL: (CTRun) -> Bool = { CTRunGetStatus($0).contains(.rightToLeft) }
                let rightAligned = mode == .standard && !wrapsBeforeTruncating && index + 1 == lineLimit ? TextSystem.attributedLineContainsRightToLeftRuns(line) : runs.first.map(isRTL) ?? false
                flush = (rightAligned == (alignment == .natural)) ? 1 : 0
            }
            let x = mode == .standard && !wrapsBeforeTruncating && flush == 0 && alignment != .naturalTrailing ? 0 : CGFloat(CTLineGetPenOffsetForFlush(line, flush, Double(width)))
            return CGPoint(x: x, y: CGFloat(index) * (lineHeight + spacing) + lineHeight - spacing * 2 + lift)
        }
        let size = CGSize(width: width, height: CGFloat(lines.count) * (lineHeight + spacing))
        return Shaped(lines: lines, origins: origins, size: size, lineHeight: lineHeight, truncated: truncated)
    }

}

extension TextSystem {
    static func prepareGlyphDrawing(emphasized: Bool) {
        guard let context = LoomRasterSpace.context(width: 16, height: 16) else { return }
        context.setAllowsFontSmoothing(false)
        func draw(_ weight: LoomFontWeight) {
            let font = LoomFont.systemFont(ofSize: LoomFont.systemFontSize, weight: weight)
            context.textPosition = CGPoint(x: 0, y: 3)
            CTLineDraw(LoomCoreTextBackend.line("…", font: font), context)
        }
        draw(.regular)
        if emphasized { draw(.semibold) }
    }

    public static func prepareSingleLine(_ text: NSAttributedString, maxWidth: CGFloat) -> LoomHostTextLayout? {
        prepareSingleLine(text, maxWidth: maxWidth, centered: true)
    }

    public static func prepareSingleLine(_ text: NSAttributedString, maxWidth: CGFloat, centered: Bool) -> LoomHostTextLayout? {
        shapeAttributedText(text, maxWidth: maxWidth, alignment: centered ? .center : .leading, mode: .singleLine)
    }

    public static func prepareParagraph(_ text: NSAttributedString, maxWidth: CGFloat, centered: Bool) -> LoomHostTextLayout? {
        return shapeAttributedText(text, maxWidth: maxWidth, alignment: centered ? .center : .leading)
    }

    public static func singleLineHeight(for font: LoomFont) -> CGFloat {
        let metrics = LoomTypesetter.lineHeight(font)
        return metrics.height + metrics.spacing
    }

    static func attributedLineWidth(_ line: CTLine) -> CGFloat {
        LoomTypesetter.lineWidth(line)
    }

    static func truncate(_ original: CTLine, maxWidth: CGFloat, truncation: CTLineTruncationType,
                                 token: () -> CTLine) -> (line: CTLine, truncated: Bool, source: CTLine?) {
        let result = LoomTypesetter.truncate(original, maxWidth: maxWidth, truncation: truncation, token: token)
        return (result.line, result.truncated, result.truncated ? original : nil)
    }

    static func attributedLineContainsRightToLeftRuns(_ line: CTLine) -> Bool {
        (CTLineGetGlyphRuns(line) as! [CTRun]).contains { CTRunGetStatus($0).contains(.rightToLeft) }
    }

    public static func shapeAttributedText(_ text: NSAttributedString, maxWidth: CGFloat, alignment: AttributedTextAlignment, lineLimit: Int? = nil, truncation: CTLineTruncationType = .end, mode: LoomTextLineMode = .standard, vouchedKeys: Set<String> = []) -> LoomHostTextLayout? {
        guard let shaped = LoomCoreTextBackend.shape(text, maxWidth: maxWidth, alignment: alignment, lineLimit: lineLimit, truncation: truncation, mode: mode) else { return nil }
        return LoomHostTextLayout(lines: shaped.lines, origins: shaped.origins, size: shaped.size, lineHeight: shaped.lineHeight,
                                  string: text, paletteIdentity: 0, supported: true, vouchedKeys: vouchedKeys)
    }
}

extension PickerEmojiRaster {
    private static let verifiedFont: CTFont? = {
        let line = LoomCoreTextBackend.line("😀", font: .systemFont(ofSize: 26))
        guard let run = (CTLineGetGlyphRuns(line) as? [CTRun])?.first,
              let font = run.font else { return nil }
        guard CTFontCopyPostScriptName(font) as String == ".AppleColorEmojiUI",
              CTFontCopyName(font, kCTFontVersionNameKey) as String? == "22.0d3e2",
              CTFontGetGlyphCount(font) == 3844 else { return nil }
        return font
    }()

    final class Run {
        let font: CTFont
        let glyphs: [CGGlyph]
        let positions: [CGPoint]

        init?(_ line: CTLine) {
            guard let verifiedFont else { return nil }
            let runs = CTLineGetGlyphRuns(line) as NSArray
            guard runs.count == 1 else { return nil }
            let run = runs[0] as! CTRun
            let count = CTRunGetGlyphCount(run)
            guard PickerEmojiPlan.glyphCounts.contains(count), CTRunGetTextMatrix(run).isIdentity,
                  let font = run.font, CFEqual(font, verifiedFont) else { return nil }
            var glyphs = [CGGlyph](repeating: 0, count: count)
            var positions = [CGPoint](repeating: .zero, count: count)
            let range = CFRange(location: 0, length: count)
            CTRunGetGlyphs(run, range, &glyphs)
            CTRunGetPositions(run, range, &positions)
            guard PickerEmojiPlan.accepts(glyphs: glyphs, positions: positions) else { return nil }
            self.font = font
            self.glyphs = glyphs
            self.positions = positions
        }

        func draw(in ctx: CGContext) { CTFontDrawGlyphs(font, glyphs, positions, glyphs.count, ctx) }
    }
}

extension LoomCoreTextBackend {
    public struct Label: Hashable {
        let storage: NSAttributedString

        public init(_ text: String, font: LoomFont, color: CGColor? = nil, alignment: NSTextAlignment? = nil, lineBreak: NSLineBreakMode? = nil, kern: CGFloat? = nil) {
            var fields: [NSAttributedString.Key: Any] = [.font: font]
            if let color { fields[.foregroundColor] = color.native }
            if let alignment {
                let paragraph = NSMutableParagraphStyle()
                paragraph.alignment = alignment
                if let lineBreak { paragraph.lineBreakMode = lineBreak }
                fields[.paragraphStyle] = paragraph
            }
            if let kern { fields[.kern] = kern }
            storage = NSAttributedString(string: text, attributes: fields)
        }

        public init(input: NSAttributedString) {
            storage = NSAttributedString(attributedString: input)
        }

        public static let empty = Label(storage: NSAttributedString())

        init?(spans: Value, theme: LoomTheme) {
            let rich = LoomSpans.parse(spans)
            let source = rich.string as NSString
            let result = NSMutableAttributedString()
            for run in rich.runs where run.location >= 0 && run.length > 0 && run.range.upperBound <= source.length {
                let font = LoomFont.systemFont(ofSize: CGFloat(run.size ?? 13), weight: LoomTheme.weight(run.weight ?? "regular"))
                let ink = theme.color(run.color, default: "text")
                result.append(Label(source.substring(with: run.range), font: font, color: ink).storage)
            }
            guard result.length > 0 else { return nil }
            storage = result
        }

        public var string: String { storage.string }
        public var length: Int { storage.length }
        public var typesetter: CTTypesetter { CTTypesetterCreateWithAttributedString(storage) }

        private static let newlines = CFCharacterSetCreateWithBitmapRepresentation(nil, CFCharacterSetCreateBitmapRepresentation(nil, CFCharacterSetGetPredefined(.newline)))!
        private static let directionChanges = CharacterSet.newlines.union(CharacterSet(charactersIn: "\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}"))

        var startsWithLetter: Bool {
            guard length > 0 else { return false }
            let text = CFAttributedStringGetString(storage)!
            let first = CFStringGetCharacterAtIndex(text, 0)
            if first < 0x80 { return (65...90).contains(first) || (97...122).contains(first) }
            return string.first?.isLetter == true
        }

        var containsNewline: Bool {
            guard length > 0 else { return false }
            let text = CFAttributedStringGetString(storage)!
            return CFStringFindCharacterFromSet(text, Self.newlines, CFRange(location: 0, length: length), [], nil)
        }

        var isSingleParagraph: Bool {
            let text = CFAttributedStringGetString(storage)!
            return !CFStringFindCharacterFromSet(text, Self.directionChanges as CFCharacterSet, CFRange(location: 0, length: length), [], nil)
        }

        var breaker: LoomTypesetter.Breaker { LoomTypesetter.Breaker(typesetter, length: length) }

        func tailBreaker(at start: Int) -> LoomTypesetter.Breaker? {
            let text = CFAttributedStringGetString(storage)!
            func latin(_ i: Int) -> Bool {
                let code = CFStringGetCharacterAtIndex(text, i)
                return (65...90).contains(code) || (97...122).contains(code)
            }
            guard start > 128, latin(0) else { return nil }
            var boundary = start - LoomTypesetter.Breaker.tailLead
            while boundary > 0 && !(latin(boundary) && CFStringGetCharacterAtIndex(text, boundary - 1) == 32) {
                boundary -= 1
            }
            return boundary > 0 ? LoomTypesetter.Breaker(tailOf: storage, from: boundary) : nil
        }

        func matches(_ previous: Self, from start: Int, to end: Int) -> Bool {
            guard start < end, end < length, end < previous.length else { return false }
            let range = CFRange(location: start, length: end - start)
            let before = CFStringCreateWithSubstring(nil, CFAttributedStringGetString(previous.storage), range)
            guard CFStringCompareWithOptions(CFAttributedStringGetString(storage), before, range, []) == .compareEqualTo else { return false }
            var index = start
            while index < end {
                var a = CFRange(), b = CFRange()
                let lhs = CFAttributedStringGetAttributes(storage, index, &a)
                let rhs = CFAttributedStringGetAttributes(previous.storage, index, &b)
                guard CFEqual(lhs, rhs) else { return false }
                index = min(a.location + a.length, b.location + b.length)
            }
            return true
        }

        public func layout(width: CGFloat, lineLimit: Int? = nil, alignment: LoomTextAlignment = .leading, truncation: CTLineTruncationType = .end) -> LoomHostTextLayout? {
            TextSystem.shapeAttributedText(storage, maxWidth: width, alignment: alignment, lineLimit: lineLimit, truncation: truncation)
        }

        public func replacingForeground(withAttribute key: String) -> Self {
            guard storage.length > 0, let color = storage.attribute(.init(key), at: 0, effectiveRange: nil) else { return self }
            let result = NSMutableAttributedString(attributedString: storage)
            result.recolor(color, NSRange(location: 0, length: result.length))
            return Self(input: result)
        }

        public static func spans(_ spans: Value, font: FontSpec, color: ColorRef? = nil, theme: LoomTheme) -> Self? {
            let rich = LoomSpans.parse(spans)
            guard !rich.string.isEmpty, let shaped = LoomSpanShaper.attributed(rich, font: font, color: color, theme: theme, resolvesInk: true) else { return nil }
            return Self(storage: shaped.text)
        }

        public func replacingForeground(_ color: CGColor) -> Self {
            let result = NSMutableAttributedString(attributedString: storage)
            result.recolor(color.native, NSRange(location: 0, length: result.length))
            return Self(input: result)
        }

        public func singleLine(maxWidth: CGFloat) -> LoomHostTextLayout? {
            TextSystem.prepareSingleLine(storage, maxWidth: maxWidth)
        }

        public func hostLayout(
            lines: [CTLine], origins: [CGPoint], size: CGSize, lineHeight: CGFloat, paletteIdentity: Int,
            fills: [(rect: CGRect, color: CGColor)] = [], spoilers: [(range: NSRange, rect: CGRect)] = [],
            spoilerColor: CGColor? = nil, emojis: [(range: NSRange, id: String, rect: CGRect)] = [],
            lineFills: [[(rect: CGRect, color: CGColor)]] = [], onSpoilerReveal: (() -> Void)? = nil
        ) -> LoomHostTextLayout? {
            LoomHostTextLayout(lines: lines, origins: origins, size: size, lineHeight: lineHeight, string: storage,
                               paletteIdentity: paletteIdentity, supported: lines.count == origins.count,
                               fills: fills, vouchedKeys: [kCTRunDelegateAttributeName as String], spoilers: spoilers,
                               spoilerColor: spoilerColor, emojis: emojis, lineFills: lineFills, onSpoilerReveal: onSpoilerReveal)
        }

        public var size: CGSize { storage.size() }
        public var line: CTLine { CTLineCreateWithAttributedString(storage) }
        public var firstFont: LoomFont? { storage.length == 0 ? nil : LoomFont.attribute(storage.attribute(.font, at: 0, effectiveRange: nil)) }
        public var firstColor: CGColor? { foreground(at: 0) }
        public var fontAndColorRuns: [(font: LoomFont, color: CGColor)]? {
            var runs: [(font: LoomFont, color: CGColor)] = []
            var plain = true
            storage.enumerateAttributes(in: NSRange(location: 0, length: storage.length)) { attributes, _, stop in
                guard attributes.keys.allSatisfy({ $0 == .font || $0 == .foregroundColor }),
                      let font = LoomFont.attribute(attributes[.font]), let color = attributes[.foregroundColor] as? NSColor else {
                    plain = false
                    stop.pointee = true
                    return
                }
                runs.append((font, color.cgColor))
            }
            return plain ? runs : nil
        }

        public func foreground(at index: Int) -> CGColor? {
            index >= 0 && index < storage.length ? (storage.attribute(.foregroundColor, at: index, effectiveRange: nil) as? NSColor)?.cgColor : nil
        }
        public var bridged: NSAttributedString { storage }
        public func draw(at point: CGPoint) { storage.draw(at: point) }
        public func draw(in rect: CGRect) { storage.draw(in: rect) }
    }

    public final class LabelLayout {
        public let label: Label
        public let lineLimit: Int
        public let truncation: CTLineTruncationType
        public let width: CGFloat
        public let alignment: LoomTextAlignment
        public let lines: [CTLine]
        public let origins: [CGPoint]
        public let size: CGSize
        public let lineHeight: CGFloat

        public init(_ label: Label, lineLimit: Int = 1, truncation: CTLineTruncationType = .end, width: CGFloat = .greatestFiniteMagnitude, alignment: LoomTextAlignment = .leading) {
            self.label = label
            self.lineLimit = lineLimit
            self.truncation = truncation
            self.width = width
            self.alignment = alignment
            let shaped = LoomCoreTextBackend.shape(label.storage, maxWidth: width, alignment: alignment, lineLimit: lineLimit, truncation: truncation, alignsToSystemBaseline: false)
            lines = shaped?.lines ?? []
            origins = shaped?.origins ?? []
            size = shaped?.size ?? .zero
            lineHeight = shaped?.lineHeight ?? 0
        }

        public static func reusing(_ previous: LabelLayout?, _ label: Label, lineLimit: Int = 1, truncation: CTLineTruncationType = .end, width: CGFloat = .greatestFiniteMagnitude, alignment: LoomTextAlignment = .leading) -> LabelLayout {
            if let previous, previous.lineLimit == lineLimit, previous.truncation == truncation, previous.width == width, previous.alignment == alignment, previous.label == label {
                return previous
            }
            return LabelLayout(label, lineLimit: lineLimit, truncation: truncation, width: width, alignment: alignment)
        }

        public var numberOfLines: Int { lines.count }

        public var firstLine: (line: CTLine, frame: CGRect)? {
            guard let line = lines.first, let origin = origins.first else { return nil }
            return (line, CGRect(x: 0, y: origin.y, width: ceil(TextSystem.attributedLineWidth(line)), height: lineHeight))
        }

        public var firstLineWidth: CGFloat { firstLine?.frame.width ?? 0 }

        public func drawFirstLine(in context: CGContext, at origin: CGPoint, filter: LoomHostTextContentFilter? = nil) {
            guard let (line, frame) = firstLine else { return }
            TextBox.configureGlyphDrawing(in: context, smooth: abs(context.ctm.a) <= 1)
            context.textPosition = CGPoint(x: origin.x + penOffset(line, width: size.width), y: origin.y + frame.minY)
            if let filter { filter.draw(line, in: context) }
            else { CTLineDraw(line, context) }
        }

        public func penOffset(_ line: CTLine, width: CGFloat) -> CGFloat {
            CGFloat(CTLineGetPenOffsetForFlush(line, alignment == .center ? 0.5 : 0, Double(width)))
        }
    }

    public static func line(_ text: String, font: LoomFont? = nil, ink: CGColor? = nil, kern: CGFloat? = nil, fromContext: Bool = false) -> CTLine {
        var fields: [NSAttributedString.Key: Any] = [:]
        if let font { fields[.font] = font }
        if let ink { fields[.init(kCTForegroundColorAttributeName as String)] = ink }
        if let kern { fields[.kern] = kern }
        if fromContext { fields[.init(kCTForegroundColorFromContextAttributeName as String)] = true }
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: fields))
    }

    public static func fittedLine(_ text: String, font: LoomFont, ink: CGColor? = nil, kern: CGFloat? = nil, width: CGFloat) -> CTLine {
        let full = line(text, font: font, ink: ink, kern: kern)
        let ellipsis = line("\u{2026}", font: font, ink: ink, kern: kern)
        return CTLineCreateTruncatedLine(full, Double(width), .end, ellipsis) ?? full
    }

    static func ink(_ attributes: NSDictionary) -> Any? {
        attributes[kCTForegroundColorAttributeName] ?? attributes[NSAttributedString.Key.foregroundColor.rawValue]
    }

    public static func glyphColor(_ run: CTRun) -> CGColor? {
        guard let value = ink(CTRunGetAttributes(run) as NSDictionary) else { return nil }
        if let color = value as? NSColor { return color.cgColor }
        return CFGetTypeID(value as CFTypeRef) == CGColor.typeID ? (value as! CGColor) : nil
    }
}

struct LoomDrawnLine {
    private let line: CTLine

    init(_ line: CTLine) { self.line = line }

    static func capHeight(of font: CTFont) -> CGFloat { CTFontGetCapHeight(font) }
    static func height(of font: CTFont) -> CGFloat { CTFontGetAscent(font) + CTFontGetDescent(font) }

    var extent: LoomLineExtent {
        var ascent: CGFloat = 0, descent: CGFloat = 0
        let width = CTLineGetTypographicBounds(line, &ascent, &descent, nil)
        return LoomLineExtent(width: CGFloat(width), ascent: ascent, descent: descent)
    }

    func draw(in context: CGContext) { CTLineDraw(line, context) }

    func image(scale: CGFloat) -> (CGImage?, CGSize) {
        let extent = extent, plan = LoomLineBitmapPlan(extent, scale: scale)
        guard let context = LoomRasterSpace.context(width: plan.width, height: plan.height, space: CGColorSpaceCreateDeviceRGB()) else { return (nil, plan.size) }
        context.setAllowsAntialiasing(true)
        context.setShouldAntialias(true)
        context.setAllowsFontSmoothing(false)
        context.setShouldSmoothFonts(false)
        context.scaleBy(x: plan.scale, y: plan.scale)
        context.textPosition = CGPoint(x: 0, y: extent.descent)
        draw(in: context)
        return (context.makeImage(), plan.size)
    }
}

extension LoomCoreTextBackend.Label {
    public typealias Spacer = LoomTextSpacer

    public struct Span {
        public var text: String
        public var font: LoomFont?
        public var color: CGColor?
        public var background: CGColor?
        public var underline = false
        public var strikethrough = false
        public var baseline: Double?
        public var link: String?
        public var linkValue: Any?
        public var attachment: NSTextAttachment?
        public var spacer: Spacer?
        public var alignment: NSTextAlignment?
        public var underlineStyle: Int?
        public var strikeStyle: Int?
        public var inkFromContext = false
        public var identity: Int?
        public var kern: CGFloat?

        public init(_ text: String, font: LoomFont?, color: CGColor? = nil, underline: Bool = false) {
            self.color = color
            self.underline = underline
            self.text = text
            self.font = font
        }

        public func replacingText(_ text: String, font: LoomFont? = nil) -> Self {
            var result = self
            result.text = text
            if let font { result.font = font }
            return result
        }
    }

    public func apply(to field: NSTextField) {
        field.attributedStringValue = storage
    }

    public func applyPlaceholder(to field: NSTextField) {
        if field.placeholderAttributedString != storage { field.placeholderAttributedString = storage }
    }

    public var framesetter: CTFramesetter { CTFramesetterCreateWithAttributedString(storage) }

    public func draw(in rect: CGRect, options: NSString.DrawingOptions) {
        storage.draw(with: rect, options: options)
    }

    public func draw(in rect: CGRect, context: CGContext, truncates: Bool = false) {
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        storage.draw(with: rect, options: truncates ? [.usesLineFragmentOrigin, .truncatesLastVisibleLine] : .usesLineFragmentOrigin)
        NSGraphicsContext.restoreGraphicsState()
    }

    public init(spans: [Span]) { self.init(spans: spans, fallback: .labelColor) }

    public init(spans: [Span], color: CGColor?) { self.init(spans: spans, fallback: color?.native) }

    private init(spans: [Span], fallback: NSColor?) {
        let result = NSMutableAttributedString()
        for span in spans where !span.text.isEmpty {
            var fields: [NSAttributedString.Key: Any] = [:]
            fields[.font] = span.font
            if span.inkFromContext {
                fields[.init(kCTForegroundColorFromContextAttributeName as String)] = true
            } else {
                fields[.foregroundColor] = span.color?.native ?? fallback
            }
            fields[.init("LoomSpanIdentity")] = span.identity
            if let alignment = span.alignment {
                let paragraph = NSMutableParagraphStyle()
                paragraph.alignment = alignment
                fields[.paragraphStyle] = paragraph
            }
            fields[.underlineStyle] = span.underlineStyle
            fields[.strikethroughStyle] = span.strikeStyle
            fields[.backgroundColor] = span.background?.native
            fields[.baselineOffset] = span.baseline
            fields[.link] = span.linkValue ?? span.link
            fields[.attachment] = span.attachment
            fields[LoomTypesetter.spacerKey] = span.spacer.flatMap(LoomTypesetter.field)
            fields[.kern] = span.kern
            if span.underline { fields[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            if span.strikethrough { fields[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            result.append(NSAttributedString(string: span.text, attributes: fields))
        }
        storage = result
    }

    public static func markdown(_ text: String, font: LoomFont, boldFont: LoomFont, color: CGColor, linkColor: CGColor) -> Self {
        let parsed = LoomMarkdown.parse(text)
        let result = NSMutableAttributedString(string: parsed.string, attributes: [.font: font, .foregroundColor: color.native])
        for range in parsed.bold where NSMaxRange(range) <= result.length { result.addAttribute(.font, value: boldFont, range: range) }
        for link in parsed.links where NSMaxRange(link.range) <= result.length {
            result.addAttributes([.link: link.target, .foregroundColor: linkColor.native], range: link.range)
        }
        return Self(input: result)
    }

    public func fitting(width: CGFloat) -> (label: Self, truncated: Bool) {
        guard storage.length > 0, width > 0 else { return (self, storage.length > 0) }
        guard CTLineGetTypographicBounds(line, nil, nil, nil) > width else { return (self, false) }
        let tail = Self(input: NSAttributedString(string: "\u{2026}", attributes: storage.attributes(at: storage.length - 1, effectiveRange: nil)))
        let remaining = width - CTLineGetTypographicBounds(tail.line, nil, nil, nil)
        guard remaining > 0 else { return (tail, true) }
        let count = CTTypesetterSuggestClusterBreak(CTTypesetterCreateWithAttributedString(storage), 0, remaining)
        guard count > 0 else { return (tail, true) }
        let prefix = storage.attributedSubstring(from: NSRange(location: 0, length: min(count, storage.length)))
        let result = NSMutableAttributedString(attributedString: prefix)
        result.append(tail.storage)
        return (Self(input: result), true)
    }
}

extension LoomCoreTextBackend {
    static func wordRange(_ text: String, at index: Int) -> NSRange {
        NSAttributedString(string: text).doubleClick(at: index)
    }

    struct DigitSource {
        private let attributed: NSAttributedString
        private static let fromContext = NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String)

        init(box: TextBox, line: CTLine, color: CGColor) {
            let fromContext = Self.fromContext
            func applyFallbackInk(_ attributes: inout [NSAttributedString.Key: Any]) {
                if attributes[fromContext] != nil || (attributes[.foregroundColor] ?? attributes[LoomCoreTextBackend.colorKey]) == nil {
                    attributes[fromContext] = nil
                    attributes[.foregroundColor] = nil
                    attributes[LoomCoreTextBackend.colorKey] = color
                }
            }

            let reconstructed = NSMutableAttributedString(string: box.string as String)
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                let range = run.characterRange
                guard range.length > 0, NSMaxRange(range) <= reconstructed.length else { continue }
                var attributes: [NSAttributedString.Key: Any] = [:]
                for (k, v) in CTRunGetAttributes(run) as NSDictionary {
                    guard let key = k as? String else { continue }
                    attributes[NSAttributedString.Key(key)] = v
                }
                applyFallbackInk(&attributes)
                reconstructed.setAttributes(attributes, range: range)
            }
            for ink in box.colorRanges { reconstructed.addAttribute(LoomCoreTextBackend.colorKey, value: ink.color, range: ink.range) }
            attributed = reconstructed
        }

        private static func clear(_ text: NSMutableAttributedString, _ range: NSRange) {
            text.removeAttribute(fromContext, range: range)
            text.removeAttribute(.foregroundColor, range: range)
            text.addAttribute(LoomCoreTextBackend.colorKey, value: CGColor.clear, range: range)
        }

        func excluding(_ indices: [Int]) -> CTLine {
            let rest = NSMutableAttributedString(attributedString: attributed)
            for index in indices { Self.clear(rest, NSRange(location: index, length: 1)) }
            return CTLineCreateWithAttributedString(rest)
        }

        func variants(at index: Int, through last: Int) -> (font: CTFont?, cacheIndex: Int, lines: [CTLine]) {
            var run = NSRange()
            let glyphAttributes = attributed.attributes(at: index, effectiveRange: &run)
            let font: CTFont? = glyphAttributes[.font].flatMap { CFGetTypeID($0 as CFTypeRef) == CTFontGetTypeID() ? ($0 as! CTFont) : nil }
            let lines = (0...last).map { CTLineCreateWithAttributedString(NSAttributedString(string: String($0), attributes: glyphAttributes)) }
            return (font, run.location, lines)
        }
    }
}

extension LoomCoreTextBackend {
    struct Style {
        private static let fromContext = kCTForegroundColorFromContextAttributeName as NSString
        private var fields: NSDictionary

        init(font: LoomFont) {
            fields = [NSAttributedString.Key.font: font, Self.fromContext: true]
        }

        mutating func apply(_ key: TextKey, font: LoomFont) {
            guard key.kern != 0 || key.strike || key.underline else { return }
            let next = NSMutableDictionary(dictionary: fields)
            if key.kern != 0 { next[NSAttributedString.Key.kern] = key.kern }
            if key.strike, key.legacyStrike {
                next[LoomCoreTextBackend.legacyStrikeKey] = LoomLegacyStrike.cap(font)
            } else if key.strike {
                next[NSAttributedString.Key.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if key.underline { next[LoomCoreTextBackend.underlineKey] = true }
            fields = next
        }

        var font: LoomFont? { LoomFont.attribute(fields[NSAttributedString.Key.font]) }

        var plain: Bool { fields.count == 2 && fields[Self.fromContext] != nil }

        func label(_ text: String) -> Label {
            Label(storage: CFAttributedStringCreate(nil, text as CFString, fields))
        }

        func text(_ string: String) -> NSMutableAttributedString {
            let text = NSMutableAttributedString(string: string)
            CFAttributedStringSetAttributes(text, CFRange(location: 0, length: text.length), fields, true)
            return text
        }

        mutating func setInk(_ index: Int?, color: CGColor?) {
            let next = NSMutableDictionary(dictionary: fields)
            next[Self.fromContext] = nil
            next[LoomCoreTextBackend.colorKey] = color
            next[LoomCoreTextBackend.inkKey] = index
            fields = next
        }

        var hidden: CFDictionary {
            var style = self
            style.setInk(nil, color: .clear)
            return CFAttributedStringGetAttributes(style.text(" "), 0, nil)
        }

        var truncationToken: CTLine {
            let token = NSMutableDictionary(dictionary: fields)
            token[LoomCoreTextBackend.truncationTokenKey] = true
            return CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, "…" as CFString, token))
        }
    }

}

extension LoomCoreTextBackend.Label {
    init(storage: NSAttributedString) {
        self.storage = storage
    }

    func collectInks(_ used: inout Set<Int>, limit: Int) {
        let key = LoomCoreTextBackend.inkKey.rawValue as CFString
        var run = CFRange(location: 0, length: 0)
        while run.location + run.length < length {
            let value = CFAttributedStringGetAttribute(storage, run.location + run.length, key, &run)
            if let index = (value as? NSNumber)?.intValue, index < limit { used.insert(index) }
        }
    }

}

extension LoomCoreTextBackend.Label: LoomParagraphText {
    var paragraphText: Self { self }

    public func paragraph(width: CGFloat, lineLimit: Int? = nil, truncationReserve: CGFloat = 0, topLeadingCutout: CGSize? = nil) -> TextSystem.AttributedParagraphShape {
        TextSystem.shapeAttributedParagraph(self, width: width, lineLimit: lineLimit, truncationReserve: truncationReserve, topLeadingCutout: topLeadingCutout)
    }

    func hidingGlyphs(in ranges: [NSRange]) -> Self {
        guard !ranges.isEmpty else { return self }
        let text = NSMutableAttributedString(attributedString: storage)
        for range in ranges { text.recolor(NSColor.clear, range) }
        return Self(storage: text)
    }

    func removingStrikethrough() -> Self {
        let result = NSMutableAttributedString(attributedString: storage)
        result.removeAttribute(.strikethroughStyle, range: NSRange(location: 0, length: result.length))
        return Self(storage: result)
    }

    var decorationFlags: (strikethrough: Bool, underline: Bool) {
        let strikethroughKey = NSAttributedString.Key.strikethroughStyle.rawValue as NSString
        let underlineKey = NSAttributedString.Key.underlineStyle.rawValue as NSString
        var strikethrough = false
        var underline = false
        let length = storage.length
        var location = 0
        while location < length, !(strikethrough && underline) {
            var range = CFRange(location: 0, length: 0)
            let attributes = CFAttributedStringGetAttributes(storage, location, &range) as NSDictionary
            if !strikethrough, attributes[strikethroughKey] != nil { strikethrough = true }
            if !underline, attributes[underlineKey] != nil { underline = true }
            location = max(location + 1, range.location + range.length)
        }
        return (strikethrough, underline)
    }

    public func lineBreaker(offset: Double) -> LoomLineBreaking {
        LoomTypesetter.Breaker(typesetter, length: length, offset: offset)
    }

    public func ellipsis(font: LoomFont, color: CGColor) -> CTLine {
        LoomCoreTextBackend.ellipsis(font: font, color: color)
    }

    public func foregroundColor(at location: Int, effectiveRange: inout NSRange) -> CGColor? {
        (storage.attribute(.foregroundColor, at: location, effectiveRange: &effectiveRange) as? NSColor)?.cgColor
    }

    public func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void) {
        storage.enumerateAttributes(in: range, options: []) { attributes, range, _ in
            body(range, LoomDecorationRun(font: LoomFont.attribute(attributes[.font]), color: (attributes[.foregroundColor] as? NSColor)?.cgColor,
                                          strikethrough: attributes[.strikethroughStyle] != nil, underline: attributes[.underlineStyle] != nil))
        }
    }
}

extension LoomCoreTextBackend {
    static func ellipsis(font: LoomFont, color: CGColor) -> CTLine {
        line("…", font: font, ink: color)
    }
}

extension NSMutableAttributedString {
    func replaceFields(_ fields: CFDictionary, _ range: NSRange) {
        CFAttributedStringSetAttributes(self, CFRange(location: range.location, length: range.length), fields, true)
    }

    func recolor(_ color: Any, _ range: NSRange) {
        removeAttribute(LoomCoreTextBackend.colorKey, range: range)
        addAttribute(.foregroundColor, value: color, range: range)
    }

    func useNativeColors() {
        enumerateAttribute(LoomCoreTextBackend.colorKey, in: NSRange(location: 0, length: length)) { value, range, _ in
            if let color = LoomCoreTextBackend.color(value) { recolor(color.native, range) }
        }
    }
}

extension LoomCoreTextBackend {
    static let inkKey = NSAttributedString.Key("LoomInk")
    static let colorKey = NSAttributedString.Key(kCTForegroundColorAttributeName as String)
    static let underlineKey = NSAttributedString.Key("LoomUnderline")
    static let legacyStrikeKey = NSAttributedString.Key("LoomLegacyStrike")
    static let truncationTokenKey = CTLine.tokenKey

    static func foreground(_ attributes: NSDictionary) -> Any? {
        attributes[NSAttributedString.Key.foregroundColor.rawValue as NSString] ?? attributes[kCTForegroundColorAttributeName as NSString]
    }

    @inline(__always)
    static func color(_ value: Any?) -> CGColor? {
        guard let value else { return nil }
        if CFGetTypeID(value as CFTypeRef) == CGColor.typeID { return (value as! CGColor) }
        if let value = value as? NSColor { return value.cgColor }
        return nil
    }

    @inline(__always)
    static func foregroundColor(_ attributes: NSDictionary) -> CGColor? {
        color(foreground(attributes))
    }

    static func foregroundColor(_ fields: [NSAttributedString.Key: Any]) -> CGColor? {
        foregroundColor(fields as NSDictionary)
    }

    static func singleLineFieldMetrics(_ font: LoomFont) -> (height: CGFloat, baseline: CGFloat) {
        let field = NSTextField()
        field.isBordered = false
        field.drawsBackground = false
        field.cell?.usesSingleLineMode = true
        field.cell?.isScrollable = true
        field.font = font
        field.stringValue = "Hg"
        let height = ceil(field.intrinsicContentSize.height)
        field.frame = NSRect(x: 0, y: 0, width: 200, height: height)
        return (height: height, baseline: field.firstBaselineOffsetFromTop)
    }
}

extension TextBox {
    func drawLegacyStrikes(color: CGColor, in ctx: CGContext) {
        let colors = inkColors
        for (line, o) in zip(lines, origins) {
            let lineRange = line.characterRange
            for strike in legacyStrikes {
                let range = NSIntersectionRange(strike.range, lineRange)
                guard range.length > 0 else { continue }
                let span = StrikeSpan(start: line.caret(at: range.location).primary, end: line.caret(at: NSMaxRange(range)).primary,
                                      lineEnd: line.caret(at: NSMaxRange(lineRange)).primary, lineWidth: LoomTypesetter.lineWidth(line))
                if span.start == 0, !NSLocationInRange(line.character(at: .zero), range) { continue }
                let fill = strike.ink.flatMap { i in colors.flatMap { i < $0.count ? $0[i] : nil } } ?? strike.color ?? color
                ctx.setFillColor(fill)
                ctx.fill(span.rect(origin: o, capHeight: strike.cap))
            }
        }
        ctx.setFillColor(color)
    }
}

extension LoomShapedLine {
    var inkBounds: CGRect { CTLineGetBoundsWithOptions(self, .useGlyphPathBounds) }

    func draw(in context: CGContext) { CTLineDraw(self, context) }

    func draw(in context: CGContext, at baseline: CGPoint) {
        context.saveGState()
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        context.textPosition = baseline
        CTLineDraw(self, context)
        context.restoreGState()
    }
}

#if (DEBUG || LOOM_BENCH) && os(macOS)
struct GPUIRasterFont {
    struct Identity: Hashable {
        fileprivate let font: NSFont
    }

    fileprivate let native: CTFont

    var identity: Identity { Identity(font: native as NSFont) }
    var size: CGFloat { CTFontGetSize(native) }
    var hasColorGlyphs: Bool { CTFontGetSymbolicTraits(native).contains(.traitColorGlyphs) }

    func bounds(of glyph: CGGlyph) -> CGRect {
        var glyph = glyph
        var box = CGRect.zero
        CTFontGetBoundingRectsForGlyphs(native, .horizontal, &glyph, &box, 1)
        return box
    }

    func draw(_ glyph: CGGlyph, in context: CGContext) {
        var glyph = glyph
        var origin = CGPoint.zero
        CTFontDrawGlyphs(native, &glyph, &origin, 1, context)
    }

    func draw(_ glyphs: [CGGlyph], positions: [CGPoint], in context: CGContext) {
        CTFontDrawGlyphs(native, glyphs, positions, glyphs.count, context)
    }
}

struct GPUIGlyphRun {
    private static let fontKey = kCTFontAttributeName as NSString
    private static let delegateKey = kCTRunDelegateAttributeName as NSString
    private static let contextKey = kCTForegroundColorFromContextAttributeName as NSString
    private static let plainAttributes = [NSAttributedString.Key.underlineStyle, .strokeWidth, .backgroundColor, .baselineOffset, .superscript].map { $0.rawValue as NSString }

    private let native: CTRun
    private let glyphs: Range<Int>
    let paint: CGColor?
    let attributes: NSDictionary
    var count: Int { glyphs.count }

    private init(_ run: CTRun, _ glyphs: Range<Int>, paint: CGColor? = nil) {
        native = run
        self.glyphs = glyphs
        self.paint = paint
        attributes = run.attributes
    }

    struct Runs: Sequence, IteratorProtocol {
        fileprivate var remaining: ArraySlice<CTRun>
        fileprivate let colors: [(range: NSRange, color: CGColor)]
        fileprivate var parts: ArraySlice<(run: CTRun, glyphs: Range<Int>, color: CGColor?)> = []

        mutating func next() -> GPUIGlyphRun? {
            while parts.isEmpty, let run = remaining.popFirst() {
                if colors.isEmpty, run.glyphCount > 0 { return GPUIGlyphRun(run, 0..<run.glyphCount) }
                parts = run.parts(of: colors)[...]
            }
            return parts.popFirst().map { GPUIGlyphRun($0.run, $0.glyphs, paint: $0.color) }
        }
    }

    static func runs(in line: CTLine, painted colors: [(range: NSRange, color: CGColor)] = []) -> Runs {
        Runs(remaining: line.glyphRuns[...], colors: colors)
    }

    var hasDelegate: Bool { attributes[Self.delegateKey] != nil }

    var hasUnsupportedAttributes: Bool {
        Self.plainAttributes.contains { attributes[$0] != nil }
    }

    var font: GPUIRasterFont? {
        guard let value = attributes[Self.fontKey], CFGetTypeID(value as CFTypeRef) == CTFontGetTypeID() else { return nil }
        return GPUIRasterFont(native: value as! CTFont)
    }

    var hasIdentityMatrix: Bool { CTRunGetTextMatrix(native).isIdentity }
    var usesContextColor: Bool { (attributes[Self.contextKey] as? Bool) == true }

    func copy(glyphs: inout [CGGlyph], positions: inout [CGPoint]) {
        let range = CFRange(location: self.glyphs.lowerBound, length: count)
        CTRunGetGlyphs(native, range, &glyphs)
        CTRunGetPositions(native, range, &positions)
    }
}
#endif

extension TextBox {
    func forEachFindGlyph(revealed: Bool, color: CGColor, budget: inout Int, _ visit: (LoomFindGlyph) -> Void) {
        func spend(_ count: Int) -> Bool {
            budget = count <= budget ? budget - count : -1
            return budget >= 0
        }
        func range(of run: CTRun) -> Range<Int> {
            let range = run.characterRange
            return range.location..<NSMaxRange(range)
        }
        func runs(of line: CTLine) -> [CTRun] {
            (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).filter { CTRunGetGlyphCount($0) > 0 }
        }
        var truncatedEnds: [Int: Int] = [:]
        if let source = truncationSource {
            guard spend(CTLineGetGlyphCount(source)) else { return }
            for run in runs(of: source) { truncatedEnds.merge(LoomGlyphClusters.ends(of: run.stringIndices, in: range(of: run))) { $1 } }
        }
        let source = LoomFindGlyphSource(string, without: emojis.map(\.range) + images.map(\.range) + (revealed ? [] : spoilers))
        for (lineIndex, line) in lines.enumerated() {
            guard origins.indices.contains(lineIndex) else { continue }
            for run in runs(of: line) {
                let count = CTRunGetGlyphCount(run)
                guard spend(count) else { return }
                let attributes = CTRunGetAttributes(run) as NSDictionary
                guard attributes[LoomCoreTextBackend.truncationTokenKey.rawValue as NSString] == nil, (runInk(attributes) ?? color).alpha > 0 else { continue }
                let starts = run.stringIndices
                let clusters = LoomGlyphClusters(starts, in: range(of: run))
                var positions = [CGPoint](repeating: .zero, count: count)
                var advances = [CGSize](repeating: .zero, count: count)
                CTRunGetPositions(run, CFRange(location: 0, length: count), &positions)
                CTRunGetAdvances(run, CFRange(location: 0, length: count), &advances)
                var ascent: CGFloat = 0, descent: CGFloat = 0
                CTRunGetTypographicBounds(run, CFRange(location: 0, length: count), &ascent, &descent, nil)
                for (i, start) in starts.enumerated() {
                    let ink = LoomFindGlyphSource.Ink(position: positions[i], advance: advances[i].width, ascent: ascent, descent: descent)
                    if let glyph = source.glyph(from: start, to: truncatedEnds[start] ?? clusters.end(ofGlyph: i), ink: ink, origin: origins[lineIndex], line: lineIndex) { visit(glyph) }
                }
            }
        }
    }
}
