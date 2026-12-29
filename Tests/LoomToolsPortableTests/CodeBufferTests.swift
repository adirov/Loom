import Foundation
@testable import LoomTools
import XCTest

final class CodeBufferTests: XCTestCase {
    private func buffer(_ text: String, at offset: Int, syntax: CodeTyping.Syntax = .loom) -> CodeBuffer {
        var buffer = CodeBuffer(text, syntax: syntax)
        buffer.select(NSRange(location: offset, length: 0))
        return buffer
    }

    func testTypingPairsBracketsAndStepsOverTheCloser() {
        var code = buffer("", at: 0)
        for character in "VStack(" { code.type(String(character)) }
        XCTAssertEqual(code.text, "VStack()")
        XCTAssertEqual(code.head, 7)
        code.type(")")
        XCTAssertEqual(code.text, "VStack()")
        XCTAssertEqual(code.head, 8)
        code.type("{")
        code.newline()
        XCTAssertEqual(code.text, "VStack(){\n    \n}")
        XCTAssertEqual(code.head, 14)
    }

    func testBackspaceRemovesAnEmptyPairAndWholeCharacters() {
        var code = buffer("()", at: 1)
        code.delete(.left)
        XCTAssertEqual(code.text, "")
        code = buffer("a👩‍👩‍👧é", at: 9)
        code.delete(.left)
        XCTAssertEqual(code.text, "aé")
        code.delete(.right)
        XCTAssertEqual(code.text, "a")
    }

    func testTypedLettersUndoTogetherAndACaretMoveSplitsThem() {
        var code = buffer("x", at: 1)
        for character in "abc" { code.type(String(character)) }
        code.move(.left, extending: false)
        code.type("d")
        XCTAssertEqual(code.text, "xabdc")
        code.undo()
        XCTAssertEqual(code.text, "xabc")
        code.undo()
        XCTAssertEqual(code.text, "x")
        XCTAssertFalse(code.canUndo)
        code.redo()
        XCTAssertEqual(code.text, "xabc")
        XCTAssertEqual(code.head, 4)
        code.type("e")
        XCTAssertFalse(code.canRedo)
        XCTAssertEqual(code.text, "xabce")
    }

    func testUndoTakesBackOnlyWhatJoinedALetter() {
        for (letter, mark) in [("e", "\u{301}"), ("👍", "🏽"), ("❤", "\u{FE0F}"), ("👩", "\u{200D}👧"), ("🇫", "🇷")] {
            var code = buffer("a" + letter, at: 1 + letter.utf16.count)
            code.insert(mark)
            XCTAssertEqual(Array(code.text.utf16), Array(("a" + letter + mark).utf16))
            code.undo()
            XCTAssertEqual(Array(code.text.utf16), Array(("a" + letter).utf16))
            code.redo()
            XCTAssertEqual(Array(code.text.utf16), Array(("a" + letter + mark).utf16))
        }
    }

    func testEveryEditIsUndoneAndRedoneExactly() {
        let words = ["a", "e\u{301}", "\u{301}", "👍", "🏽", "\u{200D}", "🇫", "\u{FE0F}", " ", "\n", "\r\n", "क", "\u{94D}", "word"]
        for _ in 0 ..< 60 {
            let start = words.shuffled().joined()
            var code = CodeBuffer(start), texts = [Array(start.utf16)]
            for _ in 0 ..< 25 {
                code.select(NSRange(location: .random(in: 0 ... code.length), length: .random(in: 0 ... 3)))
                switch Int.random(in: 0 ... 3) {
                case 0: code.delete([.left, .right, .wordLeft, .wordRight].randomElement() ?? .left)
                default: code.insert(words.randomElement() ?? "")
                }
                XCTAssertEqual(code.length, code.text.utf16.count)
                if Array(code.text.utf16) != texts.last { texts.append(Array(code.text.utf16)) }
            }
            var back = [Array(code.text.utf16)]
            while code.canUndo {
                code.undo()
                if Array(code.text.utf16) != back.last { back.append(Array(code.text.utf16)) }
            }
            XCTAssertEqual(back, texts.reversed())
            while code.canRedo { code.redo() }
            XCTAssertEqual(Array(code.text.utf16), texts.last)
        }
    }

