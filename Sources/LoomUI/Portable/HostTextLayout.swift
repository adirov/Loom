import Foundation
import LoomCore

public final class LoomHostGlyphInk {
    let bounds: CGRect

    init(_ bounds: CGRect) {
        self.bounds = bounds
    }
}

public struct LoomHostTextAction {
    public enum Area: Equatable {
        case range(NSRange)
        case rect(CGRect)
    }

    public let area: Area
    public let id: String
    public let payload: Value
    public let cursor: String
    public let label: String?

    @_spi(LoomDesktop) public var range: NSRange? {
        if case let .range(range) = area { return range }
        return nil
    }

    @_spi(LoomDesktop) public func frames(_ find: (NSRange) -> [CGRect]) -> [CGRect] {
        switch area {
        case let .rect(rect): return [rect]
        case let .range(range): return find(range)
        }
    }

    @_spi(LoomDesktop) public func spokenLabel(in text: NSString) -> String { label ?? range.map(text.substring) ?? "" }

    func hit(at index: Int, in element: Element, frame: CGRect) -> LoomTextActionHit {
        LoomTextActionHit(element: element, index: index, id: id, payload: payload, cursor: cursor, frame: frame)
    }
}

extension LoomHostTextAction {
    public init(range: NSRange, id: String, payload: Value = .null, cursor: String = "pointingHand", label: String? = nil) {
        self.init(area: .range(range), id: id, payload: payload, cursor: cursor, label: label)
    }

    public init(rect: CGRect, id: String, payload: Value = .null, cursor: String = "pointingHand", label: String? = nil) {
        self.init(area: .rect(rect), id: id, payload: payload, cursor: cursor, label: label)
    }
}

enum LoomEmbeddedText {
    static func rects(_ ranges: [NSRange], lines: [LoomShapedLine], origins: [CGPoint], truncated: Bool = true) -> [CGRect?] {
        var out = [CGRect?](repeating: nil, count: ranges.count)
        for (line, origin) in zip(lines, origins) {
            let lineRange = line.characterRange
            let pending = ranges.indices.filter { out[$0] == nil && NSIntersectionRange(lineRange, ranges[$0]) == ranges[$0] }
            guard !pending.isEmpty else { continue }
            let metrics = line.metrics
            let ascent = metrics.ascent, descent = metrics.descent
            for (n, extent) in zip(pending, line.glyphExtents(of: pending.map { ranges[$0] })) {
                let start = ranges[n].location, end = NSMaxRange(ranges[n])
                var secondary: CGFloat = 0
                if extent == nil || lineRange.location != start, truncated || (extent?.minX ?? 0) <= 0 {
                    let caret = line.caret(at: start)
                    if lineRange.location != start, caret.primary == 0 { continue }
                    secondary = caret.secondary
                }
                let left: CGFloat, right: CGFloat
                if let extent {
                    left = floor(extent.minX)
                    right = ceil(extent.maxX)
                } else {
                    left = floor(secondary)
                    right = ceil(line.caret(at: end).secondary)
                }
                guard abs(right - left) < 200 else { continue }
                let rect = LoomInlineMediaFrame.rect(from: min(left, right), to: max(left, right), ascent: ascent, descent: descent)
                out[n] = rect.offsetBy(dx: floor(origin.x), dy: origin.y)
            }
        }
        return out
    }
}

struct TextQuote {
    var frame: CGRect
    var color: LoomColor
    var secondary: LoomColor?
    var tertiary: LoomColor?
    var icon: LoomPixelImage?
    var code = false
    var header: LoomShapedLine?
    var headerText: String?
    var headerAscent: CGFloat = 0
    var headerHeight: CGFloat = 0
    var link: String?

    var fill: LoomColor {
        let fill = code ? (tertiary ?? color) : color
        return fill.copy(alpha: fill.alpha * TextQuoteMetrics.backgroundAlpha(code: code)) ?? fill
    }

    var headerFill: LoomColor { color.copy(alpha: color.alpha * TextQuoteMetrics.headerFillAlpha) ?? color }

    var headerOrigin: CGPoint { TextQuoteMetrics.headerOrigin(in: frame, ascent: headerAscent, height: headerHeight) }

    var bar: CGRect { TextQuoteMetrics.barFrame(in: frame) }

    var headerFrame: CGRect? { TextQuoteMetrics.headerFrame(in: frame, hasHeader: header != nil) }
}

public struct LoomHostTextLayout {
    #if !LOOM_PORTABLE
    var nativeParagraph: LoomTextKitParagraph?
    #endif
    public let lines: [LoomShapedLine]
    public let origins: [CGPoint]
    public let size: CGSize
    public let lineHeight: CGFloat
    public let string: NSString
    var sourceSpans: LoomParsedSpans?
    var quotes: [TextQuote] = []
    var quoteScale: CGFloat = 2

