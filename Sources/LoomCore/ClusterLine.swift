import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomGlyphCluster: Equatable {
    public let range: NSRange
    public let advance: CGFloat
    public let hasColor: Bool

    public init(range: NSRange, advance: CGFloat, hasColor: Bool = false) {
        self.range = range
        self.advance = advance
        self.hasColor = hasColor
    }
}

public struct LoomReadingPart: Equatable {
    public let end: Int
    public let level: Int
    public let paragraph: Int

    public init(end: Int, level: Int, paragraph: Int) {
        (self.end, self.level, self.paragraph) = (end, level, paragraph)
    }
}

public protocol LoomTextShaper: AnyObject {
    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster]
    func lineBreaks(in text: String) -> [Int]?
    func readingParts(of text: String) -> [LoomReadingPart]
    func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask?
}

public struct LoomTextMask {
    public let x: Int
    public let y: Int
    public let width: Int
    public let height: Int
    public let bytes: [UInt8]

    public init(x: Int, y: Int, width: Int, height: Int, bytes: [UInt8]) {
        (self.x, self.y, self.width, self.height, self.bytes) = (x, y, width, height, bytes)
    }
}

extension LoomTextShaper {
    public func lineBreaks(in text: String) -> [Int]? { nil }
    public func readingParts(of text: String) -> [LoomReadingPart] { LoomEstimatedTextShaper.readingParts(of: text) }
    public func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask? { nil }
}

public struct LoomClusterStyle {
    public var font: LoomFont
    public var color: LoomColor?
    public var kern: CGFloat
    public var strikethrough: Bool
    public var underline: Bool
    public var face = 0
    public var attachment: CGFloat?
    public var gap: CGFloat = 0

    public init(font: LoomFont, color: LoomColor? = nil, kern: CGFloat = 0, strikethrough: Bool = false, underline: Bool = false) {
        self.font = font
        self.color = color
        self.kern = kern
        self.strikethrough = strikethrough
        self.underline = underline
    }

    func shapes(like other: Self) -> Bool {
        font === other.font && kern == other.kern && face == other.face && attachment == nil && other.attachment == nil
    }

    func spaces(like other: Self) -> Bool {
        font === other.font && kern == other.kern && face == other.face && attachment == other.attachment && gap == other.gap
    }
}

extension LoomShapedCluster {
    var range: NSRange { NSRange(location: location, length: length) }
    var advance: CGFloat { CGFloat(distance) }

    func moved(by delta: Int) -> Self {
        var result = self
        result.location += delta
        return result
    }
}

public final class LoomClusterLine: LoomLineGeometry {
    typealias Cluster = LoomShapedCluster

    public struct Glyphs {
        public let range: NSRange
        public let x: CGFloat
        public let advance: CGFloat
        public let isRightToLeft: Bool
        public let isToken: Bool
        public let hasColor: Bool
        public let style: LoomClusterStyle

        func moved(by delta: Int) -> Self {
            Self(range: NSRange(location: range.location + delta, length: range.length), x: x, advance: advance, isRightToLeft: isRightToLeft, isToken: isToken, hasColor: hasColor, style: style)
        }

        var leadingEdge: CGFloat { isRightToLeft ? x + advance : x }
        var trailingEdge: CGFloat { isRightToLeft ? x : x + advance }
    }

    public let characterRange: NSRange
    public let metrics: LoomLineMetrics
    public let glyphs: [Glyphs]
    public let cut: Range<Int>?
    public let containsRightToLeft: Bool
    public let startsRightToLeft: Bool
    let clusters: [Cluster]
    private let styles: [LoomClusterStyle]
    private let logical: [Int]
    let levels: [Int]
    let readsRightToLeft: Bool

    struct Measure {
        let metrics: LoomLineMetrics
        let start: CGFloat
        let containsRightToLeft: Bool
        let startsRightToLeft: Bool
        let levels: [Int]
        let order: [Int]

