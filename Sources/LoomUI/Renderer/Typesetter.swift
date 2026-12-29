import CLoomHost
import Foundation
import LoomCore
import LoomGeometry

struct Span: Hashable {
    var text: String
    var face: Face
    var flags: UInt32 = 0
    var ink = Ink(0, 0, 0)
    var gap = 0.0
    var kern = 0.0
    var attachment: Double?
    var legacyStrike = false

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.face == rhs.face && lhs.flags == rhs.flags && lhs.legacyStrike == rhs.legacyStrike && lhs.ink == rhs.ink && lhs.gap == rhs.gap
            && lhs.kern == rhs.kern && lhs.attachment == rhs.attachment && lhs.text.utf8.elementsEqual(rhs.text.utf8)
    }

    func hash(into hasher: inout Hasher) {
        let text = text.utf8
        hasher.combine(text.suffix(16).reduce(UInt64(text.count)) { $0 &* 257 &+ UInt64($1) })
        hasher.combine(ink.packed)
    }

    func shapes(like other: Self) -> Bool {
        face == other.face && flags & 1 == other.flags & 1 && kern == other.kern && gap == 0 && other.gap == 0
            && attachment == nil && other.attachment == nil
    }
}

final class TextLayout {
    let size: CGSize
    let truncated: Bool
    let baselines: [Double]
    let lineHeight: CGFloat
    let height: Double
    let ascent: Double
    let descent: Double
    let lineMetrics: [LoomLineMetrics]
    let boxes: [(frame: CGRect, quote: Int)]
    let face: Face
    let insets: [Double]
    let indent: LoomFirstLineIndent
    let middles: [Double]
    public let bounds: [Range<Int>]
    let cuts: [Range<Int>?]
    let rightToLeft: [Bool]
    let directions: [LineDirection]
    let fillsWidth: Bool
    let runsRightToLeft: Bool
    let reach: CGFloat
    let ellipsisAt: Int?
    private let servedWidths: Range<CGFloat>?
    fileprivate var stamp = 0

    init(_ key: Typesetter.Key, headerWidths: [CGFloat?] = [], type: Typesetter) {
        let shaper = type.shaper, split = type.split(key.spans, keeps: !key.secret), text = split.text, breaker = split.breaker
        let face = key.base ?? key.spans.first?.face ?? Face(family: "", size: 13, weight: 400)
        self.face = face
        let metrics = shaper.metrics(face)
        ascent = metrics.ascent
        descent = metrics.descent
        let grid: LoomLineGrid
        if key.inField {
            grid = LoomLineGrid(LoomFieldLine(ascent: CGFloat(ascent), descent: CGFloat(descent)))
        } else if let height = key.lineHeight {
            grid = LoomLineGrid(ascent: CGFloat(ascent), descent: CGFloat(descent), fixedHeight: CGFloat(height))
        } else {
            let line = CGFloat((ascent + descent).rounded(.down))
            grid = LoomLineGrid(height: line, spacing: LoomTextBaseline.spacing(lineHeight: line))
        }
        lineHeight = grid.lineHeight
        height = Double(grid.advance)
        let width = CGFloat(key.width), shortens = key.truncation == .middle || key.truncation == .start
        let limit = key.limit > 0 ? key.limit : shortens ? 1 : Int.max
        let measurer = LoomClusterBreaker.Measurer(breaker)
        var lastRoom = width
        func last(_ start: Int, _ count: Int, _ room: CGFloat) -> (line: LoomClusterBreaker.Measurer.Line, source: LoomClusterBreaker.Measurer.Line, isCut: Bool) {
            lastRoom = room
            return measurer.lastLine(at: start, count: count, width: room, truncation: key.truncation.cut) {
                type.split([Span(text: "\u{2026}", face: face)]).breaker.rest(at: 0)
            }
        }
        let flowed: [LoomClusterBreaker.Measurer.Line]
        var origins: [CGPoint], size: CGSize, breakWidth = width
        indent = LoomFirstLineIndent(CGFloat(key.indent), in: width, fromRight: key.indentsFromRight)
        let streamKey = key.quotes.isEmpty && key.indent == 0 && limit == Int.max && key.truncation != .balance && !key.editing && !key.secret && key.spans.count > 1
            ? Typesetter.StreamLayoutKey(start: key.spans[0].hashValue, width: key.width, face: face, lineHeight: key.lineHeight, truncation: key.truncation, natural: key.natural)
            : nil
        if key.quotes.isEmpty {
            var flow = LoomTextFlow<LoomClusterBreaker.Measurer.Line>(grid: grid, width: width, indent: indent)
            if let streamKey, split.grewFrom != 0, let previous = type.streamLayout(for: streamKey),
               previous.splitId == split.grewFrom, previous.grid == grid, previous.lines.count >= 3 {
                let safe = breaker.unchangedBreakLength
                var kept = 0
                while kept + 1 < previous.lines.count, NSMaxRange(previous.lines[kept + 1].characterRange) <= safe {
                    kept += 1
                }
                if kept > 0 {
                    flow.reuse(previous.lines[..<kept], widths: previous.widths, next: previous.lines[kept].characterRange.location)
                }
            }
            breakWidth = key.truncation == .balance && limit == .max ? measurer.balancedWidth(width) : width
            flow.wrap(measurer, breakWidth: breakWidth, limit: limit, clips: key.truncation == .clip) { start, count, room in
                let fitted = last(start, count, room)
                return (fitted.line, fitted.source)
            }
            (flowed, origins, size, truncated) = (flow.lines, flow.origins, flow.size, flow.truncated)
            if let streamKey, !truncated, flowed.count >= 3 {
                type.keepStreamLayout(Typesetter.StreamLayout(splitId: split.id, grid: grid, lines: flowed, widths: flow.widths), for: streamKey)
            }
            boxes = []
        } else {
            let layout = TextQuoteLayout(measurer, length: text.length, width: width, limit: limit, quotes: key.quotes.map { ($0.range, $0.quote) },
                                         headerWidths: headerWidths, lineHeight: grid.lineHeight, spacing: grid.spacing, lift: 0,
                                         clips: key.truncation == .clip) { start, _, room in
                let fitted = last(start, measurer.count(at: start, width: room), room)
                return (fitted.line, fitted.isCut)
            }
            (flowed, origins, truncated) = (layout.lines, layout.origins, layout.truncated)
            size = CGSize(width: ceil(layout.width), height: layout.height)
            boxes = layout.boxes
        }
        var kept: Range<CGFloat>? = CGFloat.leastNonzeroMagnitude..<CGFloat.infinity, quote = 0
        var wider: [(range: NSRange, inset: CGFloat, room: CGFloat?)] = []
        for (line, origin) in zip(flowed, origins) where line.cut == nil {
            let start = line.characterRange.location
            while quote < key.quotes.count, NSMaxRange(key.quotes[quote].range) <= start { quote += 1 }
            let isQuoted = quote < key.quotes.count && key.quotes[quote].range.location <= start
            let inset = (key.quotes.isEmpty && start == 0 ? indent.width : origin.x) + (isQuoted ? TextQuoteMetrics.gap : 0)
            let widths = breaker.widths(keeping: [line.characterRange], at: min(breakWidth, .greatestFiniteMagnitude) - inset)
            kept = kept.flatMap { kept in widths.map { max(kept.lowerBound, $0.lowerBound + inset)..<min(kept.upperBound, $0.upperBound + inset) } }
            let room = widths.map { min(width, ceil($0.lowerBound + inset)) }
            if size.width > 0, room ?? .infinity > size.width { wider.append((line.characterRange, inset, room)) }
        }
        size.width = breaker.size(size.width, width: width, keeping: wider)
        let string = text.string
        let utf8View = string.utf8
        let utf8Count = utf8View.count
        let isHardEnd = string.last?.isNewline == true
        let utf16Count = string.utf16.count
        let isASCII = utf8Count == utf16Count
        var utf8Cursor = utf8View.startIndex
        var utf8Pos = 0
        var utf16Pos = 0
        func byte(_ offset: Int) -> Int {
            if isASCII { return min(offset, utf8Count) }
            let target = min(offset, utf16Count)
            if target < utf16Pos {
                utf8Cursor = utf8View.startIndex
                utf8Pos = 0
                utf16Pos = 0
            }
            while utf16Pos < target, utf8Cursor < utf8View.endIndex {
                let lead = utf8View[utf8Cursor]
                let step: Int
                let units: Int
                if lead < 0x80 {
                    step = 1
                    units = 1
                } else if lead < 0xE0 {
                    step = 2
                    units = 1
                } else if lead < 0xF0 {
                    step = 3
                    units = 1
                } else {
                    step = 4
                    units = 2
                }
                if utf16Pos + units > target { break }
                utf8Cursor = utf8View.index(utf8Cursor, offsetBy: step)
                utf8Pos += step
                utf16Pos += units
            }
            return utf8Pos
        }
        func end(_ line: LoomClusterBreaker.Measurer.Line) -> Int {
            let end = byte(NSMaxRange(line.characterRange))
            guard end > 0, line.characterRange.length > 0 else { return end }
            if isASCII {
                return utf8View[utf8View.index(utf8View.startIndex, offsetBy: end - 1)] == 0x0A ? end - 1 : end
            }
            return utf8View[utf8View.index(before: utf8Cursor)] == 0x0A ? end - 1 : end
        }
        ellipsisAt = flowed.last.flatMap { last in
            guard last.cut != nil else { return nil }
            return min(text.length - 1, breaker.clusterEnd(at: last.characterRange.location, width: lastRoom))
        }
        var bounds: [Range<Int>] = []
        var cuts: [Range<Int>?] = []
        bounds.reserveCapacity(flowed.count)
        cuts.reserveCapacity(flowed.count)
        for line in flowed {
            let lo = byte(line.characterRange.location)
            let cut = line.cut.map { byte($0.lowerBound)..<byte($0.upperBound) }
            let hi = end(line)
            bounds.append(lo..<hi)
            cuts.append(cut)
        }
        if key.editing, isHardEnd, !truncated, bounds.count < limit {
            let last = string.utf8.count
            bounds.append(last..<last)
            cuts.append(nil)
            origins.append(CGPoint(x: 0, y: grid.baseline(origins.count)))
            size.height += grid.advance
        }
        self.bounds = bounds
        self.cuts = cuts
        rightToLeft = key.editing ? LoomTextDirection.lines(string, starts: bounds.map(\.lowerBound)) : key.natural ? flowed.map(\.flowsRightToLeft) : []
        fillsWidth = key.editing
        runsRightToLeft = flowed.contains(where: \.flowsRightToLeft)
        directions = runsRightToLeft ? flowed.map { LineDirection(starts: $0.startsRightToLeft, contains: $0.flowsRightToLeft) } : []
        self.size = size
        reach = zip(flowed, origins).reduce(0) { max($0, $1.1.x + $1.0.flowWidth) }
        lineMetrics = flowed.map(\.metrics)
        baselines = origins.map { Double($0.y) }
        insets = origins.map { Double($0.x) }
        let middle = key.quotes.isEmpty ? grid.baseline(0) - grid.advance / 2 : CGFloat(ascent - descent) / 2
        middles = origins.map { Double($0.y - middle) }
        let ink = flowed.reduce(0) { max($0, $1.flowWidth) }, breaksLikeItsWidth = key.quotes.isEmpty && key.indent == 0 && key.truncation != .balance
        servedWidths = breaksLikeItsWidth && !truncated && !key.editing && ink <= width
            ? kept.map { max(ink, $0.lowerBound)..<$0.upperBound } : nil
    }

