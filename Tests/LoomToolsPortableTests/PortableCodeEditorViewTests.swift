#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomTools
import LoomUI
import XCTest

final class PortableCodeEditorViewTests: XCTestCase {
    private let window = LoomViewWindow(size: CGSize(width: 900, height: 300))
    private var editor: LoomCodeEditorView!
    private var changes: [String] = []

    override func setUp() {
        editor = LoomCodeEditorView(frame: CGRect(x: 0, y: 0, width: 900, height: 300))
        editor.onChange = { [unowned self] in changes.append($0) }
        window.root.addSubview(editor)
        send(LoomKeyEntry.focus(true))
    }

    private func send(_ record: Value) { editor.view.onEmit?("edit", [record]) }
    private func type(_ text: String) { for character in text { send(LoomKeyEntry.text("insert", String(character))) } }
    private func press(_ name: String, _ modifiers: [String] = []) {
        editor.view.handle("fieldKey", [.string(name), "code", .bool(false), .list(modifiers.map { .string($0) })])
    }
    private func value(_ name: String) -> Value { editor.view.runtime.value(of: name) ?? .null }
    private func list(_ name: String) -> [Value] { value(name).asList ?? [] }
    private func texts(_ name: String, _ field: String = "text") -> [String] {
        list(name).compactMap { item in
            guard case let .record(fields) = item else { return nil }
            return fields[field]?.asString
        }
    }
    private func labels() -> [String] { texts("completions", "label") }
    private func put(_ text: String, at offset: Int, _ language: LoomCodeEditorView.Language = .loom) {
        editor.setText(text, language: language)
        send(LoomKeyEntry.select(offset..<offset))
    }

    func testTheDocumentCompiles() throws {
        XCTAssertNoThrow(try LoomCompiler.compile(CodeEditorDocument.source))
    }

    func testTypingChangesTheTextAndReportsIt() {
        put("Text(\"a\")", at: 9, .plain)
        type("\n.b")
        XCTAssertEqual(editor.text, "Text(\"a\")\n.b")
        XCTAssertEqual(changes.last, editor.text)
        XCTAssertEqual(changes.count, 3)
        XCTAssertEqual(value("text"), .string(editor.text))
        XCTAssertEqual(value("selection"), [12, 12])
        XCTAssertEqual(texts("numbers"), ["1", "2"])
    }

    func testTypingAfterJoiningCharactersKeepsThem() {
        for (text, offset, expected) in [("🇺 🇸", 2, "🇺🇸x"), ("a\r \nb", 3, "a\r\nxb"), ("👍\n🏽", 2, "👍🏽x")] {
            put(text, at: offset, .plain)
            press("delete")
            type("x")
            XCTAssertEqual(editor.text, expected)
        }
        put("🇸", at: 0, .plain)
        type("x🇺y")
        XCTAssertEqual(editor.text, "x🇺🇸y")
    }

    func testAReadOnlyEditorSelectsButKeepsItsText() {
        put("one two", at: 0)
        editor.isEditable = false
        type("x")
        press("delete")
        send(LoomKeyEntry.command("cut"))
        editor.insert("y")
        send(LoomKeyEntry.command("selectAll"))
        XCTAssertEqual(editor.text, "one two")
        XCTAssertEqual(value("selection"), [0, 7])
        XCTAssertTrue(changes.isEmpty)
    }

    func testUpAndDownKeepTheirColumn() {
        put("abcdef\nab\nabcdef", at: 5)
        press("down")
        XCTAssertEqual(value("selection"), [9, 9])
        press("down")
        XCTAssertEqual(value("selection"), [15, 15])
        press("up", ["shift"])
        XCTAssertEqual(value("selection"), [9, 15])
        press("home", ["ctrl"])
        XCTAssertEqual(value("selection"), [0, 0])
    }

    func testClicksPlaceTheCaretAndADragExtendsWords() {
        put("one two three", at: 0)
        let step = Double(LoomCodeEditorView.advance)
        func point(_ kind: String, _ column: Double, clicks: Int = 1) { send(LoomKeyEntry.pointer(kind, at: CGPoint(x: 6 + column * step, y: 12), clicks: clicks, shift: false, wasFocused: true)) }
        point("click", 5)
        XCTAssertEqual(value("selection"), [5, 5])
        point("click", 5, clicks: 2)
        XCTAssertEqual(value("selection"), [4, 7])
        point("drag", 9, clicks: 2)
        XCTAssertEqual(value("selection"), [4, 13])
    }

    func testCompletionFiltersMovesAndAccepts() throws {
        put("VSta", at: 4)
        editor.view.onEmit?("edit", [LoomKeyEntry.text("insert", "c")])
        XCTAssertTrue(labels().contains("VStack"))
        let row = try XCTUnwrap(labels().firstIndex(of: "VStack"))
        for _ in 0..<row { press("down") }
        XCTAssertEqual(value("selected"), .int(row))
        press("return")
        XCTAssertTrue(editor.text.hasPrefix("VStack"))
        XCTAssertTrue(labels().isEmpty)
        put("VSta", at: 4)
        type("c")
        press("escape")
        XCTAssertTrue(labels().isEmpty)
        XCTAssertEqual(editor.text, "VStac")
    }

    func testJSONCompletesInsideAString() {
        editor.jsonCompletions = [LoomCompletionItem(label: "title", insert: "title", detail: "", kind: .field), LoomCompletionItem(label: "id", insert: "id", detail: "", kind: .field)]
        put("{}", at: 1, .json)
        type("\"t")
        XCTAssertEqual(labels(), ["title"])
        press("tab")
        XCTAssertEqual(editor.text, "{\"title\"}")
    }