        init(_ clusters: [Cluster], in indices: Range<Int>, styles: [LoomClusterStyle], isRightToLeft: Bool, levels known: [Int]) {
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            var style = -1
            for cluster in clusters[indices] where cluster.style != style {
                let font = styles[cluster.style].font, isFirst = style < 0
                ascent = isFirst ? font.ascender : max(ascent, font.ascender)
                descent = isFirst ? -font.descender : max(descent, -font.descender)
                leading = isFirst ? font.leading : max(leading, font.leading)
                style = cluster.style
            }
            var settled = known
            if !known.isEmpty, !loom_label_settle(clusters, clusters.count, indices.lowerBound, isRightToLeft, &settled, known.count) {
                settled = []
            }
            var visual = [Int](repeating: 0, count: settled.count)
            let line = loom_label_measure(clusters, clusters.count, indices.lowerBound, indices.count, isRightToLeft, settled, settled.count, &visual)
            levels = settled
            order = visual
            start = CGFloat(line.start)
            containsRightToLeft = line.containsRTL
            startsRightToLeft = line.startsRTL
            metrics = LoomLineMetrics(width: CGFloat(line.width), trailingWhitespace: CGFloat(line.trailing),
                                      ascent: ascent, descent: descent, leading: leading)
        }
    }

    fileprivate init(_ clusters: [Cluster], styles: [LoomClusterStyle], range: NSRange, isRightToLeft: Bool, cut: Range<Int>?, measuring: Bool, levels known: [Int]) {
        self.clusters = clusters
        self.styles = styles
        readsRightToLeft = isRightToLeft
        self.cut = cut
        characterRange = range
        let measure = Measure(clusters, in: clusters.indices, styles: styles, isRightToLeft: isRightToLeft, levels: known)
        metrics = measure.metrics
        containsRightToLeft = measure.containsRightToLeft
        startsRightToLeft = measure.startsRightToLeft
        levels = measure.levels
        guard !measuring else {
            glyphs = []
            logical = []
            return
        }
        let order = measure.order
        var x = measure.start
        var placed: [Glyphs] = []
        var positions = [Int](repeating: -1, count: clusters.count)
        placed.reserveCapacity(clusters.count)
        for position in clusters.indices {
            let index = !order.isEmpty ? order[position] : isRightToLeft ? clusters.count - 1 - position : position
            let cluster = clusters[index]
            placed.append(Glyphs(range: cluster.range, x: x, advance: cluster.advance, isRightToLeft: levels.isEmpty ? isRightToLeft : levels[index] % 2 == 1,
                                 isToken: cluster.isToken, hasColor: cluster.hasColor, style: styles[cluster.style]))
            if !cluster.isToken { positions[index] = position }
            x += cluster.advance
        }
        glyphs = placed
        if cut != nil { positions.removeAll { $0 < 0 } }
        logical = positions
    }

    private init(_ line: LoomClusterLine, movedBy delta: Int) {
        characterRange = NSRange(location: line.characterRange.location + delta, length: line.characterRange.length)
        (metrics, cut, styles, logical, levels, readsRightToLeft) = (line.metrics, line.cut, line.styles, line.logical, line.levels, line.readsRightToLeft)
        (containsRightToLeft, startsRightToLeft) = (line.containsRightToLeft, line.startsRightToLeft)
        glyphs = line.glyphs.map { $0.moved(by: delta) }
        clusters = line.clusters.map { $0.moved(by: delta) }
    }

    public func moved(by delta: Int) -> LoomClusterLine { delta == 0 ? self : LoomClusterLine(self, movedBy: delta) }

    public var typographicBounds: LoomLineMetrics { metrics }
    public var mixesDirections: Bool { containsRightToLeft && glyphs.contains { !$0.isRightToLeft } }
    public var runsLeftToRight: Bool { !containsRightToLeft }
    public var glyphCount: Int { glyphs.count }

