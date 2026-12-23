import Foundation

public protocol LoomFlowLine {
    var flowWidth: CGFloat { get }
    var flowsRightToLeft: Bool { get }
}

public protocol LoomFlowBreaking {
    associatedtype Line: LoomFlowLine
    var length: Int { get }
    func suggestedCount(at start: Int, width: CGFloat) -> Int
    func count(at start: Int, width: CGFloat) -> Int
    func line(at start: Int, count: Int) -> Line
    func rest(at start: Int) -> Line
}

extension LoomFlowBreaking {
    public func balancedWidth(_ width: CGFloat) -> CGFloat {
        func lines(_ width: CGFloat, stopAfter limit: Int) -> Int {
            var start = 0, count = 0
            while start < length && count <= limit {
                start += self.count(at: start, width: width)
                count += 1
            }
            return count
        }
        let target = lines(width, stopAfter: .max)
        guard target > 1, width < .greatestFiniteMagnitude else { return width }
        var low: CGFloat = 1
        var high = width
        while high - low > 1 {
            let middle = floor((low + high) / 2)
            guard middle > low else { break }
            if lines(middle, stopAfter: target) > target { low = middle } else { high = middle }
        }
        return high
    }
}

public struct LoomLineGrid: Equatable {
    public let lineHeight: CGFloat
    public let spacing: CGFloat
    private let lift: CGFloat
    private let fixedBaseline: CGFloat?

    public init(font: LoomFont, height: CGFloat, spacing: CGFloat, fixedHeight: CGFloat?) {
        if let fixedHeight {
            self.init(ascent: font.lineAscent, descent: font.lineDescent, fixedHeight: fixedHeight)
        } else {
            self.init(height: height, spacing: spacing, lift: LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing))
        }
    }

    public init(height: CGFloat, spacing: CGFloat, lift: CGFloat = 0) {
        lineHeight = height
        self.spacing = spacing
        self.lift = lift
        fixedBaseline = nil
    }

    public init(ascent: CGFloat, descent: CGFloat, fixedHeight: CGFloat) {
        lineHeight = fixedHeight
        spacing = 0
        lift = 0
        fixedBaseline = (fixedHeight - (ascent + descent)) / 2 + ascent
    }

    public var advance: CGFloat { lineHeight + spacing }

    public func baseline(_ line: Int) -> CGFloat {
        if let fixedBaseline { return ((CGFloat(line) * lineHeight + fixedBaseline) * 2).rounded() / 2 }
        let before = line == 0 ? 0 : CGFloat(line) * lineHeight + CGFloat(line - 1) * spacing
        return floor(before + lineHeight - spacing * 2) + (line > 0 ? spacing : 0) + lift
    }
}

public struct LoomTextFlow<Line: LoomFlowLine> {
    public private(set) var lines: [Line] = []
    public private(set) var origins: [CGPoint] = []
    public private(set) var truncated = false
    public private(set) var truncationSource: Line?
    private let grid: LoomLineGrid
    private let width: CGFloat
    private var widest: CGFloat = 0
    private var height: CGFloat = 0

    public init(grid: LoomLineGrid, width: CGFloat) {
        self.grid = grid
        self.width = width
    }

    public var size: CGSize {
        CGSize(width: ceil(widest), height: lines.isEmpty ? grid.advance : height)
    }

    public mutating func wrap<Breaker: LoomFlowBreaking>(_ breaker: Breaker, breakWidth: CGFloat, indent firstIndent: CGFloat = 0, limit: Int = .max, clips: Bool = false,
                                                         fit: (_ start: Int, _ count: Int, _ width: CGFloat) -> (line: Line, source: Line)) where Breaker.Line == Line {
        var start = 0
        while start < breaker.length {
            let indent = lines.isEmpty ? firstIndent : 0
            let lineWidth = breakWidth - indent
            let count = breaker.count(at: start, width: lineWidth)
            let isLast = lines.count + 1 == limit && start + count < breaker.length
            if isLast { truncated = true }
            if isLast, !clips {
                let fitted = fit(start, count, lineWidth)
                truncationSource = fitted.source
                append(fitted.line, indent: indent)
            } else {
                append(breaker.line(at: start, count: count), indent: indent)
            }
            start += count
            if lines.count >= limit { break }
        }
    }

    public mutating func align(_ align: Align, natural: Bool = false) {
        origins = Self.aligned(lines, origins, width: size.width, align, natural: natural)
    }

    public static func aligned(_ lines: [Line], _ origins: [CGPoint], width: CGFloat, _ align: Align, natural: Bool) -> [CGPoint] {
        guard align != .start || natural else { return origins }
        return zip(lines, origins).map { line, origin in
            guard !natural || line.flowsRightToLeft else { return origin }
            let free = width - line.flowWidth - origin.x
            return CGPoint(x: origin.x + (align == .center ? free / 2 : free), y: origin.y)
        }
    }

    private mutating func append(_ line: Line, indent: CGFloat) {
        widest = max(widest, min(width, min(width, line.flowWidth) + indent))
        origins.append(CGPoint(x: indent, y: grid.baseline(lines.count)))
        lines.append(line)
        height += grid.advance
    }
}

