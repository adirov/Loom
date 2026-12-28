import Foundation
import LoomGeometry
import LoomCore

struct TextInk: Equatable {
    let ref: ColorRef?
    let fallback: String
}

package final class TextBox {
    private static let serialLock = NSLock()
    private static var nextSerial: UInt64 = 0
    let serial: UInt64 = {
        TextBox.serialLock.lock()
        defer { TextBox.serialLock.unlock() }
        TextBox.nextSerial &+= 1
        return TextBox.nextSerial
    }()
    let key: TextKey
    let checksHostRegistration: Bool
    let width: CGFloat
    let lines: [LoomShapedLine]
    let origins: [CGPoint]
    package let size: CGSize
    var links: [(range: NSRange, target: String)] = []
    var actions: [LoomHostTextAction] = []
    var backgrounds: [LoomSpanBackground<LoomColor>] = [] {
        didSet { Self.inkLock.withLock { cachedBackgroundFigures = nil } }
    }
    var string: NSString = ""
    var lineHeight: CGFloat = 0
    var spoilers: [NSRange] = []
    var emojis: [(range: NSRange, id: String)] = []
    var images: [(range: NSRange, image: LoomPixelImage)] = []
    var imageScale: CGFloat = 2
    var inks: [TextInk] = []
    var backgroundInks: [ColorRef] = []
    var imageNames: [String] = []
    var paletteIdentity = 0
    var inkColors: [LoomColor]?
    var inkRanges: [(range: NSRange, ink: Int)] = []
    var inkBorders: [Int] { inkRanges.dropFirst().map(\.range.location) }
    var colorRanges: [(range: NSRange, color: LoomColor)] {
        guard let inkColors else { return [] }
        return inkRanges.map { ($0.range, inkColors[$0.ink]) }
    }
    var inkVersion = 0
    var hasStrike = false
    var legacyStrikes: [LoomLegacyStrike] = []
    var hiddenBackground = false
    var hostSpans: LoomParsedSpans?
    var quotes: [TextQuote] = []
    var backgroundFills: [(rect: CGRect, color: LoomColor)] = []
    var fills: [(rect: CGRect, color: LoomColor)] = []
    var hostLineFills: [[(rect: CGRect, color: LoomColor)]] = []
    var hostContentFilter: LoomHostTextContentFilter?
    var hostSpoilerRects: [CGRect]?
    var hostSpoilerReveal: (() -> Void)?
    var hostSpoilerColor: LoomColor?
    var hostSpoilerMaskBounds: CGRect?
    var hostEmojiRects: [CGRect]?
    var hostInlineMediaTint: LoomColor?
    #if !LOOM_PORTABLE
    var nativeParagraph: LoomTextKitParagraph?
    weak var liveLayer: TextLayer?, pageInk: LiveTextLayer?
    var pickerRun: PickerEmojiRaster.Run?
    #endif
    var hostDecoration: LoomHostTextDecoration?
    var hostSplitsLetters = false
    var hostSelectionGeometry: LoomHostTextDecoration.SelectionGeometry?
    var selectionGeometry: LoomHostTextDecoration.SelectionGeometry? { hostDecoration?.selectionGeometry ?? hostSelectionGeometry }
    var usesRectangularSelection = false
    var rastersOnMain: Bool { hostDecoration != nil }

    var themed: Bool { !inks.isEmpty || !backgroundInks.isEmpty || !imageNames.isEmpty || hiddenBackground || !quotes.isEmpty }

    var recolorable: Bool { ((!hasStrike && !usesNativeFont) || inks.isEmpty) && !hiddenBackground && quotes.isEmpty }

    var usedInks: [Int] = []
    var drawnColors: [LoomColor?] = []
    var truncationInk: ColorRef?

    var ownsEveryColor: Bool { !inks.isEmpty && emojis.isEmpty && images.isEmpty && quotes.isEmpty && legacyStrikes.isEmpty && key.host == nil }

    private func colors(_ theme: LoomTheme) -> [LoomColor?] {
        usedInks.map { theme.color(inks[$0].ref, default: inks[$0].fallback) } + backgroundInks.map { theme.colorOrNil($0) }
    }

    func noteColors(_ text: LoomCoreTextBackend.Label, _ theme: LoomTheme, knownInks: [Int]? = nil) {
        guard !inks.isEmpty || !backgroundInks.isEmpty else { return }
        if !inks.isEmpty {
            if truncated {
                usedInks = Array(inks.indices)
            } else if let knownInks {
                usedInks = knownInks
            } else {
                var used = Set<Int>()
                text.collectInks(&used, limit: inks.count)
                usedInks = used.sorted()
            }
        } else {
            usedInks = []
        }
        drawnColors = colors(theme)
        truncationInk = key.font.style.flatMap(theme.nativeRichTruncationInk)
    }

    func copyColors(from source: TextBox, theme: LoomTheme) {
        guard !inks.isEmpty || !backgroundInks.isEmpty else { return }
        usedInks = truncated && !inks.isEmpty ? Array(inks.indices) : source.usedInks
        drawnColors = colors(theme)
        truncationInk = key.font.style.flatMap(theme.nativeRichTruncationInk)
    }

    func keepsColors(_ theme: LoomTheme) -> Bool {
        imageNames.isEmpty && quotes.isEmpty && !drawnColors.isEmpty && colors(theme) == drawnColors
            && (!truncated || key.font.style.flatMap(theme.nativeRichTruncationInk) == truncationInk)
    }

    func recolor(_ theme: LoomTheme) {
        guard paletteIdentity != theme.identity else { return }
        paletteIdentity = theme.identity
        guard themed else { return }
        if !inks.isEmpty { inkColors = inks.map { theme.color($0.ref, default: $0.fallback) } }
        if !backgroundInks.isEmpty {
            for i in 0..<min(backgrounds.count, backgroundInks.count) {
                backgrounds[i].color = theme.colorOrNil(backgroundInks[i]) ?? backgrounds[i].color
            }
        }
        if !imageNames.isEmpty {
            for i in 0..<min(images.count, imageNames.count) {
                if let image = theme.images?(imageNames[i]) { images[i].image = image }
            }
        }
        drawnColors = colors(theme)
        inkVersion &+= 1
        inkResolved = false
    }

    func highlighted(_ key: TextKey, _ text: LoomRichText, font: LoomFont, theme: LoomTheme) -> TextBox? {
        guard string.isEqual(to: text.string) else { return nil }
        let box = TextBox(key: key, width: width, lines: lines, origins: origins, size: size), runs = text.runs
        if runs.contains(where: { $0.color != nil }) {
            for run in runs {
                let ink = TextSystem.ink(run.color ?? key.ink, "text", &box.inks), last = box.inkRanges.count - 1
                if last >= 0, box.inkRanges[last].ink == ink { box.inkRanges[last].range.length += run.length } else { box.inkRanges.append((run.range, ink)) }
            }
            guard lines.allSatisfy({ $0.keepsGlyphs(recoloredAt: box.inkBorders, in: string) }) else { return nil }
            if truncated { _ = TextSystem.ink(key.ink, "text", &box.inks) }
            box.usedInks = Array(box.inks.indices)
        }
        for run in runs {
            guard let ink = run.background else { continue }
            guard let color = theme.colorOrNil(ink), color.alpha > 0 else { return nil }
            box.backgrounds.append(LoomSpanBackground(run, range: run.range, color: color, ascent: font.lineAscent, descent: font.lineDescent))
            box.backgroundInks.append(ink)
        }
        #if (DEBUG || LOOM_BENCH) && os(macOS) && !LOOM_PORTABLE
        box.highlightBase = self.highlightBase ?? self
        #endif
        box.string = string
        box.lineHeight = lineHeight
        box.wrapped = wrapped
        box.truncated = truncated
        box.sharesLines = true
        box.truncationSource = truncationSource
        box.truncationInk = key.font.style.flatMap(theme.nativeRichTruncationInk)
        let inherited = Self.inkLock.withLock {
            (outset: cachedOutset, glyphInk: cachedGlyphInk ?? (backgrounds.isEmpty && images.isEmpty && spoilers.isEmpty && quotes.isEmpty ? cachedInk : nil), lineInk: lineInk)
        }
        if !box.needsBackgroundOutset { box.cachedOutset = inherited.outset }
        box.cachedGlyphInk = inherited.glyphInk
        box.lineInk = inherited.lineInk
        box.recolor(theme)
        return box.inkColors?.contains { $0.alpha == 0 } == true ? nil : box
    }

    enum SpoilerMode {
        case hidden
        case shown
        case only
    }
    var wrapped = false
    var truncated = false
    var sharesLines = false
    var truncationSource: LoomShapedLine?
    var rasterized = false
    #if (DEBUG || LOOM_BENCH) && os(macOS) && !LOOM_PORTABLE
    var canReuseWrappedLines = false
    weak var highlightBase: TextBox?
    var gpuiPlainSpots: GPUIText.PlainSpots?
    var gpuiText: GPUITextNote?
    var gpuiPlaced: GPUIText.Placed?
    #endif
    var piece: TextPieceRange?
    var pieceSource: UInt64 = 0

    var glyphInk: LoomColor?? = .none
    var inkResolved = false

    static let inkPad = 3

    var hostGlyphInk: CGRect?
    static let inkLock = NSLock()
    var cachedInk: CGRect?
    var cachedGlyphInk: CGRect?
    private(set) var cachedOutset: CGSize?
    private var cachedBackgroundFigures: (inkVersion: Int, figures: [(figure: LoomBackgroundFigure, color: LoomColor)])?
    private var lineInk: [(top: CGFloat, bottom: CGFloat)]?
    private var servingLimit = CGFloat.nan
    private var widestSame: CGFloat

    let usesNativeFont: Bool

    init(key: TextKey, width: CGFloat, lines: [LoomShapedLine], origins: [CGPoint], size: CGSize, usesNativeFont: Bool = false) {
        self.usesNativeFont = usesNativeFont
        self.key = key
        self.checksHostRegistration = key.host != nil || key.hostFallback
        self.width = width
        widestSame = width
        self.lines = lines
        self.origins = origins
        self.size = size
    }

    func serves(_ w: CGFloat) -> Bool {
        if key.host != nil { return w >= size.width - 0.5 }
        if width == w { return true }
        if size.width <= w && w <= width && (lines.count <= 1 || !truncated || keepsTruncationWhenNarrowed) { return true }
        if w > width, !truncated, quotes.isEmpty, key.firstLineIndent == 0, key.truncation != TextKey.balance, size.width <= w {
            guard size.width < width || !lines.contains(where: { $0.flowWidth > width }) else { return false }
            if w < maxServingWidth() { return true }
        }
        return w > width && wrapped && w <= Self.inkLock.withLock({ widestSame })
    }

    func line(at start: Int, count: Int) -> LoomShapedLine? {
        let end = truncated ? lines.count - 1 : lines.count
        let low = (0..<end).prefixEnd { lines[$0].characterRange.location < start }
        return low < end && lines[low].characterRange == NSRange(location: start, length: count) ? lines[low] : nil
    }

    func shows(_ others: [LoomShapedLine], at places: [CGPoint], size other: CGSize, truncated cut: Bool) -> Bool {
        guard lines.count == others.count, size == other, origins == places, truncated == cut else { return false }
        return zip(lines, others).allSatisfy { (a: LoomShapedLine, b: LoomShapedLine) -> Bool in
            if a === b { return true }
            guard a.characterRange == b.characterRange, a.glyphCount == b.glyphCount else { return false }
            return a.metrics == b.metrics && a.directionRuns == b.directionRuns
        }
    }

    func widen(to other: CGFloat) {
        Self.inkLock.withLock { widestSame = max(widestSame, other) }
    }

    private var keepsTruncationWhenNarrowed: Bool {
        key.truncation == 0 && key.firstLineIndent == 0 && quotes.isEmpty
    }

    private func maxServingWidth() -> CGFloat {
        guard lines.count > 1 else { return .greatestFiniteMagnitude }
        let cached = Self.inkLock.withLock { servingLimit }
        if !cached.isNaN { return cached }
        let value = computeServingLimit()
        Self.inkLock.withLock { servingLimit = value }
        return value
    }

    private func computeServingLimit() -> CGFloat {
        var limit = CGFloat.greatestFiniteMagnitude
        let totalLength = string.length
        for i in 0 ..< lines.count - 1 {
            let r0 = lines[i].characterRange
            let r1 = lines[i + 1].characterRange
            let end0 = r0.location + r0.length
            guard end0 > r0.location, end0 <= totalLength, r1.location == end0, r1.length > 0, r1.location + r1.length <= totalLength else {
                return width
            }
            let tail = string.character(at: end0 - 1)
            if tail == 0x0A || tail == 0x0D || tail == 0x2028 || tail == 0x2029 {
                continue
            }
            guard tail == 0x20 else { return width }
            var p = r1.location
            let r1End = r1.location + r1.length
            while p < r1End {
                let c = string.character(at: p)
                if (c >= 0x30 && c <= 0x39) || (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) {
                    p += 1
                } else {
                    break
                }
            }
            guard p > r1.location else { return width }
            let next = lines[i + 1]
            if next.mixesDirections, let first = next.directionRuns.first(where: { $0.range.location == r1.location })?.extent, first.minX >= 1 { return width }
            let (x0, x1) = next.offsets(of: NSRange(location: r1.location, length: p - r1.location), in: string)
            guard abs(x0) < 0.5, x1 > x0 else { return width }
            let lineFull = lines[i].metrics.width
            let needed = floor(lineFull + (x1 - x0) - 2)
            if needed < limit { limit = needed }
        }
        return limit
    }

    func smoothFonts(at scale: CGFloat) -> Bool { key.smooth || ((key.host != nil || usesNativeFont || key.font.designName == "app") && scale == 1) }

    var rasterOwner: AnyObject {
        if let host = key.host { return host }
        return self
    }

    private var drawsLineByLine: Bool {
        key.host == nil && piece == nil && inkColors == nil && spoilers.isEmpty && images.isEmpty && quotes.isEmpty && legacyStrikes.isEmpty
            && !underlined && !backgrounds.contains { $0.shape == .badge }
    }

    private var needsBackgroundOutset: Bool {
        let top = origins.first?.y ?? 0, below = size.height - (origins.last?.y ?? 0), room = LoomTextOutset.standard.height
        return backgrounds.contains { $0.shape != .plain || $0.ascent + 1 > top + room || $0.descent + 1 > below + room }
    }

    var outset: CGSize {
        guard key.host == nil else { return LoomTextOutset.standard }
        if let cached = Self.inkLock.withLock({ cachedOutset }) { return cached }
        let figures = needsBackgroundOutset ? backgroundFigures() : []
        let outset = LoomTextOutset.fitting(height: size.height, lines: zip(lines, origins).lazy.map { ($0.heights, $1.y) }, figures: figures.map(\.figure))
        Self.inkLock.withLock { cachedOutset = outset }
        return outset
    }

    var drawsInBands: Bool {
        drawsLineByLine && !backgrounds.contains { $0.shape == .pill || $0.shape == .block }
    }

    func inkSpans(reusing known: ArraySlice<(top: CGFloat, bottom: CGFloat)> = []) -> [(top: CGFloat, bottom: CGFloat)] {
        if let cached = Self.inkLock.withLock({ lineInk }) { return cached }
        let spans = Array(known) + zip(lines, origins).dropFirst(known.count).map { inkSpan($0, at: $1) }
        Self.inkLock.withLock { lineInk = spans }
        return spans
    }

    func continues(_ old: TextBox) -> Bool {
        lines.count > 2 && old.lines.count > 2 && lines[0] === old.lines[0] && width == old.width && string !== old.string
    }

    func unchangedHeight(since old: TextBox) -> CGFloat? {
        guard drawsLineByLine, old.drawsLineByLine, usesNativeFont == old.usesNativeFont, key.smooth == old.key.smooth,
              key.font == old.key.font, lineHeight == old.lineHeight else { return nil }
        var kept = 0
        while kept < min(lines.count, old.lines.count), lines[kept] === old.lines[kept], origins[kept] == old.origins[kept] { kept += 1 }
        guard kept > 1, kept < lines.count else { return nil }
        let oldSpans = old.inkSpans(), spans = inkSpans(reusing: oldSpans[..<kept])
        var same = 0
        while same < min(backgrounds.count, old.backgrounds.count), backgrounds[same] == old.backgrounds[same] { same += 1 }
        let changed = backgrounds[same...] + old.backgrounds[same...]
        let earliest = changed.map(\.range.location).min() ?? .max
        func end(_ line: Int) -> Int {
            let range = lines[line].characterRange
            return range.location + range.length
        }
        while kept > 0, end(kept - 1) > earliest { kept -= 1 }
        for background in backgrounds[..<same].reversed() {
            guard kept > 0, NSMaxRange(background.range) >= end(kept - 1) else { break }
            while kept > 0, end(kept - 1) > background.range.location { kept -= 1 }
        }
        guard kept > 1 else { return nil }
        let top = origins[kept - 1].y - lineHeight
        guard (spans[kept...] + oldSpans[kept...]).allSatisfy({ $0.top > top }), changed.allSatisfy({ $0.ascent + LoomBackgroundFigure.blockPadding * 2 < lineHeight * 2 }) else { return nil }
        return top
    }

    var underlined: Bool {
        if key.underline { return true }
        return !key.spans.isNull && LoomSpans.hasUnderline(key.spans)
    }

    func isSpoiler(_ range: NSRange) -> Bool {
        spoilers.contains { NSIntersectionRange($0, range).length > 0 }
    }

    func spoilerRects() -> [CGRect] {
        if let hostSpoilerRects { return hostSpoilerRects }
        return rects(for: spoilers)
    }

    func rects(for ranges: [NSRange]) -> [CGRect] {
        var out: [CGRect] = []
        for i in 0..<lines.count {
            let line = lines[i]
            let lineRange = line.characterRange
            let metrics = line.metrics
            let y = origins[i].y - lineHeight + 2
            let h = lineHeight + ceil(metrics.descent - metrics.leading)
            for sourceRange in ranges {
                let range = NSIntersectionRange(sourceRange, lineRange)
                guard range.length > 0 else { continue }
                for span in visualSpans(range, in: line) {
                    out.append(CGRect(x: span.lowerBound + origins[i].x, y: y, width: span.upperBound - span.lowerBound, height: h))
                }
            }
        }
        return out
    }

    func emojiRects() -> [(rect: CGRect, id: String, spoiler: Bool)] {
        if let hostEmojiRects {
            return zip(hostEmojiRects, emojis).map { rect, emoji in (rect, emoji.id, LoomInlineEmoji.isConcealed(rect, by: hostSpoilerRects ?? [])) }
        }
        let rects = embeddedRects(emojis.map { $0.range })
        return zip(rects, emojis).compactMap { rect, emoji in
            guard let rect else { return nil }
            return (rect, emoji.id, isSpoiler(emoji.range))
        }
    }

    func embeddedRects(_ ranges: [NSRange]) -> [CGRect?] {
        LoomEmbeddedText.rects(ranges, lines: lines, origins: origins, truncated: truncated)
    }

    func spoiler(at p: CGPoint) -> Bool {
        spoilerRects().contains { $0.contains(p) }
    }

    func backgroundFigures(within visible: ClosedRange<CGFloat>? = nil) -> [(figure: LoomBackgroundFigure, color: LoomColor)] {
        guard !backgrounds.isEmpty else { return [] }
        if visible == nil {
            if let cached = Self.inkLock.withLock({ cachedBackgroundFigures }), cached.inkVersion == inkVersion {
                return cached.figures
            }
            let version = inkVersion
            let computed = LoomSpanBackground.figures(backgrounds, lines: zip(lines, origins).map { ($0.characterRange, $1) }, lineHeight: lineHeight, within: nil, metrics: { lines[$0].metrics }) { line, range, isHighlight in
                let spans = isHighlight ? highlightSpans(range, in: lines[line]) : visualSpans(range, in: lines[line])
                return (spans[0].lowerBound, spans[spans.count - 1].upperBound, 0)
            }
            Self.inkLock.withLock {
                if version == inkVersion { cachedBackgroundFigures = (version, computed) }
            }
            return computed
        }
        return LoomSpanBackground.figures(backgrounds, lines: zip(lines, origins).map { ($0.characterRange, $1) }, lineHeight: lineHeight, within: visible, metrics: { lines[$0].metrics }) { line, range, isHighlight in
            let spans = isHighlight ? highlightSpans(range, in: lines[line]) : visualSpans(range, in: lines[line])
            return (spans[0].lowerBound, spans[spans.count - 1].upperBound, 0)
        }
    }

    func link(at p: CGPoint) -> String? {
        linkHit(at: p)?.target
    }

    func linkHit(at p: CGPoint) -> (target: String, frame: CGRect, range: NSRange?, header: String?)? {
        for quote in quotes {
            if let target = quote.link, let frame = quote.headerFrame, frame.contains(p) { return (target, frame, nil, quote.headerText) }
        }
        guard !links.isEmpty else { return nil }
        for (line, o) in zip(lines, origins) {
            let metrics = line.metrics
            let w = metrics.width, ascent = metrics.ascent, descent = metrics.descent
            guard p.y >= o.y - ascent, p.y <= o.y + descent, p.x >= o.x, p.x <= o.x + w else { continue }
            let r = line.characterRange
            for link in links where link.range.location >= 0 && link.range.length > 0 && link.range.length <= string.length - link.range.location {
                let lo = max(link.range.location, r.location), hi = min(link.range.location + link.range.length, r.location + r.length)
                guard lo < hi else { continue }
                for span in visualSpans(NSRange(location: lo, length: hi - lo), in: line) {
                    let frame = CGRect(x: o.x + span.lowerBound, y: o.y - ascent, width: span.upperBound - span.lowerBound, height: ascent + descent)
                    if frame.contains(p) { return (link.target, frame, link.range, nil) }
                }
            }
        }
        return nil
    }
}
