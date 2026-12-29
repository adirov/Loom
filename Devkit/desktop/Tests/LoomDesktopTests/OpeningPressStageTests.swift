@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class OpeningPressStageTests: LayerWindowTestCase {
    private static let page = """
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 60, height: 40).pressScale(0.9).tapOnPress().onTap { emit("open") }
            .onPress { emit("press", pressed, x, y) }.onLongPress { emit("hold") }.id("opener")
    }.fillWidth().fillHeight()
    """
    private let beside = CGPoint(x: 380, y: 380), over = CGPoint(x: 320, y: 200)
    private var view: LoomView!
    private var menu: LoomMenuPresenter!
    private var opensMenu = true, isActive = true
    private var events: [String] = [], picked: [[Int]] = [], titles = ["Reply", "Copy", "Delete"], submenus: [String: [LoomMenuEntry]] = [:]

    override func setUp() {
        super.setUp()
        size = CGSize(width: 400, height: 400)
        Screen.isWindowActive = { [unowned self] in isActive }
    }

    override func tearDown() {
        for active in [true, false, true] { LoomPortableInput.shared.isActive = active }
        LoomMenuPresenter.closeAll()
        super.tearDown()
        Screen.isWindowActive = loom_host_active
        (view, menu) = (nil, nil)
    }

    private func draw() { frame(Float(size.width), Float(size.height), 1, LoomHostClock.now) }

    private func settle() { stageFrames(size, 4, step: 0.5) }

    private func open(_ source: String = OpeningPressStageTests.page) throws {
        view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 20, y: 30, width: 300, height: 300), trust: .app)
        view.onEmit = { [unowned self] name, arguments in
            events.append(([name] + arguments.map(\.text)).joined(separator: " "))
            if opensMenu, name == "open" { showMenu(view.pressTapEvent ?? view.activationEvent) }
        }
        window = LoomViewWindow(size: size)
        window.setFrameOrigin(CGPoint(x: 700, y: 500))
        try openWindow("Loom", with: view, in: window)
        settle()
    }

    private func openBesideAWebPage() throws -> TestSheet {
        try open()
        let pane = TestSheet(frame: CGRect(x: 260, y: 40, width: 120, height: 300)), picture = loom_image_create()
        window.root.addSubview(pane)
        pane.picture = picture
        addTeardownBlock { loom_image_close(picture) }
        settle()
        return pane
    }

    private func showMenu(_ event: LoomInputEvent?) {
        guard let event, let context = view?.context, let made = try? makeMenu(titles.map { LoomMenuEntry(title: $0, submenu: submenus[$0] ?? []) }, context: context) else { return XCTFail("The tap runs inside a press") }
        menu = made
        menu.onPick = { [unowned self] in picked.append($0) }
        menu.show(event: event, from: view)
    }

    private func center(_ id: String, of view: LoomView) throws -> CGPoint {
        let rect = view.rect(of: try XCTUnwrap(view.element(id: id), id))
        return view.convert(CGPoint(x: rect.midX, y: rect.midY), to: nil)
    }

    private func row(_ index: Int) throws -> CGPoint { try center("menu.\(index)", of: try XCTUnwrap(menu?.levels.first).content) }
    private func down(_ p: CGPoint, button: UInt32 = 0) { mouse(1, Float(p.x), Float(p.y), button, 1, 0) }
    private func hold(_ p: CGPoint) { mouse(0, Float(p.x), Float(p.y), 1, 0, 0) }
    private func up(_ p: CGPoint, button: UInt32 = 0) { mouse(2, Float(p.x), Float(p.y), button, 1, 0) }
    private func painter() throws -> Painter { try XCTUnwrap(view.surface as? Screen).painter }

    private func click(_ p: CGPoint, button: UInt32 = 0) {
        mouse(0, Float(p.x), Float(p.y), 0, 0, 0)
        down(p, button: button)
        up(p, button: button)
    }

    private func pressOpener() throws -> CGPoint {
        let start = try center("opener", of: view)
        down(start)
        settle()
        return start
    }

    func testNothingUnderAnOpenMenuShowsAHint() throws {
        try open(#"Rect().fillWidth().fillHeight().tooltip("Tip")"#)
        view.onHostSecondaryPointer = { [unowned self] event, _ in
            showMenu(event)
            return true
        }
        func rest(at p: CGPoint) -> String? {
            mouse(0, Float(p.x), Float(p.y), 0, 0, 0)
            settle()
            return stage.screen.tooltip?.text
        }
        XCTAssertEqual(rest(at: CGPoint(x: 40, y: 50)), "Tip")
        down(CGPoint(x: 40, y: 50), button: 1)
        up(CGPoint(x: 40, y: 50), button: 1)
        XCTAssertNil(stage.screen.tooltip)
        XCTAssertNil(rest(at: CGPoint(x: 300, y: 300)))
        LoomMenuPresenter.closeAll()
        XCTAssertEqual(rest(at: CGPoint(x: 290, y: 300)), "Tip")
    }

    func testThePressThatOpensAMenuChoosesTheItemWhereItEnds() throws {
        try open()
        for index in 0..<3 {
            (events, picked) = ([], [])
            _ = try pressOpener()
            let item = try row(index)
            hold(CGPoint(x: item.x - 20, y: item.y))
            hold(item)
            settle()
            XCTAssertEqual(picked, [])
            XCTAssertNotNil(try painter().presses.target, "the button looks pressed until the release")
            up(item)
            XCTAssertEqual(picked, [[index]])
            XCTAssertTrue(menu.isClosed)
            XCTAssertNil(try painter().presses.target)
            let end = view.convert(item, from: nil)
            XCTAssertEqual(events, ["press true 30 20", "open", "press false \(Int(end.x)) \(Int(end.y))"])
            settle()
        }
    }

    func testAShortClickOpensTheMenuAndTheNextClickChooses() throws {
        try open()
        up(try pressOpener())
        settle()
        XCTAssertFalse(menu.isClosed)
        XCTAssertEqual(picked, [])
        XCTAssertEqual(events, ["press true 30 20", "open", "press false 30 20"])
        click(try row(2))
        XCTAssertEqual(picked, [[2]])
        XCTAssertTrue(menu.isClosed)
    }

    private func openMenuAboveAField(throughWindow: Bool) throws -> (LoomView, LoomTypesetEditor) {
        try open()
        let field = LoomView(document: try LoomCompiler.compile("Rect()"), frame: CGRect(x: 20, y: 350, width: 300, height: 40), trust: .app), editor = LoomTypesetEditor()
        window.root.addSubview(field)
        editor.attach(to: field)
        addTeardownBlock { editor.detach() }
        up(try pressOpener())
        settle()
        if throughWindow {
            menu.usesWindowKeyboardRouting = true
            window.router.setKey(LoomWindowRouter.anyKey, with: self, priority: .modal) { [unowned self] in menu.isClosed ? .rejected : menu.handleKeyDown($0) ? .invoked : .rejected }
        }
        XCTAssertTrue(window.makeFirstResponder(field))
        settle()
        return (field, editor)
    }

    private func typeAndChooseAboveAField(throughWindow: Bool) throws {
        let (field, editor) = try openMenuAboveAField(throughWindow: throughWindow)
        field.onHostSecondaryPointer = { _, _ in XCTFail("The Menu key reached the covered field"); return true }
        try press("menu")
        typeText(0, session: 0, text: "d")
        XCTAssertEqual(menu.levels.first?.selected, 2)
        XCTAssertEqual(editor.string, "")
        click(try row(1))
        XCTAssertEqual(picked, [[1]])
        settle()
        XCTAssertTrue(window.firstResponder === field)
        typeText(0, session: 0, text: "d")
        XCTAssertEqual(editor.string, "d")
    }

    func testAnOpenMenuTakesTheLettersAndAClickInItLeavesTheKeyboardInTheField() throws { try typeAndChooseAboveAField(throughWindow: false) }
    func testAMenuThatHearsTheKeysOfTheWindowTakesTheLettersToo() throws { try typeAndChooseAboveAField(throughWindow: true) }

    func testASpaceOverAnOpenMenuBelongsToTheNameOfARowAndNotToTheField() throws {
        titles = ["Copy", "Copy Link", "Delete"]
        for throughWindow in [false, true] {
            picked = []
            let (_, editor) = try openMenuAboveAField(throughWindow: throughWindow)
            typeText(0, session: 0, text: " ")
            typeText(Screen.repeatedText, session: 0, text: " ")
            XCTAssertNil(menu.levels.first?.selected)
            for letter in "copy l" { typeText(0, session: 0, text: String(letter)) }
            XCTAssertEqual(menu.levels.first?.selected, 1)
            XCTAssertEqual(editor.string, "")
            LoomDesktop.key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "enter"))), 0)
            settle()
            XCTAssertEqual(picked, [[1]])
            typeText(0, session: 0, text: " ")
            XCTAssertEqual(editor.string, " ")
        }
    }

    func testAHeldReturnKeyChoosesNothingInTheSubmenuItOpensAndReachesNothingBehindTheMenu() throws {
        submenus = ["Reply": [LoomMenuEntry(title: "Now"), LoomMenuEntry(title: "Later")]]
        let (field, _) = try openMenuAboveAField(throughWindow: false)
        var sent = 0
        window.router.setKey(36, with: field, priority: .low) { _ in sent += 1; return .invoked }
        try press("down")
        for modifiers: UInt32 in [0, 32, 32] { try press("enter", modifiers) }
        XCTAssertEqual(menu.levels.map(\.selected), [0, 0])
        XCTAssertEqual(picked, [])
        for modifiers: UInt32 in [0, 32, 32] { try press("enter", modifiers) }
        XCTAssertEqual(picked, [[0, 0]])
        XCTAssertEqual(sent, 0)
        for modifiers: UInt32 in [0, 32, 32] { try press("enter", modifiers) }
        XCTAssertEqual(sent, 3)
    }

    func testAnInputMethodIsOfferedTheFieldOfThePageWhenItsMenuCloses() throws {
        let (field, _) = try openMenuAboveAField(throughWindow: false)
        window.router.setResponder(with: self, priority: .low) { field }
        for target in [nil, field, nil] {
            window.makeFirstResponder(target)
            settle()
        }
        for isOpen in [true, false] {
            if !isOpen { LoomMenuPresenter.closeAll() }
            settle()
            XCTAssertNil(window.focusTarget)
            XCTAssertEqual((1...Screen.nextSession()).contains(where: stage.isOffered), !isOpen)
        }
    }

    func testTextOfAnInputMethodOverAnOpenMenuFindsARowAndNotTheField() throws {
        titles = ["复制", "全选"]
        for throughWindow in [false, true] {
            picked = []
            let (_, editor) = try openMenuAboveAField(throughWindow: throughWindow), session = Screen.nextSession() - 1
            for text in ["q", "quan"] { typeText(1, session: session, text: text, selected: text.count..<text.count) }
            XCTAssertEqual(editor.string, "")
            typeText(0, session: session, text: "全选")
            XCTAssertEqual(menu.levels.first?.selected, 1)
            XCTAssertEqual(editor.string, "")
            LoomDesktop.key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "enter"))), 0)
            settle()
            XCTAssertEqual(picked, [[1]])
            typeText(1, session: session, text: "q", selected: 1..<1)
            XCTAssertEqual(editor.string, "q")
        }
    }

    func testACompositionUnderWayStaysInTheFieldWhenAMenuOpens() throws {
        titles = ["复制", "全选"]
        let (_, editor) = try openMenuAboveAField(throughWindow: false), session = Screen.nextSession() - 1
        XCTAssertTrue(stage.takesText(1, session: session, text: "q", selected: 1..<1))
        typeText(1, session: session, text: "quan", selected: 4..<4)
        XCTAssertEqual(editor.string, "quan")
        typeText(0, session: session, text: "全")
        XCTAssertEqual(editor.string, "全")
        XCTAssertNil(menu.levels.first?.selected)
    }

    func testAPageBelowHearsNoKeysWhileAMenuIsOpenAndNothingHasTheKeyboard() throws {
        try open("on key(name) { emit(\"page\", name) }\n" + Self.page)
        up(try pressOpener())
        settle()
        window.makeFirstResponder(nil)
        events = []
        for name in ["down", "down", "enter"] { LoomDesktop.key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name))), 0) }
        settle()
        XCTAssertEqual(picked, [[1]])
        XCTAssertEqual(events, [])
    }

    func testAViewThatComesOrFadesIsDrawnInOneFrame() throws {
        try open()
        let host = TestRenderWindow(), caret = LoomHostView(frame: CGRect(x: 40, y: 10, width: 2, height: 16))
        for change in [{ self.view.addSubview(caret) }, { caret.alphaValue = 0 }, { caret.removeFromSuperview() }] {
            change()
            host.redraws = 0
            host.perform { draw() }
            XCTAssertEqual(host.redraws, LoomHostMotion.isRunning(in: window) ? 1 : 0)
        }
    }

    func testAReleaseBesideTheMenuKeepsItOpenAndEndsThePressedLook() throws {
        try open("ZStack(alignment: .topLeading) { Rect().frame(width: 60, height: 40).pressScale(0.9).tapOnPress().onTap { emit(\"open\") }.id(\"opener\") }.fillWidth().fillHeight()")
        let host = TestRenderWindow(), shown = RenderWindows.current
        RenderWindows.current = host
        defer { RenderWindows.current = shown }
        _ = try pressOpener()
        hold(beside)
        XCTAssertNotNil(try painter().presses.target)
        host.redraws = 0
        up(beside)
        XCTAssertNil(try painter().presses.target)
        XCTAssertNil(try painter().pressed)
        XCTAssertGreaterThan(host.redraws, 0, "the button is drawn again")
        settle()
        XCTAssertFalse(menu.isClosed)
        XCTAssertEqual(picked, [])
        click(beside)
        settle()
        XCTAssertTrue(menu.isClosed)
        XCTAssertEqual(picked, [])
    }

    private func expectNoPress() throws {
        XCTAssertNil(view.pressTapEvent)
        XCTAssertNil(try painter().presses.target)
    }

    func testAPressThatEndsOverAWebPageEndsForTheButton() throws {
        for opens in [false, true] {
            (opensMenu, events) = (opens, [])
            let pane = try openBesideAWebPage()
            _ = try pressOpener()
            hold(over)
            XCTAssertNotNil(try painter().presses.target)
            up(over)
            try expectNoPress()
            XCTAssertEqual(events.last, "press false 300 170")
            XCTAssertEqual(pane.heard, [])
            if opens {
                XCTAssertFalse(menu.isClosed)
                hold(over)
                click(over)
                XCTAssertTrue(menu.isClosed)
                XCTAssertEqual(pane.heard, [])
            }
            hold(over)
            XCTAssertEqual(pane.heard, [0], "the page under the pointer hears the next moves")
        }
    }

    func testARightClickOnAWebPageDuringThePressIsAWholeClick() throws {
        let pane = try openBesideAWebPage()
        _ = try pressOpener()
        hold(over)
        for expected in [[], [1, 2]] as [[UInt32]] {
            down(over, button: 1)
            up(over, button: 1)
            XCTAssertEqual(pane.heard, expected)
            XCTAssertTrue(menu.isClosed)
        }
        XCTAssertNotNil(try painter().presses.target)
        up(over)
        XCTAssertNil(try painter().presses.target)
        click(beside)
        XCTAssertEqual(pane.heard, [1, 2, 3], "the page hears that the pointer left, and nothing of the click beside it")
    }

    func testAListGoesOnScrollingWhenTheViewWithTheButtonLeavesAfterTheChoice() throws {
        try open()
        let list = LoomView(document: try LoomCompiler.compile("ScrollView { Rect().frame(width: 60, height: 4000) }.fillWidth().fillHeight()"), context: view.context, frame: CGRect(x: 330, y: 0, width: 60, height: 300), trust: .app)
        window.root.addSubview(list)
        settle()
        _ = try pressOpener()
        let item = try row(1), spot = CGPoint(x: 360, y: 100)
        hold(item)
        up(item)
        XCTAssertEqual(picked, [[1]])
        settle()
        XCTAssertTrue(stage.screen.scroll(spot, dx: 0, dy: -20, precise: true))
        _ = stage.screen.lift()
        XCTAssertTrue(stage.screen.glide(spot, dx: 0, dy: -10))
        view.removeFromSuperview()
        draw()
        XCTAssertTrue(stage.screen.glide(spot, dx: 0, dy: -10))
    }

    func testAMenuThatOpensLateGetsTheRelease() throws {
        opensMenu = false
        try open("ZStack(alignment: .topLeading) { Rect().frame(width: 60, height: 40).tapOnPress().onTap { emit(\"open\") }.id(\"opener\") }.fillWidth().fillHeight().onDrag { emit(\"drag\", dx, ended) }")
        let start = try pressOpener()
        hold(CGPoint(x: start.x + 10, y: start.y))
        XCTAssertEqual(events, ["open", "drag 10 false"], "the page keeps the press until something opens")
        showMenu(view.pressTapEvent)
        settle()
        let item = try row(1)
        hold(item)
        up(item)
        XCTAssertEqual(picked, [[1]])
        XCTAssertEqual(events, ["open", "drag 10 false"])
        XCTAssertNil(view.pressTapEvent)
        down(beside)
        XCTAssertEqual(events, ["open", "drag 10 false"], "no drag is left over")
        up(beside)
    }

    func testAPressThatTheSystemTakesAwayChoosesNothing() throws {
        try open()
        _ = try pressOpener()
        let item = try row(1)
        hold(item)
        mouse(4, 0, 0, 0, 0, 0)
        try expectNoPress()
        XCTAssertEqual(events, ["press true 30 20", "open", "press false 30 20"])
        up(item)
        XCTAssertEqual(picked, [])
        XCTAssertFalse(menu.isClosed)
        click(item)
        XCTAssertEqual(picked, [[1]])
        settle()
        _ = try pressOpener()
        hold(try row(0))
        isActive = false
        draw()
        XCTAssertTrue(menu.isClosed, "the window lost the focus")
        try expectNoPress()
        isActive = true
        draw()
        up(item)
        XCTAssertEqual(picked, [[1]])
    }

    func testTheOtherButtonsOfTheMouse() throws {
        try open()
        let start = try center("opener", of: view)
        for button: UInt32 in 1...2 { click(start, button: button) }
        XCTAssertEqual(events, [], "only the first button opens")
        XCTAssertNil(view.pressTapEvent)
        _ = try pressOpener()
        let item = try row(1)
        hold(item)
        click(item, button: 1)
        XCTAssertFalse(menu.isClosed)
        up(item)
        XCTAssertEqual(picked, [[1]])
        settle()
        _ = try pressOpener()
        hold(beside)
        down(beside, button: 1)
        up(beside, button: 1)
        XCTAssertTrue(menu.isClosed)
        XCTAssertNotNil(try painter().presses.target)
        up(item)
        XCTAssertEqual(picked, [[1]])
        XCTAssertNil(try painter().presses.target)
    }

    func testAnOpenMenuEndsTheHoldAndTheMoveOfARow() throws {
        let list = """
        VStack(spacing: 0) {
            for row in ["opener", "b", "c"] key row {
                Rect().frame(width: 200, height: 40).tapOnPress().onTap { emit("open") }.onLongPress { emit("hold") }.id(row)
            }.onMove { emit("move", from, to) }
            Spacer()
        }
        """
        for opens in [false, true] {
            (opensMenu, events) = (opens, [])
            try open(list)
            let start = try center("opener", of: view)
            down(start)
            XCTAssertEqual([try painter().reorder != nil, try XCTUnwrap((view.surface as? Screen)?.hostedPage).hasRow], [!opens, !opens])
            settle()
            XCTAssertEqual(events, opens ? ["open"] : ["open", "hold"])
            up(start)
        }
    }

    func testThePointerRestsInAWindowWithoutTheKeys() throws {
        try open(#"Rect().fillWidth().fillHeight().onHover { emit("hover", hovering) }.onTap { emit("tap") }.tooltip("tip")"#)
        let steps: [(isKey: Bool, follows: Bool, isActive: Bool, x: Float, heard: [String], tip: String?)] = [
            (false, false, true, 100, [], "tip"), (false, false, false, 110, [], nil),
            (true, false, true, 100, ["hover true"], "tip"), (false, false, true, 110, [], "tip"), (false, false, true, 380, ["hover false"], nil),
            (false, true, true, 100, ["hover true"], "tip"), (false, true, false, 380, ["hover false"], nil), (false, true, false, 100, [], nil)
        ]
        for (index, step) in steps.enumerated() {
            (window.isKeyWindow, view.tracksPointerInActiveApp, isActive, events) = (step.isKey, step.follows, step.isActive, [])
            draw()
            mouse(0, step.x, 100, 0, 0, 0)
            settle()
            XCTAssertEqual(events, step.heard, "\(index)")
            XCTAssertEqual(stage.screen.tooltip?.text, step.tip, "\(index)")
        }
        click(CGPoint(x: 100, y: 100))
        XCTAssertEqual(events, ["tap"])
    }

    func testAPressWithoutAMenuStaysWithThePage() throws {
        opensMenu = false
        try open()
        let start = try center("opener", of: view)
        down(start)
        XCTAssertNotNil(view.pressTapEvent)
        hold(CGPoint(x: start.x + 1, y: start.y))
        settle()
        up(CGPoint(x: start.x + 5, y: start.y))
        XCTAssertEqual(events, ["press true 30 20", "open", "hold", "press false 35 20"])
        try expectNoPress()
    }
}
