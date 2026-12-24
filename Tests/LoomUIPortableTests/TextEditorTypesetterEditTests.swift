import LoomCore
import XCTest
@testable import LoomUI

final class TextEditorTypesetterEditTests: XCTestCase {
    private typealias Sample = TextEditorSample

    private func check(_ laid: TextEditorTypesetterLayout, padding: CGFloat, _ note: String) {
        let fresh = TextEditorTypesetterLayout(NSAttributedString(attributedString: laid.text), width: laid.width, padding: padding)
        let lines = laid.lines, expected = fresh.lines
        XCTAssertEqual(lines.map(\.range), expected.map(\.range), note)
        XCTAssertEqual(lines.map(\.rect), expected.map(\.rect), note)
        XCTAssertEqual(lines.map(\.used), expected.map(\.used), note)
        XCTAssertEqual(laid.used, fresh.used, note)
        XCTAssertEqual(laid.lastEmptyLine, fresh.lastEmptyLine, note)
        XCTAssertEqual(lines.reduce(0) { $0 + $1.range.length }, laid.text.length, note)
        for index in stride(from: 0, to: laid.text.length, by: 7) { XCTAssertEqual(laid.glyphOrigin(at: index), fresh.glyphOrigin(at: index), note) }
    }

    func testAnEditedLayoutEqualsAFreshOne() {
        for seed in 0..<16 {
            var random = Sample.Random(state: UInt64(seed + 1) &* 7919)
            let padding: CGFloat = seed % 2 == 0 ? 0 : 5
            let laid = TextEditorTypesetterLayout(Sample.random(&random, words: 40), width: [40, 120, 300][seed % 3], padding: padding)
            for step in 0..<12 {
                let start = Int.random(in: 0...laid.text.length, using: &random), length = Int.random(in: 0...min(9, laid.text.length - start), using: &random)
                laid.replace(NSRange(location: start, length: length), with: step % 3 == 0 ? NSAttributedString(string: "") : Sample.random(&random, words: step % 4))
                if step % 2 == 0 { laid.alignParagraphs(around: NSRange(location: start, length: 0), interfaceRightToLeft: false) }
                if step % 3 != 1 { check(laid, padding: padding, "seed \(seed) step \(step)") }
            }
        }
    }

    func testALongParagraphKeepsItsUntouchedLines() {
        for seed in 0..<3 {
            var random = Sample.Random(state: UInt64(seed + 1) &* 104_729)
            let laid = TextEditorTypesetterLayout(Sample.random(&random, words: 450, breaks: false), width: 240)
            for step in 0..<12 {
                _ = laid.used
                let start = Int.random(in: 0..<laid.text.length, using: &random)
                laid.replace(NSRange(location: start, length: step % 3 == 0 ? min(2, laid.text.length - start) : 0), with: Sample.random(&random, words: step % 3, breaks: false))
                if step % 2 == 1 { check(laid, padding: 0, "seed \(seed) step \(step)") }
            }
        }
    }

    func testCarriageReturnsJoinAndSplitAroundEdits() {
        let laid = TextEditorTypesetterLayout(Sample.plain("a\rb"), width: 200)
        laid.replace(NSRange(location: 2, length: 0), with: Sample.plain("\n"))
        XCTAssertEqual(laid.pieces, ["a\r\n", "b"])
        laid.replace(NSRange(location: 2, length: 0), with: Sample.plain("x"))
        XCTAssertEqual(laid.pieces, ["a\r", "x\n", "b"])
        laid.replace(NSRange(location: 2, length: 1), with: NSAttributedString(string: ""))
        XCTAssertEqual(laid.pieces, ["a\r\n", "b"])
        laid.replace(NSRange(location: 2, length: 1), with: NSAttributedString(string: ""))
        XCTAssertEqual(laid.pieces, ["a\r", "b"])
        laid.setText(NSAttributedString(string: ""))
        XCTAssertEqual(laid.pieces, [])
    }

    func testAnEditInsideALetterKeepsTheRestOfIt() {
        for (text, location, length, left) in [("e\u{301}x", 1, 1, "ex"), ("👍🏽x", 2, 2, "👍x"), ("🇫🇷x", 2, 2, "🇫x"), ("👨‍👩‍👧x", 3, 3, "👨‍👧x")] {
            let laid = TextEditorTypesetterLayout(Sample.joined(Sample.plain(text), Sample.plain("\nb", size: 20)), width: 200)
            laid.replace(NSRange(location: location, length: length), with: NSAttributedString(string: ""))
            XCTAssertEqual(Array(laid.text.string.utf16), Array((left + "\nb").utf16))
            check(laid, padding: 0, text)
            laid.replace(NSRange(location: 1, length: 0), with: Sample.plain("a", size: 30))
            XCTAssertEqual(LoomFont.attribute(laid.text.attribute(.font, at: 1, effectiveRange: nil))?.pointSize, 30)
            check(laid, padding: 0, text)
        }
    }

