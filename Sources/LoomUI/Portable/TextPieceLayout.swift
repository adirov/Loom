import Foundation
import LoomCore
import CLoomBridge

struct TextPieceSlab: Equatable {
    static let edge: CGFloat = 100_000
    static let whole = TextPieceSlab(minX: -edge, maxX: edge)

    let minX, maxX: CGFloat
}

struct TextPieceRange: Equatable {
    static let limit = 1 << 20

    let from, to: Int
}

extension TextPieceRange {
    init?(_ value: Value) {
        guard case let .list(bounds) = value, bounds.count == 2, let from = bounds[0].asInt, let to = bounds[1].asInt,
              (-Self.limit ... Self.limit).contains(from), (-Self.limit ... Self.limit).contains(to) else { return nil }
        self.init(from: from, to: to)
    }

    var holdsToken: Bool { contains(-1) }

    func contains(_ index: Int) -> Bool { index >= from && index < to }

    func selection(_ run: some LoomGlyphRun) -> (parts: [Range<Int>], slabs: [TextPieceSlab]) {
        run.isRightToLeft ? ([], slabs(of: run)) : (parts(of: run), [])
    }

    #if LOOM_NO_SWIFT_ENGINE
    private func plan(_ run: some LoomGlyphRun, slabs: Bool) -> ArraySlice<LoomPieceSpan> {
        let glyphs = run.glyphs.map { LoomPieceGlyph(index: Int64($0.index), x: $0.x, advance: $0.advance) }
        var spans = Array(repeating: LoomPieceSpan(), count: glyphs.count)
        let count = loom_text_piece_spans(glyphs, glyphs.count, Int64(from), Int64(to), slabs, run.isToken, TextPieceSlab.edge, &spans)
        return spans.prefix(count)
    }
    func parts(of run: some LoomGlyphRun) -> [Range<Int>] { plan(run, slabs: false).map { $0.start..<$0.end } }
    func slabs(of run: some LoomGlyphRun) -> [TextPieceSlab] { plan(run, slabs: true).map { TextPieceSlab(minX: $0.left, maxX: $0.right) } }
    #else
    func parts(of run: some LoomGlyphRun) -> [Range<Int>] {
        let glyphs = run.glyphs
        guard !glyphs.isEmpty else { return [] }
        if run.isToken { return holdsToken ? [glyphs.indices] : [] }
        var parts: [Range<Int>] = []
        for (g, glyph) in glyphs.enumerated() where contains(glyph.index) {
            if let last = parts.last, last.upperBound == g { parts[parts.count - 1] = last.lowerBound ..< g + 1 }
            else { parts.append(g ..< g + 1) }
        }
        return parts
    }

    func slabs(of run: some LoomGlyphRun) -> [TextPieceSlab] {
        let owners = run.glyphs.filter { $0.advance > 0 }.sorted { $0.x < $1.x }
        var slabs: [TextPieceSlab] = []
        for (k, glyph) in owners.enumerated() where contains(glyph.index) {
            let minX = k == 0 ? -TextPieceSlab.edge : glyph.x
            let maxX = k + 1 == owners.count ? TextPieceSlab.edge : owners[k + 1].x
            if let last = slabs.last, last.maxX == minX { slabs[slabs.count - 1] = TextPieceSlab(minX: last.minX, maxX: maxX) }
            else { slabs.append(TextPieceSlab(minX: minX, maxX: maxX)) }
        }
        return slabs
    }
    #endif
}
