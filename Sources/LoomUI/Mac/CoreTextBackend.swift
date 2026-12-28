import AppKit
import CLoomBridge
import LoomCore

extension LoomCoreTextLayout {
    public func draw(in context: CGContext, at origin: CGPoint) {
        for (line, lineOrigin) in zip(host.lines, host.origins) {
            context.textPosition = CGPoint(x: origin.x + lineOrigin.x, y: origin.y + lineOrigin.y)
            CTLineDraw(line, context)
        }
    }
}

public typealias LoomLabelAlignment = NSTextAlignment
public typealias LoomLabelLineBreak = NSLineBreakMode
public typealias LoomLabelAttachment = NSTextAttachment

extension LoomCoreTextBackend {
    static let hostLayoutVouchedKeys: Set<String> = [kCTRunDelegateAttributeName as String]
    static let storedColorKey = NSAttributedString.Key.foregroundColor

    static func storedColor(_ value: Any?) -> CGColor? {
        (value as? NSColor)?.cgColor
    }

    static func shaped(_ input: NSAttributedString) -> NSAttributedString {
        NSAttributedString(attributedString: input)
    }

    static func label(from source: NSAttributedString) -> Label { Label(storage: source) }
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

    public static func prepareSingleLine(_ text: NSAttributedString, maxWidth: CGFloat, centered: Bool = true) -> LoomHostTextLayout? {
        shapeAttributedText(text, maxWidth: maxWidth, alignment: centered ? .center : .leading, mode: .singleLine)
    }

    public static func prepareParagraph(_ text: NSAttributedString, maxWidth: CGFloat, centered: Bool) -> LoomHostTextLayout? {
        return shapeAttributedText(text, maxWidth: maxWidth, alignment: centered ? .center : .leading)
    }