    func serves(_ width: CGFloat) -> Bool { servedWidths?.contains(min(width, .greatestFiniteMagnitude)) == true }
}

public final class TextBlock {
    let layout: TextLayout
    let smooth: Bool
    let secret: Bool
    let id: UInt32
    let widths: [Double]
    let quotes: [QuoteBox]
    let mirrored: [Bool]
    var speech: (text: String, turned: Bool, runs: LoomFieldTextRuns)?
    var caretPlaces: [[Int]: LoomCaretPlaces] = [:]
    private(set) var strikes: [(line: Int, rect: CGRect, ink: Ink)] = []
    var stamp = 0 { didSet { layout.stamp = stamp } }
    var isAnswer = false
    private var secretPieces: [Range<Int>: (piece: LoomTextPiece, stamp: Int)] = [:]

    var lines: Int { bounds.count }
    public var size: CGSize { layout.size }
    var truncated: Bool { layout.truncated }
    var baselines: [Double] { layout.baselines }
    var height: Double { layout.height }
    var ascent: Double { layout.ascent }
    var descent: Double { layout.descent }
    var lineMetrics: [LoomLineMetrics] { layout.lineMetrics }
    var runsRightToLeft: Bool { layout.runsRightToLeft }
    var isTwoWay: Bool { runsRightToLeft || mirrored.contains(true) }
    var cut: Range<Int>? { layout.cuts.last ?? nil }
    var isOutdated: Bool { loom_text_is_outdated(id) || quotes.contains { $0.title?.isOutdated == true } }
    private var insets: [Double] { layout.insets }
    private var middles: [Double] { layout.middles }
    private var bounds: [Range<Int>] { layout.bounds }
    private var rightToLeft: [Bool] { layout.rightToLeft }
    private var fillsWidth: Bool { layout.fillsWidth }

