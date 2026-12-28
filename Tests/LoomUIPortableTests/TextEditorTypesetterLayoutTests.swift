import LoomCore
import XCTest
@testable import LoomUI

final class TextEditorTypesetterLayoutTests: XCTestCase {
    private typealias Sample = TextEditorSample

    private func layout(_ text: String, width: CGFloat = 200, padding: CGFloat = 0, _ change: (inout TextEditorParagraphStyle) -> Void = { _ in }) -> TextEditorTypesetterLayout {
        TextEditorTypesetterLayout(Sample.plain(text, change), width: width, padding: padding)
    }

    private func width(_ text: String) -> CGFloat { layout(text, width: 0).used.width }

    func testWordsWrapAndTheirSpacesHang() {
        let laid = layout("aaa bbb   ccc", width: width("aaa bbb") + 1)
        XCTAssertEqual(laid.pieces, ["aaa bbb   ", "ccc"])
        XCTAssertEqual(laid.lines[0].used.maxX, laid.width)
        XCTAssertEqual(laid.lines[1].rect.minY, laid.lines[0].rect.maxY)
        XCTAssertEqual(laid.trailingX(at: 9), laid.width)
        XCTAssertEqual(laid.line(at: 10).range, NSRange(location: 10, length: 3))
    }

    func testEveryLineBreakEndsALineAndTheLastOneOpensAnEmptyLine() {
        let laid = layout("a\r\nb\n\nc\u{2028}d\n")
        XCTAssertEqual(laid.pieces, ["a\r\n", "b\n", "\n", "c\u{2028}", "d\n"])
        XCTAssertEqual(laid.lastEmptyLine, CGRect(x: 0, y: laid.lines[4].rect.maxY, width: 200, height: laid.lines[2].rect.height))
        XCTAssertEqual(laid.used.maxY, laid.lastEmptyLine.maxY)
        XCTAssertEqual(layout("a").lastEmptyLine.height, 0)
    }

    func testAnEmptyTextHasOneEmptyLine() {
        let laid = TextEditorTypesetterLayout(width: 80, padding: 5)
        XCTAssertGreaterThan(laid.lastEmptyLine.height, 0)
        XCTAssertEqual(laid.lastEmptyLine.width, 80)
        XCTAssertEqual(laid.used, CGRect(x: 0, y: 0, width: 10, height: laid.lastEmptyLine.height))
        XCTAssertEqual(laid.segments(of: NSRange(location: 0, length: 0)).count, 0)
        XCTAssertEqual(laid.hit(CGPoint(x: 9, y: 9)).character, 0)
    }

    func testANewlineReachesTheRightEdgeAndSegmentsFollowLines() {
        let laid = layout("ab\ncd", width: 100, padding: 5)
        let segments = laid.segments(of: NSRange(location: 1, length: 3))
        XCTAssertEqual(segments.map(\.range), [NSRange(location: 1, length: 2), NSRange(location: 3, length: 1)])
        XCTAssertEqual(segments.map(\.continues), [true, false])
        XCTAssertEqual(segments[0].bounds.maxX, 95)
        XCTAssertEqual(segments[0].bounds.minX, laid.trailingX(at: 0), accuracy: 0.01)
        XCTAssertEqual(segments[1].bounds.minX, 5)
        XCTAssertEqual(laid.glyphOrigin(at: 3), CGPoint(x: 5, y: laid.glyphOrigin(at: 1).y))
        XCTAssertEqual(laid.lines[0].used.maxX, laid.trailingX(at: 1) + 5, accuracy: 0.01)
    }

    func testAlignmentPlacesTheInkOfALine() {
        let ink = width("ab")
        for (edge, x) in [(LoomEmptyLine.Edge.left, 5), (.center, 5 + (90 - ink) / 2), (.right, 95 - ink)] as [(LoomEmptyLine.Edge, CGFloat)] {
            let laid = layout("ab\ncd   ", width: 100, padding: 5) { $0.alignment = edge }
            XCTAssertEqual(laid.glyphOrigin(at: 0).x, x, accuracy: 0.01)
            XCTAssertEqual(laid.lines[0].used.minX, x - 5, accuracy: 0.01)
            XCTAssertLessThanOrEqual(laid.lines[1].used.maxX, 100)
        }
        XCTAssertEqual(layout("ab\n", width: 100, padding: 5) { $0.alignment = .right }.used.maxX, 100)
    }

