import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomBackgroundFigure: Equatable {
    case rounded(CGRect, radius: CGFloat), pill(CGRect), block([CGRect])

    public static let plainPadding: CGFloat = 4, pillPadding: CGFloat = 10
    public static let blockPadding: CGFloat = 5, blockInnerRadius: CGFloat = 5
    private static let blockMerge: CGFloat = 40
    static let badgeTrail: CGFloat = 3, badgeGrow: CGFloat = 2

    public static func blockOuterRadius(_ rects: [CGRect]) -> CGFloat { rects.count == 1 ? rects[0].height / 2 : 10 }

    public static func blockRects(_ lines: [CGRect]) -> [CGRect] {
        var rects = lines
        for index in rects.indices.sorted(by: { rects[$0].width > rects[$1].width }) {
            for other in [index - 1, index + 1] where rects.indices.contains(other) && abs(rects[other].width - rects[index].width) < blockMerge {
                rects[other].size.width = max(rects[other].width, rects[index].width)
            }
        }
        return rects.map { rect in
            CGRect(x: rect.minX - blockPadding, y: rect.minY + floor(-blockPadding / 2), width: rect.width + blockPadding * 2, height: rect.height + blockPadding)
        }
    }
}

public struct LoomBlockCorner: Equatable {
    public let line: Int, isLeft: Bool, isTop: Bool, isInner: Bool
    public let point: CGPoint, center: CGPoint

    public var radius: CGFloat { abs(center.x - point.x) }
    public var square: CGRect { CGRect(x: point.x, y: point.y, width: center.x - point.x, height: center.y - point.y).standardized }

    public static func all(_ rects: [CGRect], outerRadius: CGFloat, innerRadius: CGFloat) -> [Self] {
        return LoomSelectionShapeModel.marks(3, rects.map(LoomControlRect.init), outerRadius, innerRadius).map {
            let r = $0.rect, k = $0.kind
            return Self(line: Int(k >> 3), isLeft: k & 1 != 0, isTop: k & 2 != 0, isInner: k & 4 != 0,
                        point: CGPoint(x: r.x, y: r.y), center: CGPoint(x: r.width, y: r.height))
        }
    }
}

public struct LoomSpanBackground<Color: Equatable>: Equatable {
    public enum Shape { case plain, badge, pill, block }

    public private(set) var range: NSRange
    public var color: Color
    public let shape: Shape
    public let padding: CGFloat
    public private(set) var ascent: CGFloat
    public private(set) var descent: CGFloat

    public init(_ shape: Shape, range: NSRange, color: Color, padding: CGFloat? = nil, ascent: CGFloat, descent: CGFloat) {
        self.shape = shape
        self.range = range
        self.color = color
        self.padding = padding ?? (shape == .pill ? LoomBackgroundFigure.pillPadding : LoomBackgroundFigure.plainPadding)
        self.ascent = ascent
        self.descent = descent
    }

    public init(_ run: LoomRun, range: NSRange, color: Color, ascent: CGFloat, descent: CGFloat) {
        self.init(run.pill ? .pill : run.block ? .block : run.badge ? .badge : .plain, range: range, color: color,
                  padding: run.backgroundPadding.map { CGFloat($0) }, ascent: ascent, descent: descent)
    }

    public var textGap: CGFloat { shape == .plain ? padding : 0 }