    fileprivate init(_ key: Typesetter.Key, titles: [TextBlock?] = [], layout: TextLayout, shaper: HostTextShaper) {
        (self.layout, smooth, secret) = (layout, key.smooth, key.secret)
        quotes = layout.boxes.map { QuoteBox(frame: $0.frame, quote: key.quotes[$0.quote].quote, title: titles[$0.quote]) }
        let borrowed = loom_ink_begin()
        defer { if borrowed { loom_ink_end() } }
        loom_text_begin()
        for span in key.spans {
            if let width = span.attachment {
                loom_text_attachment(HostTextShaper.plain(span.text), Float(span.face.size), Float(width), Float(span.gap))
            } else {
                let flags = span.legacyStrike ? span.flags & ~4 : span.flags
                loom_text_span(HostTextShaper.plain(span.text), span.face.family, Float(span.face.size), Float(span.face.weight), flags | span.face.flags,
                               span.ink.packed, Float(span.gap), Float(span.kern))
            }
        }
        var ink = key.spans.first?.ink ?? Ink(0, 0, 0)
        if let ellipsisAt = layout.ellipsisAt {
            var end = 0
            for span in key.spans {
                end += span.text.utf16.count
                if ellipsisAt < end { ink = span.ink; break }
            }
        }
        let face = layout.face
        loom_text_base(face.family, Float(face.size), Float(face.weight), face.flags, ink.packed)
        for (bytes, cut) in zip(layout.bounds, layout.cuts) {
            loom_text_line(UInt32(bytes.lowerBound), UInt32(bytes.upperBound), cut != nil, UInt32(cut?.lowerBound ?? 0), UInt32(cut?.upperBound ?? 0))
        }
        let id = key.secret ? loom_text_private_end() : loom_text_end()
        self.id = borrowed ? 0 : id
        mirrored = layout.bounds.indices.map { loom_text_right_to_left(id, UInt32($0)) }
        widths = layout.bounds.indices.map { Double(loom_text_line_width(id, UInt32($0))) }
        guard key.spans.contains(where: \.legacyStrike) else { return }
        var offset = 0
        for span in key.spans {
            let from = offset
            offset += span.text.utf8.count
            guard span.legacyStrike, span.flags & 4 != 0 else { continue }
            let cap = shaper.metrics(span.face).font.capHeight
            for (line, (bytes, cut)) in zip(layout.bounds, layout.cuts).enumerated() {
                let a = max(from, bytes.lowerBound), b = min(offset, bytes.upperBound)
                guard a < b else { continue }
                if let cut {
                    addStrike(line, a, min(b, cut.lowerBound), cap, span.ink)
                    addStrike(line, max(a, cut.upperBound), b, cap, span.ink)
                } else {
                    addStrike(line, a, b, cap, span.ink)
                }
            }
        }
    }

    private func addStrike(_ line: Int, _ a: Int, _ b: Int, _ cap: CGFloat, _ ink: Ink) {
        guard a < b else { return }
        let span = StrikeSpan(start: CGFloat(x(line, a)), end: CGFloat(x(line, b)),
                              lineEnd: CGFloat(x(line, end(line))), lineWidth: CGFloat(widths[line]))
        if span.start == 0, !(a..<b).contains(byte(line, 0)) { return }
        var rect = span.rect(origin: CGPoint(x: 0, y: baselines[line]), capHeight: cap)
        if truncated && line == lines - 1 {
            rect = rect.intersection(CGRect(x: 0, y: rect.minY, width: widths[line], height: 1))
        }
        if !rect.isEmpty { strikes.append((line, rect, ink)) }
    }

    deinit {
        loom_text_free(id)
        for entry in secretPieces.values { loom_text_free(entry.piece.id) }
    }

    fileprivate func secretPiece(_ range: Range<Int>, at frame: Int, _ make: () -> LoomTextPiece) -> LoomTextPiece {
        if let known = secretPieces[range]?.piece {
            secretPieces[range]?.stamp = frame
            return known
        }
        for (range, entry) in secretPieces where entry.stamp + 2 < frame {
            loom_text_free(entry.piece.id)
            secretPieces[range] = nil
        }
        let made = make()
        if made.id != 0 { secretPieces[range] = (made, frame) }
        return made
    }

    func x(_ line: Int, _ byte: Int) -> Double { Double(loom_text_x(id, UInt32(line), UInt32(byte))) }
    func byte(_ line: Int, _ x: Double) -> Int { Int(loom_text_byte(id, UInt32(line), Float(x))) }
    func glyph(_ line: Int, _ byte: Int) -> GlyphEdges {
        let glyph = loom_text_glyph(id, UInt32(line), UInt32(byte))
        return GlyphEdges(left: Double(glyph.left), right: Double(glyph.right), start: Int(glyph.start), backwards: glyph.backwards, glyphs: Int(glyph.glyphs), emoji: glyph.emoji)
    }
    func start(_ line: Int) -> Int { bounds.indices.contains(line) ? bounds[line].lowerBound : 0 }
    func end(_ line: Int) -> Int { bounds.indices.contains(line) ? bounds[line].upperBound : 0 }

    func line(at y: Double) -> Int { (1..<max(1, lines)).last { middles[$0 - 1] + middles[$0] <= y * 2 } ?? 0 }

    func lead(_ line: Int, width: Double, align: Align) -> Double {
        guard widths.indices.contains(line) else { return 0 }
        let start = insets[line], shift = shift(width: width, align: align)
        guard quotes.isEmpty else { return start + shift }
        let free = Double(layout.indent.free(line, size.width - CGFloat(start) - CGFloat(widths[line]))), isTrailing = isRightToLeft(line) || align == .end
        if fillsWidth, isTrailing { return max(start, width - widths[line]) }
        if isRightToLeft(line) { return start + free }
        switch align {
        case .center: return start + shift + (fillsWidth ? max(0, free) : free) / 2
        case .end: return start + shift + free
        default: return start
        }
    }

    func isRightToLeft(_ line: Int) -> Bool { rightToLeft.indices.contains(line) && rightToLeft[line] }

    func direction(_ line: Int) -> LineDirection { layout.directions.indices.contains(line) ? layout.directions[line] : LineDirection() }

    enum Region { case text, link, spoiler }

    func rects(_ from: Int, _ to: Int, for region: Region = .text, lineBreak: (Int) -> Double? = { _ in nil }, origin: (Int) -> CGPoint = { _ in .zero }) -> [CGRect] {
        rows(from, to).flatMap { line -> [CGRect] in
            let at = origin(line), (above, below) = reach(line, region), y = at.y + CGFloat(baselines[line]) - above
            return extents(line, from, to, trailing: lineBreak(line) != nil, lineBreak: lineBreak(line)).map { CGRect(x: at.x + CGFloat($0.lowerBound), y: y, width: CGFloat($0.upperBound - $0.lowerBound), height: above + below) }
        }
    }

    func line(of byte: Int) -> Int {
        (0..<lines).prefixEnd { bounds[$0].upperBound <= byte }
    }

    func lines(around bytes: Range<Int>) -> Range<Int> {
        max(0, line(of: bytes.lowerBound) - 1)..<min(lines, line(of: max(bytes.lowerBound, bytes.upperBound - 1)) + 2)
    }

    private func rows(_ from: Int, _ to: Int) -> Range<Int> {
        bounds[line(of: from - 1)...].prefix { $0.lowerBound < to }.indices
    }

    private func reach(_ line: Int, _ region: Region) -> (above: CGFloat, below: CGFloat) {
        switch region {
        case .text: return (CGFloat(ascent), CGFloat(descent))
        case .link: return (lineMetrics[line].ascent, lineMetrics[line].descent)
        case .spoiler: return (layout.lineHeight - 2, 2 + ceil(lineMetrics[line].descent - lineMetrics[line].leading))
        }
    }

    func extents(_ line: Int, _ from: Int, _ to: Int, trailing: Bool = false, lineBreak: Double? = nil) -> [ClosedRange<Double>] {
        let last = end(line)
        let a = max(from, start(line)), b = min(to, last)
        guard a < b else {
            guard let lineBreak, from <= last, to > last, start(line + 1) > last else { return [] }
            let edge = x(line, last)
            return [min(edge, edge + lineBreak)...max(edge, edge + lineBreak)]
        }
        return trailing || mirrored[line] ? extents(line, a..<b) : [extent(line, a..<b, lineEnd: last)]
    }

