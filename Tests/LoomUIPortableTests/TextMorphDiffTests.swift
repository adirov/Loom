import Foundation
import XCTest
@testable import LoomCore

final class TextMorphDiffTests: XCTestCase {
    private struct Random {
        var state: UInt64
        mutating func below(_ n: Int) -> Int {
            state ^= state << 13
            state ^= state >> 7
            state ^= state << 17
            return Int(state % UInt64(n))
        }
    }

    private let plain: [unichar] = (0...0x2200).map { unichar($0) }.filter(TextMorphDiff.isPlain)

    private func pairs(_ a: String, _ b: String) -> [Int: Int] {
        TextMorphDiff.pairs(a as NSString, b as NSString)
    }

    private func letters(_ s: NSString, _ range: NSRange) -> (ranges: [NSRange], texts: [String]) {
        let letters = TextMorphDiff.Letters(s, in: range)
        return (letters.graphemes.map { NSRange(location: $0.location, length: $0.length) }, letters.graphemes.indices.map { letters.text(letters.graphemes[$0...$0]) })
    }

    private func whole(_ s: NSString) -> [NSRange] {
        var out: [NSRange] = []
        s.enumerateSubstrings(in: NSRange(location: 0, length: s.length), options: .byComposedCharacterSequences) { _, r, _, _ in out.append(r) }
        return out
    }

    func testAnInsertedCommaKeepsTheLettersBeforeItInPlace() {
        XCTAssertEqual(pairs("да нет да", "да нет, да"), [0: 0, 1: 1, 3: 3, 4: 4, 5: 5, 7: 8, 8: 9])
    }

    func testAChangedLetterIsNotPairedWithItsReplacement() {
        XCTAssertEqual(pairs("one two three", "one twx three"), [0: 0, 1: 1, 2: 2, 4: 4, 5: 5, 8: 8, 9: 9, 10: 10, 11: 11, 12: 12])
        XCTAssertEqual(pairs("1,234 members", "1,235 members"), [0: 0, 1: 1, 2: 2, 3: 3, 6: 6, 7: 7, 8: 8, 9: 9, 10: 10, 11: 11, 12: 12])
    }

    func testTheSameWordSplitIntoOtherLettersIsPairedAsFarAsBothGo() {
        let joined = "\u{16D68}", split = "\u{16D67}\u{16D67}"
        XCTAssertEqual(joined, split)
        let loose = "\u{E01}\u{E31}3\u{F862} \u{FFFD}\u{11A8}s\u{323}\u{307}A\u{30A}", grouped = "\u{E01}\u{E31}3\u{F862}  \u{7F}\u{F860}\u{1E69}\u{C5}"
        for (a, b) in [(joined, split), (split, joined), ("a " + split, "b " + joined), (split + " a", joined + " b"), (loose, grouped), (grouped, loose)] {
            for (key, value) in pairs(a, b) {
                XCTAssertLessThan(key, a.utf16.count)
                XCTAssertLessThan(value, b.utf16.count)
            }
        }
        XCTAssertEqual(pairs(split, joined), CharacterSet.alphanumerics.contains("\u{16D67}") ? [0: 0] : [:])
        var found: [Int: Int] = [:]
        let a = NSString(characters: [0xF86B, 0x395, 0x3A9], length: 3), b = NSString(characters: [0xF86B, 0x395, 0x3A9], length: 3)
        TextMorphDiff.pairs(in: a, b, rangeA: NSRange(location: 0, length: 3), rangeB: NSRange(location: 1, length: 2), into: &found)
        XCTAssertEqual(found[1], 1)
    }

