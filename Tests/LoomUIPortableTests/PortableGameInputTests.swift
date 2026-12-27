#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableGameInputTests: XCTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var holdsPointer = false, showsInputCaptureHint = false
        var taken: Set<String> = []
        var heard: [String] = []

        func showInputCaptureHint() { showsInputCaptureHint = true }
        func hideInputCaptureHint() { showsInputCaptureHint = false }
        func releasePointerLock() { holdsPointer = false }
        func takesGameKey(_ name: String, down: Bool, isRepeat: Bool) -> Bool {
            heard.append("\(name) \(down) \(isRepeat)")
            return taken.contains(name)
        }
        func capturesGesture(_ kind: LoomEventKind, at point: CGPoint) -> Bool { kind == .scroll && point.y < 50 }
        func deliverGesture(_ event: LoomInputEvent, at point: CGPoint) { heard.append("\(event.eventKind) \(Int(point.x)),\(Int(point.y))") }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))

    override func setUp() {
        super.setUp()
        LoomView.makeSurface = { Surface($0) }
    }

    override func tearDown() {
        LoomView.makeSurface = nil
        super.tearDown()
    }

    private func game() throws -> (view: LoomView, surface: Surface) {
        let view = LoomView(document: try LoomCompiler.compile("""
        state keys = []
        on key(code, modifiers, repeats) { keys = keys + [[code, modifiers, repeats]] }
        on keyUp(code) { keys = keys + [code] }
        Rect().fillWidth().fillHeight()
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 40, width: 200, height: 100), trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        return (view, try XCTUnwrap(view.surface as? Surface))
    }

    private func key(_ code: UInt16, _ text: String? = nil, modifiers: LoomModifierFlags = [], repeats: Bool = false) -> InputEventStub {
        let event = InputEventStub()
        (event.eventKind, event.eventWindow, event.keyCode, event.charactersIgnoringModifiers) = (.keyDown, window, code, text)
        (event.eventModifiers, event.isARepeat) = (modifiers, repeats)
        return event
    }

    private func pointer(_ kind: LoomEventKind, _ y: CGFloat) -> InputEventStub {
        InputEventStub(kind, in: window, at: CGPoint(x: 10, y: y))
    }

    func testKeysReachTheHandlersOfTheDocumentByTheNamesOfTheMac() throws {
        let (view, surface) = try game()
        view.routeGameKey(key(13, "W"), down: true)
        view.routeGameKey(key(13, "w", modifiers: .shift, repeats: true), down: true)
        view.routeGameKey(key(13, "w"), down: false)
        view.routeGameKey(key(123), down: true)
        view.routeGameKey(key(49, " "), down: true)
func told(_ name: String, _ modifiers: LoomModifierFlags = [], repeats: Bool = false) -> Value { .list([.string(name), LoomView.keyModifiers(modifiers), .bool(repeats)]) }
        XCTAssertEqual(view.runtime.value(of: "keys"), .list([told("w"), told("w", .shift, repeats: true), .string("w"), told("left"), told("space")]))
        XCTAssertEqual(surface.heard, ["w true false", "w true true", "w false false", "left true false", "space true false"])
    }

    func testAKeyThatAGameTakesIsNotToldTwice() throws {
        let (view, surface) = try game()
        surface.taken = ["w"]
        view.routeGameKey(key(13, "w"), down: true)
        view.routeGameKey(key(13, "w"), down: false)
        XCTAssertEqual(view.runtime.value(of: "keys")?.asList?.count, 0)
        XCTAssertEqual(surface.heard.count, 2)
    }

    func testEscapeAndALostFocusFreeTheMouse() throws {
        let (view, surface) = try game()
        surface.holdsPointer = true
        view.routeGameKey(key(53), down: false)
        XCTAssertTrue(view.pointerLocked)
        view.routeGameKey(key(53), down: true)
        XCTAssertFalse(view.pointerLocked)
        window.makeFirstResponder(view)
        view.showInputCaptureHint()
        surface.holdsPointer = true
        XCTAssertTrue(view.inputCaptureHintShown)
        window.makeFirstResponder(nil)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertFalse(view.inputCaptureHintShown)
    }

    func testOnlyGesturesOverAVisibleHandlerAreCaptured() throws {
        let (view, surface) = try game()
        XCTAssertTrue(view.capturesGesture(pointer(.scroll, 60)))
        XCTAssertFalse(view.capturesGesture(pointer(.scroll, 100)))
        XCTAssertFalse(view.capturesGesture(pointer(.scroll, 20)))
        XCTAssertFalse(view.capturesGesture(pointer(.magnify, 60)))
        surface.holdsPointer = true
        XCTAssertTrue(view.capturesGesture(pointer(.magnify, 20)))
        view.deliverCapturedGesture(pointer(.scroll, 60))
        XCTAssertEqual(surface.heard, ["scroll 10,20"])
    }

    func testAHeldMouseTakesMovesAndGesturesOnly() throws {
        let (view, surface) = try game()
        XCTAssertFalse(view.routeCapturedPointer(pointer(.moved, 60)))
        XCTAssertFalse(view.routeCapturedPointer(pointer(.scroll, 60)))
        surface.holdsPointer = true
        XCTAssertTrue(view.routeCapturedPointer(pointer(.moved, 60)))
        XCTAssertTrue(view.routeCapturedPointer(pointer(.scroll, 60)))
        XCTAssertFalse(view.routeCapturedPointer(pointer(.primaryDown, 60)))
        XCTAssertEqual(surface.heard, ["scroll 10,20"])
    }

    func testAnOfferedEventReachesAMonitorOnce() {
        var heard = 0
        let monitor = LoomPortableInput.shared.monitor([.keyDown]) { _ in heard += 1; return false }
        defer { monitor.cancel() }
        let event = key(13, "w")
        XCTAssertFalse(LoomPortableInput.shared.offer(event))
        XCTAssertFalse(window.send(event))
        XCTAssertEqual(heard, 1)
        XCTAssertFalse(window.send(key(13, "w")))
        XCTAssertEqual(heard, 2)
    }
}
#endif