    public var directionRuns: [LoomLineRun] {
        var result: [LoomLineRun] = []
        for glyph in glyphs {
            let extent = LoomLineExtent(minX: glyph.x, maxX: glyph.x + glyph.advance)
            if let last = result.last, last.isRightToLeft == glyph.isRightToLeft, last.isToken == glyph.isToken,
               NSMaxRange(last.range) == glyph.range.location || NSMaxRange(glyph.range) == last.range.location {
                result[result.count - 1] = LoomLineRun(range: NSUnionRange(last.range, glyph.range), extent: last.extent?.union(extent) ?? extent,
                                                       isRightToLeft: last.isRightToLeft, isToken: last.isToken)
            } else {
                result.append(LoomLineRun(range: glyph.range, extent: extent, isRightToLeft: glyph.isRightToLeft, isToken: glyph.isToken))
            }
        }
        return result
    }

    public var contextColorStart: Int? { glyphs.first { $0.style.color == nil }?.range.location }

    public func caret(at index: Int) -> LoomLineCaret {
        guard let first = logical.first, let last = logical.last else { return LoomLineCaret(primary: 0, secondary: 0) }
        if index <= characterRange.location {
            let edge = glyphs[first].range.location == characterRange.location ? glyphs[first].leadingEdge : 0
            return LoomLineCaret(primary: edge, secondary: edge)
        }
        if index >= NSMaxRange(glyphs[last].range) {
            let edge = index == NSMaxRange(glyphs[last].range) || index >= NSMaxRange(characterRange) && NSMaxRange(glyphs[last].range) == NSMaxRange(characterRange)
                ? glyphs[last].trailingEdge : 0
            return LoomLineCaret(primary: edge, secondary: edge)
        }
        let position = logical.prefixEnd { NSMaxRange(glyphs[$0].range) <= index }
        let glyph = glyphs[logical[position]]
        guard glyph.range.location <= index else { return LoomLineCaret(primary: 0, secondary: 0) }
        let isBoundary = glyph.range.location == index && position > 0
        return LoomLineCaret(primary: glyph.leadingEdge, secondary: isBoundary ? glyphs[logical[position - 1]].trailingEdge : glyph.leadingEdge)
    }

    public func character(at point: CGPoint) -> Int {
        let visible = glyphs.filter { !$0.isToken }
        guard let hit = visible.first(where: { point.x < $0.x + $0.advance }) ?? visible.last else { return characterRange.location }
        let isAfter = (point.x >= hit.x + hit.advance / 2) != hit.isRightToLeft
        return isAfter ? NSMaxRange(hit.range) : hit.range.location
    }

    package func glyphIndex(at x: CGFloat) -> Int? {
        glyphs.first { !$0.isToken && x >= $0.x && x < $0.x + $0.advance }?.range.location
    }

    public func pen(flush: CGFloat, width: CGFloat) -> CGFloat {
        max(0, (width - metrics.inkWidth) * flush)
    }

    public func glyphExtent(of range: NSRange) -> LoomLineExtent? {
        glyphs.lazy.filter { !$0.isToken && NSLocationInRange($0.range.location, range) }
            .map { LoomLineExtent(minX: $0.x, maxX: $0.x + $0.advance) }
            .reduce(nil) { $0?.union($1) ?? $1 }
    }

    public func glyphExtents(of ranges: [NSRange]) -> [LoomLineExtent?] { ranges.map { glyphExtent(of: $0) } }

    public func clusters(in text: NSString) -> [LoomLineCluster] {
        glyphs.filter { !$0.isToken }.map { LoomLineCluster(location: $0.range.location, extent: LoomLineExtent(minX: $0.x, maxX: $0.x + $0.advance)) }
    }

    func truncated(maxWidth: CGFloat, reserve: CGFloat, truncation: LoomTextTruncation, token: () -> LoomClusterLine) -> (line: LoomClusterLine, truncated: Bool) {
        guard metrics.inkWidth >= maxWidth else { return (self, false) }
        return (cut(to: maxWidth - reserve, truncation: truncation, mark: token()), true)
    }