    func testLettersWrittenInTwoWaysAreTheSameLetter() {
        XCTAssertEqual(pairs("e\u{301}t\u{E9}s x", "\u{E9}te\u{301}s y"), [0: 0, 2: 1, 3: 2, 4: 4])
        XCTAssertEqual(pairs("5\u{212A} a", "5K b"), [0: 0, 1: 1])
        XCTAssertEqual(pairs("a\u{37E} b", "a; c"), [0: 0, 1: 1])
        XCTAssertEqual(pairs("x\u{1F71}bcd", "y\u{3AC}bcd"), [1: 1, 2: 2, 3: 3, 4: 4])
        XCTAssertEqual(pairs("ab\u{4E2D}cd1", "ab\u{4E2D}cd2"), [0: 0, 1: 1, 2: 2, 3: 3, 4: 4])
    }

    func testTwoWordsWithOneHashStayTwoWords() {
        let a = "\u{100}\u{12A}\u{100}\u{100}\u{100}\u{100}\u{12A}\u{123}\u{13D}", b = "\u{123}\u{100}\u{11D}\u{10C}\u{121}\u{113}\u{100}\u{100}\u{100}"
        func hash(_ s: String) -> Int { s.utf16.reduce(0) { $0 &* 1_000_003 &+ Int($1) } }
        XCTAssertEqual(hash(a), hash(b))
        XCTAssertEqual(pairs("1 " + a + " 2", "3 " + b + " 4"), [:])
    }

    func testGraphemesOfARangeStayInsideTheRange() {
        let s = "ab 👍🏽 cd 🇷🇺 ef" as NSString
        XCTAssertEqual(letters(s, NSRange(location: 3, length: 4)).ranges.map(\.location), [3])
        XCTAssertEqual(letters(s, NSRange(location: 8, length: 7)).ranges.map(\.location), [8, 9, 10, 11])
        XCTAssertEqual(letters(s, NSRange(location: 0, length: 2)).texts, ["a", "b"])
    }

    func testATranscodingHintKeepsTheUnitsThatFoundationJoinsToIt() {
        for text in ["ab\u{F860}ABcd", "\u{F862}ABCDE", "a\u{F861}ABC"] {
            let s = text as NSString
            XCTAssertEqual(letters(s, NSRange(location: 0, length: s.length)).ranges.map(\.location), whole(s).map(\.location), text)
        }
    }

    func testARangeGetsNoLetterFromOutside() {
        let s = "\u{10400}\u{034F}B c" as NSString
        XCTAssertEqual(letters(s, NSRange(location: 3, length: 3)).ranges, [NSRange(location: 3, length: 1), NSRange(location: 4, length: 1), NSRange(location: 5, length: 1)])
    }

    func testARangeCutsALetterThatReachesOutside() {
        func found(_ text: String, _ location: Int, _ length: Int) -> [NSRange] {
            letters(text as NSString, NSRange(location: location, length: length)).ranges
        }
        let one = { NSRange(location: $0, length: 1) }
        XCTAssertEqual(found("e\u{301}x", 1, 2), [one(1), one(2)])
        XCTAssertEqual(found("ae\u{301}", 0, 2), [one(0), one(1)])
        XCTAssertEqual(found("👍a", 1, 2), [one(1), one(2)])
        XCTAssertEqual(found("a👍", 0, 2), [one(0), one(1)])
        XCTAssertEqual(found("a\r\nb", 0, 4), [one(0), one(1), one(2), one(3)])
        XCTAssertEqual(found("a\r\nb", 2, 2), [one(2), one(3)])
    }

    func testPlainUnitsAreSingleClustersBesideEachOther() {
        for (index, unit) in plain.enumerated() {
            var row = [unichar](repeating: unit, count: 320)
            for k in 0..<160 { row[k * 2 + 1] = plain[(k * 8 + index) % plain.count] }
            let found = whole(NSString(characters: row, length: row.count))
            XCTAssertEqual(found.count, row.count, "unit \(String(unit, radix: 16))")
            XCTAssertTrue(found.allSatisfy { $0.length == 1 }, "unit \(String(unit, radix: 16))")
        }
    }

