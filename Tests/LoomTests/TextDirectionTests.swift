@testable import LoomCompiler
@testable import LoomCore
import XCTest

final class TextDirectionTests: XCTestCase {
    private func rightToLeft(_ text: String) throws -> Bool? {
        let document = try LoomCompiler.compile("import text\nstate label = \"\"\nVStack { Text(label).id(\"label\").disabled(text.rightToLeft(label)) }", libraries: .standard)
        let runtime = LoomTestPage(document: document, initialState: ["label": .string(text)], libraries: .standard, trust: .app)
        var found: Bool?
        runtime.root.forEachDescendant { if $0.style.id == "label" { found = $0.style.disabled } }
        return found
    }

    func testLabelsOfOneScriptHaveItsDirection() throws {
        for text in ["\u{05E2}\u{05D5}\u{05D3}", "\u{0627}\u{0644}\u{0645}\u{0632}\u{064A}\u{062F}", "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}", "\u{0710}\u{0712}", "\u{10D00}\u{10D01}"] {
            XCTAssertEqual(try rightToLeft(text), true, text)
        }
        for text in ["", "more", "\u{0435}\u{0449}\u{0451}", "\u{66F4}\u{591A}", "\u{0E40}\u{0E1E}\u{0E34}\u{0E48}\u{0E21}", "12:45", "...", "\u{1F600}"] {
            XCTAssertEqual(try rightToLeft(text), false, text)
        }
    }

    func testDigitsAndPunctuationBeforeTheFirstWordAreSkipped() throws {
        XCTAssertEqual(try rightToLeft("12 \u{05E2}\u{05D5}\u{05D3}"), true)
        XCTAssertEqual(try rightToLeft("(\u{0627}\u{0644}\u{0645}\u{0632}\u{064A}\u{062F})"), true)
        XCTAssertEqual(try rightToLeft("12 more"), false)
    }

    func testOnlyTheLastAllowedLineCountsRunsAfterItsFirst() {
        for (limit, expected) in [(nil, [false, false]), (1, [true, false]), (2, [false, true]), (3, [false, false])] as [(Int?, [Bool])] {
            XCTAssertEqual((0..<2).map { LoomTextDirection.isRightToLeftLine($0, lineLimit: limit, starts: false, contains: true) }, expected)
        }
        XCTAssertTrue(LoomTextDirection.isRightToLeftLine(0, lineLimit: nil, starts: true, contains: true))
    }

    func testEditingParagraphsUseTheOriginalUTF8OffsetsAcrossHardBreaks() {
        for separator in ["\n", "\r\n", "\r", "\u{0B}", "\u{0C}", "\u{85}", "\u{2028}", "\u{2029}"] {
            let first = "A🧭", hebrew = "שלום", neutral = "...", last = "English"
            let text = [first, hebrew, neutral, last, ""].joined(separator: separator)
            let second = first.utf8.count + separator.utf8.count
            let third = second + hebrew.utf8.count + separator.utf8.count
            let fourth = third + neutral.utf8.count + separator.utf8.count
            let starts = [0, second, second + "ש".utf8.count, third, fourth, text.utf8.count]
            XCTAssertEqual(LoomTextDirection.lines(text, starts: starts), [false, true, true, true, false, false], separator.debugDescription)
        }
    }

    func testEditingParagraphsWithoutRightToLeftLettersStayLeftToRight() {
        let paragraphs = ["one", "два", "👨‍👩‍👧 🇩🇪", "\u{1100}\u{1161}\u{11A8}", "e\u{301}", "\u{200E}12"], text = paragraphs.joined(separator: "\r\n")
        XCTAssertEqual(LoomTextDirection.lines(text, starts: Array(0...text.utf8.count)), Array(repeating: false, count: text.utf8.count + 1))
        for line in ["שלום", "م", "\u{200F}12", "\u{061C}12"] {
            XCTAssertEqual(LoomTextDirection.lines(text + "\r\n" + line, starts: [0, text.utf8.count + 2]), [false, true], line.debugDescription)
        }
    }

    func testRightToLeftIsFoundInLettersAndMarks() {
        for text in ["one ש", "12 م", "\u{05B0}", "a\u{200F}", "a\u{061C}", "\u{10900}"] { XCTAssertTrue(LoomTextDirection.containsRightToLeft(text), text.debugDescription) }
        for text in ["", "one", "два", "👨‍👩‍👧 🇩🇪", "\u{1100}\u{1161}\u{11A8}", "e\u{301}", "\u{200E}12", "漢\r\n"] { XCTAssertFalse(LoomTextDirection.containsRightToLeft(text), text.debugDescription) }
    }

    func testTheFirstLetterOrMarkDecides() {
        XCTAssertTrue(LoomTextDirection.isRightToLeft("\u{05D0} more"))
        XCTAssertFalse(LoomTextDirection.isRightToLeft("more \u{05D0}"))
        XCTAssertTrue(LoomTextDirection.isRightToLeft("\u{200F}more"))
        XCTAssertFalse(LoomTextDirection.isRightToLeft("\u{200E}\u{05D0}"))
        XCTAssertFalse(LoomTextDirection.isRightToLeft("\u{0661}\u{0662} more"))
        XCTAssertFalse(LoomTextDirection.isRightToLeft("\u{2067}\u{05D0}\u{2069} more"))
        XCTAssertTrue(LoomTextDirection.isRightToLeft("\u{2066}one \u{2068}two\u{2069}\u{2069} \u{05D0}"))
        XCTAssertFalse(LoomTextDirection.isRightToLeft("1 \u{2067}\u{05D0} more"))
        XCTAssertTrue(LoomTextDirection.isRightToLeft("\u{2069}\u{05D0}"))
    }

    func testTextPastTheLimitIsLeftToRight() throws {
        XCTAssertEqual(try rightToLeft(String(repeating: "\u{05D0}", count: 4096)), true)
        XCTAssertEqual(try rightToLeft(String(repeating: "\u{05D0}", count: 4097)), false)
    }
}
