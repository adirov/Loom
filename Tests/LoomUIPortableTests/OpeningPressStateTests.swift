import LoomCore
@testable import LoomUI
import XCTest

final class OpeningPressStateTests: XCTestCase {
    private final class Window: LoomHostWindow {
        var frame = CGRect(x: 100, y: 50, width: 300, height: 200)
        var windowNumber = 1
        var backingScaleFactor: CGFloat = 2
        var isKeyWindow = true
        var focusTarget: LoomFocusTarget?
        func convertPoint(toScreen point: CGPoint) -> CGPoint { CGPoint(x: point.x + frame.minX, y: point.y + frame.minY) }
        func convertPoint(fromScreen point: CGPoint) -> CGPoint { CGPoint(x: point.x - frame.minX, y: point.y - frame.minY) }
        func makeKeyAndOrderFront(_ sender: Any?) {}
    }

    private final class Monitor: LoomEventMonitor {
        var isCancelled = false
        func cancel() { isCancelled = true }
    }

    private final class Input: LoomInputHost {
        var modifiers: LoomModifierFlags = []
        var isActive = true
        var reducesMotion = false
        var reducesTransparency = false
        var watched: Set<LoomEventKind> = []
        var monitors: [Monitor] = []
        var deactivate: () -> Void = {}
        func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor { Monitor() }
        func hasModal(over window: LoomHostWindow) -> Bool { false }
        func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor { Monitor() }
        func onKeyLoss(of window: LoomHostWindow, _ action: @escaping () -> Void) -> LoomEventMonitor { Monitor() }

        func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor {
            deactivate = action
            return add()
        }

        func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor {
            watched = kinds
            return add()
        }

        private func add() -> Monitor {
            monitors.append(Monitor())
            return monitors[monitors.count - 1]
        }
    }

    private final class Source: LoomOpeningPressSource {
        var openingPressWindow: LoomHostWindow?
        let input = Input()
        var openingPressInput: LoomInputHost { input }
        var log: [String] = []
        init(_ window: Window?) { openingPressWindow = window }
        func openingPressDidPresent() { log.append("presented") }
        func openingPressDidFinish(at screenPoint: CGPoint?) { log.append(screenPoint.map { "released \(Int($0.x)),\(Int($0.y))" } ?? "ended") }
    }

    private let window = Window()

    private func event(_ kind: LoomEventKind, _ x: CGFloat = 10, _ y: CGFloat = 10, at time: TimeInterval) -> InputEventStub {
        let event = InputEventStub(at: time, in: window, over: CGPoint(x: x, y: y))
        event.eventKind = kind
        event.eventNumber = Int(time)
        return event
    }

    private func press(_ source: Source, protects: Bool) throws -> (press: LoomOpeningPress, down: InputEventStub) {
        let down = event(.primaryDown, at: 1)
        var found: LoomOpeningPress?
        LoomOpeningPress.dispatch(down, from: source) { found = LoomOpeningPress.current(in: source.openingPressWindow) }
        let press = try XCTUnwrap(found)
        if protects { press.protect() }
        return (press, down)
    }

    func testAnUnprotectedPressLeavesItsEventsAlone() throws {
        let source = Source(window)
        let (press, down) = try press(source, protects: false)
        press.onRelease = { _, _ in XCTFail("The document keeps this release") }
        XCTAssertEqual(source.input.watched, [.primaryDown, .primaryDragged, .primaryUp])
        XCTAssertFalse(LoomOpeningPress.consume(down, from: source))
        XCTAssertFalse(LoomOpeningPress.consume(event(.primaryDragged, 60, at: 2), from: source))
        XCTAssertNotNil(LoomOpeningPress.event(for: source))
        XCTAssertFalse(LoomOpeningPress.consume(event(.primaryUp, at: 3), from: source))
        XCTAssertNil(LoomOpeningPress.event(for: source))
        XCTAssertEqual(source.log, [])
        XCTAssertEqual(source.input.monitors.map(\.isCancelled), [true, true])
    }

    func testAProtectedPressKeepsItsEventsAndReportsTheRelease() throws {
        for (distance, dragged) in [(2.9, false), (3, true)] as [(CGFloat, Bool)] {
            let source = Source(window)
            let (press, down) = try press(source, protects: true)
            press.protect()
            var release: (CGPoint, Bool)?
            press.onRelease = { release = ($0, $1) }
            XCTAssertTrue(LoomOpeningPress.consume(down, from: source))
            XCTAssertTrue(LoomOpeningPress.consume(event(.primaryDragged, 10 + distance, at: 2), from: source))
            XCTAssertTrue(LoomOpeningPress.consume(event(.primaryDragged, at: 3), from: source))
            XCTAssertNil(release)
            XCTAssertTrue(LoomOpeningPress.consume(event(.primaryUp, 20, 30, at: 4), from: source))
            XCTAssertEqual(release?.0, CGPoint(x: 120, y: 80))
            XCTAssertEqual(release?.1, dragged)
            XCTAssertEqual(source.log, ["presented", "released 120,80"])
            XCTAssertFalse(LoomOpeningPress.consume(event(.primaryUp, at: 5), from: source))
        }
    }

    func testAnotherPressOrALostApplicationEndsIt() throws {
        for ends in [{ XCTAssertFalse(LoomOpeningPress.consume($1.event(.primaryDown, at: 2), from: $0)) }, { source, _ in source.input.deactivate() }] as [(Source, OpeningPressStateTests) -> Void] {
            let source = Source(window)
            let (press, _) = try press(source, protects: true)
            press.onRelease = { _, _ in XCTFail("Nothing was released") }
            ends(source, self)
            XCTAssertEqual(source.log, ["presented", "ended"])
            XCTAssertNil(LoomOpeningPress.event(for: source))
        }
        let first = Source(window), second = Source(window)
        _ = try press(first, protects: true)
        _ = try press(second, protects: false)
        XCTAssertEqual(first.log, ["presented", "ended"])
        XCTAssertNil(LoomOpeningPress.event(for: first))
        XCTAssertNotNil(LoomOpeningPress.event(for: second))
        second.input.deactivate()
    }

    func testEventsFromBeforeThePressAndOtherKindsPass() throws {
        let source = Source(window)
        _ = try press(source, protects: true)
        XCTAssertFalse(LoomOpeningPress.consume(event(.primaryUp, at: 0), from: source))
        XCTAssertFalse(LoomOpeningPress.consume(event(.scroll, at: 2), from: source))
        XCTAssertFalse(LoomOpeningPress.consume(event(.primaryUp, at: 2), from: Source(window)))
        XCTAssertNotNil(LoomOpeningPress.event(for: source))
        source.input.deactivate()
    }

    func testThePressIsFoundWhileItOpensAndLaterByItsEvent() throws {
        let source = Source(window), other = Window()
        let (press, down) = try press(source, protects: false)
        XCTAssertNil(LoomOpeningPress.current(in: window))
        XCTAssertNil(LoomOpeningPress.current(in: window, event: event(.primaryDown, at: 2)))
        XCTAssertTrue(LoomOpeningPress.current(in: window, event: down) === press)
        XCTAssertNil(LoomOpeningPress.current(in: other, event: down))
        XCTAssertNil(LoomOpeningPress.current(in: nil, event: down))
        source.openingPressWindow = other
        XCTAssertNil(LoomOpeningPress.event(for: source))
        source.input.deactivate()
        var opened = false
        LoomOpeningPress.dispatch(down, from: Source(nil)) { opened = LoomOpeningPress.current(in: window) == nil }
        XCTAssertTrue(opened)
    }
}