    func testClustersOfARangeAreTheClustersOfTheWholeText() {
        let hard: [[unichar]] = [
            [0x301], [0x200D], [0xFE0F], [0xD83D, 0xDC68, 0x200D, 0xD83D, 0xDC69, 0x200D, 0xD83D, 0xDC67], [0xD83C, 0xDDF7, 0xD83C, 0xDDFA], [0xD83C, 0xDDFA],
            [0xD83D, 0xDC4D, 0xD83C, 0xDFFD], [0xD83C, 0xDFFD], [0xD55C], [0x1100, 0x1161], [0x11A8], [0x600], [0x903], [0x915, 0x94D, 0x937], [0xE33], [0xE01, 0xE31],
            [0x200B], [0xAD], [0x7F], [0x85], [0x2028], [0x23, 0xFE0F, 0x20E3], [0x308], [0x0D, 0x0A], [0x0A], [0xA9], [0x203C], [0x4E2D], [0x3099], [0xD83D], [0xDC4D], [0xF860], [0xF861], [0xF862], [0xF86B], [0xF86C], [0xD801, 0xDC00], [0x34F],
        ]
        var random = Random(state: 5), checked = 0
        for round in 0..<4000 {
            var units: [unichar] = []
            for _ in 0..<(1 + random.below(14)) {
                if random.below(round % 3 == 0 ? 2 : 5) == 0 { units += hard[random.below(hard.count)] } else { units.append(plain[random.below(random.below(3) == 0 ? plain.count : 127)]) }
            }
            let s = NSString(characters: units, length: units.count)
            let all = whole(s)
            #if canImport(Darwin)
            let cuts = Array(0...s.length)
            #else
            guard zip(all, all.dropFirst()).allSatisfy({ NSMaxRange($0) == $1.location }) else { continue }
            let cuts = all.map(\.location) + [s.length]
            #endif
            for _ in 0..<5 {
                let lo = random.below(cuts.count), hi = lo + random.below(cuts.count - lo)
                let range = NSRange(location: cuts[lo], length: cuts[hi] - cuts[lo])
                let (found, texts) = letters(s, range)
                #if canImport(Darwin)
                var expected: [NSRange] = [], expectedTexts: [String] = []
                s.enumerateSubstrings(in: range, options: .byComposedCharacterSequences) { text, r, _, _ in
                    expected.append(r)
                    expectedTexts.append(text ?? "")
                }
                #else
                let expected = all.filter { $0.location >= range.location && NSMaxRange($0) <= NSMaxRange(range) }
                let expectedTexts = expected.map { s.substring(with: $0) }
                #endif
                XCTAssertEqual(found, expected, "\(units.map { String($0, radix: 16) }) \(range)")
                XCTAssertEqual(texts, expectedTexts)
                checked += 1
            }
        }
        XCTAssertGreaterThan(checked, 15000)
    }

    func testThreeThousandEditsGiveTheRecordedPairs() {
        let common = ["👍", "🔥", "😀", "🎉", "❤", "中", "한", "\n"]
        var random = Random(state: 9), hash: UInt64 = 14695981039346656037
        func mix(_ value: Int) { hash = (hash ^ UInt64(truncatingIfNeeded: value)) &* 1099511628211 }
        func text(_ parts: Int) -> String {
            (0..<parts).map { _ in
                random.below(25) == 0 ? common[random.below(common.count)] : String(utf16CodeUnits: [plain[random.below(random.below(3) == 0 ? plain.count : 127)]], count: 1)
            }.joined()
        }
        for round in 0..<3000 {
            let a = text(1 + random.below(round % 10 == 0 ? 400 : 40))
            var units = Array(a.utf16)
            for _ in 0..<(1 + random.below(4)) {
                let at = random.below(units.count + 1), inserted = Array(text(random.below(6)).utf16)
                let dropped = min(random.below(5), units.count - at)
                units.replaceSubrange(at..<(at + dropped), with: inserted)
            }
            let found = TextMorphDiff.pairs(a as NSString, NSString(characters: units, length: units.count))
            for (key, value) in found.sorted(by: { $0.key < $1.key }) {
                mix(key)
                mix(value)
            }
            mix(-1)
        }
        XCTAssertEqual(hash, 0x934d_b075_527e_a916)
    }
}
