import Foundation

struct LoomRect {
    init(x _: Double, y _: Double, width _: Double, height _: Double) {}
}

struct LoomTextEdit {
    var text = "", selection = 0..<0, marked: Range<Int>?, isTyping = false
    var caret: Int { selection.upperBound }
}

struct LoomSpellingWord: Equatable {
    let range: Range<Int>

    static func typed(at caret: Int, in words: [Self]) -> Self? { words.first { $0.range.lowerBound <= caret && caret <= $0.range.upperBound } }

    static func words(in letters: [UInt16], _ range: Range<Int>) -> [Self] {
        letters[range].split(separator: 0x20).filter { $0.count > 1 }.map { Self(range: $0.startIndex..<$0.endIndex) }
    }

    static func surroundings(of range: Range<Int>, in letters: [UInt16]) -> Range<Int> {
        var start = range.lowerBound, end = range.upperBound
        while start > 0, letters[start - 1] != 0x20 { start -= 1 }
        while end < letters.count, letters[end] != 0x20 { end += 1 }
        return start..<end
    }
}

final class LoomSpellingChecker {
    var revision = 0
    func misspellings(among words: [LoomSpellingWord]) -> [Range<Int>] { words.map(\.range).filter { ($0.count + revision) % 3 == 1 } }
}

var state: UInt64 = 4622
func next(_ limit: Int) -> Int {
    state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
    return Int((state >> 33) % UInt64(limit))
}

for _ in 0..<24 {
    let checker = LoomSpellingChecker()
    var spelling = FieldSpelling(), edit = LoomTextEdit(), letters: [UInt16] = []
    print("field")
    for _ in 0..<40 {
        edit.isTyping = false
        if next(4) > 0 {
            let start = next(letters.count + 1), end = next(3) > 0 ? start : min(letters.count, start + next(9))
            let new = (0..<[0, 1, 1, 1, 2, 7][next(6)]).map { _ in next(4) == 0 ? UInt16(0x20) : UInt16(0x61 + next(26)) }
            letters.replaceSubrange(start..<end, with: new)
            edit.selection = start + new.count..<start + new.count
            edit.isTyping = next(3) > 0
        } else {
            let start = next(letters.count + 1), end = next(4) > 0 ? start : min(letters.count, start + next(5))
            edit.selection = start..<end
        }
        edit.text = String(decoding: letters, as: UTF16.self)
        edit.marked = next(7) == 0 ? edit.selection : nil
        if next(30) == 0 { checker.revision += 1 }
        let isLeft = next(6) == 0, from = next(letters.count + 1), seen = next(3) > 0 ? 0..<100 : from..<from + next(12)
        spelling.update(edit, checker, seen: seen, isLeft: isLeft)
        let flags = [edit.isTyping, edit.marked != nil, isLeft, spelling.isPending, spelling.waits(in: 0..<10)].map { $0 ? "1" : "0" }.joined()
        let marks = spelling.marks.map { "\($0.lowerBound)-\($0.upperBound)" }.joined(separator: " ")
        print("\(edit.text)|\(edit.selection.lowerBound)-\(edit.selection.upperBound)|\(seen.lowerBound)-\(seen.upperBound)|\(checker.revision)|\(flags)|\(marks)")
    }
}