    public func truncated(to width: CGFloat, token: LoomClusterLine) -> LoomClusterLine? {
        guard metrics.width > width else { return self }
        return token.metrics.width > width ? nil : cut(to: width, truncation: .end, mark: token)
    }

    func cut(to width: CGFloat, truncation: LoomTextTruncation, mark: LoomClusterLine) -> LoomClusterLine {
        cut(to: width, truncation: truncation, mark: mark, measuring: false)
    }

    fileprivate func cut(to width: CGFloat, truncation: LoomTextTruncation, mark: LoomClusterLine, measuring: Bool) -> LoomClusterLine {
        let token = mark.clusters.map { cluster -> Cluster in
            var cluster = cluster
            cluster.isToken = true
            cluster.style += styles.count
            return cluster
        }
        let clip = loom_label_clip(clusters, clusters.count, levels, levels.count, Double(width - mark.metrics.width),
                                   truncation.rawValue, readsRightToLeft)
        let head = clusters[..<clip.head], tail = clusters[clip.tail...]
        let start = head.last.map { NSMaxRange($0.range) } ?? characterRange.location
        let end = max(start, tail.first?.range.location ?? NSMaxRange(characterRange))
        var placed: [Int] = []
        if !levels.isEmpty {
            placed = Array(levels[head.indices])
            placed.append(contentsOf: repeatElement(clip.level, count: token.count))
            placed.append(contentsOf: levels[tail.indices])
        }
        return LoomClusterLine(head + token + tail, styles: styles + mark.styles, range: characterRange, isRightToLeft: readsRightToLeft, cut: start..<end,
                               measuring: measuring, levels: placed)
    }
}

public struct LoomClusterBreaker {
    private let clusters: [LoomClusterLine.Cluster]
    private let text: LoomClusterText
    let source: NSString
    private let parts: [LoomReadingPart]
    private let containsTabs: Bool
    private var measuring = false
    public let length: Int
    public let unchangedBreakLength: Int

    public struct Measurer: LoomFlowBreaking {
        public struct Line: LoomFlowLine {
            public let characterRange: NSRange
            public let metrics: LoomLineMetrics
            public let cut: Range<Int>?
            public let flowsRightToLeft: Bool
            public let startsRightToLeft: Bool
            public var flowWidth: CGFloat { metrics.inkWidth }

            fileprivate init(_ line: LoomClusterLine) {
                characterRange = line.characterRange
                metrics = line.metrics
                cut = line.cut
                flowsRightToLeft = line.containsRightToLeft
                startsRightToLeft = line.startsRightToLeft
            }

            fileprivate init(_ part: Part, styles: [LoomClusterStyle]) {
                let measure = LoomClusterLine.Measure(part.clusters, in: part.indices, styles: styles, isRightToLeft: part.isRightToLeft, levels: part.levels)
                characterRange = part.range
                metrics = measure.metrics
                cut = nil
                flowsRightToLeft = measure.containsRightToLeft
                startsRightToLeft = measure.startsRightToLeft
            }
        }

        private let breaker: LoomClusterBreaker

        public init(_ source: LoomClusterBreaker) {
            var copy = source
            copy.measuring = true
            breaker = copy
        }

        public var length: Int { breaker.length }
        public var unchangedBreakLength: Int { breaker.unchangedBreakLength }

        public func suggestedCount(at start: Int, width: CGFloat) -> Int {
            breaker.suggestedCount(at: start, width: width)
        }

        public func count(at start: Int, width: CGFloat) -> Int {
            breaker.count(at: start, width: width)
        }

        public func line(at start: Int, count: Int) -> Line {
            breaker.measure(at: start, count: count)
        }

        public func rest(at start: Int) -> Line {
            breaker.measure(at: start, count: length - start)
        }

        public func lastLine(at start: Int, count: Int, width: CGFloat, truncation: LoomTextTruncation,
                             token: () -> LoomClusterLine) -> (line: Line, source: Line, isCut: Bool) {
            let result = breaker.lastLine(at: start, count: count, width: width, truncation: truncation, token: token)
            return (Line(result.line), Line(result.source), result.line !== result.source)
        }
    }