    mutating func attach(_ spans: LoomParsedSpans, quotes: [TextQuote], scale: CGFloat) {
        sourceSpans = spans
        self.quotes = quotes
        quoteScale = scale
        estimatedCost += spans.count * MemoryLayout<LoomRun>.stride + quotes.count * MemoryLayout<TextQuote>.stride
    }

    public private(set) var links: [(range: NSRange, target: String)]
    public private(set) var actions: [LoomHostTextAction] = []
    public private(set) var backgroundFills: [(rect: CGRect, color: LoomColor)]
    public private(set) var fills: [(rect: CGRect, color: LoomColor)]
    public let lineFills: [[(rect: CGRect, color: LoomColor)]]
    public private(set) var paletteIdentity: Int
    private var usesFixedColors = false
    public let supported: Bool
    public private(set) var spoilers: [(range: NSRange, rect: CGRect)]
    public private(set) var spoilerColor: LoomColor?
    public let spoilerMaskBounds: CGRect?
    public let onSpoilerReveal: (() -> Void)?
    public private(set) var emojis: [(range: NSRange, id: String, rect: CGRect)]
    public let inlineMediaTint: LoomColor?
    public private(set) var decoration: LoomHostTextDecoration?
    private(set) var estimatedCost: Int
    private(set) var glyphInk: LoomHostGlyphInk?
    private(set) var usesRectangularSelection = false
    private(set) var selectionGeometry: LoomHostTextDecoration.SelectionGeometry?

    public init?(
        lines: [LoomShapedLine], origins: [CGPoint], size: CGSize, lineHeight: CGFloat,
        string: String, paletteIdentity: Int, supported: Bool,
        links: [(range: NSRange, target: String)] = [], fills: [(rect: CGRect, color: LoomColor)] = [],
        backgroundFills: [(rect: CGRect, color: LoomColor)] = [], vouchedKeys: Set<String> = [],
        spoilers: [(range: NSRange, rect: CGRect)] = [], spoilerColor: LoomColor? = nil,
        emojis: [(range: NSRange, id: String, rect: CGRect)] = [], decoration: LoomHostTextDecoration? = nil,
        lineFills: [[(rect: CGRect, color: LoomColor)]] = [], spoilerMaskBounds: CGRect? = nil,
        inlineMediaTint: LoomColor? = nil, onSpoilerReveal: (() -> Void)? = nil
    ) {
        self.init(lines: lines, origins: origins, size: size, lineHeight: lineHeight, string: string, paletteIdentity: paletteIdentity,
                  supported: supported, links: links, fills: fills, backgroundFills: backgroundFills, vouchedKeys: vouchedKeys,
                  spoilers: spoilers, spoilerColor: spoilerColor, emojis: emojis, decoration: decoration, lineFills: lineFills,
                  spoilerMaskBounds: spoilerMaskBounds, inlineMediaTint: inlineMediaTint, onSpoilerReveal: onSpoilerReveal, trusted: false)
    }

    public init?(
        lines: [LoomShapedLine], origins: [CGPoint], size: CGSize, lineHeight: CGFloat,
        string: NSAttributedString, paletteIdentity: Int, supported: Bool,
        links: [(range: NSRange, target: String)] = [], fills: [(rect: CGRect, color: LoomColor)] = [],
        backgroundFills: [(rect: CGRect, color: LoomColor)] = [], vouchedKeys: Set<String> = [],
        spoilers: [(range: NSRange, rect: CGRect)] = [], spoilerColor: LoomColor? = nil,
        emojis: [(range: NSRange, id: String, rect: CGRect)] = [], decoration: LoomHostTextDecoration? = nil,
        lineFills: [[(rect: CGRect, color: LoomColor)]] = [], spoilerMaskBounds: CGRect? = nil,
        inlineMediaTint: LoomColor? = nil, onSpoilerReveal: (() -> Void)? = nil
    ) {
        if supported, !Self.supportsAttributes(of: string, vouchedKeys: vouchedKeys) { return nil }
        self.init(lines: lines, origins: origins, size: size, lineHeight: lineHeight, string: string.string, paletteIdentity: paletteIdentity,
                  supported: supported, links: links, fills: fills, backgroundFills: backgroundFills, vouchedKeys: vouchedKeys,
                  spoilers: spoilers, spoilerColor: spoilerColor, emojis: emojis, decoration: decoration, lineFills: lineFills,
                  spoilerMaskBounds: spoilerMaskBounds, inlineMediaTint: inlineMediaTint, onSpoilerReveal: onSpoilerReveal, trusted: false)
    }

