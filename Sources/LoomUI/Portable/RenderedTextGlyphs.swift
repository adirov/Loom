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
    mutating func append(_ glyph: LoomFindGlyph) { glyphs.append(glyph) }

    func forEachSegment(_ visit: (NSRange, LoomFindGlyphGroup) -> Void) {
        guard !glyphs.isEmpty else { return }
        guard let parts = try? loom_find_segments(glyphs, glyphs.count).numbers(), let count = parts.first.map(Int.init), count > 0 else { return }
        var groups = Array(repeating: LoomFindGlyphGroup(), count: count)
        for (i, group) in parts.dropFirst(1 + 2 * count).enumerated() { groups[Int(group)].append(glyphs[i]) }
        for i in groups.indices {
            visit(NSRange(location: Int(parts[2 * i + 1]), length: Int(parts[2 * i + 2])), count == 1 ? self : groups[i])
        }
    }

    private func matching(_ range: NSRange, joined: Bool) -> [LoomFindGlyph] {
        var result = Array(repeating: LoomFindGlyph(), count: glyphs.count)
        let n = loom_find_glyphs(glyphs, glyphs.count, range.location, range.length, joined, &result, glyphs.count)
        result.removeLast(result.count - n)
        return result
    }

    func rects(in range: NSRange) -> [CGRect] { matching(range, joined: true).map(\.rect) }
    func visibleGlyphs(in range: NSRange) -> [LoomFindGlyph] { matching(range, joined: false) }
}