    fileprivate struct Part {
        let clusters: [LoomClusterLine.Cluster]
        let indices: Range<Int>
        let range: NSRange
        let isRightToLeft: Bool
        let levels: [Int]
    }

    fileprivate init(_ text: LoomClusterText, lineBreaks: [Int]?, parts: [LoomReadingPart], earlier: LoomClusterBreaker?) {
        self.text = text
        let source = text.string as NSString
        self.source = source
        length = source.length
        let start = lineBreaks == nil ? 0 : earlier.map { text.unchangedLength(since: $0.text) } ?? 0
        let units = Array(start == 0 ? text.string.utf16 : source.substring(from: start).utf16)
        var clusters = text.clusters(in: NSRange(location: start, length: source.length - start), source: source, units: units)
        var kept = 0
        if start > 0, let earlier {
            kept = earlier.index(at: start)
            clusters = earlier.clusters[..<kept] + clusters
        }
        let fallback: [LoomBreakScalar] = lineBreaks == nil ? clusters.map { cluster in
            let scalar = Self.scalar(in: units, at: NSMaxRange(cluster.range) - 1)
            let category = Unicode.Scalar(scalar)?.properties.generalCategory
            return LoomBreakScalar(value: scalar, opens: category == .openPunctuation || category == .initialPunctuation,
                                   closes: category == .closePunctuation || category == .finalPunctuation)
        } : []
        let count = clusters.count
        let plan = loom_cluster_prepare(&clusters, count, kept, units, units.count, start,
                                        lineBreaks ?? [], lineBreaks?.count ?? 0, fallback, fallback.count)
        self.clusters = clusters
        self.parts = parts
        containsTabs = plan.tabs
        if let earlier, plan.unchanged > 0 {
            unchangedBreakLength = min(NSMaxRange(clusters[plan.unchanged - 1].range), Self.unchangedLength(parts, earlier.parts))
        } else {
            unchangedBreakLength = 0
        }
    }

    private static func unchangedLength(_ parts: [LoomReadingPart], _ earlier: [LoomReadingPart]) -> Int {
        let whole = [LoomReadingPart(end: .max, level: 0, paragraph: 0)]
        var length = 0
        for (part, old) in zip(parts.isEmpty ? whole : parts, earlier.isEmpty ? whole : earlier) {
            guard (part.level, part.paragraph) == (old.level, old.paragraph) else { break }
            length = min(part.end, old.end)
            if part.end != old.end { break }
        }
        return length
    }

    public var drawnWidth: CGFloat {
        var widest: CGFloat = 0, start = 0
        for index in clusters.indices where clusters[index].isHardBreak || index == clusters.count - 1 {
            let range = clusters[index].range, end = clusters[index].isHardBreak ? range.location : NSMaxRange(range)
            if end > start { widest = max(widest, measure(at: start, count: end - start).metrics.width) }
            start = NSMaxRange(range)
        }
        return widest
    }

    public func suggestedCount(at start: Int, width: CGFloat) -> Int {
        guard width > 0, start < length else { return 0 }
        let first = index(at: start)
        let fit = loom_cluster_fit(clusters, clusters.count, first, Double(width), isRightToLeft(at: start), true)
        var end = fit.end
        guard end > first else { return length - start }
        func count() -> Int { NSMaxRange(clusters[end - 1].range) - start }
        while end > first + 1, fit.checkTabs || splitsRun(at: first) || splitsRun(at: end) {
            if measure(at: start, count: count()).metrics.inkWidth <= width { break }
            end = loom_cluster_retreat(clusters, clusters.count, first, end)
        }
        return count()
    }

    private func splitsRun(at index: Int) -> Bool {
        guard index > 0, index < clusters.count, !clusters[index - 1].allowed else { return false }
        let before = clusters[index - 1], after = clusters[index]
        return !before.isWhitespace && !after.isWhitespace && text.shapesAlike(before.style, after.style)
    }

