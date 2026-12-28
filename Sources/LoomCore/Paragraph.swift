import Foundation

public struct LoomParagraphOptions {
    public enum Rules {
        case paragraph
        case textView
    }

    public struct Cutouts {
        public var topLeading: CGSize?
        public var topTrailing: CGSize?
        public var bottomTrailing: CGSize?

        public init(topLeading: CGSize? = nil, topTrailing: CGSize? = nil, bottomTrailing: CGSize? = nil) {
            self.topLeading = topLeading
            self.topTrailing = topTrailing
            self.bottomTrailing = bottomTrailing
        }
    }

    public var rules = Rules.paragraph
    public var lineLimit: Int?
    public var lineSpacing: CGFloat?
    public var defaultFont: LoomFont?
    public var baselineReferenceFont: LoomFont?
    public var cutouts = Cutouts()
    public var truncation = LoomLineTruncation.end
    public var truncationColor: LoomColor?
    public var penFlush: CGFloat = 0
    public var baselineOffset: CGFloat = 0
    public var glyphOffset: CGFloat = 0
    public var rightToLeftBlockInset: CGFloat = 28
    public var fillsWidth = false
    public var embeddedPixelScale: CGFloat?

    public init() {}
}

public struct LoomParagraphBlock {
    public let id: Int
    public let range: NSRange
    public let padding: CGFloat
    public let trailingInset: CGFloat
    public let headerSize: CGSize

    public init(range: NSRange, padding: CGFloat, trailingInset: CGFloat, headerSize: CGSize = CGSize(width: 0, height: 0), id: Int = 0) {
        self.id = id
        self.range = range
        self.padding = padding
        self.trailingInset = trailingInset
        self.headerSize = headerSize
    }
}

public struct LoomParagraphShape {
    public struct Line {
        public let line: LoomShapedLine
        public let range: NSRange
        public let frame: CGRect
        public let flush: CGFloat
        public let isLastAllowedLine: Bool
        public let isRightToLeft: Bool
        public let startsInBlock: Bool
    }
    public struct Block {
        public let index: Int
        public let firstLine: NSRange
        public var frame: CGRect
    }
    public struct EmbeddedItem {
        public let index: Int
        public let line: Int
        public let range: NSRange
        public let rect: CGRect
    }
    public struct Decoration {
        public enum Kind {
            case strikethrough
            case underline
        }

        public let kind: Kind
        public let line: Int
        public let range: NSRange
        public let color: LoomColor?
        public let frame: CGRect
    }

    public internal(set) var lines: [Line] = []
    public internal(set) var blocks: [Block] = []
    public internal(set) var size = CGSize.zero
    public internal(set) var lineHeight: CGFloat = 0
    public internal(set) var truncated = false
    public internal(set) var embeddedItems: [EmbeddedItem] = []
    public internal(set) var decorations: [Decoration] = []
    let options: LoomParagraphOptions
}

public struct LoomParagraph {
    let label: LoomParagraphText
    let shaped: LoomParagraphText
    let blocks: LoomParagraphBlocks
    let embeddedRanges: [NSRange]
    let underlineRanges: [NSRange]
    let undecoratedRanges: [NSRange]
    let hasDecorations: Bool

    public init(_ label: LoomParagraphText, shaped: LoomParagraphText, blocks: [LoomParagraphBlock] = [], embeddedRanges: [NSRange] = [],
                underlineRanges: [NSRange] = [], undecoratedRanges: [NSRange] = [], hasDecorations: Bool = false) {
        self.label = label
        self.shaped = shaped
        self.blocks = LoomParagraphBlocks(blocks)
        self.embeddedRanges = embeddedRanges
        self.underlineRanges = underlineRanges
        self.undecoratedRanges = undecoratedRanges
        self.hasDecorations = hasDecorations
    }

    public func shape(width: CGFloat, options: LoomParagraphOptions = .init()) -> LoomParagraphShape {
        guard label.length > 0, width.isFinite || options.rules == .textView,
              let font = label.firstFont ?? options.defaultFont else {
            var empty = LoomParagraphShape(options: options)
            if options.fillsWidth { empty.size.width = max(0, width) }
            return empty
        }
        var shaper = LoomParagraphShaper(paragraph: self, width: width, font: font, options: options)
        return shaper.shape()
    }
}

extension LoomParagraphShape {
    public func glyphOrigins(drawingSize: CGSize? = nil) -> [CGPoint] {
        let drawing = drawingSize ?? size
        let top = round((drawing.height - size.height) / 2)
        return lines.map { line in
            var pen = line.line.pen(flush: line.flush, width: drawing.width)
            if line.flush == 1, let cutout = options.cutouts.topTrailing, line.frame.maxY <= cutout.height { pen -= cutout.width }
            if line.isRightToLeft, blocks.contains(where: { $0.frame.contains(line.frame.origin) }) { pen -= options.rightToLeftBlockInset }
            return CGPoint(x: pen + line.frame.minX, y: top + line.frame.minY + options.glyphOffset)
        }
    }

    public func textRects(for range: NSRange) -> [(line: Int, rect: CGRect)] {
        rects(for: range) { line, part in
            let start = line.line.caret(at: part.location), end = line.line.caret(at: NSMaxRange(part))
            guard start.primary == end.primary else { return [min(start.primary, end.primary)...max(start.primary, end.primary)] }
            return [min(start.primary, start.secondary, end.secondary)...max(start.primary, start.secondary, end.secondary)]
        } origin: { lines[$0].frame.minX }
    }

    public func coverRects(for range: NSRange) -> [(line: Int, rect: CGRect)] {
        let origins = glyphOrigins()
        return rects(for: range) { line, part in
            let spans = line.line.visualSpans(part, skipsTokens: true), left = spans[0].lowerBound, right = spans[spans.count - 1].upperBound
            guard let ink = line.line.glyphExtent(of: part), ink.minX < left - 0.5 || ink.maxX > right + 0.5 else { return spans }
            return [min(left, ink.minX)...max(right, ink.maxX)]
        } origin: { origins[$0].x }
    }

    private func rects(for range: NSRange, spans: (Line, NSRange) -> [ClosedRange<CGFloat>], origin: (Int) -> CGFloat) -> [(line: Int, rect: CGRect)] {
        var result: [(line: Int, rect: CGRect)] = []
        for (index, line) in lines.enumerated() {
            let part = NSIntersectionRange(range, line.range)
            guard part.length > 0 else { continue }
            let metrics = line.line.metrics
            for span in spans(line, part) {
                result.append((index, CGRect(x: span.lowerBound + origin(index), y: line.frame.minY - line.frame.height + 2,
                                             width: span.upperBound - span.lowerBound, height: line.frame.height + ceil(metrics.descent - metrics.leading))))
            }
        }
        return result
    }
}