    func testAJustifiedLineReachesBothEdgesExceptTheLast() {
        let laid = layout("aaa bbb ccc ddd", width: width("aaa bbb ccc") + 6) { $0.isJustified = true }
        XCTAssertEqual(laid.pieces, ["aaa bbb ccc ", "ddd"])
        XCTAssertEqual(laid.trailingX(at: 10), laid.width, accuracy: 0.01)
        XCTAssertEqual(laid.trailingX(at: 3) - laid.glyphOrigin(at: 3).x, laid.trailingX(at: 7) - laid.glyphOrigin(at: 7).x, accuracy: 0.01)
        XCTAssertEqual(laid.trailingX(at: 14), width("ddd"), accuracy: 0.01)
        XCTAssertEqual(laid.drawing(in: CGRect(x: 0, y: 0, width: 200, height: 1), scale: 1)?.origins.map(\.x), [0, laid.glyphOrigin(at: 4).x, laid.glyphOrigin(at: 8).x])
    }

    func testParagraphStyleMovesAndSpacesLines() {
        let line = layout("a").lines[0].rect.height
        let laid = layout("aaa bbb\nccc", width: width("aaa") + 20) {
            ($0.firstIndent, $0.indent, $0.tailIndent) = (10, 4, -5)
            ($0.lineSpacing, $0.spacingBefore, $0.spacing) = (3, 7, 9)
        }
        XCTAssertEqual(laid.pieces, ["aaa ", "bbb\n", "ccc"])
        XCTAssertEqual(laid.lines.map(\.used.minX), [10, 4, 10])
        XCTAssertEqual(laid.lines.map(\.rect.height), [line + 3, line + 12, line + 7])
        XCTAssertEqual(laid.lines[2].used.minY, laid.lines[2].rect.minY + 7)
        XCTAssertEqual(layout("a") { $0.lineHeightMultiple = 1.5 }.lines[0].rect.height, line * 1.5)
        XCTAssertEqual(layout("a") { $0.minimumLineHeight = 40 }.lines[0].rect.height, 40)
        XCTAssertEqual(layout("a") { $0.maximumLineHeight = 9 }.lines[0].rect.height, 9)
        XCTAssertEqual(laid.emptyLine(Sample.plain("a") { $0.alignment = .center }.attributes(at: 0, effectiveRange: nil)).edge, .center)
    }

    func testTheTallestFontOfALineSetsItsHeight() {
        let small = layout("a").lineHeight([.font: LoomFont.systemFont(ofSize: 13)]), large = layout("a").lineHeight([.font: LoomFont.systemFont(ofSize: 30)])
        let laid = TextEditorTypesetterLayout(Sample.joined(Sample.plain("a"), Sample.plain("b", size: 30), Sample.plain("\nc\n")), width: 200)
        XCTAssertGreaterThan(large, small)
        XCTAssertEqual(laid.lines.map { $0.rect.height.rounded() }, [large, small])
        XCTAssertEqual(laid.glyphOrigin(at: 0).y, laid.glyphOrigin(at: 1).y)
    }

    func testTheLaterUnitsOfAnEmojiSitAtItsEnd() {
        let laid = layout("a👨‍👩‍👧b")
        let left = laid.glyphOrigin(at: 1).x, right = laid.glyphOrigin(at: 9).x
        XCTAssertGreaterThan(right, left)
        for index in 2...8 { XCTAssertEqual(laid.glyphOrigin(at: index).x, right, accuracy: 0.01) }
        let hit = laid.hit(CGPoint(x: left + (right - left) * 0.75, y: 1))
        XCTAssertEqual(hit.character, 1)
        XCTAssertEqual(hit.fraction, 0.75, accuracy: 0.01)
        XCTAssertEqual(laid.segments(of: NSRange(location: 3, length: 1)).first?.range, NSRange(location: 1, length: 8))
    }

    func testPointsOutsideTheLinesGoToTheNearestCharacter() {
        let laid = layout("ab\ncd")
        let second = laid.lines[1].rect.midY
        XCTAssertEqual(laid.hit(CGPoint(x: 50, y: -4)).character, 0)
        XCTAssertEqual(laid.hit(CGPoint(x: -9, y: second)).character, 3)
        XCTAssertEqual(laid.hit(CGPoint(x: -9, y: second)).fraction, 0)
        XCTAssertEqual(laid.hit(CGPoint(x: 150, y: 1)).character, 2)
        XCTAssertEqual(laid.hit(CGPoint(x: 0, y: 900)).character, 4)
        XCTAssertEqual(laid.hit(CGPoint(x: 0, y: 900)).fraction, 1)
    }