    public func clusterEnd(at start: Int, width: CGFloat) -> Int {
        guard start < length, let last = clusters.last, start < NSMaxRange(last.range) else { return start }
        let first = index(at: start)
        let fit = loom_cluster_fit(clusters, clusters.count, first, Double(width), isRightToLeft(at: start), false)
        return max(start + 1, NSMaxRange(clusters[max(first, fit.end - 1)].range)) - 1
    }

    public func widths(keeping lines: [NSRange], at width: CGFloat) -> Range<CGFloat>? {
        let first = lines.first.map { index(at: $0.location) } ?? 0
        let bounds = loom_cluster_widths(clusters, clusters.count, first, lines.map(NSMaxRange), lines.count, Double(width))
        return bounds.lower < bounds.upper ? CGFloat(bounds.lower)..<CGFloat(bounds.upper) : nil
    }

    public func size(_ size: CGFloat, width: CGFloat, keeping lines: [(range: NSRange, inset: CGFloat, room: CGFloat?)]) -> CGFloat {
        let widest = containsTabs || width >= .greatestFiniteMagnitude ? size : width
        var size = size
        while let line = lines.first(where: { ($0.room ?? widest) > size && suggestedCount(at: $0.range.location, width: size - $0.inset) != $0.range.length }) { size = line.room ?? widest }
        return size
    }

    public func line(at start: Int, count: Int, offset: Double? = nil) -> LoomClusterLine {
        let part = part(at: start, count: count)
        return LoomClusterLine(Array(part.clusters[part.indices]), styles: text.styles, range: part.range, isRightToLeft: part.isRightToLeft, cut: nil, measuring: measuring, levels: part.levels)
    }

    fileprivate func measure(at start: Int, count: Int) -> Measurer.Line {
        Measurer.Line(part(at: start, count: count), styles: text.styles)
    }

    private func part(at start: Int, count: Int) -> Part {
        let range = NSRange(location: start, length: max(0, min(count, length - start)))
        let first = index(at: start), end = index(at: NSMaxRange(range)), isRightToLeft = isRightToLeft(at: start)
        var storage = clusters, indices = first..<end
        if splitsRun(at: first) || splitsRun(at: end) {
            storage = text.clusters(in: range, source: source)
            indices = storage.indices
        }
        if containsTabs {
            storage = Array(storage[indices])
            indices = storage.indices
            loom_label_tabs(&storage, indices.count, isRightToLeft)
        }
        return Part(clusters: storage, indices: indices, range: range, isRightToLeft: isRightToLeft, levels: levels(of: storage[indices]))
    }

    public func rest(at start: Int, offset: Double? = nil) -> LoomClusterLine {
        line(at: start, count: length - start, offset: offset)
    }

    private func index(at location: Int) -> Int {
        clusters.prefixEnd { NSMaxRange($0.range) <= location }
    }

    private func part(at location: Int) -> Int { parts.prefixEnd { $0.end <= location } }

    private func isRightToLeft(at location: Int) -> Bool {
        let part = part(at: location)
        return part < parts.count && parts[part].paragraph == 1
    }

    private func levels(of clusters: ArraySlice<LoomClusterLine.Cluster>) -> [Int] {
        guard let first = clusters.first, !parts.isEmpty else { return [] }
        var part = part(at: first.range.location)
        return clusters.map { cluster in
            while parts[part].end <= cluster.range.location { part += 1 }
            return parts[part].level
        }
    }

    public func lastLine(at start: Int, count: Int, width: CGFloat, truncation: LoomTextTruncation, token: () -> LoomClusterLine) -> (line: LoomClusterLine, source: LoomClusterLine) {
        let source = rest(at: start)
        let first = index(at: start)
        let end = clusters[first...].firstIndex(where: \.isHardBreak)
        if truncation == .end, let end, NSMaxRange(clusters[end].range) < length {
            let paragraph = line(at: start, count: clusters[end].range.location - start), mark = token()
            return (paragraph.cut(to: min(width, ceil(paragraph.metrics.width + mark.metrics.width)), truncation: .end, mark: mark, measuring: measuring), source)
        }
        guard source.metrics.inkWidth >= width else { return (source, source) }
        let mark = token()
        return (mark.metrics.width > width ? line(at: start, count: count) : source.cut(to: width, truncation: truncation, mark: mark, measuring: measuring), source)
    }

