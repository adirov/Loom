import CLoomBridge
import Foundation

public enum TextQuoteMetrics {
    public static let gap: CGFloat = 20
    public static let headerSpace: CGFloat = 20
    public static let headerBar: CGFloat = 22
    public static let headerInset: CGFloat = 8
    public static let bar: CGFloat = 3
    public static let radius: CGFloat = 3
    public static let fillAlpha: CGFloat = 0.1
    public static let codeFillAlpha: CGFloat = 0.25
    public static let headerFillAlpha: CGFloat = 0.2
    @inlinable public static func backgroundAlpha(code: Bool) -> CGFloat { code ? codeFillAlpha : fillAlpha }
    @inlinable public static func opensHeader(link: String?, header: String?) -> Bool { link != nil && header?.isEmpty == false }
    @inlinable public static func headerFrame(in frame: CGRect, hasHeader: Bool) -> CGRect? { hasHeader ? CGRect(x: frame.minX, y: frame.minY, width: frame.width, height: headerBar) : nil }
    @inlinable public static func headerOrigin(in frame: CGRect, ascent: CGFloat, height: CGFloat) -> CGPoint { CGPoint(x: frame.minX + headerInset, y: frame.minY + headerBaseline(ascent: ascent, height: height)) }
    @inlinable public static func barFrame(in frame: CGRect, width: CGFloat = bar) -> CGRect { CGRect(x: frame.minX, y: frame.minY, width: width, height: frame.height) }
    public static func headerBaseline(ascent: CGFloat, height: CGFloat) -> CGFloat { floor((headerBar - height) / 2) - 1 + ceil(ascent) }

    public static func icon(_ size: CGSize, in box: CGRect, hasHeader: Bool) -> CGRect {
        let inset: CGFloat = hasHeader ? 3 : 4
        return CGRect(x: box.maxX - inset - size.width, y: box.minY + (hasHeader ? (headerBar - size.height) / 2 : inset), width: size.width, height: size.height)
    }
}

public struct TextQuoteStripes {
    public static let step: CGFloat = 18
    public static let slant: CGFloat = 3
    public static let monochromeBaseAlpha: CGFloat = 0.2
    public static let monochromeTertiaryAlpha: CGFloat = 0.4

    public let isMonochrome: Bool
    public let height: CGFloat
    private let first: CGFloat

    public init(secondaryAlpha: CGFloat, hasTertiary: Bool) {
        isMonochrome = abs(secondaryAlpha - Self.monochromeBaseAlpha) < 0.001
        height = hasTertiary ? 6 : 9
        first = hasTertiary ? (isMonochrome ? -2 : 0) : (isMonochrome ? -4 : 5)
    }
    @inlinable public static func radius(_ bar: CGRect, maxRadius: CGFloat = TextQuoteMetrics.radius) -> CGFloat { min(maxRadius, bar.height / 2) }
    public func tops(in bar: CGRect, isTertiary: Bool = false) -> [CGFloat] {
        guard bar.height < 1_000_000 else { return [] }
        return stride(from: 0, to: bar.height, by: Self.step).map { bar.minY + first + $0 + (isTertiary ? height : 0) }
    }
    @inlinable public func parallelogram(_ top: CGFloat, in bar: CGRect) -> [CGPoint] {
        let left = top + Self.slant
        return [CGPoint(x: bar.minX, y: left), CGPoint(x: bar.maxX, y: top), CGPoint(x: bar.maxX, y: top + height), CGPoint(x: bar.minX, y: left + height)]
    }
    public func shape(_ top: CGFloat, in bar: CGRect) -> [CGPoint] {
        let left = top + Self.slant, radius = Self.radius(bar)
        guard top < bar.minY + radius || left + height > bar.maxY - radius else { return parallelogram(top, in: bar) }
        var columns = (0...4).map { step -> (x: CGFloat, corner: CGFloat) in
            let angle = CGFloat(step) * .pi / 8
            return (radius * (1 - cos(angle)), radius * (1 - sin(angle)))
        }
        if radius < bar.width { columns.append((bar.width, 0)) }
        var upper: [CGPoint] = [], lower: [CGPoint] = [], last: (point: CGPoint, room: CGFloat)?
        for (x, corner) in columns {
            let edge = left - Self.slant * x / bar.width, point = CGPoint(x: bar.minX + x, y: max(edge, bar.minY + corner))
            let room = min(edge + height, bar.maxY - corner) - point.y
            if let last, (last.room > 0) != (room > 0) {
                let part = last.room / (last.room - room)
                upper.append(CGPoint(x: last.point.x + (point.x - last.point.x) * part, y: last.point.y + (point.y - last.point.y) * part))
            }
            if room > 0 {
                upper.append(point)
                lower.append(CGPoint(x: point.x, y: point.y + room))
            }
            last = (point, room)
        }
        return upper + lower.reversed()
    }
}

public struct TextQuoteLayout<Line: LoomFlowLine> {
    public private(set) var lines: [Line] = []
    public private(set) var origins: [CGPoint] = []
    public private(set) var width: CGFloat = 0
    public private(set) var height: CGFloat = 0
    public private(set) var truncated = false
    public private(set) var boxes: [(frame: CGRect, quote: Int)] = []
    public private(set) var source: Line?

    public init<Breaker: LoomFlowBreaking>(_ breaker: Breaker, length: Int, width: CGFloat, limit: Int, quotes: [(range: NSRange, quote: LoomQuote)], headerWidths: [CGFloat?],
         lineHeight: CGFloat, spacing: CGFloat, lift: CGFloat, clips: Bool,
         fit: (_ start: Int, _ rest: Line, _ room: CGFloat) -> (line: Line, truncated: Bool)) where Breaker.Line == Line {
        let blocks = quotes.enumerated().map { index, entry in
            let hasHeader = entry.quote.header != nil
            let measured = hasHeader && index < headerWidths.count
            return LoomLayoutBlock(start: entry.range.location, length: entry.range.length, id: index,
                                   padding: Double(entry.quote.space), trailing: TextQuoteMetrics.gap,
                                   header: hasHeader ? TextQuoteMetrics.headerSpace : 0,
                                   headerWidth: measured ? Double(headerWidths[index] ?? 0) : 0, measured: measured)
        }
        let options = LoomBlockOptions(length: length, limit: limit, width: width, lineHeight: lineHeight,
                                       spacing: spacing, lift: lift, offset: 0, flush: 0, cutWidth: 0, cutHeight: 0,
                                       leadingCut: false, hasCut: false, quote: true, clips: clips, textView: false)
        var layout = BlockLayout(blocks, options: options)
        while !layout.flow.done {
            let slot = layout.flow.slot
            let count = slot.skipBreak ? 1 : breaker.suggestedCount(at: slot.start, width: slot.room)
            guard count > 0 else {
                layout.advance(count)
                break
            }
            let line: Line
            if slot.fit {
                let original = breaker.rest(at: slot.start)
                let fitted = fit(slot.start, original, slot.room > 0 ? CGFloat(slot.room) : width)
                line = fitted.line
                if fitted.truncated { source = original }
            } else {
                line = breaker.line(at: slot.start, count: count)
            }
            lines.append(line)
            origins.append(CGPoint(x: slot.leading, y: slot.baseline))
            layout.advance(count, width: line.flowWidth)
        }
        truncated = source != nil || layout.flow.truncated
        self.width = layout.flow.width
        height = layout.flow.height
        boxes = layout.backgrounds.map { ($0.frame, $0.index) }
    }
}
