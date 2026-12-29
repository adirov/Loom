import Foundation
import LoomCompiler
import LoomCore
import XCTest

final class InputGestureSliderRulesTests: XCTestCase {
    private func compile(_ source: String, rightToLeft: Bool = false) throws -> LoomLayoutSession {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroMeasurer(), trust: .app, visibleRowsOnly: true)
        _ = session.runtime.flush()
        session.engine.rightToLeft = rightToLeft
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 100))
        return session
    }

    func testDragGestureMirrorsHorizontalMotionAndGrabInRightToLeft() throws {
        let runtime = try compile("VStack { Rect().frame(width: 120, height: 40) }", rightToLeft: true).runtime
        let element = try XCTUnwrap(runtime.root.children.first)
        var drag = LoomDragGesture(target: LoomGestureTarget(element, in: runtime), start: CGPoint(x: 50, y: 10), grab: CGPoint(x: 20, y: 5), time: 1.0)
        XCTAssertFalse(drag.activate(to: CGPoint(x: 51, y: 10), threshold: 3))
        XCTAssertTrue(drag.activate(to: CGPoint(x: 55, y: 14), threshold: 3))
        drag.sample(CGPoint(x: 60, y: 20), at: 1.05)
        let first = drag.arguments(for: element, to: CGPoint(x: 60, y: 20), ended: false, time: 1.05, modifiers: .list([.string("shift")]))
        XCTAssertEqual(first[0].asDouble, -10)
        XCTAssertEqual(first[1].asDouble, 10)
        XCTAssertEqual(first[2], .bool(false))
        XCTAssertEqual(first[3].asDouble, 100)
        XCTAssertEqual(first[4].asDouble, 5)
        XCTAssertEqual(first[7], .bool(true))
        XCTAssertEqual(first[8], .list([.string("shift")]))
        let second = drag.arguments(for: element, to: CGPoint(x: 60, y: 20), ended: true, time: 1.05, modifiers: .list([]))
        XCTAssertEqual(second[2], .bool(true))
        XCTAssertEqual(second[7], .bool(false))
    }

    func testZeroThresholdDragFinishesAfterAnyMovement() throws {
        let runtime = try compile("Rect().frame(width: 80, height: 40)").runtime
        let element = try XCTUnwrap(runtime.root)
        let drag = LoomDragGesture(target: LoomGestureTarget(element, in: runtime), start: CGPoint(x: 10, y: 10), grab: .zero, time: 0)
        XCTAssertFalse(drag.finishes(at: CGPoint(x: 10, y: 10), threshold: 0))
        XCTAssertFalse(drag.finishes(at: CGPoint(x: 10.5, y: 10), threshold: 3))
        XCTAssertTrue(drag.finishes(at: CGPoint(x: 10.5, y: 10), threshold: 0))
        XCTAssertEqual(LoomGestureArguments.press(pressed: true, local: CGPoint(x: 4, y: 8)), [.bool(true), .double(4), .double(8)])
        XCTAssertEqual(LoomGestureArguments.doubleTap(local: CGPoint(x: 7, y: 9)), [.double(7), .double(9)])
    }

    func testGestureTargetFollowDropsDetachedElements() throws {
        let runtime = try compile("state shown = true\nVStack { if shown { Rect().frame(width: 40, height: 20).id(\"box\") } }").runtime
        var box: Element?
        runtime.root.forEachDescendant { if $0.style.id == "box" { box = $0 } }
        let child = try XCTUnwrap(box)
        var target = LoomGestureTarget(child, in: runtime)
        XCTAssertTrue(target.follow(in: runtime) === child)
        runtime.set("shown", .bool(false))
        _ = runtime.flush()
        XCTAssertNil(target.follow(in: runtime))
    }

    func testVerticalSliderLayoutMatchesTrackKnobAndFillGeometry() {
        let slider = LoomVerticalSlider(size: CGSize(width: 28, height: 120), padding: Insets(top: 10, leading: 4, bottom: 10, trailing: 4))
        let half = slider.layout(fraction: 0.5, lineWidth: nil, scale: 2)
        XCTAssertEqual(half.lineWidth, 4)
        XCTAssertEqual(half.track, CGRect(x: 12, y: 20, width: 4, height: 80))
        XCTAssertEqual(half.knob, CGRect(x: 4, y: 50, width: 20, height: 20))
        XCTAssertEqual(half.fill, CGRect(x: 12, y: 60, width: 4, height: 40))

        let full = slider.layout(fraction: 1, lineWidth: 6, scale: 2)
        XCTAssertEqual(full.lineWidth, 6)
        XCTAssertEqual(full.track, CGRect(x: 11, y: 20, width: 6, height: 80))
        XCTAssertEqual(full.fill, CGRect(x: 11, y: 20, width: 6, height: 80))

        let empty = slider.layout(fraction: 0, lineWidth: 4, scale: 2)
        XCTAssertEqual(empty.fill.height, 0)
    }

    func testCaptureHintRulesEnforceMinimumWidthAndVisibilitySchedule() {
        XCTAssertFalse(LoomCaptureHintPlan.canShow(text: nil, width: 200))
        XCTAssertFalse(LoomCaptureHintPlan.canShow(text: "", width: 200))
        XCTAssertFalse(LoomCaptureHintPlan.canShow(text: "Press Esc", width: 40))
        XCTAssertTrue(LoomCaptureHintPlan.canShow(text: "Press Esc", width: 41))
        XCTAssertTrue(LoomCaptureHintPlan.isVisible(after: 0))
        XCTAssertTrue(LoomCaptureHintPlan.isVisible(after: 2.7))
        XCTAssertFalse(LoomCaptureHintPlan.isVisible(after: 2.9))
        XCTAssertEqual(LoomCaptureHintPlan.nextFrameDelay(after: 0.1), 1.0 / 60, accuracy: 0.0001)
        XCTAssertEqual(LoomCaptureHintPlan.nextFrameDelay(after: 1.0), 1.5, accuracy: 0.0001)
        XCTAssertEqual(LoomCaptureHintPlan.nextFrameDelay(after: 2.6), 1.0 / 60, accuracy: 0.0001)
    }

    func testResolvedCaptureHintRespectsExplicitEmptyOverride() {
        XCTAssertEqual(LoomPointerLockPolicy.resolvedCaptureHint(screenHint: nil, fallback: "Press Esc"), "Press Esc")
        XCTAssertNil(LoomPointerLockPolicy.resolvedCaptureHint(screenHint: nil, fallback: nil))
        XCTAssertNil(LoomPointerLockPolicy.resolvedCaptureHint(screenHint: nil, fallback: ""))
        XCTAssertNil(LoomPointerLockPolicy.resolvedCaptureHint(screenHint: "", fallback: "Press Esc"))
        XCTAssertEqual(LoomPointerLockPolicy.resolvedCaptureHint(screenHint: "Custom", fallback: nil), "Custom")
    }

    func testFocusedControlKeyActivationAndBusyRules() throws {
        let button = try XCTUnwrap(try compile("Button(\"Go\") { }").runtime.root)
        let disabledButton = try XCTUnwrap(try compile("Button(\"Go\") { }.disabled(true)").runtime.root)
        let segments = try XCTUnwrap(try compile("Segments(titles: [\"A\", \"B\"], selected: 0)").runtime.root)
        XCTAssertTrue(LoomFocusedControlKey.canActivate(button))
        XCTAssertFalse(LoomFocusedControlKey.canActivate(disabledButton))
        XCTAssertFalse(LoomFocusedControlKey.canActivate(segments))
        XCTAssertTrue(LoomFocusedControlKey.consumesWhenBusy("left"))
        XCTAssertTrue(LoomFocusedControlKey.consumesWhenBusy("right"))
        XCTAssertFalse(LoomFocusedControlKey.consumesWhenBusy("up"))
    }
}