    init?(
        lines: [LoomShapedLine], origins: [CGPoint], size: CGSize, lineHeight: CGFloat,
        string: String, paletteIdentity: Int, supported: Bool,
        links: [(range: NSRange, target: String)] = [], fills: [(rect: CGRect, color: LoomColor)] = [],
        backgroundFills: [(rect: CGRect, color: LoomColor)] = [], vouchedKeys: Set<String> = [],
        spoilers: [(range: NSRange, rect: CGRect)] = [], spoilerColor: LoomColor? = nil,
        emojis: [(range: NSRange, id: String, rect: CGRect)] = [], decoration: LoomHostTextDecoration? = nil,
        lineFills: [[(rect: CGRect, color: LoomColor)]] = [], spoilerMaskBounds: CGRect? = nil,
        inlineMediaTint: LoomColor? = nil, onSpoilerReveal: (() -> Void)? = nil, trusted: Bool
    ) {
        let lines = supported ? lines : []
        if supported, !trusted {
            guard lineFills.isEmpty || lineFills.count == lines.count else { return nil }
        }

        var glyphCount = 0
        for line in lines {
            if !trusted {
                guard Self.supportsAttributes(of: line, vouchedKeys: vouchedKeys) else { return nil }
            }
            glyphCount += line.glyphCount
        }

        self.lines = lines
        self.origins = supported ? origins : []
        self.size = CGSize(width: ceil(size.width), height: ceil(size.height))
        self.lineHeight = lineHeight
        self.string = string as NSString
        self.links = supported ? links : []
        self.backgroundFills = supported ? backgroundFills : []
        self.fills = supported ? fills : []
        self.lineFills = supported ? lineFills : []
        self.paletteIdentity = paletteIdentity
        self.supported = supported
        self.spoilers = supported ? spoilers : []
        self.spoilerColor = supported ? spoilerColor : nil
        self.spoilerMaskBounds = supported ? spoilerMaskBounds : nil
        self.onSpoilerReveal = supported && !spoilers.isEmpty ? onSpoilerReveal : nil
        self.emojis = supported ? emojis : []
        self.inlineMediaTint = supported && !emojis.isEmpty ? inlineMediaTint : nil
        self.decoration = supported ? decoration : nil
        let fillCount = self.lineFills.reduce(self.backgroundFills.count + self.fills.count) { $0 + $1.count }
        let lineFillCost = self.lineFills.count * MemoryLayout<[(CGRect, LoomColor)]>.stride
        let extraCost = lineFillCost + self.spoilers.count * MemoryLayout<(NSRange, CGRect)>.stride + self.emojis.count * (MemoryLayout<(NSRange, String, CGRect)>.stride + 32)
            + (self.decoration?.cost ?? 0)
        self.estimatedCost = string.utf16.count * 2 + glyphCount * 24 + 512 + fillCount * MemoryLayout<(CGRect, LoomColor)>.stride + extraCost
    }

    @_spi(LoomDesktop) public var splitsLetters: Bool {
        spoilers.isEmpty && quotes.isEmpty && emojis.isEmpty && decoration == nil && lineFills.isEmpty && !lines.isEmpty
    }

    @_spi(LoomDesktop) public var emojiRects: [(rect: CGRect, id: String, spoiler: Bool)] {
        let covers = spoilers.map(\.rect)
        return emojis.map { ($0.rect, $0.id, LoomInlineEmoji.isConcealed($0.rect, by: covers)) }
    }

    public func embeddedRect(for range: NSRange) -> CGRect? {
        guard range.location >= 0, range.location < string.length,
              range.length > 0, range.length <= string.length - range.location,
              lines.count == origins.count else { return nil }
        return LoomEmbeddedText.rects([range], lines: lines, origins: origins)[0]
    }

    public var inkBand: (top: CGFloat, height: CGFloat)? {
        guard let metrics = lines.first?.metrics, let first = origins.first, let last = origins.last else { return nil }
        return (first.y - metrics.ascent.rounded(), last.y - first.y + metrics.ascent.rounded() + metrics.descent.rounded())
    }

    public func measuredGlyphInk() -> LoomHostGlyphInk {
        glyphInk ?? LoomHostGlyphInk(LoomEmbeddedText.inkBounds(lines: lines, origins: origins))
    }

    public func withGlyphInk(_ ink: LoomHostGlyphInk) -> Self {
        var result = self
        result.glyphInk = ink
        return result
    }

