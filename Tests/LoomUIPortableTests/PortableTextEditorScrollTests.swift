#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableTextEditorScrollTests: XCTestCase {
    private final class Pane: LoomHostView {
        var offset = CGFloat.zero { didSet { subviews.first?.setFrameOrigin(CGPoint(x: 0, y: -offset)) } }

        func reveal(_ rect: CGRect) {
            offset += rect.minY < 0 ? rect.minY : max(0, rect.maxY - bounds.height)
        }
    }

    private let window = LoomViewWindow(size: CGSize(width: 300, height: 300))
    private let scroll = Pane(frame: CGRect(x: 20, y: 80, width: 200, height: 60))
    private let document = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 60))
    private var view: LoomView!
    private var editor: LoomTypesetEditor!

    override func setUpWithError() throws {
        window.root.addSubview(scroll)
        scroll.addSubview(document)
        view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), frame: document.bounds, trust: .app)
        document.addSubview(view)
        editor = LoomTypesetEditor()
        editor.caretBlinkInterval = 0
        editor.onTextChange = { [unowned self] in
            let size = CGSize(width: 200, height: max(60, editor.contentSize.height))
            document.setFrameSize(size)
            view.setFrameSize(size)
        }
        editor.revealHandler = { [unowned self] in
            scroll.reveal(view.convert($0, to: scroll))
            return true
        }
        editor.attach(to: view)
        window.makeFirstResponder(view)
    }

    override func tearDown() { editor.detach() }

    private func type(_ text: String) { editor.insert(text, replacing: NSRange(location: NSNotFound, length: 0)) }

    private func lines(_ word: String = "line") -> String { (1 ... 20).map { "\(word) \($0)" }.joined(separator: "\n") }

    private var end: Int { editor.string.utf16.count }

    private func shows(_ index: Int) -> Bool { scroll.bounds.insetBy(dx: -1, dy: -1).contains(view.convert(editor.caretRect(at: index), to: scroll)) }

    private func key(_ name: String, _ modifiers: LoomModifierFlags = []) {
        XCTAssertTrue(window.send(InputEventStub(.keyDown, in: window, key: LoomKeyNames.code(of: name) ?? 0, modifiers: modifiers)))
    }

    private func pointer(_ kind: LoomEventKind, atHeight y: CGFloat) {
        XCTAssertTrue(window.send(InputEventStub(kind, in: window, at: scroll.convert(CGPoint(x: 150, y: y), to: nil))))
    }

    private func wait(for condition: () -> Bool) {
        let limit = Date().addingTimeInterval(5)
        while !condition(), Date() < limit { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
    }

    func testTheCaretRestsWhileItsWindowOrTheAppIsInactive() {
        defer { LoomPortableInput.shared.isActive = true }
        let state = { [self] in [editor.caretPaint().count, view.subviews.contains { $0.blink != nil } ? 1 : 0] }
        window.isKeyWindow = true
        editor.caretBlinkInterval = 0.5
        _ = RunLoop.main.run(mode: .default, before: .distantPast)
        XCTAssertEqual(state(), [1, 1])
        for toggle in [{ self.window.isKeyWindow = $0 }, { LoomPortableInput.shared.isActive = $0 }, { self.window.isMiniaturized = !$0 }, { self.window.isVisible = $0 }, { self.scroll.isHidden = !$0 }, { self.editor.isEditable = $0 }] as [(Bool) -> Void] {
            toggle(false)
            XCTAssertEqual(state(), [0, 0])
            toggle(true)
            XCTAssertEqual(state(), [1, 1])
        }
        type("hello")
        editor.select(NSRange(location: 1, length: 3))
        XCTAssertEqual(state(), [0, 0])
        editor.select(NSRange(location: 2, length: 0))
        XCTAssertEqual(state(), [1, 1])
    }

    func testTheViewFollowsTheCaret() {
        type(lines())
        XCTAssertEqual(scroll.offset, document.frame.height - 60, accuracy: 4)
        XCTAssertTrue(shows(end))
        key("home", .command)
        XCTAssertTrue(shows(0))
        for _ in 1 ..< 20 {
            key("down")
            XCTAssertTrue(shows(editor.selection.location))
        }
        XCTAssertGreaterThan(scroll.offset, 100)
        editor.select(NSRange(location: 0, length: 0))
        XCTAssertTrue(shows(0))
        key("end", [.command, .shift])
        XCTAssertTrue(shows(end))
        type("\nnew")
        type("\n")
        XCTAssertTrue(shows(end))
    }

    func testPageKeysUseTheScrollWindowInsteadOfTheWholeDocument() {
        type(lines())
        XCTAssertGreaterThan(view.bounds.height, scroll.bounds.height * 2)
        key("pageup", .shift)
        let first = editor.selection.location
        XCTAssertGreaterThan(first, end / 2)
        XCTAssertLessThan(first, end)
        XCTAssertTrue(shows(first))
        key("pageup", .shift)
        XCTAssertLessThan(editor.selection.location, first)
        XCTAssertTrue(shows(editor.selection.location))
        key("pagedown", .shift)
        XCTAssertEqual(editor.selection, NSRange(location: first, length: end - first))
        key("pagedown", .shift)
        XCTAssertEqual(editor.selection, NSRange(location: end, length: 0))
        XCTAssertTrue(shows(end))
    }

    func testReversingPageSelectionFromATallLineReturnsToItsAnchor() {
        let text = NSMutableAttributedString(string: String(repeating: "a\n", count: 12), attributes: editor.defaultAttributes)
        text.addAttribute(.font, value: LoomFont.systemFont(ofSize: 36), range: NSRange(location: 8, length: 1))
        editor.setAttributedText(text)
        let row = editor.caretRect(at: 0).height
        XCTAssertGreaterThan(editor.caretRect(at: 8).height, row)
        scroll.setFrameSize(CGSize(width: 200, height: 5 * row))
        editor.select(NSRange(location: 0, length: 0))
        key("pagedown", .shift)
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 8))
        key("pageup", .shift)
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 0))
    }

    func testASelectionDraggedPastAnEdgeScrollsUntilItsEnd() {
        type(lines())
        editor.select(NSRange(location: 0, length: 0))
        XCTAssertEqual(scroll.offset, 0, accuracy: 4)
        pointer(.primaryDown, atHeight: 8)
        pointer(.primaryDragged, atHeight: 90)
        XCTAssertGreaterThan(scroll.offset, 0)
        let first = scroll.offset
        wait { NSMaxRange(editor.selection) == end }
        XCTAssertEqual(NSMaxRange(editor.selection), end)
        XCTAssertLessThan(editor.selection.location, 10)
        XCTAssertGreaterThan(scroll.offset, first)
        XCTAssertTrue(shows(end))
        pointer(.primaryDragged, atHeight: -30)
        wait { scroll.offset == 0 }
        XCTAssertEqual(scroll.offset, 0)
        XCTAssertLessThan(NSMaxRange(editor.selection), 10)
        pointer(.primaryDragged, atHeight: 90)
        pointer(.primaryUp, atHeight: 90)
        let released = scroll.offset
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(scroll.offset, released)
        editor.select(NSRange(location: 0, length: 0))
        pointer(.primaryDown, atHeight: 8)
        pointer(.primaryDragged, atHeight: 90)
        XCTAssertNotNil(LoomDragScroll.timer)
        editor.detach()
        wait { LoomDragScroll.timer?.isValid != true }
        XCTAssertNotEqual(LoomDragScroll.timer?.isValid, true)
    }

    func testAViewScrolledByHandStaysWhileTheCaretStands() {
        type(lines())
        scroll.offset = 0
        editor.caretColor = .white
        editor.layout()
        view.setFrameSize(CGSize(width: 190, height: document.frame.height))
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        XCTAssertEqual(scroll.offset, 0)
        key("left")
        XCTAssertTrue(shows(end - 1))
    }

    func testAnEditorWithoutTheKeyboardLeavesTheViewAlone() {
        type(lines())
        window.makeFirstResponder(nil)
        scroll.offset = 0
        editor.select(NSRange(location: end, length: 0))
        XCTAssertEqual(scroll.offset, 0)
    }

    func testRightToLeftLinesAreFollowedToo() {
        editor.alignsParagraphsByWritingDirection = true
        editor.interfaceRightToLeft = true
        type(lines("שורה"))
        XCTAssertTrue(shows(end))
        key("home", .command)
        XCTAssertTrue(shows(0))
    }

    func testAnEditorWithoutARevealHandlerStaysWhereItIs() {
        window.root.addSubview(view)
        view.frame = CGRect(x: 20, y: 10, width: 200, height: 60)
        editor.onTextChange = nil
        editor.revealHandler = nil
        window.makeFirstResponder(view)
        type(lines())
        for (kind, y) in [(LoomEventKind.primaryDown, 5.0), (.primaryDragged, 90), (.primaryUp, 90)] {
            XCTAssertTrue(window.send(InputEventStub(kind, in: window, at: view.convert(CGPoint(x: 10, y: y), to: nil))))
        }
        XCTAssertGreaterThan(editor.selection.length, 0)
        XCTAssertEqual(view.frame, CGRect(x: 20, y: 10, width: 200, height: 60))
    }
}
#endif
