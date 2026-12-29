import Foundation
import LoomCore

struct FoundMark {
    public weak var element: Element?
    let rects: [CGRect]
    let ink: Ink
    let text: LoomParsedSpans?

    init(element: Element?, rects: [CGRect], ink: Ink) {
        (self.element, self.rects, self.ink, text) = (element, rects, ink, element?.textRuns)
    }
}

extension Typesetter.Placed {
    func glyphs(revealed: Bool) -> [(range: NSRange, rect: CGRect, line: Int)] {
        guard (content.tint?.a ?? 1) > 0 else { return [] }
        let marks = Dictionary(content.marks.filter { $0.start < $0.end }.map { ($0.start, $0) }) { first, _ in first }
        var hidden: [Range<Int>] = [], start = 0
        for span in content.spans where !span.text.isEmpty {
            let bytes = start..<start + span.text.utf8.count, mark = marks[start]
            start = bytes.upperBound
            if mark?.image != nil || (mark?.spoiler == true ? !revealed : span.ink.a <= 0) { hidden.append(bytes) }
        }
        var glyphs: [(range: NSRange, rect: CGRect, line: Int)] = [], line = 0, byte = 0, unit = 0, next = 0
        for character in string {
            let bytes = byte..<byte + character.utf8.count, range = NSRange(location: unit, length: character.utf16.count)
            (byte, unit) = (bytes.upperBound, NSMaxRange(range))
            while line + 1 < block.lines, block.start(line + 1) <= bytes.lowerBound { line += 1 }
            while next < hidden.count, hidden[next].upperBound <= bytes.lowerBound { next += 1 }
            guard line < block.lines, block.lineMetrics.indices.contains(line), bytes.lowerBound >= block.start(line), next == hidden.count || !hidden[next].overlaps(bytes),
                  block.layout.cuts[line]?.overlaps(bytes) != true, let extent = extent(of: character, bytes, line: line) else { continue }
            let metrics = block.lineMetrics[line], left = Double(origin.x) + block.lead(line, width: width, align: align)
            glyphs.append((range, CGRect(x: left + extent.lowerBound, y: Double(origin.y) + block.baselines[line] - Double(metrics.ascent),
                                         width: extent.upperBound - extent.lowerBound, height: Double(metrics.ascent + metrics.descent)), line))
        }
        return glyphs
    }

    private func extent(of character: Character, _ bytes: Range<Int>, line: Int) -> ClosedRange<Double>? {
        let end = block.end(line), width = block.widths[line]
        guard bytes.upperBound > end else {
            var left = Double.infinity, right = -Double.infinity, byte = bytes.lowerBound
            for scalar in character.unicodeScalars {
                let glyph = block.glyph(line, byte)
                (left, right) = (min(left, glyph.left, glyph.right), max(right, glyph.left, glyph.right))
                byte += scalar.utf8.count
            }
            return min(left, width)...min(right, width)
        }
        guard character.isNewline, bytes.lowerBound == end else { return nil }
        let x = min(block.x(line, end), width)
        return x...x
    }
}

extension Painter {
    func mark(_ marks: [FoundMark]) {
        guard !marks.isEmpty || !found.isEmpty else { return }
        found = Dictionary(grouping: marks.filter { $0.element != nil }) { ObjectIdentifier($0.element!) }
    }

    func paintFound(_ e: Element, _ c: Canvas) {
        guard !found.isEmpty, let marks = found[ObjectIdentifier(e)], let first = marks.first, first.element === e, first.text == e.textRuns else { return }
        c.cut(to: type.selectable(e).cut) { c in
            for mark in marks {
                for rect in mark.rects { c.fill(rect, mark.ink) }
            }
        }
    }
}