    func testLetterSpacingOfAnyNumberIsLaidOut() {
        let text = NSMutableAttributedString(string: "aaaa", attributes: [.font: LoomFont.systemFont(ofSize: 13)]), plain = TextEditorTypesetterLayout(text, width: 200).used.width
        text.addAttribute(.kern, value: CGFloat(2), range: NSRange(location: 0, length: 4))
        XCTAssertEqual(TextEditorTypesetterLayout(text, width: 200).used.width, plain + 8, accuracy: 0.01)
    }

    func testEveryChangeIsReportedAfterTheText() {
        let laid = TextEditorTypesetterLayout(width: 200)
        var edits: [String] = []
        laid.onEdit = { [unowned laid] range, delta, characters, attributes in
            edits.append("\(range.location)+\(range.length) \(delta) \(characters) \(attributes) \(laid.text.length)")
        }
        laid.setText(Sample.plain("abc"))
        laid.replace(NSRange(location: 1, length: 2), with: Sample.plain("שלום\n"))
        laid.replace(NSRange(location: 0, length: 1), with: NSAttributedString(string: ""))
        XCTAssertEqual(edits, ["0+3 3 true true 3", "1+5 3 true true 6", "0+0 -1 true true 5"])
        edits = []
        laid.alignParagraphs(around: NSRange(location: 0, length: 0), interfaceRightToLeft: false)
        laid.alignParagraphs(around: NSRange(location: 0, length: 0), interfaceRightToLeft: false)
        XCTAssertEqual(edits, ["0+5 0 false true 5"])
        XCTAssertEqual(laid.trailingX(at: 0), 200, accuracy: 0.01)
        laid.setText(Sample.plain("abc\n"))
        laid.alignParagraphs(around: NSRange(location: 0, length: 0), interfaceRightToLeft: true)
        edits = []
        laid.alignParagraphs(around: NSRange(location: 4, length: 0), interfaceRightToLeft: false)
        XCTAssertEqual(edits, [])
    }

    func testFlagsMoveWithTheText() {
        for (range, text, expected) in [(5..<5, "XY", "..###..###...."), (2..<2, "XY", "....######...."), (8..<8, "XY", "..######......"), (4..<6, "XYZ", "..##...##...."),
                                        (4..<6, "", "..####...."), (0..<4, "Q", ".####...."), (1..<9, "XYZ", ".......")] {
            let laid = TextEditorTypesetterLayout(Sample.plain("abcdefghijkl"), width: 200)
            laid.flag(NSRange(location: 2, length: 6), .spelling)
            laid.replace(NSRange(location: range.lowerBound, length: range.count), with: Sample.plain(text))
            XCTAssertEqual((0..<laid.text.length).map { laid.flagState(at: $0) == nil ? "." : "#" }.joined(), expected)
        }
    }

    func testFlagsJoinSplitAndClear() {
        let laid = TextEditorTypesetterLayout(Sample.plain("abcdefgh"), width: 200)
        laid.flag(NSRange(location: 0, length: 2), .spelling)
        laid.flag(NSRange(location: 4, length: 2), .grammar)
        laid.flag(NSRange(location: 2, length: 2), .spelling)
        XCTAssertEqual(laid.flags().map(\.range), [NSRange(location: 0, length: 4), NSRange(location: 4, length: 2)])
        XCTAssertEqual(laid.flagState(at: 5)?.state, LoomTextCheckingSession.Mark.grammar.rawValue)
        laid.clearFlags(in: NSRange(location: 1, length: 4))
        XCTAssertEqual(laid.flags().map(\.range), [NSRange(location: 0, length: 1), NSRange(location: 5, length: 1)])
    }

    func testMarkedTextIsUnderlinedInTheVisibleLines() throws {
        let laid = TextEditorTypesetterLayout(Sample.plain("abc\ndef\nghi"), width: 200), rects = laid.lines.map(\.rect)
        laid.underline(NSRange(location: 1, length: 4), .marked)
        laid.underline(NSRange(location: 5, length: 1), .clause)
        let drawn = try XCTUnwrap(laid.drawing(in: rects[1].insetBy(dx: 0, dy: 1), scale: 2))
        XCTAssertEqual(drawn.lines.count, 1)
        XCTAssertEqual(drawn.origins, [CGPoint(x: 0, y: rects[1].minY + laid.glyphOrigin(at: 4).y)])
        XCTAssertEqual(drawn.fills.map(\.rect.minX), [0, laid.glyphOrigin(at: 5).x])
        XCTAssertGreaterThan(drawn.fills[1].rect.height, drawn.fills[0].rect.height)
        XCTAssertEqual(laid.drawing(in: CGRect(origin: .zero, size: laid.used.size), scale: 2)?.fills.count, 3)
        laid.clearUnderlines()
        XCTAssertEqual(laid.drawing(in: rects[1], scale: 2)?.fills.count, 0)
        XCTAssertNil(laid.drawing(in: CGRect(x: 0, y: 900, width: 10, height: 10), scale: 2))
    }
}
