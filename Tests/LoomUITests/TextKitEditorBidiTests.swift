import AppKit
import LoomCore
import LoomUI
import XCTest

final class TextKitEditorBidiTests: XCTestCase {
    private func makeEditor(width: CGFloat = 300) -> (editor: LoomTextKitEditor, view: LoomView, window: NSWindow) { textKitEditor(CGSize(width: width, height: 160), inset: CGSize(width: 6, height: 4)) }

    private func set(_ text: String, in editor: LoomTextKitEditor) {
        editor.setAttributedText(NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 15), .foregroundColor: NSColor.black]))
    }

    func testLeftArrowAdvancesLogicallyInRightToLeftText() {
        let (editor, view, _) = makeEditor()
        set("שלום עולם", in: editor)
        XCTAssertGreaterThan(editor.caretRect(at: 0).minX, editor.caretRect(at: 4).minX)
        editor.select(NSRange(location: 0, length: 0))
        view.doCommand(by: #selector(NSResponder.moveLeft(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 1, length: 0))
        view.doCommand(by: #selector(NSResponder.moveRight(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 0))
        view.doCommand(by: #selector(NSResponder.moveForward(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 1, length: 0))
        view.doCommand(by: #selector(NSResponder.moveWordLeft(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 4, length: 0))
        view.doCommand(by: #selector(NSResponder.moveToRightEndOfLine(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 0))
    }

    func testRightArrowMovesVisuallyThroughMixedText() {
        let (editor, view, _) = makeEditor()
        set("abc אבג def", in: editor)
        editor.select(NSRange(location: 0, length: 0))
        var previous = editor.caretRect(at: 0).minX
        var visited = Set([0])
        for _ in 0..<20 {
            view.doCommand(by: #selector(NSResponder.moveRight(_:)))
            let head = view.selectedRange().location
            if visited.contains(head) { break }
            visited.insert(head)
            let x = editor.caretRect(at: head).minX
            XCTAssertGreaterThan(x, previous, "index \(head)")
            previous = x
        }
        XCTAssertGreaterThanOrEqual(visited.count, 10)
        XCTAssertTrue(visited.contains(11))
    }

    func testDeleteToBeginningOfLineUsesTheVisibleSideOfASoftWrap() throws {
        let (editor, view, _) = makeEditor(width: 90)
        let text = "aaaa bbbb cccc"
        set(text, in: editor)
        editor.select(NSRange(location: 0, length: 0))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        let end = view.selectedRange()
        XCTAssertTrue(editor.caretIsUpstream)
        view.doCommand(by: #selector(NSResponder.deleteToBeginningOfLine(_:)))
        XCTAssertEqual(editor.string, (text as NSString).substring(from: end.location))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 0))
        view.undo(nil)
        XCTAssertEqual(editor.string, text)
        XCTAssertEqual(view.selectedRange(), end)
        editor.select(end)
        XCTAssertFalse(editor.caretIsUpstream)
        view.doCommand(by: #selector(NSResponder.deleteToBeginningOfLine(_:)))
        XCTAssertEqual(editor.string, text)
        XCTAssertEqual(view.selectedRange(), end)
    }

    func testCaretAtTheEndOfASoftWrappedLineStaysOnThatLine() throws {
        let (editor, view, window) = makeEditor(width: 90)
        set("aaaa bbbb cccc", in: editor)
        let firstLine = editor.caretRect(at: 0)
        editor.select(NSRange(location: 0, length: 0))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        let end = view.selectedRange().location
        XCTAssertTrue(editor.caretIsUpstream)
        XCTAssertGreaterThan(end, 0)
        XCTAssertEqual(editor.caretRect(at: end).minY, firstLine.minY, accuracy: 0.5)
        XCTAssertGreaterThan(editor.caretRect(at: end).minX, firstLine.minX)
        view.doCommand(by: #selector(NSResponder.moveToBeginningOfLine(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 0))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        view.doCommand(by: #selector(NSResponder.moveLeft(_:)))
        XCTAssertFalse(editor.caretIsUpstream)
        XCTAssertEqual(view.selectedRange(), NSRange(location: end - 1, length: 0))

        let point = view.convert(NSPoint(x: 85, y: firstLine.midY), to: nil)
        let click = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                     context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        view.mouseDown(with: click)
        XCTAssertEqual(view.selectedRange(), NSRange(location: end, length: 0))
        XCTAssertTrue(editor.caretIsUpstream)
        XCTAssertEqual(editor.caretRect(at: end).minY, firstLine.minY, accuracy: 0.5)
        view.doCommand(by: #selector(NSResponder.moveDown(_:)))
        XCTAssertGreaterThan(editor.caretRect(at: view.selectedRange().location).minY, firstLine.maxY - 0.5)
    }

    func testClickPastASoftWrappedLineInsideTheSelectionKeepsTheCaretOnThatLine() throws {
        let (editor, view, window) = makeEditor(width: 90)
        set("aaaa bbbb cccc", in: editor)
        let firstLine = editor.caretRect(at: 0)
        editor.select(NSRange(location: 0, length: 0))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        let end = view.selectedRange().location
        let lineEnd = editor.caretRect(at: end)
        let point = NSPoint(x: lineEnd.midX, y: lineEnd.midY)
        editor.select(NSRange(location: 0, length: editor.textStorage.length))
        func event(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 0,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        view.mouseDown(with: try event(.leftMouseDown))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: editor.textStorage.length))
        view.mouseUp(with: try event(.leftMouseUp))
        XCTAssertEqual(view.selectedRange(), NSRange(location: end, length: 0))
        XCTAssertTrue(editor.caretIsUpstream)
        XCTAssertEqual(editor.caretRect(at: end).minY, firstLine.minY, accuracy: 0.5)
        view.doCommand(by: #selector(NSResponder.moveToBeginningOfLine(_:)))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 0))
    }
}
