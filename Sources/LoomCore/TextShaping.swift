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
}

public protocol LoomLineBreaking {
    func suggestedCount(at start: Int, width: CGFloat) -> Int
    func clusterEnd(at start: Int, width: CGFloat) -> Int
    func line(at start: Int, count: Int, offset: Double?) -> LoomShapedLine
    func rest(at start: Int, offset: Double?) -> LoomShapedLine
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