    func selectionRects(_ range: Range<Int>, lineHeight: CGFloat, origin: (Int) -> CGPoint) -> [CGRect] {
        (0..<lines).flatMap { line -> [CGRect] in
            let at = origin(line)
            let band = LoomSelectionShapeModel.band(baseline: at.y + CGFloat(baselines[line]), lineHeight: lineHeight, metrics: lineMetrics[line])
            return extents(line, range.lowerBound, range.upperBound, lineBreak: 0).map { CGRect(x: at.x + CGFloat($0.lowerBound), y: band.y, width: CGFloat($0.upperBound - $0.lowerBound), height: band.height) }
        }
    }

    func forEachImageRect(_ marks: [Mark], concealed: Bool = false, origin: (Int) -> CGPoint, draw: (String, CGRect, Mark) -> Void) {
        Mark.imageFragments(marks, concealed: concealed, lines: lines, bounds: { start($0)..<end($0) }) { name, line, bytes, _, mark in
            if let cut = layout.cuts[line], cut.lowerBound <= bytes.lowerBound, bytes.upperBound <= cut.upperBound { return }
            let extent = extent(line, bytes), at = origin(line)
            let metrics = lineMetrics[line], width = CGFloat(extent.right - extent.left)
            let frame = LoomInlineMediaFrame.rect(from: floor(CGFloat(extent.left)), to: CGFloat(extent.right), ascent: metrics.ascent, descent: metrics.descent)
                .offsetBy(dx: floor(at.x), dy: at.y + CGFloat(baselines[line]))
            if mark.isEmoji { return draw(name, frame, mark) }
            draw(name, LoomInlineMediaFrame.picture(CGSize(width: width, height: mark.height ?? min(width, (ascent + descent) * 1.25)), in: frame), mark)
        }
    }

    func extent(_ line: Int, _ bytes: Range<Int>) -> (left: Double, right: Double, gap: Double) {
        let extent = loom_text_extent(id, UInt32(line), UInt32(bytes.lowerBound), UInt32(bytes.upperBound))
        return (Double(extent.left), Double(extent.right), Double(extent.gap))
    }

    func covers(_ line: Int, _ bytes: Range<Int>, _ x: Double) -> Bool {
        guard runsRightToLeft else { return x >= self.x(line, bytes.lowerBound) && x < self.x(line, bytes.upperBound) }
        let edges = extent(line, bytes)
        return x >= edges.left && x < edges.right
    }

    private func extent(_ line: Int, _ bytes: Range<Int>, lineEnd: Int) -> ClosedRange<Double> {
        let edges = runsRightToLeft ? extent(line, bytes) : nil
        let left = edges?.left ?? x(line, bytes.lowerBound), right = min(widths[line], edges?.right ?? (bytes.upperBound == lineEnd ? widths[line] : x(line, bytes.upperBound)))
        return min(left, right)...max(left, right)
    }

    func extents(_ line: Int, _ bytes: Range<Int>) -> [ClosedRange<Double>] {
        let row = UInt32(line), from = UInt32(bytes.lowerBound), to = UInt32(bytes.upperBound)
        return (0..<loom_text_extents(id, row, from, to)).map { i in
            let left = Double(loom_text_extent_edge(id, row, from, to, i, false))
            return left...max(left, Double(loom_text_extent_edge(id, row, from, to, i, true)))
        }
    }
}

public final class Typesetter: LoomHostLinkMeasurer, LoomSpanTextLayout {
    enum Truncation: Int {
        case end, middle, start, balance, clip

        init(_ value: UInt8) { self = Self(rawValue: Int(value)) ?? .end }

        var cut: LoomTextTruncation {
            switch self {
            case .middle: return .middle
            case .start: return .start
            default: return .end
            }
        }
    }

    public struct Key: Hashable {
        var spans: [Span]
        var quotes: [Quoted] = []
        var width: Double
        var limit = 0
        var truncation = Truncation.end
        var indent = 0.0
        var indentsFromRight = false
        var lineHeight: Double?
        var base: Face?
        var editing = false
        var inField = false
        var natural = false
        var smooth = false
        var secret = false

        public func hash(into hasher: inout Hasher) {
            hasher.combine(width)
            hasher.combine(limit)
            hasher.combine(spans)
        }

        var unpainted: Self {
            var key = self
            key.smooth = false
            key.spans = []
            for var span in spans {
                span.ink = Ink(0, 0, 0)
                span.flags &= 1
                span.legacyStrike = false
                if let last = key.spans.last, last.shapes(like: span) {
                    key.spans[key.spans.count - 1].text += span.text
                } else {
                    key.spans.append(span)
                }
            }
            return key
        }
    }

    public struct Content {
        var spans: [Span]
        var marks: [Mark]
        var backgrounds: [LoomSpanBackground<Ink>] = []
        var quotes: [Quoted] = []
        var pictures: [(name: String, size: CGSize?)] = []
        var tint: Ink?
        var lineHeight: Double?
        var base: Face?
        var secret = false

        var splits: Bool { backgrounds.isEmpty && streams }

        var streams: Bool {
            quotes.isEmpty && !marks.contains { $0.spoiler || $0.image != nil } && !spans.contains { $0.attachment != nil }
        }
    }

    final class Split {
        let id: Int
        let grewFrom: Int
        let spans: [Span]
        let text: LoomClusterText
        let breaker: LoomClusterBreaker

        fileprivate init(_ spans: [Span], _ shaper: HostTextShaper, id: Int, growing earlier: Split?) {
            self.id = id
            self.spans = spans
            text = LoomClusterText(spans.map { span in
                .init(span.text, style: shaper.style(span.face, italic: span.flags & 1 != 0, kern: span.kern, attachment: span.attachment, gap: span.gap))
            }, shaper: shaper)
            let built = text.breaker(growing: earlier?.breaker)
            breaker = built
            grewFrom = built.unchangedBreakLength > 0 ? (earlier?.id ?? 0) : 0
        }
    }

    fileprivate struct StreamLayoutKey: Hashable {
        let start: Int
        let width: Double
        let face: Face
        let lineHeight: Double?
        let truncation: Truncation
        let natural: Bool
    }

    fileprivate struct StreamLayout {
        let splitId: Int
        let grid: LoomLineGrid
        let lines: [LoomClusterBreaker.Measurer.Line]
        let widths: [CGFloat]
    }

