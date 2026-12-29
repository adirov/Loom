import Foundation
@testable import LoomTools
import XCTest

final class CodeHighlightTests: XCTestCase {
    private func length(_ text: String) -> Int { text.utf16.count }

    private func painted(_ repaint: CodeRepaint, in text: String) -> [String] {
        repaint.tokens.map { token in
            let range = NSRange(location: repaint.range.location + token.range.location, length: token.range.length)
            return token.kind.rawValue + " " + (text as NSString).substring(with: range)
        }
    }

    func testClassifyTellsStatesLibrariesAndMembersApart() {
        let source = "state total = 1\nui.card(total).padding(true)"
        let repaint = CodeRepaint(range: NSRange(location: 0, length: length(source)),
                                  tokens: LoomCodeToken.classify(source, syntax: .loom, libraries: ["ui"]))
        let found = painted(repaint, in: source)

        XCTAssertTrue(found.contains("library ui"))
        XCTAssertTrue(found.contains("member card"))
        XCTAssertTrue(found.contains("state total"))
        XCTAssertEqual(LoomCodeToken.classify(source, syntax: .plain, libraries: []), [])
    }

    func testClassifyJSONSeparatesKeysStringsNumbersAndLiterals() {
        let source = #"{"a":"b\"c","n":-1.5e+3,"f":false,"x":nil}"#
        let repaint = CodeRepaint(range: NSRange(location: 0, length: length(source)),
                                  tokens: LoomCodeToken.classify(source, syntax: .json, libraries: []))

        XCTAssertEqual(painted(repaint, in: source),
                       [#"key "a""#, #"string "b\"c""#, #"key "n""#, "number -1.5e+3", #"key "f""#, "literal false", #"key "x""#])
    }

    func testAnEditRepaintsOnlyAroundTheChangedTokens() throws {
        var highlight = CodeHighlight()
        let before = "Text(1)\nText(2)\nText(3)"
        let after = "Text(1)\nText(25)\nText(3)"
        _ = highlight.repaintAll(before, length: length(before), syntax: .loom, libraries: [])
        XCTAssertNil(highlight.repaintEdit(after, length: length(after), syntax: .loom, libraries: []))

        highlight.noteEdit(NSRange(location: 14, length: 1), changeInLength: 1, syntax: .loom)
        let repaint = try XCTUnwrap(highlight.repaintEdit(after, length: length(after), syntax: .loom, libraries: []))

        XCTAssertGreaterThanOrEqual(repaint.range.location, 8)
        XCTAssertLessThanOrEqual(NSMaxRange(repaint.range), 17)
        XCTAssertEqual(painted(repaint, in: after), ["number 25"])
    }

    func testOneJSONEditRepaintsItsLineAndMovesTheIndex() throws {
        var highlight = CodeHighlight()
        var lines = LineOffsetIndex()
        let before = "{\n\"a\": 1,\n\"b\": 2\n}"
        let after = "{\n\"a\": 10,\n\"b\": 2\n}"
        lines.rebuild(before)
        _ = highlight.repaintAll(before, length: length(before), syntax: .json, libraries: [])
        highlight.noteEdit(NSRange(location: 8, length: 1), changeInLength: 1, syntax: .json)
        let repaint = try XCTUnwrap(highlight.repaintJSONEdit(after, length: length(after), syntax: .json, lines: &lines))

        XCTAssertEqual(repaint.range, NSRange(location: 2, length: 9))
        XCTAssertEqual(painted(repaint, in: after), [#"key "a""#, "number 10"])
        XCTAssertEqual(lines.totalLength, length(after))
    }

    func testSeveralJSONEditsOrContinuedLinesNeedAFullRepaint() {
        var highlight = CodeHighlight()
        var lines = LineOffsetIndex()
        let text = "[1, 2]"
        lines.rebuild(text)
        _ = highlight.repaintAll(text, length: length(text), syntax: .json, libraries: [])
        highlight.noteEdit(NSRange(location: 1, length: 1), changeInLength: 0, syntax: .json)
        highlight.noteEdit(NSRange(location: 4, length: 1), changeInLength: 0, syntax: .json)
        XCTAssertNil(highlight.repaintJSONEdit(text, length: length(text), syntax: .json, lines: &lines))

        let continued = "\"a\\\nb\""
        lines.rebuild(continued)
        _ = highlight.repaintAll(continued, length: length(continued), syntax: .json, libraries: [])
        highlight.noteEdit(NSRange(location: 4, length: 1), changeInLength: 0, syntax: .json)
        XCTAssertNil(highlight.repaintJSONEdit(continued, length: length(continued), syntax: .json, lines: &lines))
    }

    func testAnExistingImportIsFoundByItsWholeLine() {
        let typing = CodeTyping("  import charts  \nimport uikit\n", syntax: .loom)

        XCTAssertNil(typing.libraryImport("charts", preserving: NSRange()).text)
        XCTAssertEqual(typing.libraryImport("ui", preserving: NSRange()).text, "import ui\n")
    }
}
