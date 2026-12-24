import LoomCore
@testable import LoomUI
import XCTest

final class TextEditorKeysTests: XCTestCase {
    private func command(_ name: String, _ modifiers: LoomModifierFlags = [], on platform: TextEditorKeys.Platform) -> String? {
        let event = InputEventStub()
        event.eventModifiers = modifiers
        event.keyCode = LoomKeyNames.code(of: name) ?? 0
        if name.count == 1 { event.charactersIgnoringModifiers = name }
        return TextEditorKeys.command(for: event, on: platform)
    }

    func testKeysNameTheirCommands() {
        for platform in [TextEditorKeys.Platform.mac, .linux, .windows] {
            let main: LoomModifierFlags = platform == .mac ? .command : .control, word: LoomModifierFlags = platform == .mac ? .option : .control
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
        XCTAssertEqual(command("down", .control, on: .linux), "moveToEndOfDocument:")
        XCTAssertEqual(command("down", .control, on: .windows), "moveParagraphForward:")
        XCTAssertNil(command("a", [.control, .option], on: .windows))
    }
}