    private static func scalar(in units: [UInt16], at index: Int) -> UInt32 {
        let unit = UInt32(units[index])
        guard unit & 0xFC00 == 0xDC00, index > 0 else { return unit }
        let lead = UInt32(units[index - 1])
        return lead & 0xFC00 == 0xD800 ? 0x10000 + (lead & 0x3FF) << 10 + unit & 0x3FF : unit
    }
}

public struct LoomClusterText {
    public struct Run {
        public let text: String
        public let style: LoomClusterStyle

        public init(_ text: String, style: LoomClusterStyle) {
            self.text = text
            self.style = style
        }
    }

    public let string: String
    public let length: Int
    fileprivate let styles: [LoomClusterStyle]
    private let runs: [(range: NSRange, text: String)]
    private let shaper: LoomTextShaper

    public init(_ runs: [Run], shaper: LoomTextShaper) {
        self.shaper = shaper
        string = runs.count == 1 ? runs[0].text : runs.map(\.text).joined()
        let runs = runs.filter { !$0.text.isEmpty }
        var location = 0
        self.runs = runs.map { run in
            let range = NSRange(location: location, length: run.text.utf16.count)
            location += range.length
            return (range, run.text)
        }
        styles = runs.map(\.style)
        length = location
    }

    public var firstFont: LoomFont? { styles.first?.font }

    public func breaker(growing earlier: LoomClusterBreaker? = nil) -> LoomClusterBreaker {
        LoomClusterBreaker(self, lineBreaks: shaper.lineBreaks(in: string), parts: shaper.readingParts(of: string), earlier: earlier)
    }

    fileprivate func unchangedLength(since earlier: LoomClusterText) -> Int {
        guard shaper === earlier.shaper else { return 0 }
        var same = 0
        while same < min(runs.count, earlier.runs.count), styles[same].spaces(like: earlier.styles[same]),
              runs[same].text.utf8.elementsEqual(earlier.runs[same].text.utf8) { same += 1 }
        while same > 0, joinsPrevious(same) || earlier.joinsPrevious(same) { same -= 1 }
        return same == 0 ? 0 : NSMaxRange(runs[same - 1].range)
    }

    private func joinsPrevious(_ run: Int) -> Bool {
        run < runs.count && styles[run].shapes(like: styles[run - 1])
    }

    fileprivate func shapesAlike(_ first: Int, _ second: Int) -> Bool {
        first == second ? styles[first].attachment == nil : styles[first].shapes(like: styles[second])
    }

    private func text(of runs: ClosedRange<Int>, in range: NSRange, source: NSString) -> String {
        guard range.location == self.runs[runs.lowerBound].range.location, NSMaxRange(range) == NSMaxRange(self.runs[runs.upperBound].range) else {
            return source.substring(with: range)
        }
        return runs.count == 1 ? self.runs[runs.lowerBound].text : self.runs[runs].map(\.text).joined()
    }

