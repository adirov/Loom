import LoomCore
@testable import LoomUI
import XCTest

final class MenuKeyPressTests: XCTestCase {
    private func key(_ code: UInt16, _ characters: String = "", _ modifiers: LoomModifierFlags = []) -> InputEventStub {
        InputEventStub(.keyDown, key: code, characters: characters, modifiers: modifiers)
    }

    func testCommandShortcutsNeedOnlyCommandAndFallBackToTheKeyPosition() {
        XCTAssertEqual(LoomMenuNavigation.keyEquivalent(for: key(8, "c", .command)), "⌘C")
        XCTAssertEqual(LoomMenuNavigation.keyEquivalent(for: key(8, "с", [.command, .capsLock])), "⌘C")
        XCTAssertNil(LoomMenuNavigation.keyEquivalent(for: key(8, "c", [.command, .shift])))
        XCTAssertNil(LoomMenuNavigation.keyEquivalent(for: key(8, "c")))
    }

    func testReturnKeysMatchTheEntryWithTheSameModifiers() {
        let label = LoomMenuNavigation.returnKeyEquivalent(key: "\r", modifiers: [.command, .shift])
        XCTAssertEqual(label, "⇧⌘↩")
        let entries = [LoomMenuEntry(title: "Send"), LoomMenuEntry(title: "Send Silently", key: label ?? "")]
        for code: UInt16 in [36, 76] {
            XCTAssertEqual(LoomMenuNavigation.returnKeyEquivalent(entries, for: key(code, "\r", [.command, .shift])), 1)
        }
        XCTAssertNil(LoomMenuNavigation.returnKeyEquivalent(entries, for: key(0, "a", [.command, .shift])))
    }

    func testKeyPressesDriveTheMenuKeyboard() {
        var keyboard = LoomMenuKeyboard(submenus: false)
        let entries = [LoomMenuEntry(title: "Reply"), LoomMenuEntry(title: "Copy", key: "⌘C")]
        XCTAssertEqual(keyboard.press(LoomMenuKeyPress(key(125)), entries: entries, selected: nil), .select(0))
        XCTAssertEqual(keyboard.press(LoomMenuKeyPress(key(53)), entries: entries, selected: 0), .close)
        XCTAssertEqual(keyboard.press(LoomMenuKeyPress(key(8, "c", .command)), entries: entries, selected: 0), .shortcut("⌘C"))
    }

    func testEventKindsReachTheMenuPolicy() {
        let kinds: [(LoomEventKind, LoomMenuEventPolicy.EventKind)] = [
            (.keyDown, .keyDown(53)), (.primaryDown, .leftMouseDown), (.secondaryDown, .rightMouseDown), (.otherDown, .otherMouseDown),
            (.primaryUp, .leftMouseUp), (.secondaryUp, .rightMouseUp), (.moved, .mouseMoved), (.entered, .mouseEntered),
            (.exited, .mouseExited), (.scroll, .scrollWheel), (.otherUp, .other), (.keyUp, .other), (.magnify, .other)
        ]
        for (kind, expected) in kinds {
            let event = key(53)
            event.eventKind = kind
            XCTAssertEqual(LoomMenuEventPolicy.EventKind(event), expected)
        }
    }
}