    public var palette: Palette { didSet { generation += 1 } }
    private(set) var generation = 0, surface = 0, imageRevision = 0
    var looks: Int { generation - surface }
    let images: Images
    private(set) var shaper = HostTextShaper()
    var hostedText: ((Value) -> HostedText?)?
    let spoilers = Spoilers()
    public var textFieldInset: CGFloat = 8
    var alignsTextFieldsByWritingDirection = false
    var hostsTextFields = false
    var measureChild: ((Element, CGSize) -> CGSize?)?
    var measureNative: ((Element, CGFloat) -> CGSize?)?
    var rects: (TextBlock, Mark, (Int) -> CGPoint) -> [CGRect] = { block, mark, origin in
        let region: TextBlock.Region = mark.spoiler && mark.shown == 0 ? .spoiler : .link
        return block.rects(mark.start, mark.end, for: region, origin: origin)
    }
    var edges: (TextBlock, [Int]) -> [Double]? = { block, bytes in
        guard block.lines == 1, !block.truncated, !block.runsRightToLeft else { return nil }
        let end = block.end(0)
        return bytes.map { $0 == end ? block.widths[0] : block.x(0, $0) }
    }
    var grown: [(field: Element, untouched: Bool, end: CGFloat)] = []
    private(set) var blocks: [Key: TextBlock] = [:]
    var recorded: [TextBlock]?
    private struct PieceKey: Hashable {
        let id: UInt32, from: Int, to: Int
    }
    private var pieces: [PieceKey: (piece: LoomTextPiece, stamp: Int)] = [:]
    private(set) var layouts: [Key: TextLayout] = [:]
    private(set) var splits: [Int: [Split]] = [:]
    private var olderSplits: [Int: [Split]] = [:]
    private var starts: [Int: Split] = [:], olderStarts: [Int: Split] = [:]
    private var streamLayouts: [StreamLayoutKey: StreamLayout] = [:], olderStreamLayouts: [StreamLayoutKey: StreamLayout] = [:]
    private var nextSplitId = 0, splitLength = 0
    static let splitCapacity = 1 << 15
    private(set) var secrets: [String: String] = [:]
    struct SecretText {
        weak var element: Element?
        let name: String
    }
    var privatePage: UInt64 = 0 { willSet { if privatePage != 0 && privatePage != newValue { loom_text_private_forget(privatePage) } } }
    private(set) var secretTexts: [ObjectIdentifier: SecretText] = [:]
    private var frame = 0
    private var surfaceSession = loom_image_session()
    var needsSweep: Bool { !waiting.isEmpty || !secrets.isEmpty || surfaceSession != loom_image_session() }
    private var waiting: [ObjectIdentifier: (element: Element, images: Set<String>)] = [:]

    public init(palette: Palette, images: Images) {
        (self.palette, self.images) = (palette, images)
    }

    deinit {
        if privatePage != 0 { loom_text_private_forget(privatePage) }
        for entry in pieces.values { loom_text_free(entry.piece.id) }
    }

    func sweep() {
        let session = loom_image_session()
        if surfaceSession != session {
            surfaceSession = session
            blocks.removeAll()
            pieces.removeAll()
            generation += 1
            surface += 1
        }
        for (key, entry) in pieces where entry.stamp + 2 < frame {
            loom_text_free(entry.piece.id)
            pieces[key] = nil
        }
        for (key, (element, names)) in waiting where !names.allSatisfy(images.loading) {
            element.invalidateLayout()
            waiting[key] = nil
            imageRevision &+= 1
        }
        frame += 1
        guard frame % 8 == 0 else { return }
        if !secretTexts.isEmpty { secretTexts = secretTexts.filter { $0.value.element != nil } }
        (olderSplits, splits, splitLength) = (splits, [:], 0)
        (olderStarts, starts) = (starts, [:])
        (olderStreamLayouts, streamLayouts) = (streamLayouts, [:])
        for (key, block) in blocks where block.stamp + (block.lines > 24 ? 8 : 128) <= frame { blocks[key] = nil }
        for (key, layout) in layouts where layout.stamp + (layout.bounds.count > 24 ? 8 : 32) <= frame { layouts[key] = nil }
    }

    public func isOutdated(_ element: Element) -> Bool {
        switch element.kind {
        case .text: return ElementText.measured(element)?.isOutdated != false
        case .image, .divider: return false
        case .media: return element.style.width == nil || element.style.height == nil
        default: return Look.draws(element.kind)
        }
    }

    public func forgetShapes() -> Bool {
        let outdated = blocks.filter { $0.value.isOutdated }
        for key in outdated.keys { blocks[key] = nil }
        shaper = HostTextShaper()
        (layouts, splits, olderSplits, splitLength) = ([:], [:], [:], 0)
        (starts, olderStarts, streamLayouts, olderStreamLayouts) = ([:], [:], [:], [:])
        return outdated.values.contains(where: \.isAnswer)
    }

    func setSecret(_ text: String?, for name: String) -> Bool {
        guard secrets[name] != text else { return false }
        if text == nil { privatePage = 0 }
        (secrets[name], generation) = (text, generation + 1)
        return true
    }

    func secret(_ s: ElementStyle) -> String {
        guard let text = secrets[s.secretText] else { return "" }
        let format = s.secretFormat
        return format.range(of: "%@").map { format.replacingCharacters(in: $0, with: text) } ?? text
    }

    public func block(_ key: Key) -> TextBlock {
        if key.secret {
            let made = shaper.withoutRemembering { TextBlock(key, layout: TextLayout(key.unpainted, type: self), shaper: shaper) }
            keep(made)
            return made
        }
        if let known = blocks[key] {
            keep(known)
            return known
        }
        let titles = key.quotes.map { $0.title.map { block(Key(spans: [$0], width: .infinity, limit: 1)) } }
        let made = TextBlock(key, titles: titles, layout: layout(key.unpainted, titles.map { $0?.size.width }), shaper: shaper)
        keep(made)
        if made.id != 0 { blocks[key] = made }
        return made
    }

    private func layout(_ key: Key, _ headerWidths: [CGFloat?]) -> TextLayout {
        if let known = layouts[key] { return known }
        let made = TextLayout(key, headerWidths: headerWidths, type: self)
        layouts[key] = made
        return made
    }

    fileprivate func streamLayout(for key: StreamLayoutKey) -> StreamLayout? { streamLayouts[key] ?? olderStreamLayouts[key] }

    fileprivate func keepStreamLayout(_ layout: StreamLayout, for key: StreamLayoutKey) { streamLayouts[key] = layout }

    fileprivate func split(_ spans: [Span], keeps: Bool = true) -> Split {
        let mark = keeps ? spans.hashValue : 0
        if keeps, let made = splits[mark]?.first(where: { $0.spans == spans }) { return made }
        let start = keeps && spans.count > 1 ? spans[0].hashValue : nil
        let earlier = start.flatMap { starts[$0] ?? olderStarts[$0] }
        let made: Split
        if keeps, let known = olderSplits[mark]?.first(where: { $0.spans == spans }) {
            made = known
        } else {
            nextSplitId &+= 1
            if nextSplitId == 0 { nextSplitId = 1 }
            made = Split(spans, shaper, id: nextSplitId, growing: earlier)
        }
        guard keeps, splitLength + made.text.length <= Self.splitCapacity else { return made }
        splitLength += made.text.length
        splits[mark, default: []].append(made)
        if let start { starts[start] = made }
        return made
    }

    func keep(_ block: TextBlock) {
        block.stamp = frame
        recorded?.append(block)
    }

    func piece(_ value: Value, of placed: Placed) -> LoomTextPiece? {
        guard case let .list(bounds) = value, bounds.count == 2,
              let from = bounds[0].asInt, let to = bounds[1].asInt,
              (-1_048_576...1_048_576).contains(from), (-1_048_576...1_048_576).contains(to), placed.content.splits else { return nil }
        guard from < to else { return LoomTextPiece(id: 0, count: 0) }
        return piece(of: placed.block, from: from, to: to, token: from <= -1 && to > -1) { Self.bytes(of: placed.text, from: from, to: to) }
    }

    func piece(_ letter: LoomTextMorph.Letter, of block: TextBlock) -> LoomTextPiece {
        piece(letter.bytes, units: letter.units, of: block)
    }

    func piece(_ bytes: Range<Int>, units: Range<Int>, of block: TextBlock) -> LoomTextPiece {
        piece(of: block, from: units.lowerBound, to: units.upperBound, token: false) { UInt32(bytes.lowerBound)..<UInt32(bytes.upperBound) }
    }