    fileprivate func clusters(in selection: NSRange, source: NSString, units supplied: [UInt16]? = nil) -> [LoomClusterLine.Cluster] {
        let selected = selection.length == length ? string : source.substring(with: selection)
        let units = supplied ?? Array(selected.utf16)
        var clusters: [LoomClusterLine.Cluster] = []
        clusters.reserveCapacity(selection.length)
        func append(_ range: NSRange, advance: CGFloat, hasColor: Bool = false, style: Int) {
            let start = range.location - selection.location
            clusters.append(.init(location: range.location, length: range.length, style: style, distance: Double(advance),
                                  isWhitespace: units[start..<(start + range.length)].allSatisfy(Self.isWhitespace),
                                  isTab: range.length == 1 && units[start] == 0x09, isToken: false, hasColor: hasColor,
                                  isHardBreak: false, blank: false, allowed: false))
        }
        var first = selection.location == 0 ? 0 : runs.prefixEnd { NSMaxRange($0.range) <= selection.location }
        while first < runs.count, runs[first].range.location < NSMaxRange(selection) {
            let style = styles[first]
            var last = first
            if let width = style.attachment {
                append(NSIntersectionRange(selection, runs[first].range), advance: width + style.gap, style: first)
                first += 1
                continue
            }
            while last + 1 < runs.count, runs[last + 1].range.location < NSMaxRange(selection), styles[last + 1].shapes(like: style) { last += 1 }
            let range = NSIntersectionRange(selection, NSUnionRange(runs[first].range, runs[last].range))
            var end = NSMaxRange(runs[first].range), gap = style.gap
            for cluster in shaper.clusters(of: range == selection ? selected : text(of: first...last, in: range, source: source), style: style) {
                let location = range.location + cluster.range.location
                while first < last, end <= location {
                    first += 1
                    (end, gap) = (NSMaxRange(runs[first].range), styles[first].gap)
                }
                let advance = units[location - selection.location] == 0x09 ? 0 : cluster.advance
                append(NSRange(location: location, length: cluster.range.length), advance: advance + (location + cluster.range.length >= end ? gap : 0),
                       hasColor: cluster.hasColor, style: first)
            }
            first = last + 1
        }
        return clusters
    }

    static func isWhitespace(_ unit: UInt16) -> Bool {
        unit < 0x1680 ? unit == 0x20 || (0x09...0x0D).contains(unit) || unit == 0x85 || unit == 0xA0 : Unicode.Scalar(unit)?.properties.isWhitespace == true
    }

    public func mark(_ text: String, font: LoomFont, color: LoomColor) -> LoomClusterLine {
        LoomClusterText([Run(text, style: LoomClusterStyle(font: font, color: color))], shaper: shaper).breaker().rest(at: 0)
    }

    func mark(_ text: String, style: LoomClusterStyle) -> LoomClusterLine {
        LoomClusterText([Run(text, style: style)], shaper: shaper).breaker().rest(at: 0)
    }

    public func style(at location: Int, effectiveRange: inout NSRange) -> LoomClusterStyle? {
        guard let run = runs.firstIndex(where: { NSLocationInRange(location, $0.range) }) else { return nil }
        effectiveRange = runs[run].range
        return styles[run]
    }

    public func forEachStyle(in range: NSRange, _ body: (NSRange, LoomClusterStyle) -> Void) {
        for (run, style) in zip(runs, styles) {
            let part = NSIntersectionRange(run.range, range)
            if part.length > 0 { body(part, style) }
        }
    }
}

#if !(canImport(AppKit) && canImport(CoreText))
public typealias LoomShapedLine = LoomClusterLine
public typealias LoomLineTruncation = LoomTextTruncation

extension LoomClusterBreaker: LoomLineBreaking {
    public func truncated(_ line: LoomClusterLine, maxWidth: CGFloat, reserve: CGFloat, truncation: LoomTextTruncation,
                          token: () -> LoomClusterLine) -> (line: LoomClusterLine, truncated: Bool) {
        line.truncated(maxWidth: maxWidth, reserve: reserve, truncation: truncation, token: token)
    }
}

extension LoomClusterText: LoomParagraphText {
    public func lineBreaker(offset: Double) -> LoomLineBreaking { breaker() }
    public func ellipsis(font: LoomFont, color: LoomColor) -> LoomClusterLine { mark("…", font: font, color: color) }

    public func foregroundColor(at location: Int, effectiveRange: inout NSRange) -> LoomColor? {
        style(at: location, effectiveRange: &effectiveRange)?.color
    }

    public func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void) {
        forEachStyle(in: range) { range, style in
            body(range, LoomDecorationRun(font: style.font, color: style.color, strikethrough: style.strikethrough, underline: style.underline))
        }
    }
}
#endif
