#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableTextEditorTests: XCTestCase {
    private let window = LoomViewWindow(size: CGSize(width: 300, height: 200))
    private var view: LoomView!
    private var editor: LoomTypesetEditor!

    override func setUpWithError() throws {
        view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), frame: CGRect(x: 20, y: 10, width: 200, height: 100), trust: .app)
        window.root.addSubview(view)
        editor = LoomTypesetEditor()
        editor.caretBlinkInterval = 0
        editor.attach(to: view)
        window.makeFirstResponder(view)
    }

    override func tearDown() {
        editor.detach()
        LoomTypesetEditor.copiesText = { _ in false }
    }

    private var page: LoomView { view.subviews.compactMap { $0 as? LoomView }[0] }
    private var shapes: [LoomHostView] { view.subviews.filter { !($0 is LoomView) } }

    private var layout: LoomHostTextLayout? { page.elements(where: { $0.kind == .text }).first.flatMap { page.hostText($0.style.spans)?.layout } }
    private var drawn: String? { layout.map { layout in layout.lines.map { layout.string.substring(with: $0.characterRange) }.joined() } }

    @discardableResult
    private func key(_ name: String, _ modifiers: LoomModifierFlags = []) -> Bool {
        let event = InputEventStub()
        (event.eventKind, event.eventModifiers, event.keyCode, event.eventWindow) = (.keyDown, modifiers, LoomKeyNames.code(of: name) ?? 0, window)
        if name.count == 1 { event.charactersIgnoringModifiers = name }
        return window.send(event)
    }

    @discardableResult
    private func pointer(_ kind: LoomEventKind, at index: Int, clicks: Int = 1, moved: CGFloat = 0) -> Bool {
        let caret = editor.caretRect(at: index), event = InputEventStub()
        (event.eventKind, event.clickCount, event.eventWindow) = (kind, clicks, window)
        event.locationInWindow = view.convert(CGPoint(x: caret.minX + moved, y: caret.midY), to: nil)
        return window.send(event)
    }

    private let main = LoomModifierFlags.command

    func testKeysReachTheFocusedEditor() {
        editor.insert("one two", replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(key("left"))
        XCTAssertTrue(key("backspace"))
        XCTAssertEqual(editor.string, "one to")
        XCTAssertTrue(key("enter"))
        XCTAssertEqual(editor.string, "one t\no")
        XCTAssertTrue(key("a", main))
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 7))
        XCTAssertFalse(key("escape"))
        editor.keyHandler = { $0.keyCode == LoomKeyNames.code(of: "enter") }
        XCTAssertTrue(key("enter"))
        XCTAssertEqual(editor.string, "one t\no")
        window.makeFirstResponder(nil)
        XCTAssertFalse(key("backspace"))
    }

    func testAHandlerOfTheWindowComesBeforeTheEditor() {
        let owner = NSObject()
        window.router.setKey(LoomKeyNames.code(of: "enter") ?? 0, with: owner, priority: .modal, modifiers: nil) { _ in .invoked }
        XCTAssertTrue(key("enter"))
        XCTAssertEqual(editor.string, "")
    }

    func testCopyCutPasteAndUndo() {
        var copied: [String] = []
        LoomTypesetEditor.copiesText = { copied.append($0); return true }
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        editor.select(NSRange(location: 0, length: 3))
        key("c", main)
        key("x", main)
        XCTAssertEqual(copied, ["one", "one"])
        XCTAssertEqual(editor.string, " two")
        editor.paste("1")
        XCTAssertEqual(editor.string, "1 two")
        key("z", main)
        key("z", main)
        XCTAssertEqual(editor.string, "one two")
        key("z", main.union(.shift))
        XCTAssertEqual(editor.string, " two")
        view.copyAttributedText = { copied.append("rich " + $0.string); return true }
        key("a", main)
        key("c", main)
        XCTAssertEqual(copied.last, "rich  two")
    }

    func testAPressSelectsAndKeepsTheDragOutsideTheView() {
        editor.setAttributedText(NSAttributedString(string: "one two three", attributes: editor.typingAttributes))
        window.makeFirstResponder(nil)
        pointer(.primaryDown, at: 4)
        XCTAssertIdentical(window.focusTarget, view)
        XCTAssertTrue(window.isPressingText)
        pointer(.primaryDragged, at: 7)
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
        pointer(.primaryDragged, at: 0, moved: -30)
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 4))
        pointer(.primaryUp, at: 0, moved: -30)
        XCTAssertFalse(window.isPressingText)
        pointer(.primaryDown, at: 5, clicks: 2)
        pointer(.primaryUp, at: 5, clicks: 2)
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
    }

    func testPressesReachTheEditorInsideASlot() throws {
        let host = LoomHostView(), slot = LoomViewSlot(host)
        view.removeFromSuperview()
        view.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        host.addSubview(view)
        let outer = LoomView(document: try LoomCompiler.compile("Media(\"editor\").frame(width: 200, height: 100)"), frame: CGRect(x: 20, y: 10, width: 200, height: 100), media: { _, _ in slot }, trust: .app)
        window.root.addSubview(outer)
        outer.updateNow()
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        for policy in [LoomNativeHitPolicy.view, .subviews] {
            slot.hitPolicy = policy
            window.makeFirstResponder(nil)
            XCTAssertTrue(pointer(.primaryDown, at: 4))
            XCTAssertIdentical(window.focusTarget, view)
            XCTAssertTrue(pointer(.primaryDragged, at: 7))
            XCTAssertTrue(pointer(.primaryUp, at: 7))
            XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
            editor.select(NSRange(location: 0, length: 0))
        }
        slot.hitPolicy = .none
        XCTAssertFalse(pointer(.primaryDown, at: 4))
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 0))
    }

    func testADragFromOutsideIsLeftToTheOthers() {
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        editor.select(NSRange(location: 1, length: 2))
        XCTAssertFalse(pointer(.primaryDragged, at: 5))
        XCTAssertFalse(pointer(.primaryUp, at: 5))
        XCTAssertEqual(editor.selection, NSRange(location: 1, length: 2))
    }

    func testSelectedTextIsDraggedToAnotherPlace() {
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        editor.select(NSRange(location: 0, length: 4))
        pointer(.primaryDown, at: 1)
        pointer(.primaryDragged, at: 5)
        pointer(.primaryDragged, at: 7)
        pointer(.primaryUp, at: 7)
        XCTAssertEqual(editor.string, "twoone ")
        XCTAssertEqual(editor.selection, NSRange(location: 3, length: 4))
        key("z", main)
        XCTAssertEqual(editor.string, "one two")
    }

    func testACompositionIsUnderlinedCancelledAndCommitted() throws {
        let place = NSRange(location: NSNotFound, length: 0)
        editor.insert("a", replacing: place)
        editor.mark("ni", selecting: NSRange(location: 2, length: 0), replacing: place)
        XCTAssertEqual(editor.markedRange, NSRange(location: 1, length: 2))
        XCTAssertEqual(drawn, "ani")
        XCTAssertEqual(layout?.fills.count, 1)
        XCTAssertEqual(try XCTUnwrap(editor.rect(for: editor.selection)).rect, editor.caretRect(at: 3))
        XCTAssertTrue(key("backspace"))
        XCTAssertEqual(editor.string, "a")
        editor.mark("ni", selecting: place, replacing: place)
        editor.insert("\u{4F60}", replacing: place)
        XCTAssertEqual(editor.string, "a\u{4F60}")
        editor.mark("h", selecting: place, replacing: place)
        window.makeFirstResponder(nil)
        XCTAssertEqual(editor.markedRange.location, NSNotFound)
        XCTAssertEqual(editor.string, "a\u{4F60}h")
    }

    func testTheViewShowsTextSelectionAndCaret() throws {
        XCTAssertNil(drawn)
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 0)])
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        XCTAssertEqual(drawn, "one two")
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 7)])
        XCTAssertEqual(shapes.map(\.backgroundColor), [view.theme.color(.token("accent"), default: "accent")])
        editor.select(NSRange(location: 0, length: 3))
        XCTAssertEqual(shapes.map(\.frame), editor.selectionRects())
        XCTAssertLessThan(try XCTUnwrap(view.subviews.firstIndex { $0 === shapes[0] }), try XCTUnwrap(view.subviews.firstIndex { $0 === page }))
        XCTAssertIdentical(window.root.hitTest(CGPoint(x: 25, y: 15)), view)
        (editor.selectionColor, editor.caretColor) = (.white, .black)
        XCTAssertEqual(shapes.map(\.backgroundColor), [.white])
        key("right")
        XCTAssertEqual(shapes.map(\.backgroundColor), [.black])
        editor.detach()
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertNil(view.documentTextInput)
    }

    func testABlinkMovesOnlyTheCaret() {
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        var updates = 0
        page.onUpdate = { _ in updates += 1 }
        editor.blinkCaret()
        XCTAssertTrue(shapes.isEmpty)
        editor.blinkCaret()
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 7)])
        key("left")
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 6)])
        XCTAssertEqual(updates, 0)
        editor.insert("s", replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(updates, 1)
        XCTAssertEqual(drawn, "one twso")
    }

    func testAScrolledEditorShowsTheLinesInSight() {
        editor.scrollsWithinBounds = true
        editor.setAttributedText(NSAttributedString(string: (0..<40).map { "line \($0)" }.joined(separator: "\n"), attributes: editor.typingAttributes))
        XCTAssertGreaterThan(editor.scrollOffset, 0)
        XCTAssertEqual(page.frame.minY, -editor.scrollOffset - LoomAttributedTextDocument.inkInset.height, accuracy: 0.01)
        XCTAssertTrue(view.masksToBounds)
        XCTAssertLessThan(layout?.lines.count ?? .max, 12)
        XCTAssertEqual(layout?.origins.last?.y ?? 0, editor.typeset.used.maxY, accuracy: 8)
        key("a", main)
        XCTAssertLessThan(shapes.count, 12)
        let event = InputEventStub()
        (event.eventKind, event.eventWindow, event.locationInWindow, event.scrollingDeltaY) = (.scroll, window, CGPoint(x: 60, y: 40), 10_000)
        XCTAssertTrue(window.send(event))
        XCTAssertEqual(editor.scrollOffset, 0)
        XCTAssertEqual(shapes.first?.frame.minY, 0)
        XCTAssertLessThan(layout?.origins.first?.y ?? .infinity, 20)
    }

    func testAnAttachmentKeepsItsPlaceAndIsCopiedAsText() {
        var frames: [LoomTextAttachmentFrame] = [], copied = ""
        LoomTypesetEditor.copiesText = { copied = $0; return true }
        editor.onAttachmentFrames = { frames = $0 }
        editor.insert("a", replacing: NSRange(location: NSNotFound, length: 0))
        editor.insertAttachment(LoomTextInlineAttachment(identifier: "face", size: CGSize(width: 18, height: 18), baselineOffset: 4, text: "(face)"))
        XCTAssertEqual(frames.map(\.frame.size), [CGSize(width: 18, height: 18)])
        XCTAssertEqual(frames.first?.frame.minX ?? 0, editor.caretRect(at: 1).minX, accuracy: 0.01)
        XCTAssertEqual(editor.caretRect(at: 2).minX, editor.caretRect(at: 1).minX + 18, accuracy: 0.01)
        key("a", main)
        key("c", main)
        XCTAssertEqual(copied, "a(face)")
    }
}
#endif