    func piece(_ units: Range<Int>, of placed: Placed) -> LoomTextPiece {
        piece(of: placed.block, from: units.lowerBound, to: units.upperBound, token: false) { Self.bytes(of: placed.text, from: units.lowerBound, to: units.upperBound) }
    }

    private func piece(of block: TextBlock, from: Int, to: Int, token: Bool, bytes: () -> Range<UInt32>) -> LoomTextPiece {
        func make() -> LoomTextPiece {
            let bytes = bytes()
            return loom_text_piece(block.id, bytes.lowerBound, bytes.upperBound, token)
        }
        if block.secret { return block.secretPiece(from..<to, at: frame, make) }
        let key = PieceKey(id: block.id, from: from, to: to)
        if let known = pieces[key] {
            pieces[key]?.stamp = frame
            return known.piece
        }
        let piece = make()
        if piece.id != 0 { pieces[key] = (piece, frame) }
        return piece
    }

    static func letters(of string: String, in part: (units: Range<Int>, bytes: Range<Int>)?) -> [LoomTextMorph.Letter]? {
        guard part?.bytes.count ?? string.utf8.count <= LoomTextMorph.maxLetters * 8 else { return nil }
        let letters = part.map { LoomTextMorph.letters(of: string, in: $0.units, from: $0.bytes.lowerBound) } ?? LoomTextMorph.letters(of: string)
        return letters.count <= LoomTextMorph.maxLetters ? letters : nil
    }

    static func style(of span: Span, in styles: inout [Span]) -> Int {
        var style = span
        style.text = ""
        if let known = styles.firstIndex(of: style) { return known }
        styles.append(style)
        return styles.count - 1
    }

    func letters(_ placed: Placed, in part: (units: Range<Int>, bytes: Range<Int>)? = nil, styles: inout [Span]) -> LoomTextMorph.Text? {
        let block = placed.block, string = placed.string
        guard placed.drawsLetters, let letters = Self.letters(of: string, in: part) else { return nil }
        var ends = 0
        let spans = placed.content.spans.map { span in
            ends += span.text.utf8.count
            return (end: ends, style: Self.style(of: span, in: &styles))
        }
        var text = LoomTextMorph.Text(string), line = 0, span = 0
        for letter in letters {
            while line + 1 < block.lines, block.start(line + 1) <= letter.bytes.lowerBound { line += 1 }
            while span + 1 < spans.count, spans[span].end <= letter.bytes.lowerBound { span += 1 }
            guard letter.bytes.upperBound <= block.end(line), piece(letter, of: block).count > 0 else { continue }
            text.add(letter, line: line, frame: placed.frame(of: letter.bytes, in: line), baseline: placed.start(of: line).y, style: spans[span].style)
        }
        return text
    }

    static func bytes(of text: String, from: Int, to: Int) -> Range<UInt32> {
        let utf8Count = text.utf8.count
        if utf8Count == text.utf16.count {
            let low = max(0, min(from, utf8Count))
            let high = max(low, min(to, utf8Count))
            return UInt32(clamping: low)..<UInt32(clamping: high)
        }
        let scalars = text.unicodeScalars
        var cursor = scalars.startIndex, units = 0
        func byte(_ bound: Int) -> UInt32 {
            while units < bound, cursor < scalars.endIndex {
                units += scalars[cursor].value > 0xffff ? 2 : 1
                scalars.formIndex(after: &cursor)
            }
            return UInt32(clamping: text.utf8.distance(from: text.startIndex, to: cursor))
        }
        return byte(from)..<byte(to)
    }

    func line(_ text: String, _ face: Face, _ ink: Ink, width: Double = .infinity) -> TextBlock {
        block(Key(spans: [Span(text: text.isEmpty ? "\u{200b}" : text, face: face, ink: ink)], width: width, limit: 1))
    }

    func content(_ e: Element, drawing: Bool = false, ink: Ink? = nil) -> Content { text(e, drawing: drawing, ink: ink).content }

    func text(_ e: Element, drawing: Bool = false, ink: Ink? = nil) -> ElementText {
        if ink == nil, let known = e.textLayout as? ElementText, known.serves(e, generation: generation), known.content.pictures.allSatisfy(holds) {
            if drawing { spoilers.forget(e) }
            return known
        }
        let made = ElementText(e, build(e, drawing: drawing, ink: ink), generation: generation), content = made.content
        if ink == nil, e.kind == .text, !content.secret, !content.marks.contains(where: \.spoiler), content.pictures.allSatisfy(holds) { e.textLayout = made }
        return made
    }

    private func holds(_ picture: (name: String, size: CGSize?)) -> Bool {
        images.size(picture.name) == picture.size && (picture.size != nil || !images.loading(picture.name))
    }

    func content(_ e: Element, showing text: String, ink: Ink?) -> Content { build(e, drawing: true, ink: ink, showing: text) }

    private func build(_ e: Element, drawing: Bool, ink: Ink?, showing shownText: String? = nil) -> Content {
        let s = e.style
        var spec = e.effectiveFont
        if !s.counter.isEmpty, spec.monospaced != true { spec.digits = true }
        let base = ink ?? palette.ink(e.effectiveForeground, "text")
        var flags: UInt32 = 0
        if s.underline { flags |= 2 }
        if s.strikethrough { flags |= 4 }
        let face = palette.face(spec)
        let lineHeight = spec.lineHeight(pointSize: CGFloat(face.size)).map { Double($0) }
        let parsed = shownText != nil || s.markdown.isEmpty && s.spans.isNull ? nil : e.textRuns
        let shown = shownText == nil && drawing || parsed?.hasSpoiler == true ? spoilers.shown(e, parsed, drawing: drawing) : 0
        if let parsed, !parsed.isPlain, !parsed.string.isEmpty {
            var rich = content(parsed.rich, spec, base, flags, kern: Double(s.kerning), link: s.markdownLinkInk, shown: shown, for: e)
            rich.lineHeight = lineHeight
            rich.base = face
            return rich
        }
        let secret = shownText == nil && !s.secretText.isEmpty
        let text = shownText ?? (secret ? self.secret(s) : parsed?.string ?? s.rawText)
        let span = Span(text: text.isEmpty ? "\u{200b}" : text, face: face, flags: flags, kern: Double(s.kerning), legacyStrike: s.legacyStrike)
        return Content(spans: [span], marks: [], tint: base, lineHeight: lineHeight, secret: secret)
    }

    func laid(_ source: Value, style s: Style, maxWidth: CGFloat, lineLimit: Int?) -> LaidText? {
        let spans: Value
        if case let .string(text) = source { spans = .spans(LoomParsedSpans(plain: text)) } else { spans = source }
        let rich = s.markdown.isEmpty ? LoomSpans.parse(spans) : LoomSpans.parse(spans, markdown: s.markdown, boldInk: s.markdownInk, linkWeight: s.markdownLink)
        guard !rich.string.isEmpty else { return nil }
        let content = content(rich, s.font, Ink(0, 0, 0), 0, kern: Double(s.kerning), link: nil, shown: 1)
        return laid(content.spans, quotes: content.quotes, base: palette.face(s.font), style: s, maxWidth: maxWidth, lineLimit: lineLimit)
    }

