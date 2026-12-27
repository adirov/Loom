import CLoomBridge
import LoomBridge
import LoomCore
import Foundation
import LoomGeometry

typealias LoomFindGlyph = LoomShownGlyph

extension LoomShownGlyph {
    init(range: NSRange, rect: CGRect, line: Int) { self.init(start: range.location, length: range.length, box: .init(rect), line: line) }
    var range: NSRange { NSRange(location: start, length: length) }
    var rect: CGRect { CGRect(x: box.x, y: box.y, width: box.width, height: box.height) }
}

struct LoomFindGlyphGroup {
    private var glyphs: [LoomFindGlyph] = []
    private var inSourceOrder = true

    mutating func append(_ glyph: LoomFindGlyph) {
        if !loomRustControls, let last = glyphs.last, last.range.location > glyph.range.location || NSMaxRange(last.range) > NSMaxRange(glyph.range) {
            inSourceOrder = false
        }
        glyphs.append(glyph)
    }

    func forEachSegment(_ visit: (NSRange, LoomFindGlyphGroup) -> Void) {
        guard let first = glyphs.first else { return }
        if loomRustControls {
            guard let parts = try? loom_find_segments(glyphs, glyphs.count).numbers(), let count = parts.first.map(Int.init), count > 0 else { return }
            var groups = Array(repeating: LoomFindGlyphGroup(), count: count)
            for (i, group) in parts.dropFirst(1 + 2 * count).enumerated() { groups[Int(group)].append(glyphs[i]) }
            for i in groups.indices {
                visit(NSRange(location: Int(parts[2 * i + 1]), length: Int(parts[2 * i + 2])), count == 1 ? self : groups[i])
            }
            return
        }
        var available = IndexSet()
        var span = first.range
        for glyph in glyphs.dropFirst() {
            if glyph.range.location > NSMaxRange(span) || NSMaxRange(glyph.range) < span.location {
                available.insert(integersIn: span.location..<NSMaxRange(span))
                span = glyph.range
            } else {
                span = NSUnionRange(span, glyph.range)
            }
        }
        if available.isEmpty {
            visit(span, self)
            return
        }
        available.insert(integersIn: span.location..<NSMaxRange(span))
        let ranges = Array(available.rangeView)
        var grouped = Array(repeating: LoomFindGlyphGroup(), count: ranges.count)
        for glyph in glyphs {
            let lower = ranges.prefixEnd { $0.upperBound <= glyph.range.location }
            if grouped.indices.contains(lower) { grouped[lower].append(glyph) }
        }
        for (index, range) in ranges.enumerated() {
            let sourceRange = NSRange(location: range.lowerBound, length: range.count)
            visit(sourceRange, grouped[index])
        }
    }

    private func matching(_ range: NSRange, joined: Bool) -> [LoomFindGlyph] {
        var result = Array(repeating: LoomFindGlyph(), count: glyphs.count)
        let n = loom_find_glyphs(glyphs, glyphs.count, range.location, range.length, joined, &result, glyphs.count)
        result.removeLast(result.count - n)
        return result
    }

    func rects(in range: NSRange) -> [CGRect] {
        if loomRustControls { return matching(range, joined: true).map(\.rect) }
        let glyphs = visibleGlyphs(in: range).sorted { $0.line == $1.line ? $0.rect.minX < $1.rect.minX : $0.line < $1.line }
        var result: [CGRect] = []
        var previousLine: Int?
        for glyph in glyphs {
            if previousLine == glyph.line, let last = result.last, glyph.rect.minX <= last.maxX + 0.5 {
                result[result.count - 1] = last.union(glyph.rect)
            } else {
                result.append(glyph.rect)
            }
            previousLine = glyph.line
        }
        return result
    }

    func visibleGlyphs(in range: NSRange) -> [LoomFindGlyph] {
        if loomRustControls { return matching(range, joined: false) }
        guard range.length > 0 else { return [] }
        guard inSourceOrder else {
            return glyphs.filter { NSIntersectionRange($0.range, range).length > 0 && $0.rect.width > 0 }
        }
        let lower = glyphs.prefixEnd { NSMaxRange($0.range) <= range.location }
        let end = NSMaxRange(range)
        return glyphs[lower...].prefix { $0.range.location < end }.filter { $0.rect.width > 0 }
    }
}