    public static func shapeAttributedText(_ text: NSAttributedString, maxWidth: CGFloat, alignment: AttributedTextAlignment, lineLimit: Int? = nil, truncation: CTLineTruncationType = .end, mode: LoomTextLineMode = .standard, vouchedKeys: Set<String> = []) -> LoomHostTextLayout? {
        let shaped = mode == .textView
            ? (text.length > 0 && maxWidth.isFinite && maxWidth > 0 && LoomFont.attribute(text.attribute(.font, at: 0, effectiveRange: nil)) != nil
                ? LoomCoreTextBackend.shapeTextView(LoomCoreTextBackend.Label(storage: text), width: maxWidth, lineLimit: lineLimit, alignment: alignment, truncation: truncation) : nil)
            : LoomCoreTextBackend.stacked(text, width: maxWidth, lineLimit: lineLimit, alignment: alignment, truncation: truncation, mode: mode)
        guard let shaped else { return nil }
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

extension LoomCoreTextBackend.Label {
    init?(spans: Value, theme: LoomTheme) {
        let rich = LoomSpans.parse(spans)
        let source = rich.string as NSString
        let result = NSMutableAttributedString()
        for run in rich.runs where run.location >= 0 && run.length > 0 && run.range.upperBound <= source.length {
            let font = LoomFont.systemFont(ofSize: CGFloat(run.size ?? 13), weight: LoomTheme.weight(run.weight ?? "regular"))
            let ink = theme.color(run.color, default: "text")
            result.append(Self(source.substring(with: run.range), font: font, color: ink).storage)
        }
        guard result.length > 0 else { return nil }
        self.init(storage: result)
    }

    public var typesetter: CTTypesetter { CTTypesetterCreateWithAttributedString(storage) }

    private static let newlines = CFCharacterSetCreateWithBitmapRepresentation(nil, CFCharacterSetCreateBitmapRepresentation(nil, CFCharacterSetGetPredefined(.newline)))!

    var containsNewline: Bool {
        guard length > 0 else { return false }
        let text = CFAttributedStringGetString(storage)!
        return CFStringFindCharacterFromSet(text, Self.newlines, CFRange(location: 0, length: length), [], nil)
    }

    var isSingleParagraph: Bool { !contains(Self.paragraphChanges) }
    var keepsDirection: Bool { !contains(Self.directionChanges) }

    private func contains(_ set: CharacterSet) -> Bool {
        CFStringFindCharacterFromSet(CFAttributedStringGetString(storage)!, set as CFCharacterSet, CFRange(location: 0, length: length), [], nil)
    }

    func tailBreaker(at start: Int, paragraphStart: (Int) -> Int) -> LoomTypesetter.Breaker? {
        let text = CFAttributedStringGetString(storage)!
        func latin(_ i: Int) -> Bool {
            let code = CFStringGetCharacterAtIndex(text, i)
            return (65...90).contains(code) || (97...122).contains(code)
        }
        guard start > 128 else { return nil }
        var boundary = start - LoomTypesetter.Breaker.tailLead
        let paragraph = paragraphStart(boundary)
        if latin(paragraph) {
            while boundary > paragraph && !(latin(boundary) && CFStringGetCharacterAtIndex(text, boundary - 1) == 32) {
                boundary -= 1
            }
        } else {
            boundary = paragraph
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

    public var size: CGSize { storage.size() }

    public func draw(at point: CGPoint) { storage.draw(at: point) }
    public func draw(in rect: CGRect) { storage.draw(in: rect) }
}

extension LoomCoreTextBackend {

    public static func line(_ text: String, font: LoomFont? = nil, ink: CGColor? = nil, kern: CGFloat? = nil, fromContext: Bool = false) -> CTLine {
        var fields: [NSAttributedString.Key: Any] = [:]
        if let font { fields[.font] = font }
        if let ink { fields[.init(kCTForegroundColorAttributeName as String)] = ink }
        if let kern { fields[.kern] = kern }
        if fromContext { fields[.init(kCTForegroundColorFromContextAttributeName as String)] = true }
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: fields))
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
    public func apply(to field: NSTextField) {
        field.attributedStringValue = storage
    }

    public func applyPlaceholder(to field: NSTextField) {
        if field.placeholderAttributedString != storage { field.placeholderAttributedString = storage }
    }

    public func draw(in rect: CGRect, options: NSString.DrawingOptions) {
        storage.draw(with: rect, options: options)
    }

    public func draw(in rect: CGRect, context: CGContext, truncates: Bool = false) {
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        storage.draw(with: rect, options: truncates ? [.usesLineFragmentOrigin, .truncatesLastVisibleLine] : .usesLineFragmentOrigin)
        NSGraphicsContext.restoreGraphicsState()
    }
}

extension LoomCoreTextBackend.Label.Span {
    func applyPlatformFields(into fields: inout [NSAttributedString.Key: Any], fallback: LoomColor?, usesDefault: Bool) {
        if inkFromContext {
            fields[.init(kCTForegroundColorFromContextAttributeName as String)] = true
        } else {
            fields[.foregroundColor] = color?.native ?? fallback?.native ?? (usesDefault ? NSColor.labelColor : nil)
        }
        if alignment != nil || lineBreak != nil {
            let paragraph = NSMutableParagraphStyle()
            if let alignment { paragraph.alignment = alignment }
            if let lineBreak { paragraph.lineBreakMode = lineBreak }
            fields[.paragraphStyle] = paragraph
        }
        fields[.backgroundColor] = background?.native
        fields[.link] = linkValue ?? link
        fields[.attachment] = attachment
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
            LoomCoreTextBackend.applyDecorations(key, font: font) { next[$0] = $1 }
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
    func collectInks(_ used: inout Set<Int>, limit: Int) {
        let key = LoomCoreTextBackend.inkKey.rawValue as CFString
        var run = CFRange(location: 0, length: 0)
        while run.location + run.length < length {
            let value = CFAttributedStringGetAttribute(storage, run.location + run.length, key, &run)
            if let index = (value as? NSNumber)?.intValue, index < limit { used.insert(index) }
        }
    }
}

extension LoomCoreTextBackend.Label {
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
}

extension NSMutableAttributedString {
    func applyForeground(_ color: LoomColor, in range: NSRange) {
        recolor(color.native, range)
    }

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
    static let colorKey = NSAttributedString.Key(kCTForegroundColorAttributeName as String)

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

extension TextBox {
    func attributed(_ range: NSRange) -> NSAttributedString? {
        guard range.location != NSNotFound, range.length > 0, NSMaxRange(range) <= string.length else { return nil }
        let out = NSMutableAttributedString(string: string.substring(with: range))
        let fontKey = kCTFontAttributeName as NSString
        let strikeKey = NSAttributedString.Key.strikethroughStyle.rawValue as NSString
        for line in lines {
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                let r = run.characterRange
                let lo = max(r.location, range.location), hi = min(NSMaxRange(r), NSMaxRange(range))
                guard lo < hi else { continue }
                let target = NSRange(location: lo - range.location, length: hi - lo)
                let attributes = CTRunGetAttributes(run) as NSDictionary
                if let font = attributes[fontKey], CFGetTypeID(font as CFTypeRef) == CTFontGetTypeID() {
                    out.addAttribute(.font, value: font as! NSFont, range: target)
                }
                if let strike = attributes[strikeKey] { out.addAttribute(.strikethroughStyle, value: strike, range: target) }
                if attributes[LoomCoreTextBackend.legacyStrikeKey.rawValue as NSString] != nil { out.addAttribute(.strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: target) }
                if attributes[LoomCoreTextBackend.underlineKey.rawValue as NSString] != nil { out.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: target) }
            }
        }
        for link in links {
            let lo = max(link.range.location, range.location), hi = min(NSMaxRange(link.range), NSMaxRange(range))
            guard lo < hi else { continue }
            out.addAttribute(.link, value: link.target, range: NSRange(location: lo - range.location, length: hi - lo))
        }
        return out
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
    func runInk(_ attributes: NSDictionary) -> CGColor? {
        if let colors = inkColors, let i = attributes[LoomCoreTextBackend.inkKey.rawValue as NSString] as? Int, i < colors.count { return colors[i] }
        return LoomCoreTextBackend.foregroundColor(attributes)
    }

    var singleInk: CGColor?? {
        if inkResolved { return glyphInk }
        inkResolved = true
        glyphInk = singleInk(lines)
        return glyphInk
    }

    private func singleInk(_ lines: [LoomShapedLine]) -> CGColor?? {
        var first: CGColor?, seen = false
        for line in lines {
            for run in line.glyphRuns {
                let color = runInk(run.attributes)
                if let color, color.alpha == 0 { continue }
                if run.hasColorGlyphs { return .none }
                if seen, first != color { return .none }
                if !seen { first = color; seen = true }
            }
        }
        return .some(first)
    }

    func forEachFindGlyph(revealed: Bool, color: CGColor, budget: inout Int, _ visit: (LoomFindGlyph) -> Void) {
        func spend(_ count: Int) -> Bool {
            budget = loomRustControls ? max(-1, loom_find_balance(budget, count)) : (count <= budget ? budget - count : -1)
            return budget >= 0
        }
        func range(of run: CTRun) -> Range<Int> { let r = run.characterRange; return r.location..<NSMaxRange(r) }
        func runs(of line: CTLine) -> [CTRun] { (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).filter { CTRunGetGlyphCount($0) > 0 } }
        var truncatedEnds: [Int: Int] = [:], samples: [LoomFindInk] = [], groups: [LoomFindRun] = []
        if let source = truncationSource {
            guard spend(CTLineGetGlyphCount(source)) else { return }
            for run in runs(of: source) {
                if loomRustControls {
                    let starts = run.stringIndices
                    groups.append(.init(count: starts.count, upper: NSMaxRange(run.characterRange), line: -1, x: 0, y: 0, ascent: 0, descent: 0))
                    samples += starts.map { .init(start: $0, x: 0, y: 0, advance: 0) }
                } else { truncatedEnds.merge(LoomGlyphClusters.ends(of: run.stringIndices, in: range(of: run))) { $1 } }
            }
        }
        let excluded = emojis.map(\.range) + images.map(\.range) + (revealed ? [] : spoilers)
        let source = loomRustControls ? nil : LoomFindGlyphSource(string, without: excluded)
        defer {
            if loomRustControls, !samples.isEmpty {
                let hidden = excluded.map { LoomShownRange(start: $0.location, end: NSMaxRange($0)) }, text = Array((string as String).utf16)
                var glyphs = Array(repeating: LoomFindGlyph(), count: samples.count)
                let count = loom_find_ink(text, text.count, hidden, hidden.count, groups, groups.count, samples, samples.count, &glyphs, samples.count)
                glyphs.prefix(count).forEach(visit)
            }
        }
        for (lineIndex, line) in lines.enumerated() {
            guard origins.indices.contains(lineIndex) else { continue }
            for run in runs(of: line) {
                let count = CTRunGetGlyphCount(run)
                guard spend(count) else { return }
                let attributes = CTRunGetAttributes(run) as NSDictionary
                guard attributes[LoomCoreTextBackend.truncationTokenKey.rawValue as NSString] == nil, (runInk(attributes) ?? color).alpha > 0 else { continue }
                let starts = run.stringIndices
                var positions = [CGPoint](repeating: .zero, count: count), advances = [CGSize](repeating: .zero, count: count)
                CTRunGetPositions(run, CFRange(location: 0, length: count), &positions)
                CTRunGetAdvances(run, CFRange(location: 0, length: count), &advances)
                var ascent: CGFloat = 0, descent: CGFloat = 0
                CTRunGetTypographicBounds(run, CFRange(location: 0, length: count), &ascent, &descent, nil)
                guard let source else {
                    let origin = origins[lineIndex]
                    groups.append(.init(count: starts.count, upper: NSMaxRange(run.characterRange), line: lineIndex, x: origin.x, y: origin.y, ascent: ascent, descent: descent))
                    for (i, start) in starts.enumerated() { samples.append(.init(start: start, x: positions[i].x, y: positions[i].y, advance: advances[i].width)) }
                    continue
                }
                let clusters = LoomGlyphClusters(starts, in: range(of: run))
                for (i, start) in starts.enumerated() {
                    let ink = LoomFindGlyphSource.Ink(position: positions[i], advance: advances[i].width, ascent: ascent, descent: descent)
                    if let glyph = source.glyph(from: start, to: truncatedEnds[start] ?? clusters.end(ofGlyph: i), ink: ink, origin: origins[lineIndex], line: lineIndex) { visit(glyph) }
                }
            }
        }
    }
}
