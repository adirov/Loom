import Foundation
import LoomGeometry

public struct LoomLineMetrics: Equatable {
    public let width: CGFloat
    public let trailingWhitespace: CGFloat
    public let ascent: CGFloat
    public let descent: CGFloat
    public let leading: CGFloat

    public var inkWidth: CGFloat { width - trailingWhitespace }
}

public struct LoomLineCaret: Equatable {
    public let primary: CGFloat
    public let secondary: CGFloat
}

public struct LoomLineExtent: Equatable {
    public let minX: CGFloat
    public let maxX: CGFloat

    public func union(_ other: Self) -> Self {
        Self(minX: min(minX, other.minX), maxX: max(maxX, other.maxX))
    }
}

public struct LoomLineCluster: Equatable {
    public let location: Int
    public let extent: LoomLineExtent

    public init(location: Int, extent: LoomLineExtent) {
        self.location = location
        self.extent = extent
    }
}

public struct LoomLineRun: Equatable {
    public let range: NSRange
    public let extent: LoomLineExtent?
    public let isRightToLeft: Bool
    public let isToken: Bool

    public init(range: NSRange, extent: LoomLineExtent?, isRightToLeft: Bool, isToken: Bool = false) {
        self.range = range
        self.extent = extent
        self.isRightToLeft = isRightToLeft
        self.isToken = isToken
    }
}

package protocol LoomLineGeometry: AnyObject {
    var characterRange: NSRange { get }
    var metrics: LoomLineMetrics { get }
    var startsRightToLeft: Bool { get }
    var containsRightToLeft: Bool { get }
    var mixesDirections: Bool { get }
    var runsLeftToRight: Bool { get }
    var glyphCount: Int { get }
    var directionRuns: [LoomLineRun] { get }
    var contextColorStart: Int? { get }
    func caret(at index: Int) -> LoomLineCaret
    func character(at point: CGPoint) -> Int
    func glyphIndex(at x: CGFloat) -> Int?
    func pen(flush: CGFloat, width: CGFloat) -> CGFloat
    func glyphExtent(of range: NSRange) -> LoomLineExtent?
    func glyphExtents(of ranges: [NSRange]) -> [LoomLineExtent?]
    func clusters(in text: NSString) -> [LoomLineCluster]
}

extension LoomLineGeometry { package var heights: LoomLineMetrics { metrics } }

package struct LoomRunGlyph: Equatable {
    package let index: Int
    package let x: CGFloat
    package let advance: CGFloat
}

package protocol LoomClusteredRun {
    var characterRange: NSRange { get }
    var stringIndices: [Int] { get }
}

package protocol LoomGlyphRun {
    var isRightToLeft: Bool { get }
    var isToken: Bool { get }
    var glyphs: [LoomRunGlyph] { get }
}

extension LoomLineGeometry {
    package func offsets(of range: NSRange, in text: NSString) -> (start: CGFloat, end: CGFloat) {
        (caret(at: range.location).primary, caret(at: NSMaxRange(range)).primary)
    }

    package func visualSpans(_ range: NSRange, skipsTokens: Bool = false) -> [ClosedRange<CGFloat>] {
        let spans = mixesDirections ? runSpans(range, skipsTokens: skipsTokens) : []
        guard spans.isEmpty else { return spans }
        let start = caret(at: range.location).primary, end = caret(at: NSMaxRange(range)).primary
        return [min(start, end)...max(start, end)]
    }

    package func runSpans(_ selection: NSRange, skipsTokens: Bool = false, in runs: [LoomLineRun]? = nil) -> [ClosedRange<CGFloat>] {
        let spans = (runs ?? directionRuns).compactMap { run -> ClosedRange<CGFloat>? in
            let part = NSIntersectionRange(selection, run.range)
            guard part.length > 0, let extent = run.extent, !(skipsTokens && run.isToken) else { return nil }
            let (leading, trailing) = run.isRightToLeft ? (extent.maxX, extent.minX) : (extent.minX, extent.maxX)
            let start = part.location == run.range.location ? leading : caret(at: part.location).primary
            let end = NSMaxRange(part) == NSMaxRange(run.range) ? trailing : caret(at: NSMaxRange(part)).primary
            return start == end ? nil : min(start, end)...max(start, end)
        }
        return spans.sorted { $0.lowerBound < $1.lowerBound }.reduce(into: []) { joined, span in
            guard let last = joined.last, span.lowerBound <= last.upperBound + 0.5 else { return joined.append(span) }
            joined[joined.count - 1] = last.lowerBound...max(last.upperBound, span.upperBound)
        }
    }
}

public protocol LoomLineBreaking {
    func suggestedCount(at start: Int, width: CGFloat) -> Int
    func clusterEnd(at start: Int, width: CGFloat) -> Int
    func line(at start: Int, count: Int, offset: Double?) -> LoomShapedLine
    func rest(at start: Int, offset: Double?) -> LoomShapedLine
    func paragraphEndLine(from start: Int, maxWidth: CGFloat, truncation: LoomLineTruncation, token: () -> LoomShapedLine) -> LoomShapedLine?
    func truncated(_ line: LoomShapedLine, maxWidth: CGFloat, reserve: CGFloat, truncation: LoomLineTruncation,
                   token: () -> LoomShapedLine) -> (line: LoomShapedLine, truncated: Bool)
}

public struct LoomDecorationRun {
    public let font: LoomFont?
    public let color: LoomColor?
    public let strikethrough: Bool
    public let underline: Bool

    public init(font: LoomFont?, color: LoomColor?, strikethrough: Bool, underline: Bool) {
        self.font = font
        self.color = color
        self.strikethrough = strikethrough
        self.underline = underline
    }
}

public protocol LoomParagraphText {
    var length: Int { get }
    var firstFont: LoomFont? { get }
    func lineBreaker(offset: Double) -> LoomLineBreaking
    func ellipsis(font: LoomFont, color: LoomColor) -> LoomShapedLine
    func foregroundColor(at location: Int, effectiveRange: inout NSRange) -> LoomColor?
    func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void)
}