public struct LoomResumedBreaker<Breaker: LoomFlowBreaking>: LoomFlowBreaking {
    private let breaker: Breaker
    private let lines: [Breaker.Line]
    private let starts: [Int]

    public init(_ breaker: Breaker, lines: [Breaker.Line], kept: LoomKeptLines?) {
        self.breaker = breaker
        self.lines = lines
        starts = kept?.starts ?? []
    }

    public var length: Int { breaker.length }

    public func suggestedCount(at start: Int, width: CGFloat) -> Int {
        index(at: start).map { starts[$0 + 1] - start } ?? breaker.suggestedCount(at: start, width: width)
    }

    public func count(at start: Int, width: CGFloat) -> Int {
        index(at: start).map { starts[$0 + 1] - start } ?? breaker.count(at: start, width: width)
    }

    public func line(at start: Int, count: Int) -> Breaker.Line {
        index(at: start).map { lines[$0] } ?? breaker.line(at: start, count: count)
    }

    public func rest(at start: Int) -> Breaker.Line { breaker.rest(at: start) }

    private func index(at start: Int) -> Int? {
        let index = starts.orderedFirstIndex { $0 >= start }
        return index + 1 < starts.count && starts[index] == start ? index : nil
    }
}

public struct LoomKeptLines: Equatable {
    public let starts: [Int]
    public let context: Int

    public init?(starts: [Int], text: [UInt16], shared: Int) {
        let stable = text[..<shared].firstIndex(where: Self.isolatesDirection) ?? shared
        guard let last = starts.lastIndex(where: { $0 <= stable }), last > 0 else { return nil }
        let first = (1...last).last { text[starts[$0] - 1] == 0x0A } ?? 0
        if last > first + 1, let context = Self.context(text, paragraph: starts[first], next: starts[last - 1], end: starts[last]) {
            (self.starts, self.context) = (Array(starts[..<last]), context)
        } else if first > 0 {
            (self.starts, context) = (Array(starts[...first]), starts[first])
        } else {
            return nil
        }
    }

    public static func shared(_ text: [UInt16], _ previous: [UInt16]) -> Int {
        let limit = min(text.count, previous.count)
        var end = 0
        while end < limit, text[end] == previous[end] { end += 1 }
        return end
    }

    private static func context(_ text: [UInt16], paragraph: Int, next: Int, end: Int) -> Int? {
        guard text[paragraph..<next].contains(where: isLetter), text[next..<end].contains(where: isLetter) else { return nil }
        var hasBracket = false, hasRightToLeft = false
        for unit in text[paragraph...] {
            if unit == 0x0A { break }
            switch unit {
            case 0x0B...0x0D, 0x1C...0x1E, 0x85, 0x061C, 0x200E, 0x200F, 0x2028...0x202E, 0x2066...0x2069: return nil
            case 0x28, 0x29, 0x5B, 0x5D, 0x7B, 0x7D, 0x2329, 0x232A, 0x3008...0x3011, 0x3014...0x301B, 0xFF08, 0xFF09, 0xFF3B, 0xFF3D, 0xFF5B, 0xFF5D: hasBracket = true
            case 0x0590...0x08FF, 0xD802, 0xD803, 0xD83A, 0xD83B, 0xFB1D...0xFDFF, 0xFE70...0xFEFF: hasRightToLeft = true
            default: break
            }
            if hasBracket && hasRightToLeft { return nil }
        }
        let margin = 64
        guard next - paragraph > 2 * margin, text[paragraph..<next].first(where: { $0 >= 0x80 || startsWord($0) }).map(startsWord) == true else { return paragraph }
        return (paragraph + 1...next - margin).last { text[$0 - 1] == 0x20 && startsWord(text[$0]) } ?? paragraph
    }

    private static func isolatesDirection(_ unit: UInt16) -> Bool {
        (0x202A...0x202E).contains(unit) || (0x2066...0x2069).contains(unit)
    }

    private static func startsWord(_ unit: UInt16) -> Bool {
        switch unit {
        case 0x41...0x5A, 0x61...0x7A, 0x0400...0x0481: return true
        default: return false
        }
    }

    private static func isLetter(_ unit: UInt16) -> Bool {
        switch Unicode.Scalar(unit)?.properties.generalCategory {
        case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .otherLetter: return true
        default: return false
        }
    }
}

extension LoomClusterLine: LoomFlowLine {
    public var flowWidth: CGFloat { metrics.inkWidth }
    public var flowsRightToLeft: Bool { containsRightToLeft }
}

extension LoomClusterBreaker: LoomFlowBreaking {
    public func count(at start: Int, width: CGFloat) -> Int {
        let count = suggestedCount(at: start, width: width)
        return count > 0 ? count : clusterEnd(at: start, width: width) - start + 1
    }

    public func line(at start: Int, count: Int) -> LoomClusterLine { line(at: start, count: count, offset: nil) }
    public func rest(at start: Int) -> LoomClusterLine { rest(at: start, offset: nil) }
}
