import Foundation
import LoomCompiler
import LoomCore
import XCTest

final class SliderControlTests: XCTestCase {
    private func compile(_ body: String) throws -> LoomTestPage {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(body))
        runtime.flush()
        return runtime
    }

    private func elements(in root: Element, _ kind: NodeKind) -> [Element] {
        var found: [Element] = []
        root.forEachDescendant { if $0.kind == kind { found.append($0) } }
        if root.kind == kind { found.insert(root, at: 0) }
        return found
    }

    func testVerticalSliderGeometryNudgeClickAndFraction() throws {
        let slider = LoomVerticalSlider(size: CGSize(width: 30, height: 100), padding: Insets(top: 11, leading: 6, bottom: 11, trailing: 6))
        XCTAssertEqual(slider.content, CGRect(x: 6, y: 11, width: 18, height: 78))
        XCTAssertEqual(slider.top, 20)
        XCTAssertEqual(slider.length, 60)
        XCTAssertEqual(slider.knob(at: 0, scale: 2), CGRect(x: 6, y: 71, width: 18, height: 18))
        XCTAssertEqual(slider.knob(at: 0.5, scale: 2), CGRect(x: 6, y: 41, width: 18, height: 18))
        XCTAssertEqual(slider.knob(at: 1, scale: 2), CGRect(x: 6, y: 11, width: 18, height: 18))
        XCTAssertNil(slider.nudged(0.5, by: 0))
        XCTAssertEqual(slider.nudged(0.5, by: 15) ?? -1, 0.75, accuracy: 1e-9)
        XCTAssertEqual(slider.nudged(0.5, by: 999) ?? -1, 1, accuracy: 1e-9)
        XCTAssertEqual(slider.nudged(0.5, by: -999) ?? -1, 0, accuracy: 1e-9)
        XCTAssertEqual(slider.clicked(at: 20, step: 4, span: 10) ?? -1, 1, accuracy: 1e-9)
        XCTAssertEqual(slider.clicked(at: 64, step: 4, span: 10) ?? -1, 0.2, accuracy: 1e-9)
        XCTAssertEqual(slider.clicked(at: 200, step: 1, span: 10) ?? -1, 0, accuracy: 1e-9)
        XCTAssertEqual(slider.clicked(at: 35, step: nil, span: 10) ?? -1, 0.75, accuracy: 1e-9)
        XCTAssertEqual(slider.fraction(atY: 35, fallbackHeight: 100), 0.75, accuracy: 1e-9)

        let collapsed = LoomVerticalSlider(size: CGSize(width: 20, height: 10), padding: Insets())
        XCTAssertEqual(collapsed.length, 0)
        XCTAssertNil(collapsed.nudged(0.5, by: 5))
        XCTAssertNil(collapsed.clicked(at: 5, step: 1, span: 10))
        XCTAssertEqual(collapsed.fraction(atY: 2.5, fallbackHeight: 10), 0.75, accuracy: 1e-9)

        let runtime = try compile("VStack { Slider(0.5); Slider(50, min: 0, max: 100, step: 40, vertical: true) }")
        let sliders = elements(in: runtime.root, .slider)
        XCTAssertNil(LoomVerticalSlider(sliders[0]))
        XCTAssertNotNil(LoomVerticalSlider(sliders[1], size: CGSize(width: 24, height: 80)))
        XCTAssertEqual(slider.clickedValue(at: 64, style: sliders[1].style) ?? -1, 20, accuracy: 1e-9)
        XCTAssertEqual(slider.nudgedValue(from: 50, by: 15, style: sliders[1].style) ?? -1, 75, accuracy: 1e-9)
        XCTAssertNil(slider.nudgedValue(from: 100, by: 15, style: sliders[1].style))
    }

    func testSliderStepFollowsCurrentValueAndAllowsMaxBetweenSteps() throws {
        let runtime = try compile("""
        VStack {
            Slider(90, min: 0, max: 100, step: 30)
            Slider(90, min: 0, max: 100, step: 0)
            Slider(90, min: 0, max: 100, step: -10)
            Slider(90, min: 0, max: 100)
            Slider(0.55, min: 0, max: 1, step: 0.1)
            Slider(0.5, min: 0, max: 1, knob: 16).origin(0.5)
            Slider(0.5, min: 0, max: 1, knob: 16).origin(0.5).disabled(true)
            Slider(0.5, min: 0, max: 1, lineWidth: 3, knob: 16).origin(0.5)
            Slider(0.5, min: 0, max: 1, knob: 16)
        }
        """)
        let sliders = elements(in: runtime.root, .slider)
        let style = sliders[0].style
        XCTAssertEqual(LoomSliderStep.increment(for: style), 30)
        XCTAssertEqual(LoomSliderStep.value(from: 90, by: 1, style: style), 100)
        XCTAssertNil(LoomSliderStep.value(from: 100, by: 1, style: style))
        XCTAssertEqual(LoomSliderStep.value(from: 100, by: -1, style: style), 70)
        XCTAssertEqual(LoomSliderStep.value(to: 100, from: 70, style: style), 100)
        XCTAssertEqual(LoomSliderStep.value(to: 44, from: 0, style: style), 30)
        XCTAssertEqual(LoomSliderStep.value(to: 46, from: 0, style: style), 60)
        XCTAssertNil(LoomSliderStep.value(to: .nan, from: 0, style: style))
        XCTAssertNil(LoomSliderStep.value(to: .infinity, from: 0, style: style))

        XCTAssertEqual(LoomSliderStep.increment(for: sliders[1].style), 5)
        XCTAssertEqual(LoomSliderStep.increment(for: sliders[2].style), 5)
        XCTAssertEqual(LoomSliderStep.increment(for: sliders[3].style), 5)

        let unit = sliders[4].style
        XCTAssertEqual(LoomSliderStep.value(from: 0.55, by: 1, style: unit) ?? -1, 0.65, accuracy: 1e-12)
        XCTAssertEqual(LoomSliderStep.value(from: 0.65, by: -1, style: unit) ?? -1, 0.55, accuracy: 1e-12)
        XCTAssertEqual(LoomSliderStep.value(from: 0.5, by: 1, style: unit) ?? -1, 0.6, accuracy: 1e-12)
        XCTAssertEqual(LoomSliderStep.value(from: 0.9, by: 1, style: unit), 1)
        XCTAssertNil(LoomSliderStep.value(from: 1, by: 1, style: unit))

        XCTAssertTrue(LoomSliderStep.isResetClick(clicks: 2, style: sliders[5].style))
        XCTAssertFalse(LoomSliderStep.isResetClick(clicks: 1, style: sliders[5].style))
        XCTAssertEqual(LoomSliderStep.resetValue(for: sliders[5].style), 0.5)
        XCTAssertFalse(LoomSliderStep.isResetClick(clicks: 2, style: sliders[6].style))
        XCTAssertFalse(LoomSliderStep.isResetClick(clicks: 2, style: sliders[7].style))
        XCTAssertEqual(LoomSliderStep.resetValue(for: sliders[8].style), 0)
    }

    func testSeekBarClassificationDragAndReleaseSteps() throws {
        let runtime = try compile("""
        state v = 0
        VStack {
            Slider(v, min: 0, max: 100)
            Slider(v, min: 0, max: 100, knob: 16)
            Slider(v, min: 0, max: 100, lineWidth: 3)
            Slider(v, min: 0, max: 100, lineWidth: 3).linear(["live": false, "scrubUsesControlWidth": true]).padding(h: 8)
            Slider(v, min: 0, max: 100, lineWidth: 3).linear(["live": true])
            Slider(v, min: 0, max: 100, vertical: true)
            Slider(v, min: 0, max: 100, lineWidth: 3).linear(["live": false]).disabled(true)
        }
        """)
        let s = elements(in: runtime.root, .slider)
        XCTAssertEqual(s.count, 7)

        XCTAssertEqual(LoomSeekBar.releaseStep(for: s[0]), .none)
        XCTAssertEqual(LoomSeekBar.releaseStep(for: s[1]), .knob)
        XCTAssertEqual(LoomSeekBar.releaseStep(for: s[2]), .track(emitsTrailingMove: false))
        XCTAssertEqual(LoomSeekBar.releaseStep(for: s[3]), .track(emitsTrailingMove: true))
        XCTAssertEqual(LoomSeekBar.releaseStep(for: s[4]), .track(emitsTrailingMove: true))
        XCTAssertEqual(LoomSeekBar.releaseStep(for: s[5]), .vertical)

        XCTAssertFalse(LoomSeekBar.takes(s[0]))
        XCTAssertTrue(LoomSeekBar.hasKnob(s[1]))
        XCTAssertTrue(LoomSeekBar.takes(s[2]))
        XCTAssertFalse(LoomSeekBar.isLinear(s[2]))
        XCTAssertTrue(LoomSeekBar.isLinear(s[3]))
        XCTAssertTrue(LoomSeekBar.usesControlWidth(s[3]))
        XCTAssertFalse(LoomSeekBar.isLive(s[3]))
        XCTAssertTrue(LoomSeekBar.isLive(s[4]))

        XCTAssertEqual(LoomSeekBar.scrubValue(s[3], atX: 55.25, width: 216, trackFraction: 47.25 / 200), 55.25 / 216 * 100, accuracy: 1e-12)
        XCTAssertEqual(LoomSeekBar.scrubValue(s[4], atX: 55.25, width: 216, trackFraction: 47.25 / 200), 47.25 / 200 * 100, accuracy: 1e-12)
        XCTAssertEqual(LoomSeekBar.scrubValue(s[3], atX: 10, width: 0, trackFraction: 0.5), 0)

        XCTAssertEqual(LoomSeekBar.dragStep(for: s[0], fraction: 0.5, preview: 50), .step(50))
        XCTAssertEqual(LoomSeekBar.dragStep(for: s[1], fraction: 0.5, preview: 50), .knob(50))
        XCTAssertEqual(LoomSeekBar.dragStep(for: s[3], fraction: 0.25, preview: 30), .seekPreview(fraction: 0.25, value: 30))
        XCTAssertEqual(LoomSeekBar.dragStep(for: s[4], fraction: 0.25, preview: 25), .seekLive(25))
        XCTAssertEqual(LoomSeekBar.dragStep(for: s[6], fraction: 0.25, preview: 25), .none)
        let box = CGSize(width: 216, height: 80)
        XCTAssertEqual(LoomSeekBar.trackFraction(s[0], at: CGPoint(x: 54, y: 0), in: box), 0.25, accuracy: 1e-12)
        XCTAssertEqual(LoomSeekBar.trackFraction(s[1], at: CGPoint(x: 58, y: 0), in: box), 0.25, accuracy: 1e-12)
        XCTAssertEqual(LoomSeekBar.trackFraction(s[3], at: CGPoint(x: 58, y: 0), in: box), 0.25, accuracy: 1e-12)
        XCTAssertEqual(LoomSeekBar.trackFraction(s[5], at: CGPoint(x: 12, y: 20), in: CGSize(width: 20, height: 80)), 50.0 / 60.0, accuracy: 1e-12)
    }

    func testSeekDragTracksControlWidthSeparatelyFromTheValue() throws {
        for live in [false, true] {
            let runtime = try compile("""
            Slider(0, min: 0, max: 100, lineWidth: 3).linear(["live": \(live), "scrubUsesControlWidth": true]).onScrub { emit("scrub", phase, value) }
            """)
            let slider = try XCTUnwrap(runtime.root)
            var state = LoomScrubState()
            _ = state.moveHover(to: slider, value: 0)
            XCTAssertNil(state.drag(slider, atX: 25, width: 100, fraction: 0.2, tracksHover: false).hover)
            let drag = state.drag(slider, atX: 25, width: 100, fraction: 0.2)
            XCTAssertEqual(drag.hover?.value, 25)
            XCTAssertEqual(drag.step, live ? .seekLive(20) : .seekPreview(fraction: 0.2, value: 25))
            XCTAssertNil(state.drag(slider, atX: 25, width: 100, fraction: 0.2).hover)
        }
    }

    func testScrubStateHandlesHoverDisableBusyDetachAndCancel() throws {
        let runtime = try compile("""
        state offA = false
        state offB = false
        VStack {
            Slider(0.5, min: 0, max: 1, lineWidth: 3).disabled(offA).onScrub { emit("a", phase, value) }
            Slider(0.5, min: 0, max: 1, lineWidth: 3).disabled(offB).onScrub { emit("b", phase, value) }
            Slider(0.5, min: 0, max: 1, lineWidth: 3)
        }
        """)
        let sliders = elements(in: runtime.root, .slider)
        let a = sliders[0], b = sliders[1], plain = sliders[2]
        var state = LoomScrubState()

        XCTAssertNil(state.start(plain))
        let actionA = try XCTUnwrap(state.start(a, rowKey: .int(1)))
        XCTAssertEqual(actionA, a.style.onScrub)

        XCTAssertEqual(state.moveHover(to: a, value: 0.25).map(\.value), [0.25])
        XCTAssertTrue(state.moveHover(to: a, value: 0.25).isEmpty)
        XCTAssertEqual(state.updateHoverValue(on: a, to: 0.5)?.value, 0.5)
        XCTAssertNil(state.updateHoverValue(on: a, to: 0.5))
        XCTAssertNil(state.updateHoverValue(on: b, to: 0.5))

        let switched = state.moveHover(to: b, value: 0.75)
        XCTAssertEqual(switched.count, 2)
        XCTAssertTrue(switched[0].element === a && switched[0].value == nil)
        XCTAssertTrue(switched[1].element === b && switched[1].value == 0.75)

        runtime.set("offB", .bool(true))
        runtime.flush()
        let disabledHover = state.moveHover(to: nil, value: nil)
        XCTAssertEqual(disabledHover.count, 1)
        XCTAssertTrue(disabledHover[0].element === b && disabledHover[0].value == nil)
        XCTAssertFalse(state.hasHover)

        runtime.set("offB", .bool(false))
        runtime.flush()
        _ = state.moveHover(to: a, value: 0.4)
        if case .finish = state.finish(element: a, isBusy: { _ in false }, isAttached: { _ in true }) {} else { XCTFail("expected finish") }

        _ = state.start(a, rowKey: .int(1))
        runtime.set("offA", .bool(true))
        runtime.flush()
        if case let .endOnly(target, action) = state.finish(element: nil, isBusy: { _ in false }, isAttached: { _ in true }, sameRow: { _, key in key == .int(1) }) {
            XCTAssertTrue(target === a)
            XCTAssertEqual(action, actionA)
        } else {
            XCTFail("expected endOnly when disabled even if drag was cleared")
        }
        XCTAssertFalse(state.hasHover)

        runtime.set("offA", .bool(false))
        runtime.flush()
        _ = state.start(a, rowKey: .int(1))
        if case .endOnly = state.finish(element: a, isBusy: { _ in true }, isAttached: { _ in true }) {} else { XCTFail("expected endOnly when busy") }

        _ = state.start(a, rowKey: .int(1))
        if case .none = state.finish(element: a, isBusy: { _ in true }, isAttached: { _ in false }) {} else { XCTFail("expected none when detached") }

        _ = state.start(a, rowKey: .int(1))
        if case .none = state.finish(element: a, isBusy: { _ in true }, isAttached: { _ in true }, sameRow: { _, _ in false }) {} else { XCTFail("expected none when row changed") }

        _ = state.start(a)
        let cancelled = state.cancel()
        XCTAssertTrue(cancelled?.element === a && cancelled?.action == actionA)
        XCTAssertNil(state.cancel())

        _ = state.start(a)
        runtime.set("offA", .bool(true))
        runtime.flush()
        XCTAssertNil(state.cancel())
    }

    func testToggleReleaseAndWriteRules() throws {
        let runtime = try compile("""
        state on = false
        state locked = false
        VStack {
            Toggle(isOn: $on).disabled(locked)
            Toggle(value: on).onChange { emit("c", newValue) }
            Button("Wrap") {}.disabled(true)
            Rect().onTap { emit("row") }.tapOnPress()
            Rect().onTap { emit("row") }
        }
        """)
        let toggles = elements(in: runtime.root, .toggle)
        let buttons = elements(in: runtime.root, .button)
        let rects = elements(in: runtime.root, .rect)
        let bound = toggles[0], changed = toggles[1], disabledButton = buttons[0], tapOnPress = rects[0], row = rects[1]

        XCTAssertEqual(LoomToggleDrag.write(to: bound, side: true), .binding(true))
        XCTAssertEqual(LoomToggleDrag.write(to: changed, side: true), .change(true))
        XCTAssertEqual(LoomToggleDrag.write(to: changed, side: true, allowsChange: false), .tap)
        XCTAssertEqual(LoomToggleDrag.write(to: row, side: true), .tap)

        let click = LoomToggleDrag(at: .zero, shown: false, value: false)
        XCTAssertEqual(click.release(toggle: bound, in: row, value: false, isBusy: false, isAttached: true, isBelow: true), .click)

        var drag = LoomToggleDrag(at: .zero, shown: false, value: false)
        drag.move(to: CGPoint(x: 12, y: 0), unit: 1)
        XCTAssertEqual(drag.release(toggle: bound, in: row, value: false, isBusy: false, isAttached: true, isBelow: true), .turn(true))
        XCTAssertEqual(drag.release(toggle: bound, in: row, shown: false, value: false, isBusy: false, isAttached: true, isBelow: true), .ignore)
        XCTAssertEqual(drag.release(toggle: bound, in: row, value: false, isBusy: true, isAttached: true, isBelow: true), .ignore)
        XCTAssertEqual(drag.release(toggle: bound, in: row, value: false, isBusy: false, isAttached: false, isBelow: true), .ignore)
        XCTAssertEqual(drag.release(toggle: bound, in: row, value: false, isBusy: false, isAttached: true, isBelow: false), .ignore)
        XCTAssertEqual(drag.release(toggle: bound, in: tapOnPress, value: false, isBusy: false, isAttached: true, isBelow: true), .ignore)
        XCTAssertEqual(drag.release(toggle: bound, in: disabledButton, value: false, isBusy: false, isAttached: true, isBelow: true), .ignore)

        runtime.set("locked", .bool(true))
        runtime.flush()
        XCTAssertEqual(LoomToggleDrag.write(to: bound, side: true), .tap)
        XCTAssertEqual(drag.release(toggle: bound, in: row, value: false, isBusy: false, isAttached: true, isBelow: true), .turn(true))
        XCTAssertEqual(drag.release(toggle: bound, in: bound, value: false, isBusy: false, isAttached: true, isBelow: true), .ignore)
    }

    func testToggleDragSessionChecksBothElementsAndHoldsWeakReference() throws {
        let runtime = try compile("""
        state on = false
        VStack {
            Toggle(isOn: $on)
            Rect().onTap { emit("row") }
        }
        """)
        let toggle = try XCTUnwrap(elements(in: runtime.root, .toggle).first)
        let row = try XCTUnwrap(elements(in: runtime.root, .rect).first)

        var session = LoomToggleDrag.Session(element: toggle, at: .zero, shown: false, value: false)
        XCTAssertTrue(session.move(to: CGPoint(x: 12, y: 0), unit: 1))
        XCTAssertEqual(session.release(in: row, value: false, isBusy: false, isAttached: { _ in true }, isBelow: true), .turn(true))
        XCTAssertEqual(session.release(in: row, value: false, isBusy: false, isAttached: { $0 === row }, isBelow: true), .ignore)
        XCTAssertEqual(session.release(in: row, value: false, isBusy: false, isAttached: { $0 === toggle }, isBelow: true), .ignore)

        func makeReleased() -> LoomToggleDrag.Session? {
            guard let temporary = try? compile("Toggle(value: false)"),
                  let detached = elements(in: temporary.root, .toggle).first else { return nil }
            var temporarySession = LoomToggleDrag.Session(element: detached, at: .zero, shown: false, value: false)
            _ = temporarySession.move(to: CGPoint(x: 12, y: 0), unit: 1)
            return temporarySession
        }
        let released = try XCTUnwrap(makeReleased())
        XCTAssertNil(released.element)
        XCTAssertEqual(released.release(in: row, value: false, isBusy: false, isAttached: { _ in true }, isBelow: true), .ignore)
    }
}
