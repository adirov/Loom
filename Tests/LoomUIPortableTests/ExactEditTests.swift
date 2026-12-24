import XCTest
@testable import LoomCore

final class ExactEditTests: XCTestCase {
    private struct Random: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 29)
        }
    }

    private struct Model: Equatable {
        var units: [UInt16]
        var marks: [Int]

        init(_ text: String, _ mark: Int) {
            units = Array(text.utf16)
            marks = units.map { _ in mark }
        }

        init(_ text: NSAttributedString) {
            units = Array(text.string.utf16)
            marks = []
            var run = NSRange()
            while NSMaxRange(run) < text.length {
                let value = text.attribute(ExactEditTests.key, at: NSMaxRange(run), effectiveRange: &run) as? Int
                marks += Array(repeating: value ?? -1, count: run.length)
            }
        }

        mutating func replace(_ range: NSRange, with text: String, _ mark: Int?) {
            let own = marks.isEmpty ? -1 : marks[range.length > 0 ? range.location : max(0, range.location - 1)]
            units.replaceSubrange(range.location..<NSMaxRange(range), with: Array(text.utf16))
            marks.replaceSubrange(range.location..<NSMaxRange(range), with: text.utf16.map { _ in mark ?? own })
        }

        var text: String { String(decoding: units, as: UTF16.self) }
    }

    private static let key = NSAttributedString.Key("mark")

    private func marked(_ text: String, _ mark: Int) -> NSMutableAttributedString {
        NSMutableAttributedString(string: text, attributes: [Self.key: NSNumber(value: mark)])
    }

    private func check(_ text: String, _ location: Int, _ length: Int, _ replacement: String, _ expected: [UInt16], line: UInt = #line) {
        let range = NSRange(location: location, length: length), want = String(decoding: expected, as: UTF16.self)
        for edit in [{ $0.replaceExactly(in: range, with: replacement) }, { $0.replaceWholeLetters(around: range, with: replacement) }] as [(NSMutableString) -> Void] {
            let edited = NSMutableString(string: text)
            edit(edited)
            XCTAssertEqual(edited.length, expected.count, line: line)
            XCTAssertEqual(String(decoding: Array((edited as String).utf16), as: UTF16.self), want, line: line)
        }
        for mark in [nil, 2] as [Int?] {
            for exact in [true, false] {
                let edited = marked(text, 1)
                switch (mark, exact) {
                case let (mark?, true): edited.replaceExactly(in: range, with: marked(replacement, mark))
                case let (mark?, false): edited.replaceWholeLetters(around: range, with: marked(replacement, mark))
                case (nil, true): edited.replaceExactly(in: range, with: replacement)
                case (nil, false): edited.replaceWholeLetters(around: range, with: replacement)
                }
                var model = Model(text, 1)
                model.replace(range, with: replacement, mark)
                XCTAssertEqual(edited.length, expected.count, line: line)
                XCTAssertEqual(String(decoding: Array(edited.string.utf16), as: UTF16.self), want, line: line)
                XCTAssertEqual(Model(edited).marks, model.marks, line: line)
            }
        }
    }

    func testAnEditInsideALetterChangesOnlyItsRange() {
        check("e\u{301}x", 1, 1, "", [0x65, 0x78])
        check("e\u{301}x", 0, 1, "", [0x301, 0x78])
        check("e\u{301}x", 1, 0, "a", [0x65, 0x61, 0x301, 0x78])
        check(" \u{301}x", 0, 1, "", [0x301, 0x78])
        check("\r\nx", 0, 1, "", [0x0A, 0x78])
        check("ex", 1, 0, "\u{301}", [0x65, 0x301, 0x78])
        check("a\r\nb", 1, 1, "", [0x61, 0x0A, 0x62])
        check("a\r\nb", 2, 1, "", [0x61, 0x0D, 0x62])
        check("👍🏽x", 2, 2, "", [0xD83D, 0xDC4D, 0x78])
        check("🇫🇷x", 2, 2, "", [0xD83C, 0xDDEB, 0x78])
        check("👨‍👩‍👧x", 3, 3, "", [0xD83D, 0xDC68, 0x200D, 0xD83D, 0xDC67, 0x78])
        check("👨‍👩‍👧x", 2, 5, "e", [0xD83D, 0xDC68, 0x65, 0xDC67, 0x78])
    }

    func testHalvesOfTwoPairsJoinAndASingleHalfKeepsItsLength() {
        check("👍👎x", 1, 2, "", [0xD83D, 0xDC4E, 0x78])
        check("👍x", 1, 1, "", [0xD83D, 0x78])
        check("👍x", 1, 0, "ab", [0xD83D, 0x61, 0x62, 0xDC4D, 0x78])
    }

    func testEditsAtTheEndsAndOfNothing() {
        check("", 0, 0, "e\u{301}", [0x65, 0x301])
        check("e\u{301}", 2, 0, "\u{302}", [0x65, 0x301, 0x302])
        check("e\u{301}", 0, 2, "", [])
        check("e\u{301}", 1, 0, "", [0x65, 0x301])
    }

    func testRandomEditsMatchAnArrayOfUnits() {
        let words = ["The", "👍🏽", "👨‍👩‍👧", "🇫🇷", "🇫", "❤️", "مرحبا", "e\u{301}te\u{301}", "\u{301}", "\u{200D}", "\u{FE0F}", "🏽", "한국어", "\u{1112}\u{1161}\u{11AB}", "नमस्ते", "a\r\n", "\n", ""]
        for whole in [false, true] {
            for seed in 1...40 {
                var random = Random(state: UInt64(seed) &* 7919)
                let start = words.shuffled(using: &random).joined(), text = NSMutableString(string: start), styled = marked(start, 0)
                var model = Model(start, 0)
                for step in 1...60 {
                    var cuts = [Int](), at = 0
                    for scalar in model.text.unicodeScalars {
                        cuts.append(at)
                        at += scalar.utf16.count
                    }
                    cuts.append(at)
                    let from = Int.random(in: 0..<cuts.count, using: &random), to = min(cuts.count - 1, from + Int.random(in: 0...3, using: &random))
                    let range = NSRange(location: cuts[from], length: cuts[to] - cuts[from]), word = words.randomElement(using: &random) ?? "", plain = step % 3 == 0
                    model.replace(range, with: word, plain ? nil : step)
                    if whole {
                        text.replaceWholeLetters(around: range, with: word)
                        if plain { styled.replaceWholeLetters(around: range, with: word) } else { styled.replaceWholeLetters(around: range, with: marked(word, step)) }
                    } else {
                        text.replaceExactly(in: range, with: word)
                        if plain { styled.replaceExactly(in: range, with: word) } else { styled.replaceExactly(in: range, with: marked(word, step)) }
                    }
                    XCTAssertEqual(Array((text as String).utf16), model.units, "seed \(seed) step \(step)")
                    XCTAssertEqual(Model(styled), model, "seed \(seed) step \(step)")
                }
            }
        }
    }
}