    func testUndoFallsBackToTheOwnerOnceTheTextHasNothingToUndo() {
        final class Owner: LoomUndoing {
            var events: [String] = []
            let canUndo = true, canRedo = true
            func undo() { events.append("undo") }
            func redo() { events.append("redo") }
        }
        let owner = Owner()
        editor.fallbackUndoManager = owner
        put("a", at: 1, .plain)
        type("b")
        XCTAssertTrue(shortcut(6))
        XCTAssertEqual(editor.text, "a")
        XCTAssertTrue(shortcut(6))
        XCTAssertTrue(shortcut(6, .shift))
        XCTAssertEqual(editor.text, "ab")
        XCTAssertTrue(shortcut(6, .shift))
        XCTAssertEqual(owner.events, ["undo", "redo"])
    }

    func testShortcutsSaveAndCommentOnlyWhileFocused() {
        var saves = 0
        editor.onSave = { saves += 1 }
        put("a", at: 0)
        XCTAssertTrue(shortcut(1))
        XCTAssertTrue(shortcut(44))
        XCTAssertEqual(editor.text, "// a")
        send(LoomKeyEntry.focus(false))
        XCTAssertFalse(shortcut(1))
        XCTAssertEqual(saves, 1)
    }

    private func shortcut(_ code: UInt16, _ extra: LoomModifierFlags = []) -> Bool {
        window.send(Key(code, window: window, modifiers: extra.union(.command)))
    }

    func testDiagnosticsShowUntilTheNextEdit() {
        put("one\ntwo", at: 0)
        editor.setDiagnostics([LoomCodeDiagnostic(line: 2, column: 1, message: "Unknown name")])
        XCTAssertEqual(texts("notes"), ["⊗ Unknown name"])
        XCTAssertEqual(list("waves").count, 1)
        editor.view.onEmit?("gutter", [.double(30)])
        XCTAssertEqual(value("selection"), [4, 4])
        type("x")
        XCTAssertTrue(list("notes").isEmpty && list("waves").isEmpty)
    }

    func testOnlyRowsNearTheViewportAreDrawnAndACaretMoveScrolls() throws {
        put((1...2000).map { "line\($0)" }.joined(separator: "\n"), at: 0)
        XCTAssertLessThan(list("rows").count, 60)
        press("end", ["ctrl"])
        let offset = try XCTUnwrap(editor.view.element(id: "scroll")).scrollOffset.y
        XCTAssertEqual(offset, 2000 * 19 + 16 - 300, accuracy: 1)
        XCTAssertEqual(texts("numbers").last, "2000")
        XCTAssertLessThan(list("rows").count, 60)
        editor.reveal(line: 1, column: 1)
        XCTAssertEqual(editor.view.element(id: "scroll")?.scrollOffset.y, 0)
    }

    func testDocumentationShowsOverAKnownNameAndHidesOnAnEdit() {
        put("VStack {}", at: 9)
        editor.showDocumentation(at: 2)
        XCTAssertFalse(list("help").isEmpty)
        XCTAssertEqual(editor.hoveredRange, NSRange(location: 0, length: 6))
        type(" ")
        XCTAssertTrue(list("help").isEmpty)
    }

    func testFindMovesBetweenMatchesAndClosesOnEscape() {
        put("Row row\nrow", at: 0)
        XCTAssertTrue(shortcut(3))
        XCTAssertEqual(value("finding"), .bool(true))
        editor.view.onEmit?("query", ["row"])
        XCTAssertEqual(value("selection"), [0, 3])
        XCTAssertEqual(value("found"), "1 of 3")
        editor.view.onEmit?("find", ["next"])
        XCTAssertEqual(value("selection"), [4, 7])
        for _ in 0..<2 { editor.view.onEmit?("find", ["previous"]) }
        XCTAssertEqual(value("selection"), [8, 11])
        XCTAssertEqual(value("found"), "3 of 3")
        editor.view.onEmit?("query", ["none"])
        XCTAssertEqual(value("found"), "No matches")
        editor.view.onEmit?("findKey", ["escape", []])
        XCTAssertEqual(value("finding"), .bool(false))
    }

    func testNewTextForgetsUndoAndDiagnostics() {
        put("a", at: 1)
        type("b")
        editor.setDiagnostics([LoomCodeDiagnostic(line: 1, column: 1, message: "Bad")])
        changes = []
        editor.setText("c", language: .json)
        _ = shortcut(6)
        XCTAssertEqual(editor.text, "c")
        XCTAssertEqual(editor.language, .json)
        XCTAssertTrue(list("notes").isEmpty && changes.isEmpty)
    }
}

final class Key: LoomInputEvent {
    let eventKind = LoomEventKind.keyDown, eventPhase: LoomEventPhase = [], eventMomentum: LoomEventPhase = []
    let eventWindow: LoomHostWindow?
    let eventModifiers: LoomModifierFlags
    let keyCode: UInt16
    let rawScrollDelta = (x: 0.0, y: 0.0, count: 0), timestamp = 0.0, locationInWindow = CGPoint.zero, eventNumber = 0, clickCount = 0
    let deltaX: CGFloat = 0, deltaY: CGFloat = 0, scrollingDeltaX: CGFloat = 0, scrollingDeltaY: CGFloat = 0
    let hasPreciseScrollingDeltas = false, isDirectionInvertedFromDevice = false, magnification: CGFloat = 0, rotation: Float = 0, isARepeat = false
    let characters: String? = nil, charactersIgnoringModifiers: String? = nil

    init(_ keyCode: UInt16, window: LoomViewWindow, modifiers: LoomModifierFlags) { (self.keyCode, eventWindow, eventModifiers) = (keyCode, window, modifiers) }
}
#endif
