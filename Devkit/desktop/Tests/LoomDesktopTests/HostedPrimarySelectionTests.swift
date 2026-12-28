@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class HostedPrimarySelectionTests: HostedEditorTestCase {
    private final class SelectingWindow: LoomViewWindow {
        var selection: String?
        override var selectedText: String? { selection }
    }

    private lazy var shown = SelectingWindow(size: size)
    private var page: LoomView!
    private var offered: [String] = []
    private var pastes = 0

    override func setUpWithError() throws {
        try super.setUpWithError()
        hold(Screen.offerSelection, { [unowned self] in offered.append($0) }) { Screen.offerSelection = $0 }
        hold(Screen.pasteSelection, { [unowned self] in pastes += 1 }) { Screen.pasteSelection = $0 }
        let source = "state name = \"\"\nTextField(text: $name).fillWidth().frame(height: 40).id(\"field\")"
        page = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 20, y: 10, width: 200, height: 40), trust: .app)
        try mountEditor(frame: CGRect(x: 20, y: 100, width: 300, height: 160), extra: [page], in: shown)
        editor.setAttributedText(NSAttributedString(string: "one two\nthree four", attributes: editor.typingAttributes))
        settle()
    }

    private func point(_ index: Int) -> CGPoint {
        let caret = view.convert(editor.caretRect(at: index), to: nil)
        return CGPoint(x: caret.minX, y: caret.midY)
    }

    private func press(_ start: CGPoint, to end: CGPoint? = nil, button: UInt32 = 0, clicks: UInt32 = 1, modifiers: UInt32 = 0) {
        let end = end ?? start
        mouse(1, Float(start.x), Float(start.y), button, clicks, modifiers)
        if end != start { mouse(0, Float(end.x), Float(end.y), button + 1, 1, modifiers) }
        mouse(2, Float(end.x), Float(end.y), button, clicks, modifiers)
        settle()
    }

    private var session: UInt32 { Screen.nextSession() - 1 }

    private func pasted(_ text: String, session: UInt32? = nil) { XCTAssertTrue(stage.takesText(4, session: session ?? self.session, text: text)) }

    func testAFieldThatWaitsAsksForTheKeyboardOnceForEachPress() {
        let host = TestRenderWindow(), shown = RenderWindows.current
        (host.screen, host.stage, RenderWindows.current) = (stage.screen, stage, host)
        defer { RenderWindows.current = shown }
        func asks(_ change: () -> Void) -> [Bool?] {
            host.keyboards = []
            change()
            settle()
            return host.keyboards.filter { $0 != false }
        }
        view.opensKeyboard = false
        XCTAssertEqual(asks { window.makeFirstResponder(view) }, [])
        XCTAssertFalse(host.keyboards.isEmpty)
        for _ in 0..<2 { XCTAssertEqual(asks { press(point(4)) }, [true]) }
        XCTAssertEqual(asks { view.opensKeyboard? = true }, [true])
        view.opensKeyboard = nil
        XCTAssertEqual(Set(asks { press(point(5)) }), [nil])
        XCTAssertNil(view.opensKeyboard)
    }

    func testAMouseSelectionInAnEditorIsOffered() {
        press(point(4))
        XCTAssertEqual(offered, [])
        press(point(4), to: point(7))
        press(point(9), clicks: 2)
        press(point(4), to: point(13))
        XCTAssertEqual(offered, ["two", "three", "two\nthree"])
        press(point(0))
        press(point(3), modifiers: 1)
        XCTAssertEqual(offered.dropFirst(3), ["one"])
        editor.select(NSRange(location: 0, length: 7))
        settle()
        XCTAssertEqual(offered.count, 4)
    }

    func testASelectionOfTheAppIsOfferedWhenAPressOrAKeyChangesIt() {
        var kept: String?, released: String? = "from a message"
        for kind in [LoomEventKind.primaryDown, .primaryUp] {
            window.router.setPointer(kind, with: self, priority: .low) { [unowned self] _ in
                shown.selection = kind == .primaryDown ? kept : released
                return .invoked
            }
        }
        let start = CGPoint(x: 5, y: 5)
        press(start, clicks: 2)
        press(start, to: CGPoint(x: 390, y: 290))
        XCTAssertEqual(offered, ["from a message", "from a message"])
        kept = released
        press(start)
        released = nil
        press(start)
        XCTAssertEqual(offered.count, 2)
        window.router.setKey(124, with: self, priority: .low) { [unowned self] _ in
            shown.selection = "from two messages"
            return .invoked
        }
        for _ in 0..<2 { _ = stage.takesKey("right", modifiers: 1) }
        XCTAssertEqual(offered.dropFirst(2), ["from two messages"])
    }

    func testAKeyboardSelectionInAnEditorIsOffered() {
        press(point(7))
        XCTAssertEqual(offered, [])
        XCTAssertTrue(stage.takesKey("home", modifiers: 1))
        XCTAssertEqual(offered, ["one two"])
        XCTAssertTrue(stage.takesKey("left", modifiers: 0))
        XCTAssertTrue(stage.takesKey("c", modifiers: 16))
        XCTAssertEqual(offered, ["one two"])
        XCTAssertTrue(stage.takesKey("a", modifiers: 16))
        XCTAssertEqual(offered, ["one two", "one two\nthree four"])
    }

    func testASecureEditorOffersNothingByMouseOrKey() {
        view.setAccessibilitySubrole(.secureTextField)
        press(point(4), to: point(7))
        XCTAssertTrue(stage.takesKey("home", modifiers: 1))
        XCTAssertTrue(stage.takesKey("a", modifiers: 16))
        XCTAssertEqual(offered, [])
    }

    func testAnEditorOffersWhatIsSelectedWhenThePointerLeavesIt() {
        press(point(14), to: CGPoint(x: 390, y: 290))
        XCTAssertEqual(offered, ["four"])
    }

    func testStyledTextIsOfferedAsPlainText() {
        let text = NSMutableAttributedString(string: "plain bold", attributes: editor.typingAttributes)
        text.addAttribute(.font, value: LoomFont.boldSystemFont(ofSize: 15), range: NSRange(location: 6, length: 4))
        var picture = editor.typingAttributes
        picture[.attachment] = LoomTextInlineAttachment(identifier: "smile", size: CGSize(width: 18, height: 18), text: ":)")
        text.append(NSAttributedString(string: "\u{fffc}", attributes: picture))
        editor.setAttributedText(text)
        settle()
        press(point(3), to: point(11))
        XCTAssertEqual(offered, ["in bold:)"])
    }

    func testAMiddleClickPastesIntoAnEditorAtThePointer() {
        press(point(3), button: 2)
        XCTAssertEqual(pastes, 1)
        XCTAssertTrue(stage.isTyping)
        XCTAssertEqual(editor.selection, NSRange(location: 3, length: 0))
        let session = session
        pasted(" and a half", session: session)
        XCTAssertEqual(editor.string, "one and a half two\nthree four")
        press(point(0), to: point(3))
        press(point(24), button: 2)
        pasted(" times", session: session)
        XCTAssertEqual(editor.string, "one and a half two\nthree times four")
        XCTAssertEqual(offered, ["one"])
    }

    func testAMiddleClickMovesTheKeysFromAFieldToTheEditor() throws {
        XCTAssertTrue(page.focusField(id: "field"))
        settle()
        XCTAssertFalse(stage.isTyping)
        let menu = try XCTUnwrap(DocumentMenu.show([.string("One")], from: stage.screen, over: page, .init(picked: { _ in })))
        defer { menu.close() }
        press(point(18), button: 2)
        XCTAssertFalse(menu.isShown)
        XCTAssertEqual(pastes, 0)
        XCTAssertEqual(page.focusedFieldId, "field")
        press(point(18), button: 2)
        XCTAssertTrue(stage.isTyping)
        pasted("!")
        XCTAssertEqual(editor.string, "one two\nthree four!")
        XCTAssertEqual(page.runtime.value(of: "name"), .string(""))
    }

    func testAMiddleClickEndsACompositionBeforeItPastes() {
        press(point(18))
        XCTAssertTrue(stage.takesText(1, session: session, text: "ni", selected: 2..<2))
        press(point(0), button: 2)
        pasted("zero ")
        XCTAssertEqual(editor.string, "zero one two\nthree fourni")
        XCTAssertEqual(editor.markedRange.location, NSNotFound)
    }

    func testAMiddleClickLeavesAnEditorThatOnlyShows() {
        editor.isEditable = false
        press(point(3), button: 2)
        XCTAssertFalse(stage.isTyping)
        XCTAssertEqual(pastes, 0)
        press(point(4), to: point(7))
        XCTAssertEqual(offered, ["two"])
    }

    func testAMiddleClickPastesNothingWhereTheSystemHasNoSelection() {
        (Screen.offerSelection, Screen.pasteSelection) = (nil, nil)
        press(point(3), button: 2)
        XCTAssertFalse(stage.isTyping)
        XCTAssertEqual(editor.selection.length, 0)
        press(point(4), to: point(7))
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
    }

    func testOnlyTheMainButtonPressesAViewAndDragsASelection() {
        var kinds: [LoomEventKind] = []
        view.onHostPrimaryPointer = { event, _ in
            kinds.append(event.eventKind)
            return true
        }
        for button: UInt32 in [2, 3] { press(point(4), to: point(7), button: button) }
        XCTAssertEqual(kinds, [])
        press(point(4), to: point(7))
        XCTAssertEqual(kinds, [.primaryDown, .primaryDragged, .primaryUp])
    }

    func testExternalTextHoversAndDropsIntoHostedEditorAndNestedField() throws {
        let screen = stage.screen
        let target = point(4)
        screen.carry(DraggedContent(text: ""))
        screen.dragFiles(to: target)
        settle()
        XCTAssertEqual(editor.dropCaretIndex, 4)
        screen.dragFiles(to: CGPoint(x: 390, y: 290))
        XCTAssertNil(editor.dropCaretIndex)
        screen.dragFiles(to: target)
        XCTAssertEqual(editor.dropCaretIndex, 4)
        screen.dragFiles(to: nil)
        XCTAssertNil(editor.dropCaretIndex)

        screen.carry(DraggedContent(text: "big "))
        XCTAssertTrue(screen.dropFiles(at: target))
        settle()
        XCTAssertNil(editor.dropCaretIndex)
        XCTAssertEqual(editor.string, "one big two\nthree four")
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 4))
        XCTAssertTrue(stage.isTyping)
        XCTAssertTrue(editor.performCommand("undo:"))
        XCTAssertEqual(editor.string, "one two\nthree four")

        let fieldPoint = CGPoint(x: 60, y: 30)
        screen.carry(DraggedContent(text: ""))
        screen.dragFiles(to: fieldPoint)
        let pageScreen = try XCTUnwrap(page.surface as? Screen)
        XCTAssertNotNil(pageScreen.painter.fieldDrop)
        screen.carry(DraggedContent(text: "hello"))
        XCTAssertTrue(screen.dropFiles(at: fieldPoint))
        settle()
        XCTAssertNil(pageScreen.painter.fieldDrop)
        XCTAssertEqual(page.runtime.value(of: "name"), .string("hello"))
        XCTAssertFalse(stage.isTyping)

        editor.isEditable = false
        screen.carry(DraggedContent(text: ""))
        screen.dragFiles(to: target)
        XCTAssertNil(editor.dropCaretIndex)
        screen.carry(DraggedContent(text: "nope"))
        XCTAssertFalse(screen.dropFiles(at: target))
        XCTAssertEqual(editor.string, "one two\nthree four")

        editor.isEditable = true
        let cover = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(cover)
        settle()
        screen.carry(DraggedContent(text: "blocked"))
        XCTAssertFalse(screen.dropFiles(at: target))
        XCTAssertFalse(screen.dropFiles(at: fieldPoint))
        XCTAssertEqual(editor.string, "one two\nthree four")
        XCTAssertEqual(page.runtime.value(of: "name"), .string("hello"))
    }
}