    func shaped(_ source: Value, style s: Style, maxWidth: CGFloat, lineLimit: Int?) -> LaidText? {
        guard case let .list(items) = source else { return laid(source, style: s, maxWidth: maxWidth, lineLimit: lineLimit) }
        let spans = items.compactMap { item -> Span? in
            guard let text = item.fields?["text"]?.asString, !text.isEmpty, let style = LoomTextMeasure.rendererStyle(item) else { return nil }
            return Span(text: text, face: palette.face(style.font), kern: Double(style.kerning))
        }
        return spans.first.flatMap { laid(spans, base: $0.face, style: s, maxWidth: maxWidth, lineLimit: lineLimit) }
    }

    private func laid(_ spans: [Span], quotes: [Quoted] = [], base: Face, style s: Style, maxWidth: CGFloat, lineLimit: Int?) -> LaidText? {
        guard !spans.isEmpty else { return nil }
        let made = block(Key(spans: spans, quotes: quotes, width: maxWidth < .greatestFiniteMagnitude ? Double(maxWidth) : .infinity, limit: lineLimit ?? 0,
                             truncation: Truncation(s.truncation), base: base, natural: s.naturalTextAlignment))
        made.isAnswer = true
        return LaidText(block: made, spans: spans, base: base) { Double(self.split(spans).breaker.drawnWidth) }
    }

    public func loomSpanTextSize(_ spans: Value, style s: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
        Self.size(laid(spans, style: s, maxWidth: maxWidth, lineLimit: lineLimit), maxWidth: maxWidth)
    }

    public func loomShapedSpanSize(_ spans: Value, font: Value, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
        Self.size(TextQueries(self).laid([spans, font], width: .double(Double(maxWidth)), lineLimit: lineLimit.map { .int($0) } ?? .null), maxWidth: maxWidth)
    }

    public func loomDrawnWidth(_ spans: Value, style: Style) -> CGFloat? {
        guard let laid = laid(spans, style: style, maxWidth: .greatestFiniteMagnitude, lineLimit: nil), (laid.block as? TextBlock)?.quotes.isEmpty == true else { return nil }
        return CGFloat(laid.drawnWidth())
    }

    private static func size(_ laid: LaidText?, maxWidth: CGFloat) -> (size: CGSize, lines: Int) {
        guard let laid else { return (.zero, 0) }
        guard let block = laid.block as? TextBlock, block.quotes.isEmpty, let width = block.widths.max() else { return (laid.block.size, laid.block.lines) }
        return (CGSize(width: min(width, Double(maxWidth)), height: block.size.height), block.lines)
    }

    func badge(_ value: Value) -> Placed? {
        let rich = LoomSpans.parse(value.asString == nil ? value : .list([.record(["text": value])]))
        guard !rich.string.isEmpty else { return nil }
        let content = content(rich, Style().font, palette.ink(nil, "text"), 0, kern: 0, link: nil, shown: 1)
        let block = block(Key(spans: content.spans, width: .infinity, limit: 1, base: palette.face(Style().font)))
        return Placed(content: content, block: block, align: .start, width: Double(block.size.width), origin: .zero)
    }

