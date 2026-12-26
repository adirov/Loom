import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class EditorWordsWithoutSpacesTests: XCTestCase {
    private func layout(_ text: String) -> TextEditorTypesetterLayout { TextEditorTypesetterLayout(TextEditorSample.plain(text) { _ in }, width: 200) }

    func testWordsInSeveralParagraphs() {
        let laid = layout("我们周末去\n\nพรุ่งนี้เรา\nok 公园散步。")
        XCTAssertEqual([0, 3, 4].map(laid.word(at:)), [NSRange(location: 0, length: 2), NSRange(location: 2, length: 2), NSRange(location: 4, length: 1)])
        XCTAssertEqual([9, 12, 16].map(laid.word(at:)), [NSRange(location: 7, length: 5), NSRange(location: 12, length: 3), NSRange(location: 15, length: 3)])
        XCTAssertEqual(laid.word(at: 24), NSRange(location: 24, length: 2))

        var forward = [0], backward = [27]
        laid.system = .linux
        while let last = forward.last, last < 27, forward.count < 30 { forward.append(laid.nextWord(from: last, forward: true)) }
        while let last = backward.last, last > 0, backward.count < 30 { backward.append(laid.nextWord(from: last, forward: false)) }
        XCTAssertEqual(forward, [0, 2, 4, 5, 12, 15, 18, 21, 24, 26, 27])
        XCTAssertEqual(backward, [27, 24, 22, 19, 15, 12, 7, 4, 2, 0])
    }

    #if LOOM_PORTABLE
    private func word(_ text: String, _ index: Int) -> String { (text as NSString).substring(with: LoomCoreTextBackend.wordRange(text, at: index)) }

    func testADoubleClickOnATextTakesOneWord() {
        XCTAssertEqual(word("one\n我们周末去", 7), "周末")
        XCTAssertEqual(word("พรุ่งนี้เรา", 6), "นี้")
        XCTAssertEqual(word("don't今天 ok", 3), "don't")
        XCTAssertEqual(word("don't今天 ok", 6), "今天")
        XCTAssertEqual(word("𠮷野家", 1), "𠮷")
        XCTAssertEqual(word("今天，。明天", 2), "，")
        XCTAssertEqual(word("今天  明天", 3), "  ")
        XCTAssertEqual(word("今天\n明天", 2), "\n")
        XCTAssertEqual(word("今天.明天", 2), ".")
        XCTAssertEqual(word("한국어를 배워요", 2), "한국어를")
        XCTAssertEqual(word("می\u{200c}خواهم", 1), "می\u{200c}خواهم")
        XCTAssertEqual(word("ok👍今天", 3), "👍")
        XCTAssertEqual(LoomCoreTextBackend.wordRange("a\t\u{301}b", at: 1), ("a\t\u{301}b" as NSString).rangeOfComposedCharacterSequence(at: 1))
    }

    func testADoubleClickInsideALetterTakesItsWholeWord() {
        XCTAssertEqual([0, 1, 2].map { word("น้ำ", $0) }, ["น้ำ", "น้ำ", "น้ำ"])
        XCTAssertEqual(word("ok น้ำ", 5), "น้ำ")
        XCTAssertEqual([0, 1, 2, 3, 4].map { word("ทำน้ำ", $0) }, ["ทำ", "ทำ", "น้ำ", "น้ำ", "น้ำ"])
        XCTAssertEqual([0, 1].map { word("ນຳ", $0) }, ["ນຳ", "ນຳ"])
    }
    #endif
}
