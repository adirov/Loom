import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class StepSliderTests: StepSliderTestCase {
    private func makeView(value: Int = 1, steps: String = "[\"1h\", \"1d\", \"1w\", \"Never\"]", markers: String = "[]", extra: String = "") throws -> (LoomView, Element) {
        let source = """
        state v = \(value)
        state changes = 0
        VStack {
            StepSlider(value: v, steps: \(steps), markers: \(markers)).padding(h: 14, v: 12).fillWidth().onChange { v = newValue; changes = changes + 1 }.id("slider")\(extra)
        }.frame(width: 400)
        """
        let view = try loomView(source, width: 400, height: 200, encoded: true)
        shown(view)
        let e = try XCTUnwrap(view.element(id: "slider"))
        XCTAssertEqual(view.rustPage?.isLive, true)
        return (view, e)
    }

    private func mouse(_ type: NSEvent.EventType, _ view: LoomView, _ e: Element, local: CGPoint) -> NSEvent {
        let r = view.rect(of: e)
        let p = view.convert(NSPoint(x: r.minX + local.x, y: r.minY + local.y), to: nil)
        return NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    func testVoiceOverSeesASliderThatStepsAtOnce() throws {
        let (view, e) = try makeView(value: 1, steps: "[[\"title\": \"1h\", \"label\": \"1 hour\"], [\"title\": \"1d\", \"label\": \"1 day\"], [\"title\": \"1w\", \"label\": \"1 week\"]]")
        XCTAssertEqual(view.accessibilityRole(for: e), .slider)
        let info = view.accessibilityInfo(for: e, prefix: "")
        XCTAssertEqual(info.label, "1 hour \u{2013} 1 week")
        XCTAssertEqual(info.value, .text("1 day"))
        XCTAssertTrue(view.step(e, up: true))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(2))
        let updated = try XCTUnwrap(view.element(id: "slider"))
        XCTAssertEqual(view.accessibilityInfo(for: updated, prefix: "").value, .text("1 week"))
        XCTAssertFalse(view.step(updated, up: true))
        XCTAssertTrue(view.step(updated, up: false))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(1))
    }

    func testAnExplicitAccessibilityLabelWins() throws {
        let (view, e) = try makeView(extra: ".accessibility(\"Text size\")")
        XCTAssertEqual(view.accessibilityInfo(for: e, prefix: "").label, "Text size")
    }

    func testArrowKeysStepAFocusedSlider() throws {
        let (view, e) = try makeView(value: 1)
        view.focus(e)
        let right = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 124)!
        view.keyDown(with: right)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(2))
        let left = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 123)!
        view.keyDown(with: left)
        view.keyDown(with: left)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(0))
    }

    func testThePointerIsAHandOverASteps() throws {
        let (view, e) = try makeView(value: 1)
        let r = view.rect(of: e)
        XCTAssertEqual(view.resolvedCursor(at: CGPoint(x: r.minX + 256, y: r.minY + 47)), .pointingHand)
        XCTAssertNil(view.resolvedCursor(at: CGPoint(x: r.minX + 200, y: r.minY + 47)))
    }

    func testADisabledSliderIgnoresClicks() throws {
        let (view, e) = try makeView(value: 0, extra: ".disabled(true)")
        view.mouseDown(with: mouse(.leftMouseDown, view, e, local: CGPoint(x: 256, y: 47)))
        view.mouseUp(with: mouse(.leftMouseUp, view, e, local: CGPoint(x: 256, y: 47)))
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(0))
        XCTAssertEqual(view.runtime.value(of: "v"), .int(0))
        XCTAssertFalse(view.step(e, up: true))
    }

    func testOutOfRangeHostValuesClampToTheSteps() {
        XCTAssertEqual(LoomStepSliderGeometry.index(of: 1e300, count: 4), 3)
        XCTAssertEqual(LoomStepSliderGeometry.index(of: -1e300, count: 4), 0)
        XCTAssertEqual(LoomStepSliderGeometry.index(of: .nan, count: 4), 0)
        XCTAssertEqual(LoomStepSliderGeometry.index(of: .infinity, count: 4), 0)
        XCTAssertEqual(LoomStepSliderGeometry.index(of: 2.4, count: 4), 2)
        XCTAssertEqual(LoomStepSliderGeometry.index(of: 7, count: 0), 0)
    }
}
