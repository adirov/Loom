import LoomCore
@testable import LoomUI
import XCTest

final class TextEditorKeysTests: XCTestCase {
    private func command(_ name: String, _ modifiers: LoomModifierFlags = [], on platform: LoomSystem) -> String? {
        let event = InputEventStub(.keyDown, key: LoomKeyNames.code(of: name) ?? 0, modifiers: modifiers)
        if name.count == 1 { event.charactersIgnoringModifiers = name }
        return TextEditorKeys.command(for: event, on: platform)
    }

    func testKeysNameTheirCommands() {
        for platform in [LoomSystem.mac, .linux, .windows] {
            let main = LoomModifierFlags.command, word: LoomModifierFlags = platform == .mac ? .option : .command
            XCTAssertEqual(command("left", on: platform), "moveLeft:")
            XCTAssertEqual(command("right", [.shift], on: platform), "moveRightAndModifySelection:")
            XCTAssertEqual(command("left", word, on: platform), "moveWordLeft:")
            XCTAssertEqual(command("right", word.union(.shift), on: platform), "moveWordRightAndModifySelection:")
            XCTAssertEqual(command("backspace", on: platform), "deleteBackward:")
            XCTAssertEqual(command("backspace", word, on: platform), "deleteWordBackward:")
            XCTAssertEqual(command("delete", word, on: platform), "deleteWordForward:")
            XCTAssertEqual(command("home", on: platform), "moveToBeginningOfLine:")
            XCTAssertEqual(command("end", main, on: platform), "moveToEndOfDocument:")
            XCTAssertEqual(command("enter", on: platform), "insertNewline:")
            XCTAssertNil(command("enter", main, on: platform))
            XCTAssertEqual(command("tab", on: platform), "insertTab:")
            XCTAssertNil(command("tab", [.shift], on: platform))
            XCTAssertNil(command("escape", on: platform))
            XCTAssertNil(command("a", on: platform))
            XCTAssertEqual(command("a", main, on: platform), "selectAll:")
            XCTAssertEqual(command("z", main, on: platform), "undo:")
            XCTAssertEqual(command("z", main.union(.shift), on: platform), "redo:")
            XCTAssertNil(command("b", main, on: platform))
        }
        XCTAssertEqual(command("left", .command, on: .mac), "moveToLeftEndOfLine:")
        XCTAssertEqual(command("backspace", .command, on: .mac), "deleteToBeginningOfLine:")
        XCTAssertEqual(command("up", .command, on: .mac), "moveToBeginningOfDocument:")
        XCTAssertEqual(command("down", .command, on: .linux), "moveToEndOfDocument:")
        XCTAssertEqual(command("down", .command, on: .windows), "moveToNextParagraph:")
        XCTAssertNil(command("a", [.command, .option], on: .windows))
    }

    func testShortcutsUseOneUnmodifiedLetter() {
        func shortcut(_ text: String?) -> String? {
            TextEditorKeys.command(for: InputEventStub(.keyDown, key: 0, characters: text, modifiers: .command))
        }
        for text in [nil, "a\0", "aa", "á", ""] { XCTAssertNil(shortcut(text)) }
        XCTAssertEqual(shortcut("C"), "copy:")
    }

    func testWindowsParagraphKeysCrossTheBreakAndKeepTheAnchor() throws {
        let editor = GridEditor("😀a\ntwo\n\nlast", columns: 2)
        let down = try XCTUnwrap(command("down", .command, on: .windows))
        let extend = try XCTUnwrap(command("down", [.command, .shift], on: .windows))
        editor.select(NSRange(0))
        editor.send(down)
        XCTAssertEqual(editor.selection, NSRange(4))
        editor.send(extend, extend)
        XCTAssertEqual(editor.selection, NSRange(4, 5))
        editor.send(try XCTUnwrap(command("up", [.command, .shift], on: .windows)))
        XCTAssertEqual(editor.selection, NSRange(4, 4))
        editor.send(down, down, down)
        XCTAssertEqual(editor.selection, NSRange(13))
    }
}
