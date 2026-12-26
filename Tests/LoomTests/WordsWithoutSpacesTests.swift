import LoomCore
import XCTest

final class WordsWithoutSpacesTests: XCTestCase {
    private struct Seeded: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 29)
        }
    }

    private static let sentences: [[String]] = [
        ["我们", "周末", "去", "公园", "散步"],
        ["我們", "週末", "去", "公園", "散步"],
        ["漢字", "を", "読む"],
        ["พรุ่ง", "นี้", "เรา", "ไป", "ทะเล"],
        ["ថ្ងៃនេះ", "អាកាសធាតុ", "ល្អ"],
        ["ມື້ນີ້", "ອາກາດ", "ດີ"],
        ["ဒီ", "နေ့"],
        ["iPhone", "手机", "壳"],
        ["iPhone", "ケース"],
        ["今天", "_", "明天"],
        ["第", "3", "章"],
        ["don't", "今天"],
        ["𠮷", "野家"],
        ["ｶﾀｶﾅ", "で", "書く"],
        ["これ", "は", "すし"],
        ["㐂", "㐅"],
        ["𠀋", "𠮷"],
        ["\u{F900}", "\u{F901}"],
    ]

    private static let plain = ["a", "word", "Don't", "3.14", "1,200", "_", "-", " ", "  ", "\n", "\r\n", "\t", ".", "//", "@", "é", "e\u{301}", "\u{301}", "Привет", "ё", "שלום", "צה\"ל", "مرحبا", "\u{200d}", "\u{200f}",
                                "👍🏽", "👨‍👩‍👧", "🇫🇷", "❤️", "한국어", "안녕", "नमस्ते", "“", "$", "\u{ad}", "\u{2019}", "½", "\u{FFFC}", "・", "฿", "๑๒"]
    private static let wide = ["今天", "天气很好", "。", "，", "「", "」", "𠮷", "日本語", "を", "カタカナ", "ー", "ｶﾅ", "สวัสดี", "น้ำ", "์", "๑๒", "မြန်မာ", "ខ្មែរ", "ລາວ", "々", "・"]

    private func forward(_ text: String, on system: LoomSystem = .linux) -> [String] {
        let edit = LoomTextEdit(text, multiline: true)
        var at = 0, steps: [String] = []
        while at < edit.length {
            let next = edit.dictionaryWord(from: at, forward: true, on: system)
            guard next > at else { return steps + ["stuck"] }
            steps.append(edit[at..<next])
            at = next
        }
        return steps
    }

    private func backward(_ text: String) -> [String] {
        let edit = LoomTextEdit(text, multiline: true)
        var at = edit.length, steps: [String] = []
        while at > 0 {
            let next = edit.dictionaryWord(from: at, forward: false)
            guard next < at else { return ["stuck"] + steps }
            steps.insert(edit[next..<at], at: 0)
            at = next
        }
        return steps
    }

    private func clicked(_ text: String) -> [String] {
        let edit = LoomTextEdit(text, multiline: true)
        var at = 0, words: [String] = []
        while at < edit.length {
            let word = edit.dictionaryWord(at: at)
            words.append(edit[word])
            at = max(at + 1, word.upperBound)
        }
        return words
    }

    func testEachWordIsAStepAndAClick() {
        for words in Self.sentences {
            let text = words.joined()
            for system in [LoomSystem.mac, .linux, .windows] { XCTAssertEqual(forward(text, on: system), words) }
            XCTAssertEqual(backward(text), words)
            XCTAssertEqual(clicked(text), words)
        }
    }

    func testMarksBelongToTheStepBesideThem() {
        let text = "她说「明天见」，然后走了。"
        XCTAssertEqual(forward(text), ["她", "说", "「明天", "见", "」，然后", "走了", "。"])
        XCTAssertEqual(backward(text), ["她", "说「", "明天", "见」，", "然后", "走了。"])
        XCTAssertEqual(clicked(text), ["她", "说", "「", "明天", "见", "」，", "然后", "走了", "。"])
        XCTAssertEqual(forward("今天.明天"), ["今天", ".明天"])
        XCTAssertEqual(backward("今天.明天"), ["今天.", "明天"])
    }

    func testOnWindowsAStepForwardEndsWhereTheNextWordStarts() {
        let steps: KeyValuePairs = [
            "one two  three": ["one ", "two  ", "three"], "  one\tx  ": ["  ", "one\t", "x  "], "one, (two)": ["one", ", ", "(", "two", ")"], "wait... a.b": ["wait", "... ", "a.b"],
            "one \n\n two\r\n": ["one ", "\n", "\n", " ", "two", "\r\n"], "ok 👍👍 \u{FFFC} yes": ["ok ", "👍👍 ", "\u{FFFC} ", "yes"], "one שלום עולם": ["one ", "שלום ", "עולם"],
            "今天 明天散步。 ok": ["今天 ", "明天", "散步", "。 ", "ok"], "พรุ่งนี้ ok": ["พรุ่ง", "นี้ ", "ok"], "don't e\u{301}t": ["don't ", "e\u{301}t"],
        ]
        for (text, words) in steps { XCTAssertEqual(forward(text, on: .windows), words) }
        XCTAssertEqual(forward("one two  three"), ["one", " two", "  three"])
        let edit = LoomTextEdit("one   two")
        XCTAssertEqual([1, 3, 4, 7, 9].map { edit.dictionaryWord(from: $0, forward: true, on: .windows) }, [6, 6, 6, 9, 9])
    }

    func testOtherWordsStayWholeNextToChinese() {
        XCTAssertEqual(forward("שלום 你好 צה\"ל"), ["שלום", " 你好", " צה\"ל"])
        XCTAssertEqual(backward("مرحبا 今天散步"), ["مرحبا ", "今天", "散步"])
        XCTAssertEqual(forward("x² 今天"), ["x²", " 今天"])
        XCTAssertEqual(backward("今天 x²"), ["今天 ", "x²"])
    }

    func testACaretInsideAWordOrALetterMovesToTheEndOfThatWord() {
        let chinese = LoomTextEdit("我们周末去")
        XCTAssertEqual([0, 1, 2, 3, 4, 5].map { chinese.dictionaryWord(from: $0, forward: true) }, [2, 2, 4, 4, 5, 5])
        XCTAssertEqual([0, 1, 2, 3, 4, 5].map { chinese.dictionaryWord(from: $0, forward: false) }, [0, 0, 0, 2, 2, 4])
        XCTAssertEqual([0, 1, 2, 3, 4, 5].map(chinese.dictionaryWord(at:)), [0..<2, 0..<2, 2..<4, 2..<4, 4..<5, 4..<5])
        let pair = LoomTextEdit("𠮷野家")
        XCTAssertEqual([0, 1].map(pair.dictionaryWord(at:)), [0..<2, 0..<2])
        XCTAssertEqual([0, 1, 2].map { pair.dictionaryWord(from: $0, forward: true) }, [2, 2, 4])
        XCTAssertEqual(LoomTextEdit("天\u{E33}").dictionaryWord(at: 0), 0..<2)
        let marked = LoomTextEdit("พรุ่งนี้เรา")
        XCTAssertEqual([0, 3, 4].map(marked.dictionaryWord(at:)), [0..<5, 0..<5, 0..<5])
        XCTAssertEqual([5, 6, 7].map(marked.dictionaryWord(at:)), [5..<8, 5..<8, 5..<8])
    }

    func testALineBreakAndTheEndKeepTheRulesOfOtherTexts() {
        let edit = LoomTextEdit("今天\n明天", multiline: true)
        XCTAssertEqual([2, 5, 99].map(edit.dictionaryWord(at:)), [0..<2, 3..<5, 3..<5])
        XCTAssertEqual(LoomTextEdit("").dictionaryWord(at: 0), 0..<0)
        XCTAssertEqual(LoomTextEdit("").dictionaryWord(from: 0, forward: true), 0)
        XCTAssertEqual(LoomTextEdit("\n今天", multiline: true).dictionaryWord(at: 0), 0..<0)
    }

    func testOtherTextsKeepTheirWords() {
        var random = Seeded(state: 11)
        for _ in 0..<1_000 {
            let text = (0..<Int.random(in: 1...12, using: &random)).map { _ in Self.plain.randomElement(using: &random) ?? "" }.joined()
            let edit = LoomTextEdit(text, multiline: true)
            for at in 0...edit.length {
                XCTAssertEqual(edit.dictionaryWord(at: at), edit.word(at: at), text)
                for forward in [true, false] { XCTAssertEqual(edit.dictionaryWord(from: at, forward: forward, on: .linux), edit.word(from: at, forward: forward), text) }
            }
        }
    }

    func testMixedTextsAreCutBetweenLettersAndNeverStandStill() {
        var random = Seeded(state: 23)
        for _ in 0..<1_000 {
            let text = (0..<Int.random(in: 1...12, using: &random)).map { _ in (Self.plain + Self.wide + Self.wide).randomElement(using: &random) ?? "" }.joined()
            let edit = LoomTextEdit(text, multiline: true)
            for at in 0...edit.length {
                let run = edit.word(at: at), word = edit.dictionaryWord(at: at)
                let next = edit.dictionaryWord(from: at, forward: true, on: .linux), last = edit.dictionaryWord(from: at, forward: false)
                XCTAssertEqual(word.isEmpty, run.isEmpty, text)
                XCTAssertTrue(run.lowerBound <= word.lowerBound && word.upperBound <= run.upperBound, text)
                XCTAssertEqual(word.contains(at), run.contains(at), text)
                XCTAssertTrue(at == edit.length ? next == at : at < next && next <= edit.word(from: at, forward: true), text)
                XCTAssertTrue(at == 0 ? last == 0 : last < at && last >= edit.word(from: at, forward: false), text)
                for edge in [word.lowerBound, word.upperBound, next, last] where edge < edit.length && edge != at { XCTAssertEqual(edit.character(at: edge), edge, text) }
            }
        }
    }

    func testALongTextIsCutLikeAShortOne() {
        let edit = LoomTextEdit(String(repeating: "我们周末去公园散步", count: 400))
        XCTAssertEqual(edit.length, 3_600)
        XCTAssertEqual(edit[edit.dictionaryWord(at: 1_803)], "周末")
        XCTAssertEqual(edit.dictionaryWord(from: 1_800, forward: true), 1_802)
        XCTAssertEqual(edit.dictionaryWord(from: 3_600, forward: false), 3_598)
    }

    func testADoubleClickTakesAWordOrAllSpaces() {
        let edit = LoomTextEdit("don't  公园散步，。")
        XCTAssertEqual([2, 5, 6, 8, 9].map(edit.doubleClicked(at:)), [0..<5, 5..<7, 5..<7, 7..<9, 9..<11])
        XCTAssertEqual([11, 12, 13].map(edit.doubleClicked(at:)), [nil, nil, nil])
        XCTAssertNil(LoomTextEdit("今天\n", multiline: true).doubleClicked(at: 2))
    }
}