    func testARightToLeftLineRunsFromTheRight() throws {
        let text = "שלום abc", laid = layout(text, width: 200) { $0.alignment = .right }
        XCTAssertTrue(laid.isRightToLeft(at: 0))
        XCTAssertFalse(layout("abc שלום").isRightToLeft(at: 0))
        XCTAssertGreaterThan(laid.glyphOrigin(at: 0).x, laid.glyphOrigin(at: 3).x)
        XCTAssertGreaterThan(laid.glyphOrigin(at: 7).x, laid.glyphOrigin(at: 5).x)
        XCTAssertGreaterThan(laid.glyphOrigin(at: 0).x, laid.glyphOrigin(at: 7).x)
        XCTAssertEqual(laid.trailingX(at: 0), 200, accuracy: 0.01)
        let bidi = try XCTUnwrap(laid.bidiLine(NSRange(location: 0, length: 8), in: laid.line(at: 0)))
        XCTAssertTrue(bidi.rightToLeftBase)
        XCTAssertEqual(bidi.caret(0).primary, 200, accuracy: 0.01)
        XCTAssertEqual(bidi.rightToLeftRuns.reduce(0) { $0 + $1.length }, 5)
        XCTAssertNil(laid.bidiLine(NSRange(location: 5, length: 3), in: laid.line(at: 0)))
    }

    func testAttachmentsTakeTheirBoxAndKeepTheirValue() throws {
        let item = Sample.Item(30, 40, offset: 6)
        let laid = TextEditorTypesetterLayout(Sample.joined(Sample.plain("a"), Sample.inline(item), Sample.plain("b")), width: 200)
        let line = laid.line(at: 0), origin = laid.glyphOrigin(at: 1)
        XCTAssertEqual(line.rect.height, 40)
        XCTAssertEqual(laid.trailingX(at: 1) - origin.x, 30, accuracy: 0.01)
        XCTAssertEqual(origin.y, 40)
        XCTAssertEqual(laid.glyphOrigin(at: 0).y, 34)
        let found = try XCTUnwrap(laid.attachments(in: NSRange(location: 0, length: 3)).first)
        XCTAssertTrue(found.value === item)
        XCTAssertEqual(found.range, NSRange(location: 1, length: 1))
        XCTAssertEqual(found.box.frame(line: line.rect, glyph: origin, inset: 0, top: 0).minY, 0)
    }

    func testAHostMovesLinesAndSpacesParagraphs() {
        let laid = layout("aaa\nbbb\n", width: 100)
        let height = laid.lines[0].rect.height
        laid.rules = LoomEditorLineRules(line: { rect, index in index < 4 ? rect : CGRect(x: 10, y: 0, width: rect.width - 30, height: rect.height) },
                                         before: { $0 == 4 ? 5 : 0 }, after: { $0 == 3 ? 6 : 0 })
        XCTAssertEqual(laid.lines.map(\.rect), [CGRect(x: 0, y: 0, width: 100, height: height + 6), CGRect(x: 10, y: height + 6, width: 70, height: height + 5)])
        XCTAssertEqual(laid.lines[1].used.minX, 10)
        XCTAssertEqual(laid.lastEmptyLine.minX, 10)
        laid.rules = nil
        XCTAssertEqual(laid.lines[1].rect.minY, height)
    }

    func testOneLineEndsWithAnEllipsisAndKeepsTheWholeTextInReach() {
        let cut = width("aaa bb") + width("…"), laid = layout("aaa bb WWWW\nddd\n", width: cut + 1)
        laid.isOneLine = true
        XCTAssertEqual(laid.used.width, cut, accuracy: 0.01)
        XCTAssertEqual(laid.used.height, laid.lines[0].rect.height)
        XCTAssertEqual(laid.segments(of: NSRange(location: 0, length: 16)).map(\.range), [NSRange(location: 0, length: 12)])
        laid.replace(NSRange(location: 3, length: 9), with: Sample.plain(""))
        XCTAssertEqual(laid.used.width, width("aaaddd"))
    }

    func testWordsStopAtParagraphs() {
        let laid = layout("one two\n\nthree")
        XCTAssertEqual(laid.word(at: 5), NSRange(location: 4, length: 3))
        laid.system = .linux
        XCTAssertEqual([0, 3, 7, 8].map { laid.nextWord(from: $0, forward: true) }, [3, 7, 14, 14])
        laid.system = .windows
        XCTAssertEqual([0, 3, 4, 7, 8, 9, 14].map { laid.nextWord(from: $0, forward: true) }, [4, 4, 7, 8, 9, 14, 14])
        XCTAssertEqual([14, 9, 8, 4, 0].map { laid.nextWord(from: $0, forward: false) }, [9, 4, 4, 0, 0])
    }

    func testLettersTooWideForTheContainerGoOneToALine() {
        let laid = layout("WW", width: 3)
        XCTAssertEqual(laid.pieces, ["W", "W"])
        XCTAssertEqual(laid.lines[0].used.width, 3)
        XCTAssertEqual(layout("ab", width: 10, padding: 8).glyphOrigin(at: 0).x, 8)
    }
}
