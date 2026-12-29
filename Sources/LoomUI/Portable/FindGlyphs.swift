import Foundation

struct LoomFindGlyphSource {
    struct Ink { let position: CGPoint, advance: CGFloat, ascent: CGFloat, descent: CGFloat }

    private static let replacement = "\u{fffc}"
    private let string: NSString, excluded: IndexSet

    init(_ string: NSString, without ranges: [NSRange]) {
        var excluded = IndexSet()
        for range in ranges {
            let clipped = NSIntersectionRange(range, NSRange(location: 0, length: string.length))
            if clipped.length > 0 { excluded.insert(integersIn: clipped.location..<NSMaxRange(clipped)) }
        }
        (self.string, self.excluded) = (string, excluded)
    }

    func glyph(from start: Int, to end: Int?, ink: Ink, origin: CGPoint, line: Int) -> LoomFindGlyph? {
        guard let end, start >= 0, end > start, end <= string.length, excluded.isEmpty || !excluded.intersects(integersIn: start..<end) else { return nil }
        let range = NSRange(location: start, length: end - start)
        let isReplacement = range.length == 1 ? string.character(at: start) == 0xfffc : string.range(of: Self.replacement, range: range).location != NSNotFound
        guard !isReplacement else { return nil }
        let rect = CGRect(x: origin.x + min(ink.position.x, ink.position.x + ink.advance), y: origin.y - ink.position.y - ink.ascent,
                          width: abs(ink.advance), height: ink.ascent + ink.descent)
        guard rect.minX.isFinite, rect.minY.isFinite, rect.width.isFinite, rect.height.isFinite, rect.height > 0 else { return nil }
        return LoomFindGlyph(range: range, rect: rect, line: line)
    }
}
