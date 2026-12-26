import Foundation

extension LoomTextEdit {
    private static let edges = try? NSRegularExpression(pattern: "\\b", options: .useUnicodeWordBoundaries)

    public func dictionaryWord(at offset: Int) -> Range<Int> {
        let run = word(at: offset)
        guard Self.isWrittenWithoutSpaces(self[run]) else { return run }
        let pieces = pieces(of: run)
        return pieces.first { offset < $0.upperBound } ?? pieces.last ?? run
    }

    public func dictionaryWord(from offset: Int, forward: Bool, on system: LoomSystem = .current) -> Int {
        if forward, system == .windows { return nextStart(from: offset) }
        let edge = word(from: offset, forward: forward)
        guard Self.isWrittenWithoutSpaces(self[min(offset, edge)..<max(offset, edge)]) else { return edge }
        let words = pieces(of: word(at: forward ? edge - 1 : edge)).filter(isWord)
        return (forward ? words.first { $0.upperBound > offset }?.upperBound : words.last { $0.lowerBound < offset }?.lowerBound) ?? edge
    }

    private func nextStart(from offset: Int) -> Int {
        let next = after(offset)
        guard !self[character(at: offset)..<next].allSatisfy(\.isNewline) else { return next }
        let end = dictionaryWord(at: offset).upperBound, gap = word(at: end)
        return self[gap].allSatisfy(\.isWhitespace) ? gap.upperBound : end
    }

    public func doubleClicked(at offset: Int) -> Range<Int>? {
        let word = dictionaryWord(at: offset)
        return word.contains(offset) && (isWord(word) || self[word].allSatisfy(\.isWhitespace)) ? word : nil
    }

    private func isWord(_ range: Range<Int>) -> Bool {
        let piece = self[range]
        return piece.indices.contains { Self.isWord(piece, $0) }
    }

    private func pieces(of run: Range<Int>) -> [Range<Int>] {
        let part = self[run], length = NSRange(location: 0, length: run.count)
        let cuts = (Self.edges?.matches(in: part, range: length) ?? []).map { run.lowerBound + $0.range.location }
            .filter { run.lowerBound < $0 && $0 < run.upperBound && character(at: $0) == $0 }
        return zip([run.lowerBound] + cuts, cuts + [run.upperBound]).map { $0..<$1 }
    }

    private static func isWrittenWithoutSpaces(_ text: String) -> Bool {
        text.unicodeScalars.contains { scalar in
            switch scalar.value {
            case 0xE00...0xEFF, 0x1000...0x109F, 0x1780...0x17FF, 0x3040...0x30FF, 0x3400...0x4DBF, 0x4E00...0x9FFF, 0xF900...0xFAFF, 0x20000...0x3FFFF:
                return scalar.properties.isAlphabetic
            default: return false
            }
        }
    }
}
