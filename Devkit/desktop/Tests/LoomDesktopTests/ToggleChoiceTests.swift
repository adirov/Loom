@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class ToggleChoiceTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 44, height: 24) }

    private func open(_ toggle: String) throws -> Screen { try super.open("state on = false\nstate busy = false\n\(toggle).accessibilityLabel(\"Sound\")") }

    private func node(_ screen: Screen) throws -> Access.Node { try XCTUnwrap(screen.accessNodes().first { $0.label == "Sound" }) }

    private func press(_ screen: Screen, at x: CGFloat = 20, dragging dx: CGFloat = 0) throws -> Bool? {
        screen.down(CGPoint(x: x, y: 12), button: 0, clicks: 1, modifiers: 0)
        if dx != 0 { screen.move(CGPoint(x: x + dx, y: 12), held: true) }
        screen.up(CGPoint(x: x + dx, y: 12), button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
        return try node(screen).on
    }

    private func set(_ screen: Screen, _ name: String, _ value: Bool) throws -> Bool? {
        screen.runtime.set(name, .bool(value))
        screen.frame(size, scale: 1, time: 0)
        return try node(screen).on
    }

    func testAClickMovesTheSwitchBeforeItsValueArrives() throws {
        let screen = try open("Toggle(value: on).onChange { emit(\"set\", newValue) }")
        XCTAssertEqual(try press(screen), true)
        XCTAssertEqual(try press(screen), false)
        XCTAssertEqual(try press(screen), true)
        XCTAssertEqual(try set(screen, "on", true), true)
        XCTAssertEqual(try set(screen, "on", false), false)
        XCTAssertEqual(try press(screen), true)
        XCTAssertEqual(events, ["set true", "set false", "set true", "set true"])
    }

    func testTheNextRenderedValueDecidesWhereTheSwitchStays() throws {
        let screen = try open("Toggle(value: on).tint(busy ? .red : .green).onTap { emit(\"tap\") }")
        XCTAssertEqual(try press(screen), true)
        XCTAssertEqual(try set(screen, "busy", true), false)
        XCTAssertEqual(try press(screen), true)
        XCTAssertEqual(events, ["tap", "tap"])
    }

    func testADragLeavesTheSwitchOnItsSide() throws {
        let screen = try open("Toggle(value: on).onChange { emit(\"set\", newValue) }")
        XCTAssertEqual(try press(screen, at: 10, dragging: 14), true)
        XCTAssertEqual(try press(screen, at: 30, dragging: 5), true)
        XCTAssertEqual(events, ["set true"])
        XCTAssertEqual(try press(screen, at: 30, dragging: -14), false)
        XCTAssertEqual(events, ["set true", "set false"])
    }

    func testAnActionThatTurnsItsOwnStateRunsOnce() throws {
        let screen = try open("state sets = 0\nToggle(value: on).onChange { on = !on; sets = sets + 1; emit(\"set\", on, sets) }")
        XCTAssertEqual([try press(screen), try press(screen, at: 30, dragging: -14)], [true, false])
        XCTAssertEqual(events, ["set true 1", "set false 2"])
    }

    func testAControlledSwitchWaitsForItsValue() throws {
        let screen = try open("Toggle(value: on).controlled().onChange { emit(\"set\", newValue) }")
        XCTAssertEqual(try press(screen), false)
        XCTAssertEqual(try press(screen, at: 10, dragging: 14), false)
        XCTAssertEqual(events, ["set true", "set true"])
        XCTAssertEqual(try set(screen, "on", true), true)
    }

    func testABoundSwitchShowsItsSlot() throws {
        let screen = try open("Toggle(isOn: $on).onTap { if busy { on = false } }")
        XCTAssertEqual(try press(screen), true)
        XCTAssertEqual(try press(screen), false)
        _ = try set(screen, "busy", true)
        XCTAssertEqual(try press(screen), false)
    }

    func testSpaceAndAScreenReaderMoveTheSwitchToo() throws {
        let screen = try open("Toggle(value: on).onChange { emit(\"set\", newValue) }")
        for key in ["tab", "space"] {
            if !screen.takes(key, modifiers: 0) { screen.key(key, modifiers: 0) }
            screen.frame(size, scale: 1, time: 0)
        }
        XCTAssertEqual(try node(screen).on, true)
        screen.perform(try node(screen), .press, value: .nan, text: "")
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(try node(screen).on, false)
        XCTAssertEqual(events, ["set true", "set false"])
    }

    func testTheSwitchIsDrawnOnTheChosenSide() throws {
        let requested = GlassSetting.requested
        GlassSetting.requested = .flat
        defer { GlassSetting.requested = requested }
        func shot(_ body: String, width: CGFloat = 44, _ steps: String...) throws -> Data { try pictureData(body, CGSize(width: width, height: 24), steps) }
        func toggle(_ on: Bool) -> String { "Toggle(value: \(on)).onChange { emit(\"set\", newValue) }" }
        func row(_ on: Bool) -> String { "HStack { Spacer(); Toggle(value: \(on)).frame(width: 44, height: 24) }.frame(width: 100, height: 24).pressOpacity(1).onTap { emit(\"row\") }" }
        let off = try shot(toggle(false)), on = try shot(toggle(true))
        XCTAssertNotEqual(off, on)
        XCTAssertEqual(try shot(toggle(false), "--click", "20,12"), on)
        XCTAssertEqual(try shot(toggle(true), "--click", "20,12"), off)
        XCTAssertEqual(try shot(toggle(false), "--mouse-down", "10,12", "--mouse-drag", "24,12", "--mouse-up", "24,12"), on)
        XCTAssertEqual(try shot(row(false), width: 100, "--click", "78,12"), try shot(row(true), width: 100))
        XCTAssertEqual(try shot(row(false), width: 100, "--click", "20,12"), try shot(row(false), width: 100))
    }
}