    public func withLinks(_ links: [(range: NSRange, target: String)], paletteIdentity identity: Int) -> Self {
        var result = self
        result.links = supported ? links : []
        result.paletteIdentity = identity
        result.usesFixedColors = false
        return result
    }

    public func withFills(_ fills: [(rect: CGRect, color: LoomColor)], backgroundFills: [(rect: CGRect, color: LoomColor)] = []) -> Self {
        guard supported else { return self }
        var result = self
        result.fills = fills
        result.backgroundFills = backgroundFills
        result.estimatedCost += (fills.count + backgroundFills.count - self.fills.count - self.backgroundFills.count) * MemoryLayout<(CGRect, LoomColor)>.stride
        return result
    }

    public func withSpoilers(_ spoilers: [(range: NSRange, rect: CGRect)], color: LoomColor?) -> Self {
        guard supported, !(spoilers.isEmpty && self.spoilers.isEmpty) else { return self }
        var result = self
        result.spoilers = spoilers
        result.spoilerColor = color
        result.estimatedCost += (spoilers.count - self.spoilers.count) * MemoryLayout<(NSRange, CGRect)>.stride
        return result
    }

    public func withEmojis(_ emojis: [(range: NSRange, id: String, rect: CGRect)]) -> Self {
        guard supported else { return self }
        var result = self
        result.emojis = emojis
        result.estimatedCost += (emojis.count - self.emojis.count) * (MemoryLayout<(NSRange, String, CGRect)>.stride + 32)
        return result
    }

    public func withActions(_ actions: [LoomHostTextAction]) -> Self {
        var result = self
        result.actions = supported ? actions : []
        result.estimatedCost += (result.actions.count - self.actions.count) * 96
        return result
    }

    public func withPaletteIdentity(_ identity: Int) -> Self {
        var result = self
        result.paletteIdentity = identity
        result.usesFixedColors = false
        return result
    }

    public func withHighlight(_ rects: [CGRect], color: LoomColor) -> Self {
        guard supported, !rects.isEmpty else { return self }
        let inner = decoration
        let bounds = rects.reduce(inner?.bounds ?? .null) { $0.union($1) }
        var result = self
        result.decoration = LoomHostTextDecoration(
            bounds: bounds, cost: inner?.cost ?? 1024, selectionGeometry: inner?.selectionGeometry,
            drawsLiveWithConcealedSpoilers: inner?.drawsLiveWithConcealedSpoilers ?? false
        ) { context, pass, drawGlyphs in
            if pass == .full {
                context.setFillColor(color)
                rects.forEach { context.fill($0) }
            }
            if let inner { inner.draw(context, pass, drawGlyphs) } else { drawGlyphs() }
        }
        return result
    }

    public func withSelectionGeometry(_ geometry: LoomHostTextDecoration.SelectionGeometry) -> Self {
        guard supported else { return self }
        var result = self
        result.selectionGeometry = geometry
        return result
    }

    public func withRectangularSelection() -> Self {
        var result = self
        result.usesRectangularSelection = true
        return result
    }

    public func withFixedColors() -> Self {
        var result = self
        result.usesFixedColors = true
        return result
    }

    func matchesPalette(_ identity: Int) -> Bool {
        usesFixedColors || paletteIdentity == identity
    }
}

public struct LoomHostTextDecoration {
    public enum Pass {
        case full
        case glyphsOnly
    }

    public struct SelectionGeometry {
        let paintX: (Int, CGPoint) -> CGFloat
        let dragX: (Int) -> CGFloat
        let constrainsLeadingEdge: (Int) -> Bool

        public init(paintX: @escaping (Int, CGPoint) -> CGFloat, dragX: @escaping (Int) -> CGFloat,
                    constrainsLeadingEdge: @escaping (Int) -> Bool) {
            self.paintX = paintX
            self.dragX = dragX
            self.constrainsLeadingEdge = constrainsLeadingEdge
        }
    }

    public let bounds: CGRect
    public let cost: Int
    let selectionGeometry: SelectionGeometry?
    let drawsLiveWithConcealedSpoilers: Bool
    public let draw: (LoomDrawingContext, Pass, () -> Void) -> Void

    public init(bounds: CGRect, cost: Int = 1024, selectionGeometry: SelectionGeometry? = nil, drawsLiveWithConcealedSpoilers: Bool = false,
                draw: @escaping (LoomDrawingContext, Pass, () -> Void) -> Void) {
        self.bounds = bounds
        self.cost = max(0, cost)
        self.selectionGeometry = selectionGeometry
        self.drawsLiveWithConcealedSpoilers = drawsLiveWithConcealedSpoilers
        self.draw = draw
    }
}