    func content(_ rich: LoomRichText, _ spec: FontSpec, _ base: Ink, _ flags: UInt32, kern: Double, link: ColorRef?, shown: Double, for element: Element? = nil) -> Content {
        let units = rich.string.utf16, length = units.count
        var spans: [Span] = [], marks: [Mark] = [], backgrounds: [LoomSpanBackground<Ink>] = [], pictures: [(name: String, size: CGSize?)] = []
        var offset = 0
        var cursor = units.startIndex
        var cursorOffset = 0
        for run in rich.runs where run.location >= 0 && run.length >= 0 && run.location + run.length <= length {
            let piece: String
            if run.location == 0 && run.length == length {
                piece = rich.string
            } else {
                let start = run.location >= cursorOffset
                    ? units.index(cursor, offsetBy: run.location - cursorOffset)
                    : units.index(units.startIndex, offsetBy: run.location)
                let end = units.index(start, offsetBy: run.length)
                cursor = end
                cursorOffset = run.location + run.length
                let part = units[start..<end]
                piece = String(part) ?? String(decoding: part, as: UTF16.self)
            }
            var styled = spec
            if let style = run.style, palette.fonts[style] != nil { styled.style = style; styled.size = nil; styled.weight = nil }
            var face = palette.face(styled.applying(run) { CGFloat(palette.face($0).size) })
            if let name = run.fontName { face.family = name }
            if run.rounded { face.family = Palette.rounded }
            var span = Span(text: piece, face: face, flags: flags, ink: base, kern: run.kern ?? kern, legacyStrike: element?.style.legacyStrike == true)
            if run.italic { span.flags |= 1 }
            if run.underline { span.flags |= 2 }
            if run.strike { span.flags |= 4 }
            if let color = run.color { span.ink = palette.ink(color, "text") } else if run.link != nil { span.ink = palette.ink(link ?? .token("link"), "accent") }
            var mark = Mark(start: offset, end: offset + piece.utf8.count, link: run.link, spoiler: run.spoiler, shown: run.spoiler ? shown * shown * (3 - 2 * shown) : 1)
            if let image = run.image ?? run.emoji {
                mark.image = image
                mark.imageRGBA = span.ink.packed
                let own = run.image.flatMap { size($0, for: element) }
                if let name = run.image { pictures.append((name, own)) }
                mark.height = own.map { Double($0.height) }
                mark.isEmoji = run.image == nil
                span.attachment = own.map { Double($0.width) } ?? shaper.width(of: piece, style: shaper.style(face, italic: run.italic, kern: span.kern))
            }
            if run.spoiler { span.ink = span.ink.faded(mark.shown) }
            if let ink = run.background.map({ palette.ink($0, "surface") }), ink.a > 0 {
                let metrics = shaper.metrics(face), range = NSRange(location: offset, length: piece.utf8.count)
                let background = LoomSpanBackground(run, range: range, color: ink.faded(mark.shown), ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent))
                if !spans.isEmpty { spans[spans.count - 1].gap += Double(background.textGap) }
                span.gap = Double(background.textGap)
                backgrounds.append(background)
            }
            if mark.link != nil || mark.image != nil || mark.spoiler { marks.append(mark) }
            offset += piece.utf8.count
            spans.append(span)
        }
        return Content(spans: spans, marks: marks, backgrounds: backgrounds, quotes: quoted(rich, spec), pictures: pictures)
    }

    public func block(_ e: Element, content: Content, width: CGFloat) -> TextBlock {
        block(Key(e.style, content, width: width.isFinite ? Double(width) : .infinity))
    }

    func marks(_ e: Element, at local: CGPoint, slop: CGFloat = 0) -> [Mark] {
        if let hosted = hosted(e) {
            let origin = hosted.origin(in: e)
            return hosted.marks(at: CGPoint(x: local.x - origin.x, y: local.y - origin.y), slop: slop)
        }
        let text = text(e), content = text.content
        guard !content.marks.isEmpty || !content.quotes.isEmpty else { return [] }
        let placed = placed(e, text), block = placed.block
        let point = CGPoint(x: local.x - placed.origin.x, y: local.y - placed.origin.y)
        return placed.headers.filter { $0.frame.contains(local) }.map { Mark(start: 0, end: 0, link: $0.target) } + content.marks.filter { mark in
            rects(block, mark) { CGPoint(x: block.lead($0, width: placed.width, align: placed.align), y: 0) }.contains { $0.insetBy(dx: 0, dy: -slop).contains(point) }
        }
    }

    public func block(_ e: Element, width: CGFloat) -> TextBlock { block(e, text(e), width: width) }

    public func block(_ e: Element, _ text: ElementText, width: CGFloat) -> TextBlock {
        let made = text.block(width: width) { block(e, content: text.content, width: width) }, id = ObjectIdentifier(e)
        if made.secret || secretTexts[id] != nil { secretTexts[id] = SecretText(element: e, name: e.style.secretText) }
        keep(made)
        return made
    }

    package func hostedLetters(_ e: Element, _ bytes: [Int]) -> [Value] {
        let run = placed(e)
        return stride(from: 0, to: bytes.count, by: 2).map { i in
            let line = run.line(of: bytes[i])
            guard line < run.block.lines, bytes[i] <= bytes[i + 1], bytes[i + 1] <= run.block.end(line) else { return .null }
            let f = run.frame(of: bytes[i]..<bytes[i + 1], in: line)
            return .list([.int(line)] + [f.minX, f.minY, f.width, f.height].map { .double(Double($0)) })
        }
    }

    package func hostedParts(_ e: Element, in area: CGRect, actions: Bool) -> [Value] {
        guard let hosted = hosted(e) else { return [] }
        let origin = HostedText.origin(of: hosted.size, e, in: area)
        func part(_ data: [Value], _ frames: [CGRect]) -> Value {
            let f = frames.reduce(CGRect.null) { $0.union($1) }.offsetBy(dx: origin.x, dy: origin.y)
            return f.isNull ? .null : .list(data + [f.minX, f.minY, f.width, f.height].map { .double(Double($0)) })
        }
        if actions { return hosted.actions.map { part([.string($0.label()), .string($0.id), $0.payload], $0.frames) } }
        return hosted.links.map { part([.string($0.text), .string($0.target)], $0.frames) }.filter { !$0.isNull }
    }

    func links(_ e: Element) -> [(text: String, target: String, frame: CGRect)] {
        if let hosted = hosted(e) {
            let origin = hosted.origin(in: e)
            return hosted.links.compactMap { link in
                let f = link.frames.reduce(CGRect.null) { $0.union($1) }
                return f.isNull ? nil : (link.text, link.target, f.offsetBy(dx: origin.x, dy: origin.y))
            }
        }
        let text = text(e), content = text.content
        guard content.hasLinks else { return [] }
        var links: [(range: NSRange, target: String)] = []
        for mark in content.marks {
            if let target = mark.link { LoomMarkdown.appendLink(target, range: NSRange(mark.start..<mark.end), to: &links) }
        }
        let layout = placed(e, text), bytes = Array(layout.text.utf8)
        return layout.headers + links.compactMap { range, target in
            guard range.upperBound <= bytes.count else { return nil }
            let span = range.location..<range.upperBound, frame = layout.rects(span).reduce(CGRect.null) { $0.union($1) }
            return frame.isNull ? nil : (String(decoding: bytes[span], as: UTF8.self), target, frame)
        }
    }

    func hosted(_ e: Element) -> HostedText? {
        e.kind == .text && !e.style.spans.isNull ? hostedText?(e.style.spans) : nil
    }

    public func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
        if let hosted = hosted(element) { return hosted.size }
        let text = text(element), made = block(element, text, width: maxWidth)
        if element.textLayout === text { text.measured = made } else { element.textLayout = made }
        return made.size
    }

    public func textBrokeLines(_ element: Element) -> Bool? { hosted(element).map { $0.lines > 1 } ?? ElementText.measured(element).flatMap { $0.lines > 0 && element.style.firstLineIndent == 0 ? $0.truncated || $0.lines > 1 : nil } }

    public func firstBaseline(_ element: Element) -> CGFloat? { hosted(element)?.baseline ?? ElementText.measured(element)?.baselines.first.map { CGFloat($0) } }

    func fieldLine(_ face: Face) -> LoomFieldLine {
        let metrics = shaper.metrics(face)
        return LoomFieldLine(ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent))
    }

    public func fieldBaseline(_ element: Element, height: CGFloat) -> CGFloat? {
        let line = fieldLine(palette.face(element.effectiveFont))
        return (height - line.height) / 2 + line.baseline
    }

    private func size(_ image: String, for element: Element?) -> CGSize? {
        if let size = images.size(image) { return size }
        if let element, images.loading(image) { waiting[ObjectIdentifier(element), default: (element, [])].images.insert(image) }
        return nil
    }

    public func imageSize(_ element: Element) -> CGSize {
        let s = element.style
        if s.width == nil, s.height == nil, !s.image.isEmpty, let box = images.symbolSize(s.image, element) ?? size(s.image, for: element) {
            guard !s.checkmark.isEmpty, let mark = size(s.checkmark, for: element) else { return box }
            return CGSize(width: max(box.width, mark.width), height: max(box.height, mark.height))
        }
        let side = CGFloat(palette.face(element.effectiveFont).size)
        let w = s.width.flatMap { $0.isFinite ? $0 : nil }, h = s.height.flatMap { $0.isFinite ? $0 : nil }
        return CGSize(width: w ?? h ?? side + 4, height: h ?? w ?? side + 4)
    }

    public func mediaSize(_ element: Element, offered: CGSize) -> CGSize? { measureChild?(element, offered) }

    public func measureControl(_ element: Element, maxWidth: CGFloat) -> CGSize? {
        if let size = measureNative?(element, maxWidth) { return size }
        let s = element.style
        switch element.kind {
        case .segments:
            let titles = LoomSegmentOption.read(s.steps)
            if GlassSetting.active == .gpui, !s.disabled, !titles.isEmpty, let size = MetalGlassSegmentSize(name: s.glassSize) {
                let face = Face(family: Palette.system, size: MetalGlassSegmentedLayout.fontSize, weight: 400)
                let layout = MetalGlassSegmentedLayout(labels: titles.map(\.title), advances: titles.map { Double(line($0.title, face, Ink(0, 0, 0)).size.width) }, size: size)
                return maxWidth.isFinite ? CGSize(width: min(layout.controlSize.width, maxWidth), height: layout.controlSize.height) : layout.controlSize
            }
            return SegmentsLayout.measure(element, self, maxWidth: maxWidth)
        case .tokenField:
            let width = maxWidth.isFinite ? maxWidth : 200
            return CGSize(width: width, height: min(tokens(element, width: width).height, LoomTokenFlow.maximumHeight))
        case .textField where s.lineLimit > 1 || Field.wrapsPlaceholder(element):
            let width = maxWidth.isFinite ? maxWidth : 200, sides = Field.sides(element, self), inner = width + s.padding.horizontal - sides.leading - sides.trailing
            let field = Field.block(element, self, width: inner)
            var lines = min(field.lines, max(1, s.lineLimit))
            if Field.wrapsPlaceholder(element) { lines = max(lines, Field.block(element, self, width: inner, text: "").lines) }
            return CGSize(width: width, height: LoomFieldLine.fieldHeight(lines: lines, advance: CGFloat(field.height)))
        case .chart, .chartLegend: return measureChart(element, width: maxWidth)
        default:
            return nil
        }
    }
}

extension Typesetter {
    public func oneLine(_ text: String, _ face: Face, _ ink: Ink = Ink(0, 0, 0), width: Double = .infinity) -> TextBlock {
        block(Key(spans: [Span(text: text, face: face, ink: ink)], width: width, limit: 1))
    }
}
