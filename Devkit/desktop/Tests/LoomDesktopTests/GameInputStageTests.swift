#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class GameInputStageTests: WindowStageTestCase {
    override var size: CGSize { CGSize(width: 200, height: 200) }
    override var title: String { "Chat" }
    private let game = """
    state keys = []
    state wheel = 0
    state pinches = 0
    state swipes = []
    on key(code) { keys = keys + [code] }
    on keyUp(code) { keys = keys + [code + " up"] }
    VStack(spacing: 0) {
        Rect().frame(width: 200, height: 60).onScroll { wheel += dy }.onMagnify { pinches += 1 }
        Rect().frame(width: 200, height: 40).onSwipe { swipes = swipes + [direction] }
    }
    """
    private var view: LoomView!
    private var monitor: LoomEventMonitor?
    private var gestures: [LoomEventKind: Bool] = [:]

    override func setUpWithError() throws {
        Screen.isWindowActive = { true }
        try super.setUpWithError()
    }

    override func tearDown() {
        monitor?.cancel()
        super.tearDown()
        Screen.isWindowActive = loom_host_active
        (view, monitor, gestures) = (nil, nil, [:])
    }

    private func draw() { stageFrames(size, 2, step: 0.5) }

    private func show(_ source: String, focused: Bool = true) throws {
        view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 100, width: 200, height: 100), trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        draw()
        monitor = LoomPortableInput.shared.monitor([.keyDown, .keyUp, .scroll, .magnify, .rotate]) { [unowned self] event in
            guard window.focusTarget === view else { return false }
            if event.eventKind == .keyDown || event.eventKind == .keyUp {
                view.routeGameKey(event, down: event.eventKind == .keyDown)
                return true
            }
            if event.eventPhase.isEmpty || event.eventPhase == .began { gestures[event.eventKind] = view.capturesGesture(event) }
            guard gestures[event.eventKind] == true else { return false }
            view.deliverCapturedGesture(event)
            return true
        }
        if focused { window.makeFirstResponder(view) }
    }

    private func value(_ name: String) -> Value? { view.runtime.value(of: name) }
    private func keys() -> [String] { value("keys")?.asList?.map(\.text) ?? [] }

    func testLettersKeysAndTheirReleaseReachTheFocusedGame() throws {
        try show(game)
        XCTAssertTrue(letterOffered(0, "W"))
        keyUp("W")
        try press("left")
        keyUp("left")
        XCTAssertFalse(letterOffered(0, "."))
        XCTAssertFalse(letterOffered(1, "w"))
        XCTAssertEqual(keys(), ["w", "w up", "left", "left up"])
    }

    func testAGameWithoutTheFocusHearsNothingFromTheHost() throws {
        try show(game, focused: false)
        XCTAssertFalse(letterOffered(0, "w"))
        XCTAssertFalse(stage.offersKeyUp("w"))
        XCTAssertFalse(stage.offersKey("left", modifiers: 0))
        XCTAssertFalse(stage.offersWheel(CGPoint(x: 100, y: 120), dx: 0, dy: -40))
        XCTAssertFalse(stage.offersPinch(.magnify, CGPoint(x: 100, y: 120), by: 0.1, .began))
        XCTAssertEqual(keys(), [])
    }

    func testTheAppCanKeepAKeyAndANotchOfTheFocusedView() throws {
        try show(game)
        monitor?.cancel()
        var heard: [LoomEventKind] = []
        monitor = LoomPortableInput.shared.monitor([.keyDown, .scroll]) {
            heard.append($0.eventKind)
            return true
        }
        try press("left")
        scroll(100, 120, 0, -40, false)
        XCTAssertEqual(heard, [.keyDown, .scroll])
        XCTAssertEqual(keys(), [])
        XCTAssertEqual(value("wheel")?.asDouble, 0)
        heard = []
        window.makeFirstResponder(nil)
        XCTAssertFalse(letterOffered(0, "w"))
        XCTAssertEqual(heard, [])
    }

    func testAKeyThatNobodyTakesIsOfferedOnce() throws {
        try show("Rect()")
        monitor?.cancel()
        var heard = 0
        monitor = LoomPortableInput.shared.monitor([.keyDown]) { _ in
            heard += 1
            return false
        }
        try press("left")
        XCTAssertEqual(heard, 1)
    }

    func testAFieldInsideTheDocumentKeepsItsLetters() throws {
        try show("state name = \"\"\nTextField(\"Name\", text: $name).frame(width: 200, height: 40)")
        for kind: UInt32 in 0...2 { mouse(kind, 100, 120, 0, 1, 0) }
        draw()
        XCTAssertEqual(Desktop.screen?.editing, true)
        XCTAssertFalse(letterOffered(0, "w"))
        XCTAssertFalse(stage.offersKey("left", modifiers: 0))
    }

    func testAPlatformerRunsUntilTheKeyIsReleased() throws {
        try show("""
        import p2d
        state held = []
        on look() { held = p2d.keys() }
        Physics(gravity: [0, 0], bounds: false) {
            Rect().frame(width: 20, height: 20).offset(x: 20, y: 40).body(.platformer, speed: 100).id("hero")
        }.frame(width: 200, height: 100)
        """)
        let screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertTrue(letterOffered(0, "d"))
        screen.send("look")
        XCTAssertEqual(screen.runtime.value(of: "held"), .list([.string("d")]))
        keyUp("d")
        screen.send("look")
        XCTAssertEqual(screen.runtime.value(of: "held"), .list([]))
    }

    func testAWheelAndATouchpadStayWithTheHandlerTheyBeganOver() throws {
        try show(game)
        scroll(100, 120, 0, -80, false)
        XCTAssertEqual(value("wheel")?.asDouble, -2)
        scroll(100, 180, 0, -40, false)
        XCTAssertEqual(value("wheel")?.asDouble, -2)
        scroll(100, 120, 0, -3, true)
        scroll(100, 180, 0, -4, true)
        XCTAssertEqual(value("wheel")?.asDouble, -9)
        _ = stage.endScroll(.ended)
        scroll(100, 180, 0, -4, true)
        XCTAssertEqual(value("wheel")?.asDouble, -9)
    }

    func testASwipeAndAPinchReachTheirHandlers() throws {
        try show(game)
        for _ in 0..<4 { scroll(100, 180, -20, 0, true) }
        _ = stage.endScroll(.ended)
        XCTAssertEqual(value("swipes")?.asList?.map(\.text), ["1"])
        let over = CGPoint(x: 100, y: 120), beside = CGPoint(x: 100, y: 180)
        XCTAssertTrue(stage.offersPinch(.magnify, over, by: 0.1, .began))
        XCTAssertTrue(stage.offersPinch(.magnify, beside, by: 0.1, .changed))
        XCTAssertTrue(stage.offersPinch(.magnify, beside, by: 0, .ended))
        XCTAssertEqual(value("pinches")?.asDouble, 3)
        XCTAssertFalse(stage.offersPinch(.magnify, beside, by: 0.1, .began))
    }

    func testACapturedTurnReachesOnlyAViewThatTurns() throws {
        try show("""
        state turned = 0
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 60).onRotate { turned += degrees }
            Rect().frame(width: 200, height: 40).onMagnify { }
        }
        """)
        let over = CGPoint(x: 100, y: 120), beside = CGPoint(x: 100, y: 180)
        XCTAssertFalse(stage.offersPinch(.rotate, beside, by: 5, .began))
        XCTAssertTrue(stage.offersPinch(.rotate, over, by: 0, .began))
        XCTAssertTrue(stage.offersPinch(.rotate, beside, by: -5, .changed))
        XCTAssertTrue(stage.offersPinch(.rotate, beside, by: 0, .ended))
        XCTAssertEqual(value("turned")?.asDouble, -5)
    }

    func testEscapeFreesTheMouseAndThenReachesTheGameOnce() throws {
        var isLocked = false
        PointerLock.capture = PointerCapture(lock: { isLocked = true; return true }, isLocked: { isLocked }, move: { .zero }, unlock: { isLocked = false })
        defer {
            PointerLock.end()
            PointerLock.capture = .system
        }
        try show("""
        state keys = []
        on key(code) { keys = keys + [code] }
        Rect().fillWidth().fillHeight().onLook { let turned = dx }
        """)
        try XCTUnwrap(view.surface as? Screen).painter.isActive = { true }
        for kind: UInt32 in 0...2 { mouse(kind, 100, 150, 0, 1, 0) }
        XCTAssertTrue(view.pointerLocked)
        XCTAssertTrue(view.inputCaptureHintShown)
        try press("escape")
        XCTAssertFalse(view.pointerLocked)
        XCTAssertFalse(isLocked)
        XCTAssertEqual(keys(), ["escape"])
    }
}
#endif
