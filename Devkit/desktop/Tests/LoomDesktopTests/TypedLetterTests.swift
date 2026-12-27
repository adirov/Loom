@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
@_spi(LoomTools) import LoomUI
import XCTest

final class TypedLetterTests: WindowStageTestCase {
    override var size: CGSize { CGSize(width: 200, height: 200) }
    override var title: String { "Chats" }
    private var view: LoomView!
    private var heard: [String] = []
    private var asks = 0

    override func setUpWithError() throws {
        prepareDesktopText()
        Screen.isWindowActive = { true }
        try super.setUpWithError()
        view = try page("state query = \"\"\nSearchField(text: $query).fillWidth().frame(height: 40).id(\"search\")", at: 0)
    }

    override func tearDown() {
        super.tearDown()
        Screen.isWindowActive = loom_host_active
        (view, heard) = (nil, [])
    }

    private func page(_ source: String, at y: CGFloat) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: y, width: 200, height: 100), trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        draw()
        return view
    }

    private func draw() { stageFrames(size, 2, step: 0.5) }

    private func onLetter(_ result: KeyHandlerResult = .invokeNext, _ action: @escaping () -> Void) {
        window.router.setKey(LoomWindowRouter.anyKey, with: self, priority: .supreme) { [unowned self] event in
            heard.append(event.characters ?? "")
            action()
            return result
        }
    }

    private func onLetterSearch(_ result: KeyHandlerResult = .invokeNext) {
        onLetter(result) { [unowned self] in XCTAssertTrue(view.focusField(id: "search")) }
    }

    private func searchInput() -> LoomFocusTarget? {
        XCTAssertTrue(view.focusField(id: "search"))
        defer { leaveTheField() }
        return window.focusTarget
    }

    private func leaveTheField() {
        window.makeFirstResponder(nil)
        (view.surface as? Screen)?.unfocus()
        draw()
    }

    private func type(_ text: String) { text.forEach { $0 == " " ? press("space") : typeText(0, session: 0, text: String($0)) } }
    private func press(_ name: String, _ modifiers: UInt32 = 0) { key(0, UInt32(Screen.keys.firstIndex(of: name)!), modifiers) }
    private var query: String? { view.runtime.value(of: "query")?.asString }

    func testALetterThatOpensASearchStandsInIt() {
        onLetterSearch()
        type("l")
        XCTAssertEqual(query, "l")
        draw()
        XCTAssertTrue(stage.screen.editing)
        XCTAssertEqual(query, "l")
        XCTAssertEqual(heard, ["l"])
    }

    func testLettersTypedBeforeTheNextFrameAllArriveInOrder() {
        onLetterSearch()
        type("Lab 2")
        XCTAssertEqual(query, "Lab 2")
        XCTAssertEqual(heard, ["L"])
    }

    func testLettersSignsAndDigitsOfEveryAlphabetReachTheKeysOfTheWindow() {
        let signs = ["п", "é", "ł", "ش", "語", "@", "#", ":", "?", "!", "(", "\"", "_", "+", "$", "€", "№", "«", "¿", "—", "٣", "/", "7"]
        onLetterSearch()
        for sign in signs {
            view.runtime.set("query", .string(""))
            leaveTheField()
            type(sign)
            XCTAssertEqual(query, sign)
        }
        XCTAssertEqual(heard, signs)
    }

    func testALetterThatAKeyUsesIsNotTyped() {
        onLetterSearch(.invoked)
        type("l")
        XCTAssertEqual(query, "")
        type("a")
        XCTAssertEqual(query, "a")
        XCTAssertEqual(heard, ["l"])
    }

    func testALetterWithoutAFieldIsTypedNowhere() {
        onLetter {}
        type("l@🙂")
        draw()
        XCTAssertEqual(query, "")
        XCTAssertFalse(stage.screen.editing)
        XCTAssertEqual(heard, ["l", "@", "🙂"])
    }

    func testAHeldLetterGoesOnInTheFieldItOpened() {
        onLetterSearch()
        type("l")
        typeText(Screen.repeatedText, session: 0, text: "l")
        XCTAssertEqual(query, "ll")
        XCTAssertEqual(heard, ["l"])
    }

    func testALetterThatOpensAnEditorStandsInIt() throws {
        let editor = LoomTypesetEditor(), message = try page("Rect().fillWidth().fillHeight()", at: 100)
        editor.attach(to: message)
        draw()
        onLetter { [unowned self] in XCTAssertTrue(window.makeFirstResponder(message)) }
        type("Hey you")
        XCTAssertEqual(editor.string, "Hey you")
        XCTAssertEqual(query, "")
        XCTAssertEqual(heard, ["H"])
    }

    func testALetterThatOpensAPaneOfTheHostGoesThere() {
        let sheet = TestSheet(frame: CGRect(x: 0, y: 100, width: 200, height: 100))
        sheet.text = PaneText(caret: .zero, fontSize: 13, ink: Ink(rgb: 0), paper: Ink(rgb: 0xffffff), isSecret: false, composed: "")
        window.root.addSubview(sheet)
        draw()
        onLetter { [unowned self] in XCTAssertTrue(window.makeFirstResponder(sheet)) }
        type("la")
        XCTAssertEqual(sheet.edits, [.insert("l"), .insert("a")])
        XCTAssertEqual(query, "")
    }

    func testALetterReturnsTheKeyboardToTheFieldOfThePage() {
        let field = searchInput()
        window.router.setResponder(with: self, priority: .low, ignoring: LoomWindowRouter.movementKeys) { field }
        for text in ["so", "@ada", ":)"] {
            view.runtime.set("query", .string(""))
            leaveTheField()
            type(text)
            XCTAssertEqual(query, text)
            draw()
            XCTAssertTrue(stage.screen.editing)
        }
    }

    private var offered: UInt32? { (1...Screen.nextSession()).last(where: stage.isOffered) }

    private func leave(_ field: LoomFocusTarget?, after change: () -> Void = {}) {
        asks = 0
        window.router.setResponder(with: self, priority: .low, ignoring: LoomWindowRouter.movementKeys) { [unowned self] in
            asks += 1
            return field
        }
        window.makeFirstResponder(field)
        draw()
        change()
        leaveTheField()
    }

    func testAnInputMethodComposesItsFirstLetterInTheFieldOfThePage() throws {
        let editor = LoomTypesetEditor(), message = try page("Rect().fillWidth().fillHeight()", at: 100)
        editor.attach(to: message)
        for (field, text) in [(searchInput(), { [unowned self] in query }), (message, { editor.string })] as [(LoomFocusTarget?, () -> String?)] {
            leave(field)
            let session = try XCTUnwrap(offered)
            XCTAssertEqual(asks, 0, "a page may open its field when it's asked for it")
            for part in ["に", "にほん"] {
                typeText(1, session: session, text: part, selected: part.count..<part.count)
                draw()
                XCTAssertEqual(text(), part)
            }
            typeText(0, session: session, text: "日本")
            type(" 2")
            XCTAssertEqual(text(), "日本 2")
            XCTAssertEqual(asks, 1)
        }
    }

    func testAnInputMethodWithoutTextLeavesTheKeyboardWhereItIs() throws {
        leave(searchInput())
        let session = try XCTUnwrap(offered)
        var presses = 0
        window.router.setKey(49, with: self, priority: .low) { _ in
            presses += 1
            return .invoked
        }
        for (kind, text) in [(0, ""), (1, ""), (2, ""), (4, "copied"), (0, "\u{3000}"), (0, " ")] as [(UInt32, String)] {
            typeText(kind, session: session, text: text)
            XCTAssertNil(window.focusTarget, "\(kind) \(text)")
        }
        XCTAssertEqual(presses, 2)
        XCTAssertEqual(query, "")
    }

    func testAnInputMethodIsOfferedOnlyAFieldThatTakesItsText() throws {
        for (kind, isOffered) in [("TextField(text: $code)", true), ("TextField(text: $code).secure()", false), ("TextField(text: $code).disabled(locked)", false),
                                  ("CodeField(count: 4, code: $code)", false), ("KeyEntry(text: code, selection: [0, 0])", false)] {
            let other = try page("state code = \"\"\nstate locked = false\n\(kind).fillWidth().frame(height: 40).id(\"code\")", at: 100)
            XCTAssertTrue(other.focusField(id: "code"), kind)
            leave(window.focusTarget) {
                XCTAssertNil(offered, "\(kind) has the keyboard")
                other.runtime.set("locked", .bool(true))
                (other.surface as? Screen)?.unfocus()
            }
            XCTAssertFalse(stage.isTyping || stage.screen.editing, kind)
            XCTAssertEqual(offered != nil, isOffered, kind)
            other.removeFromSuperview()
            draw()
            XCTAssertNil(offered, "\(kind) is gone")
        }
        let editor = LoomTypesetEditor(), message = try page("Rect().fillWidth().fillHeight()", at: 100)
        editor.attach(to: message)
        for isEditable in [true, false] {
            leave(message) { editor.isEditable = isEditable }
            XCTAssertEqual(offered != nil, isEditable)
        }
    }

    private final class Page: LoomScreenHost {
        var asksForItsField = false
        private weak var field: LoomFocusTarget?

        init(_ view: LoomHostView, field: LoomFocusTarget?) {
            self.field = field
            super.init()
            installView(view)
        }

        override func becomeFirstResponder() -> Bool? { asksForItsField }
        override func firstResponder() -> LoomFocusTarget? { field }
    }

    func testAnInputMethodIsOfferedAFieldThatHadTheKeyboardBeforeItsPageAppeared() throws {
        let field = try XCTUnwrap(searchInput()), page = Page(view, field: field), lock = Page(try self.page("Text(\"Locked\")", at: 100), field: nil)
        for asks in [true, false] {
            page.asksForItsField = asks
            window.makeFirstResponder(field)
            draw()
            page.viewDidAppear(false)
            lock.viewDidAppear(false)
            draw()
            leaveTheField()
            XCTAssertNil(offered, "the page in front has no field")
            lock.viewWillDisappear(false)
            draw()
            XCTAssertNotNil(offered)
            page.viewWillDisappear(false)
            draw()
            XCTAssertNil(offered)
        }
    }

    func testAnInputMethodIsOfferedTheFieldOfThePageWhenTheSearchInItCloses() throws {
        let field = try XCTUnwrap(searchInput()), whole = LoomHostView(frame: CGRect(origin: .zero, size: size)), page = Page(whole, field: field)
        let search = try self.page("state word = \"\"\nTextField(text: $word).fillWidth().frame(height: 40).id(\"word\")", at: 100)
        window.root.addSubview(whole)
        for part in [view, search] as [LoomView] { whole.addSubview(part) }
        page.viewDidAppear(false)
        window.makeFirstResponder(field)
        draw()
        window.router.setResponder(with: search, priority: .modal) { nil }
        XCTAssertTrue(search.focusField(id: "word"))
        draw()
        window.router.removeResponder(of: search)
        search.removeFromSuperview()
        leaveTheField()
        let session = try XCTUnwrap(offered)
        typeText(1, session: session, text: "に", selected: 1..<1)
        XCTAssertEqual(query, "に")
    }

    func testAnInputMethodIsOfferedNothingBehindAPageAMenuOrAViewThatTakesTheKeys() throws {
        XCTAssertNil(offered)
        let field = searchInput(), front = NSObject()
        leave(field)
        XCTAssertNotNil(offered)
        window.router.setResponder(with: front, priority: .modal) { nil }
        draw()
        XCTAssertNil(offered, "another page is in front")
        window.router.removeResponder(of: front)
        draw()
        XCTAssertNotNil(offered)
        for hint in [nil, "Press Esc to exit"] {
            view.inputCaptureHint = hint
            window.makeFirstResponder(view)
            draw()
            XCTAssertEqual(offered != nil, hint == nil, "a view that captures the input keeps its letters")
        }
        let other = try page("Text(\"Readable text\").selectable().id(\"words\")", at: 100), words = try XCTUnwrap(other.element(id: "words"))
        let place = other.convert(other.rect(of: words), to: nil)
        leave(field)
        other.setTextSelection(words, NSRange(location: 0, length: 13))
        draw()
        XCTAssertNotNil(offered)
        for kind: UInt32 in 1...2 { mouse(kind, Float(place.midX), Float(place.midY), 1, 1, 0) }
        draw()
        XCTAssertTrue(stage.screen.showsMenu)
        XCTAssertFalse(stage.isTyping || stage.screen.editing)
        XCTAssertNil(offered)
    }

    func testAMovementOrAShortcutLeavesTheKeyboardWhereItIs() throws {
        let field = searchInput()
        window.router.setResponder(with: self, priority: .low, ignoring: LoomWindowRouter.movementKeys) { field }
        for (name, modifiers) in [("down", 0), ("escape", 0), ("space", 0), ("f", 2), ("f", 4), ("f", 2 | 16)] as [(String, UInt32)] {
            press(name, modifiers)
            XCTAssertNil(window.focusTarget, name)
        }
        type(" \u{a0}")
        XCTAssertNil(window.focusTarget)
        draw()
        XCTAssertFalse(stage.screen.editing)
        XCTAssertEqual(query, "")
    }

    func testThePageInFrontKeepsLettersFromTheFieldBehindIt() {
        let field = searchInput()
        window.router.setResponder(with: view, priority: .low) { field }
        window.router.setResponder(with: self, priority: .modal) { nil }
        type("so")
        XCTAssertEqual(query, "")
        window.router.removeResponder(of: self)
        type("so")
        XCTAssertEqual(query, "so")
    }

    func testALetterForAnOpenMenuStaysThere() {
        onLetterSearch()
        for kind: UInt32 in 1...2 { mouse(kind, 60, 20, 1, 1, 0) }
        XCTAssertTrue(stage.screen.showsMenu)
        type("z")
        XCTAssertEqual(query, "")
        XCTAssertEqual(heard, [])
    }

    func testAShortcutThatOpensAFieldTypesNothing() throws {
        onLetterSearch()
        press("f", 2)
        draw()
        XCTAssertTrue(stage.screen.editing)
        XCTAssertEqual(query, "")
        XCTAssertEqual(heard, ["f"])
    }
}