    public static func figures(_ backgrounds: [Self], lines: [(range: NSRange, origin: CGPoint)], lineHeight: CGFloat, within visible: ClosedRange<CGFloat>? = nil, metrics: (Int) -> LoomLineMetrics,
                               extent: (_ line: Int, _ range: NSRange, _ isHighlight: Bool) -> (left: CGFloat, right: CGFloat, gap: CGFloat)) -> [(figure: LoomBackgroundFigure, color: Color)] {
        guard !backgrounds.isEmpty else { return [] }
        let ends = backgrounds.count > 1 ? lineEnds(lines.map(\.range)) : nil
        func parts(_ range: NSRange) -> [(line: Int, range: NSRange)] {
            Self.lines(for: range, count: lines.count, ends: ends).compactMap { line in
                let part = NSIntersectionRange(range, lines[line].range)
                return part.length > 0 ? (line, part) : nil
            }
        }
        func inkExtent(_ line: Int, _ range: NSRange) -> (left: CGFloat, right: CGFloat) {
            let x = extent(line, range, false), origin = lines[line].origin.x
            return (origin + max(0, x.left), origin + min(metrics(line).inkWidth, x.right))
        }
        var figures: [(figure: LoomBackgroundFigure, color: Color)] = []
        var blocks: [Self] = []
        for background in backgrounds {
            if background.shape == .block {
                if let index = blocks.firstIndex(where: { $0.color == background.color && NSMaxRange($0.range) == background.range.location }) {
                    blocks[index].range.length += background.range.length
                    blocks[index].ascent = max(blocks[index].ascent, background.ascent)
                    blocks[index].descent = max(blocks[index].descent, background.descent)
                } else {
                    blocks.append(background)
                }
                continue
            }
            for (line, range) in parts(background.range) {
                let origin = lines[line].origin
                let starts = range.location == background.range.location, finishes = NSMaxRange(range) == NSMaxRange(background.range)
                if background.shape == .pill {
                    let x = inkExtent(line, range), height = floor(lineHeight)
                    guard x.right > x.left else { continue }
                    let width = ceil(x.right - x.left) + background.padding * 2
                    let top = origin.y - (height - LoomTextBaseline.spacing(lineHeight: height) * 2) - 2
                    figures.append((.pill(CGRect(x: (x.left + x.right) / 2 - width / 2, y: top, width: width, height: height + 5)), background.color))
                    continue
                }
                if let visible, background.shape == .plain,
                   origin.y + background.descent + 1 < visible.lowerBound || origin.y - background.ascent - 1 > visible.upperBound { continue }
                let x = extent(line, range, background.shape == .plain && background.padding == 0), rect: CGRect, radius: CGFloat
                guard x.right > x.left else { continue }
                if background.shape == .badge {
                    let metrics = metrics(line), height = metrics.ascent + metrics.descent + metrics.leading + LoomBackgroundFigure.badgeGrow
                    rect = CGRect(x: origin.x + x.left, y: origin.y - (background.ascent - background.descent) / 2 - height / 2,
                                  width: x.right - x.left + (finishes ? LoomBackgroundFigure.badgeTrail : 0), height: height)
                    radius = rect.height / 2
                } else {
                    let left = max(0, origin.x + x.left - (starts ? background.padding : 0)), right = origin.x + x.right + min(x.gap, background.padding)
                    rect = CGRect(x: left, y: origin.y - background.ascent - 1, width: right - left, height: background.ascent + background.descent + 2)
                    radius = min(4, rect.height / 2)
                }
                figures.append((.rounded(rect, radius: radius), background.color))
            }
        }
        for block in blocks {
            let rects = parts(block.range).map { line, range in
                let x = inkExtent(line, range)
                return CGRect(x: x.left, y: lines[line].origin.y - floor(block.ascent) + 2, width: max(0, x.right - x.left), height: floor(block.ascent + block.descent))
            }
            figures.append((.block(LoomBackgroundFigure.blockRects(rects)), block.color))
        }
        return figures
    }

    private static func lineEnds(_ lines: [NSRange]) -> [Int]? {
        guard lines.count > 1 else { return nil }
        var ends: [Int] = []
        ends.reserveCapacity(lines.count)
        for range in lines {
            guard range.location >= (ends.last ?? 0), range.length >= 0, range.length <= Int.max - range.location else { return nil }
            ends.append(range.location + range.length)
        }
        return ends
    }

    private static func lines(for range: NSRange, count: Int, ends: [Int]?) -> Range<Int> {
        guard let ends else { return 0..<count }
        let low = ends.prefixEnd { $0 <= range.location }
        var upper = low
        while upper < ends.count {
            upper += 1
            if ends[upper - 1] >= NSMaxRange(range) { break }
        }
        return low..<upper
    }
}