    func testAWordIsDeletedWithTheMarksOfItsLastLetter() {
        var code = buffer("cafe\u{301} x", at: 0)
        code.delete(.wordRight)
        XCTAssertEqual(code.text, " x")
    }

    func testUndoRestoresTheSelectionThatWasReplaced() {
        var code = buffer("one two", at: 0)
        code.select(NSRange(location: 4, length: 3))
        code.type("2")
        XCTAssertEqual(code.text, "one 2")
        code.undo()
        XCTAssertEqual(code.selectedText, "two")
        code.reset("fresh")
        XCTAssertFalse(code.canUndo || code.canRedo)
    }

    func testMovesByWordLineAndDocument() {
        var code = buffer("let first_name = 1\n    next", at: 0)
        code.move(.wordRight, extending: false)
        XCTAssertEqual(code.head, 3)
        code.move(.wordRight, extending: true)
        XCTAssertEqual(code.selectedText, " first_name")
        code.move(.right, extending: false)
        XCTAssertEqual(code.selection, NSRange(location: 14, length: 0))
        code.move(.end, extending: false)
        code.move(.lineStart, extending: false)
        XCTAssertEqual(code.head, 23)
        code.move(.lineStart, extending: false)
        XCTAssertEqual(code.head, 19)
        code.move(.lineEnd, extending: true)
        XCTAssertEqual(code.selectedText, "    next")
        code.move(.start, extending: true)
        XCTAssertEqual(code.selection, NSRange(location: 0, length: 19))
    }

    func testALineEndsBeforeItsCarriageReturn() {
        var code = buffer("ab\r\ncd", at: 0)
        code.move(.lineEnd, extending: false)
        XCTAssertEqual(code.head, 2)
        code.move(.right, extending: false)
        XCTAssertEqual(code.head, 4)
        code.newline()
        XCTAssertEqual(code.text, "ab\r\n\r\ncd")
    }

    func testClicksSelectAWordAndALine() {
        let code = CodeBuffer("one two\nthree")
        XCTAssertEqual(code.unit(clicks: 1, at: 5), NSRange(location: 5, length: 0))
        XCTAssertEqual(code.unit(clicks: 2, at: 5), NSRange(location: 4, length: 3))
        XCTAssertEqual(code.unit(clicks: 3, at: 5), NSRange(location: 0, length: 8))
        XCTAssertEqual(code.unit(clicks: 3, at: 13), NSRange(location: 8, length: 5))
    }

    func testAnImportKeepsTheCaretAndASnippetPlacesIt() {
        var code = buffer("Text()", at: 6)
        code.importLibrary("ui")
        XCTAssertEqual(code.text, "import ui\nText()")
        XCTAssertEqual(code.head, 16)
        code.insertSnippet("Button(\"\")")
        XCTAssertEqual(code.head, 24)
        code.undo()
        code.undo()
        XCTAssertEqual(code.text, "Text()")
    }

    func testCommentingTogglesTheSelectedLines() {
        var code = buffer("a\nb", at: 0)
        code.select(NSRange(location: 0, length: 3))
        code.toggleComment()
        XCTAssertEqual(code.text, "// a\n// b")
        code.toggleComment()
        XCTAssertEqual(code.text, "a\nb")
    }

    func testACopyIsEditedOnItsOwn() {
        let first = buffer("one two", at: 3)
        var second = first
        second.type("s")
        second.move(.end, extending: true)
        XCTAssertEqual(first.text, "one two")
        XCTAssertEqual(first.selection, NSRange(location: 3, length: 0))
        XCTAssertFalse(first.canUndo)
        XCTAssertEqual(second.selectedText, " two")
        second.undo()
        XCTAssertEqual(second.text, first.text)
    }
}
