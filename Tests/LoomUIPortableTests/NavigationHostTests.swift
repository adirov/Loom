#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class NavigationHostTests: HeldMotionTestCase {
    private final class Screen: LoomScreenHost {
        let document: LoomView
        var events: [String] = []
        var allowsBack = true
        var kept = (left: CGFloat(0), top: CGFloat(0))
        var usualField: String?, takesFocus = false, behindHeaders = false

        override var extendsBehindNavigationHeaders: Bool { behindHeaders }
        override var stake: (keepLeft: CGFloat, keepTop: () -> CGFloat) { (kept.left, { [kept] in kept.top }) }

        init(_ name: String, _ source: String) throws {
            document = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), trust: .app, rendersInitially: false)
            super.init()
            barTitle = name
        }

        override func defaultInitializer() -> LoomPlatformView {
            document.frame = _frameRect
            return document
        }

        override var enableBack: Bool { true }
        override func becomeFirstResponder() -> Bool? { takesFocus }
        override func firstResponder() -> LoomFocusTarget? { usualField.flatMap(document.textInputResponder) }
        override func invokeNavigationBack() -> Bool { allowsBack }
        override func nextKeyAction() -> KeyHandlerResult { events.append("next"); return .invoked }
        override func viewWillAppear(_ animated: Bool) { super.viewWillAppear(animated); events.append("willAppear") }
        override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); events.append("didAppear") }
        override func viewWillDisappear(_ animated: Bool) { super.viewWillDisappear(animated); events.append("willDisappear") }
        override func viewDidDisappear(_ animated: Bool) { super.viewDidDisappear(animated); events.append("didDisappear") }
    }

    private static let bar = """
    state bar = nil
    state center = 0
    state trailing = 0
    state trailingWidth = 0
    state blurEnabled = false
    state barLeading = 0
    HStack { Rect().frame(width: 40, height: 40).onTap { emit("navigationBack") }.id("back") Spacer() }.frame(height: 50)
    """
    private static let list = """
    state picked = ""
    on closed(name) { picked = name }
    VStack(spacing: 0) {
        Rect().frame(width: 200, height: 44).onTap { emit("open", "first") }.id("first")
        Media("slot").frame(width: 80, height: 30).id("slot")
    }
    """
    private static let detail = "VStack { Rect().frame(width: 200, height: 60).id(\"body\") }"

    private let window = LoomViewWindow(size: CGSize(width: 400, height: 600))
    private var navigation: LoomNavigationHost!
    private var root: Screen!

    override func setUpWithError() throws {
        let bar = try LoomCompiler.compile(Self.bar)
        NavigationBarStyle.skinned = { _, _ in bar }
        try start()
    }

    private func start(isPrimary: ((LoomScreenHost) -> Bool)? = nil) throws {
        root = try Screen("Chats", Self.list)
        navigation = LoomNavigationHost(root, window, isPrimary: isPrimary)
        navigation._frameRect = window.root.bounds
        window.root.addSubview(navigation.view)
        navigation.viewDidAppear(false)
        settle()
    }

    override func tearDown() {
        NavigationBarStyle.skinned = nil
        super.tearDown()
    }

    private func settle() {
        awaitMain()
        pass(2)
    }

    private func center(of id: String, in view: LoomView) throws -> CGPoint {
        let rect = view.rect(of: try XCTUnwrap(view.element(id: id)))
        return CGPoint(x: rect.midX, y: rect.midY)
    }

    private func open(_ name: String, settles: Bool = true) throws -> Screen {
        let screen = try Screen(name, Self.detail)
        screen.didSetReady = true
        navigation.push(screen)
        if settles { settle() }
        return screen
    }

    func testSpokenLabelsFillTranslatedPlaceholders() throws {
        let page = try open("Details")
        XCTAssertEqual(["Back to {0}", "Back to %1$@"].map { text in page.backLabel { _ in text } }, ["Back to Chats", "Back to Chats"])
        XCTAssertEqual(LoomCodeFieldNames { _ in "{1} digits, number {0}" }.cell(1, of: 5), "5 digits, number 2")
    }

    func testTheRootFillsTheWindowUnderItsBar() throws {
        XCTAssertTrue(root.view.window === window)
        XCTAssertEqual(root.view.frame.width, 400)
        XCTAssertEqual(root.view.frame.height, 600)
        XCTAssertEqual(root.events, ["willAppear", "didAppear"])
        let bar = try XCTUnwrap(root.navigationBarSurface)
        XCTAssertEqual(bar.frame.height, root.barHeight)
        guard case let .record(content)? = bar.runtime.value(of: "bar") else { return XCTFail("no bar content") }
        XCTAssertEqual(content["title"]?.asString, "Chats")
    }

    func testOpenPagesAndTheirBarsTurnWithTheInterface() throws {
        defer { LoomView.setInterfaceRightToLeft(false) }
        let next = try open("first")
        XCTAssertEqual(try center(of: "back", in: XCTUnwrap(next.navigationBarSurface)).x, 20)
        LoomView.setInterfaceRightToLeft(true)
        XCTAssertEqual(try center(of: "back", in: XCTUnwrap(next.navigationBarSurface)).x, 380)
        XCTAssertEqual(next.document.userInterfaceLayoutDirection, .rightToLeft)
        XCTAssertEqual(root.document.userInterfaceLayoutDirection, .rightToLeft)
        navigation.back()
        settle()
        XCTAssertTrue(navigation.controller === root)
        XCTAssertEqual(root.view.frame.minX, 0)
    }

    func testWhatAPageHoldsAtItsBottomStaysWhileABarAboveComesAndGoes() throws {
        defer { LoomPortableInput.shared.reducesMotion = false }
        let bar = try Screen("Player", Self.detail).document, page = try XCTUnwrap(root.page?.view), half = LoomNavigationStage.headerMotion.duration / 2
        func held(_ top: CGFloat, line: UInt = #line) {
            XCTAssertEqual(page.shownFrame.minY, top, accuracy: 0.5, line: line)
            XCTAssertEqual(page.shownFrame.minY + root.view.frame.maxY, 600, accuracy: 0.5, line: line)
        }
        navigation.showHeader(.audio, view: bar, height: 40)
        pass(half)
        let shown = page.shownFrame.minY
        XCTAssertTrue(shown > 1 && shown < 39, "\(shown)")
        navigation.viewDidResized(navigation.view.frame.size)
        held(shown)
        navigation.hideHeader(.audio)
        XCTAssertEqual(bar.shownFrame.maxY, shown, accuracy: 0.5)
        held(shown)
        navigation.showHeader(.audio, view: bar, height: 40)
        pass(half)
        _ = try open("Over", settles: false)
        awaitMain()
        pass(half / 4)
        XCTAssertNotNil(page.superview)
        settle()
        XCTAssertEqual(page.frame.minY, 40)
        navigation.back()
        settle()
        held(40)
        navigation.hideHeader(.audio)
        pass(half)
        navigation.view.frame.size.width = 500
        XCTAssertEqual(page.frame, CGRect(x: 0, y: 0, width: 500, height: 600))
        LoomPortableInput.shared.reducesMotion = true
        navigation.showHeader(.audio, view: bar, height: 40)
        held(40)
    }

    func testAChatHeaderTracksThePlayerBarOnTheSameClock() throws {
        defer { LoomPortableInput.shared.reducesMotion = false }
        root.behindHeaders = true
        var offsets: [(CGFloat, LoomCurve?)] = []
        root.hostedHeaderOffset = { offsets.append(($0, $1)) }
        let bar = try Screen("Player", Self.detail).document
        func check(_ step: TimeInterval, line: UInt = #line) {
            pass(step)
            XCTAssertEqual(offsets.last?.0 ?? -1, bar.shownFrame.maxY, accuracy: 1, line: line)
            XCTAssertNil(offsets.last?.1, line: line)
        }
        navigation.showHeader(.audio, view: bar, height: 52)
        for step in [0.0, 0.06, 0.06, 0.06, 0.06] { check(step) }
        XCTAssertEqual(offsets.last?.0, 52)
        navigation.hideHeader(.audio)
        for step in [0.0, 0.06, 0.06, 0.06] { check(step) }
        pass(0.06)
        XCTAssertNil(bar.superview)
        XCTAssertEqual(offsets.last?.0, 0)
        LoomPortableInput.shared.reducesMotion = true
        navigation.showHeader(.audio, view: bar, height: 52)
        XCTAssertEqual(offsets.last?.0, 52)
        navigation.hideHeader(.audio)
        XCTAssertNil(bar.superview)
        XCTAssertEqual(offsets.last?.0, 0)
    }

    func testTheRoomAPageLeavesAboveItselfStillTakesClicksOfThePageBelow() throws {
        let point = try center(of: "first", in: root.document)
        let target = root.document.convert(point, to: nil)
        let detail = try Screen("Topics", Self.detail)
        detail.kept = (left: 70, top: target.y + 40)
        detail.didSetReady = true
        navigation.push(detail)
        settle()
        XCTAssertTrue(navigation.controller === detail)
        let page = detail.document.convert(detail.document.bounds, to: nil)
        XCTAssertFalse(page.contains(target))
        XCTAssertGreaterThan(target.x, page.minX)
        let hit = try XCTUnwrap(window.root.hitTest(target))
        XCTAssertTrue(hit === root.document || hit.isDescendant(of: root.document), "the press goes to \(hit) at \(hit.frame)")
    }

    func testAPushedScreenSlidesInAndItsBarGoesBack() throws {
        root.document.onEmit = { [unowned self] name, arguments in
            if name == "open" { _ = try? open(arguments.first?.asString ?? "", settles: false) }
        }
        let point = root.document.convert(try center(of: "first", in: root.document), to: nil)
        let hit = try XCTUnwrap(window.root.hitTest(point) as? LoomView)
        XCTAssertTrue(hit === root.document)
        XCTAssertTrue(hit.click(at: hit.convert(point, from: nil)))
        let next = try XCTUnwrap(navigation.controller as? Screen)
        XCTAssertEqual(next.barTitle, "first")
        XCTAssertEqual(navigation.stack.count, 2)
        pass(0.05)
        let page = try XCTUnwrap(next.page?.view)
        XCTAssertGreaterThan(page.shownFrame.minX, 0)
        XCTAssertLessThan(page.shownFrame.minX, 400)
        settle()
        XCTAssertEqual(page.shownFrame.minX, 0)
        XCTAssertEqual(next.events, ["willAppear", "didAppear"])
        XCTAssertEqual(root.events.suffix(2), ["willDisappear", "didDisappear"])
        XCTAssertNil(root.view.window)

        let bar = try XCTUnwrap(next.navigationBarSurface), center = try center(of: "back", in: bar)
        let target = try XCTUnwrap(window.root.hitTest(bar.convert(center, to: nil)) as? LoomView)
        XCTAssertTrue(target === bar)
        XCTAssertTrue(bar.click(at: center))
        XCTAssertTrue(navigation.controller === root)
        settle()
        XCTAssertEqual(navigation.stack.count, 1)
        XCTAssertNil(next.view.window)
        XCTAssertTrue(root.view.window === window)
        XCTAssertEqual(next.events.suffix(2), ["willDisappear", "didDisappear"])
    }

    @discardableResult
    private func send(_ phase: LoomEventPhase, _ delta: CGFloat = 0) -> Bool {
        let event = InputEventStub(dx: delta, phase: phase, at: now)
        (event.locationInWindow, event.isDirectionInvertedFromDevice) = (CGPoint(x: 200, y: 300), true)
        let handled = window.send(event)
        pass(0.02)
        return handled
    }

    private func drag(_ steps: [CGFloat]) {
        send(.began, steps[0])
        for step in steps { send(.changed, step) }
        pass(0.2)
    }

    private func swipe(_ steps: [CGFloat]) {
        drag(steps)
        send(.ended)
    }

    func testDisappearingDuringASwipeReleasesTheWindowAndKeepsThePage() throws {
        let next = try open("swiped")
        let page = try XCTUnwrap(next.page?.view)
        drag([10, 100, 120])
        XCTAssertGreaterThan(page.shownFrame.minX, 100)
        XCTAssertTrue(navigation.isLocked)
        XCTAssertTrue(window.router.isSwiping)

        navigation.viewWillDisappear(false)
        XCTAssertFalse(window.router.isSwiping)
        XCTAssertFalse(navigation.isLocked)
        XCTAssertEqual(page.shownFrame.minX, 0)
        XCTAssertEqual(page.shownOpacity, 1)
        XCTAssertNil(root.view.window)
        XCTAssertFalse(send(.ended))
        XCTAssertTrue(navigation.controller === next)
        XCTAssertEqual(navigation.stack.count, 2)

        navigation.viewDidAppear(false)
        swipe([10, 100, 120])
        XCTAssertTrue(navigation.controller === root)
    }

    func testAPageStaysWhileAMenuIsOpen() throws {
        let next = try open("covered"), rows = try LoomCompiler.compile("state items = []\nstate selected = -1\nstate hovered = -1\nstate scrolls = false\nRect().frame(width: 160, height: 28)")
        let menu = LoomMenuPresenter(entries: [LoomMenuEntry(title: "Copy")], style: .init(backdrop: .veil, dark: false, fill: .white)) { items in
            LoomView(document: rows, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["items": items], trust: .app, rendersInitially: false)
        }
        menu.show(event: HostEvent(.secondaryDown, in: window, at: CGPoint(x: 40, y: 200)), from: next.document)
        XCTAssertFalse(menu.isClosed)
        swipe([10, 100, 120])
        XCTAssertTrue(navigation.controller === next)
        XCTAssertFalse(window.router.isSwiping)
        menu.close()
        swipe([10, 100, 120])
        XCTAssertTrue(navigation.controller === root)
    }

    func testRemovingAnotherOwnerLeavesTheSwipeAlone() throws {
        let next = try open("swiped")
        drag([10, 100, 120])
        LoomView.windowBridge.removeAllHandlers(window, next)
        XCTAssertTrue(window.router.isSwiping)
        XCTAssertTrue(send(.ended))
        XCTAssertTrue(navigation.controller === root)
    }

    private func finishWhileDisappearing(_ screen: Screen, with phase: LoomEventPhase) -> [LoomSwipeTracker.Phase] {
        var phases: [LoomSwipeTracker.Phase] = []
        screen.hostedSwipe = { [unowned self] swipe, _, _ in
            phases.append(swipe.phase)
            navigation.viewWillDisappear(false)
        }
        send(phase)
        screen.hostedSwipe = nil
        return phases
    }

    func testRemovingHandlersDuringCancellationDoesNotCancelTwice() throws {
        let next = try open("swiped")
        let page = try XCTUnwrap(next.page?.view)
        drag([10, 20, 20])
        XCTAssertEqual(finishWhileDisappearing(next, with: .cancelled), [.cancelled])
        XCTAssertTrue(page.isSliding)
        settle()
        XCTAssertEqual(page.shownFrame.minX, 0)
        XCTAssertFalse(navigation.isLocked)
    }

    func testRemovingHandlersDuringCommitDoesNotCancel() throws {
        let next = try open("swiped")
        drag([10, 100, 120])
        XCTAssertEqual(finishWhileDisappearing(next, with: .ended), [.committed])
        XCTAssertTrue(navigation.controller === root)
    }

    func testRemovingHandlersDuringCommitStillAllowsAVetoToCancel() throws {
        let next = try open("swiped")
        next.allowsBack = false
        drag([10, 100, 120])
        XCTAssertEqual(finishWhileDisappearing(next, with: .ended), [.committed, .cancelled])
        XCTAssertFalse(window.router.isSwiping)
        XCTAssertFalse(navigation.isLocked)
        XCTAssertTrue(navigation.controller === next)
        XCTAssertEqual(next.page?.view.shownFrame.minX, 0)
    }

    func testASwipeAcrossThePageGoesBack() throws {
        let next = try open("swiped")
        swipe([10, 100, 120])
        XCTAssertTrue(navigation.controller === root)
        settle()
        XCTAssertNil(next.view.window)
        XCTAssertEqual(navigation.stack.count, 1)
    }

    func testAShortSwipeReturnsToThePage() throws {
        let next = try open("swiped")
        swipe([10, 20, 20])
        settle()
        XCTAssertTrue(navigation.controller === next)
        XCTAssertEqual(next.page?.view.shownFrame.minX, 0)
        XCTAssertNil(root.view.window)
        XCTAssertFalse(navigation.isLocked)
    }

    func testEscapeGoesBackOnlyInTheKeyWindow() throws {
        _ = try open("keys")
        window.isKeyWindow = false
        XCTAssertFalse(press(53))
        window.isKeyWindow = true
        XCTAssertTrue(press(53))
        XCTAssertTrue(navigation.controller === root)
    }

    @discardableResult
    private func press(_ code: UInt16) -> Bool {
        defer { settle() }
        return window.send(InputEventStub(.keyDown, in: window, key: code))
    }

    func testArrowsStayInTheFieldThatHasTheKeyboard() throws {
        navigation.viewWillDisappear(false)
        navigation.view.removeFromSuperview()
        try start { _ in true }
        let form = try Screen("Form", "state name = \"ab\"\nstate query = \"\"\nVStack { TextField(text: $name).frame(width: 200, height: 30).id(\"name\") SearchField(\"Search\", text: $query).frame(width: 200, height: 30).id(\"query\") }")
        form.didSetReady = true
        navigation.push(form)
        settle()
        for id in ["name", "query"] {
            XCTAssertTrue(form.document.focusField(id: id))
            settle()
            press(123)
            press(124)
            XCTAssertTrue(navigation.controller === form && !form.events.contains("next"), id)
        }
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), frame: CGRect(x: 0, y: 400, width: 200, height: 40), trust: .app), editor = LoomTypesetEditor()
        form.document.addSubview(view)
        editor.attach(to: view)
        XCTAssertTrue(window.makeFirstResponder(view))
        press(124)
        XCTAssertEqual(form.events.last, "next")
        editor.insert("hi", replacing: NSRange(location: NSNotFound, length: 0))
        press(123)
        press(123)
        editor.insert("o", replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(editor.string, "ohi")
        press(124)
        XCTAssertTrue(navigation.controller === form)
        XCTAssertEqual(form.events.filter { $0 == "next" }.count, 1)
        editor.insert("", replacing: NSRange(location: 0, length: 3))
        press(123)
        XCTAssertTrue(navigation.controller === root)
    }

    func testAFieldGetsItsFocusBackWithItsPage() throws {
        let form = try Screen("Form", "state name = \"\"\nstate query = \"\"\nVStack { TextField(text: $name).frame(width: 200, height: 30).id(\"name\") TextField(text: $query).frame(width: 200, height: 30).id(\"query\") }")
        form.didSetReady = true
        form.usualField = "query"
        navigation.push(form)
        settle()
        for (left, taken, kept) in [("name", nil, "name"), ("name", "query", "name"), ("query", "name", "name")] {
            XCTAssertTrue(form.document.focusField(id: left))
            _ = try open("next")
            XCTAssertNil(form.document.window)
            XCTAssertFalse(window.focusTarget is LoomViewInput)
            navigation.back()
            if let taken { XCTAssertTrue(form.document.focusField(id: taken)) }
            settle()
            XCTAssertTrue(navigation.controller === form)
            XCTAssertEqual(form.document.focusedFieldId, kept)
        }
    }

    func testLettersTypedWhileAPageSlidesInWaitForItsField() throws {
        var typed: [String] = []
        func type(_ letters: String) {
            for letter in letters {
                let press = { typed.append(letter.uppercased() + " " + ((self.navigation.controller as? Screen)?.document.focusedFieldId ?? "nowhere")) }
                if !LoomTypingHold.keeps(isReturn: letter == "\n", press) { press() }
            }
        }
        func form(_ field: String) throws {
            let page = try Screen(field, "state text = \"\"\nTextField(text: $text).frame(width: 200, height: 30).id(\"\(field)\")")
            (page.didSetReady, page.usualField, page.takesFocus) = (true, field, true)
            navigation.push(page)
        }
        try form("name")
        type("a\nb")
        navigation.back()
        settle()
        _ = try open("plain", settles: false)
        type("c")
        settle()
        try form("first")
        type("d")
        try form("second")
        type("e")
        settle()
        XCTAssertEqual(typed, ["A name", "B name", "C nowhere", "D second", "E second"])
        let chat = LoomTypingHold()
        try form("chat")
        type("f\n")
        settle()
        XCTAssertEqual(typed.count, 5)
        chat.end(opened: true)
        XCTAssertEqual(typed.suffix(2), ["F chat", "\n chat"])
    }

    func testAResizedWindowLaysOutTheVisiblePage() throws {
        let next = try open("wide")
        navigation.view.frame = CGRect(x: 0, y: 0, width: 700, height: 500)
        XCTAssertEqual(next.view.frame.size, CGSize(width: 700, height: 500))
        XCTAssertEqual(next.document.runtime.root.frame.width, 700)
    }

    func testAScreenThatIsNotReadyWaits() throws {
        let screen = try Screen("slow", Self.detail)
        navigation.push(screen)
        XCTAssertTrue(navigation.controller === root)
        screen.readyOnce()
        XCTAssertTrue(navigation.controller === screen)
    }

    func testANativeSlotHoldsAHostViewWhereItsElementIs() {
        let hosted = LoomHostView()
        root.document.media = { element, _ in element.style.image == "slot" ? LoomViewSlot(hosted) : nil }
        XCTAssertTrue(hosted.superview === root.document)
        XCTAssertEqual(hosted.frame, root.document.element(id: "slot").map { root.document.rect(of: $0) })
        XCTAssertTrue(hosted.window === window)
        root.document.media = nil
        XCTAssertNil(hosted.superview)
    }

    func testStateSurvivesADocumentUpdate() throws {
        root.document.publish("picked", .string("kept"))
        let next = try LoomCompiler.compile("state picked = \"\"\nVStack { Rect().frame(width: 10, height: 10).id(\"new\") }")
        root.document.update(context: root.document.context, document: next)
        XCTAssertEqual(root.document.runtime.value(of: "picked")?.asString, "kept")
        XCTAssertNotNil(root.document.element(id: "new"))
    }
}
#endif
