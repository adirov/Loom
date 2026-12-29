import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SliderDirectionTests: StepSliderTestCase {
    private func view(_ source: String, rtl: Bool) throws -> LoomView {
        let view = try loomView(source, width: 400, height: 200, encoded: true)
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        return shown(view)
    }

    private func mouse(_ type: NSEvent.EventType, _ view: LoomView, _ e: Element, x: CGFloat) -> NSEvent {
        let r = view.rect(of: e)
        let p = view.convert(NSPoint(x: r.minX + x, y: r.midY), to: nil)
        return NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
    }

    private func click(_ view: LoomView, _ id: String, x: CGFloat) throws {
        let e = try XCTUnwrap(view.element(id: id))
        view.mouseDown(with: mouse(.leftMouseDown, view, e, x: x))
        view.mouseUp(with: mouse(.leftMouseUp, view, e, x: x))
        view.updateNow()
    }

    private func key(_ view: LoomView, _ code: UInt16) {
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)!
        view.keyDown(with: event)
        view.updateNow()
    }

    private func double(_ view: LoomView, _ name: String) -> Double { view.runtime.value(of: name)?.asDouble ?? .nan }

    private func sliders(_ extra: String) -> String {
        """
        state v = 50.0
        VStack(spacing: 10) {
            Slider(value: $v, min: 0, max: 100\(extra)).frame(width: 200, height: 20).id("s")
        }
        """
    }

    func testAKnobSliderTurnedVerticalDropsItsOriginTick() throws {
        let view = try view("""
        state up = false
        state v = 0.8
        VStack { Slider(value: $v, knob: 12, origin: 0.5, vertical: up).frame(width: 30, height: 100).id("s") }
        """, rtl: false)
        let layer = try XCTUnwrap(view.element(id: "s")?.renderObject as? BarLayer)
        let tick = CGSize(width: 4, height: 12)
        XCTAssertTrue((layer.sublayers ?? []).contains { $0.bounds.size == tick })
        view.runtime.set("up", .bool(true))
        view.updateNow()
        XCTAssertFalse((layer.sublayers ?? []).contains { $0.bounds.size == tick })
    }

    func testAPlainSliderFillsFromTheRightAndAClickMapsFromTheRight() throws {
        let view = try view(sliders(""), rtl: true)
        let e = try XCTUnwrap(view.element(id: "s"))
        XCTAssertTrue(e.style.flipsForRightToLeft)
        XCTAssertEqual((e.renderObject as? CALayer)?.transform.m11, -1)
        try click(view, "s", x: 50)
        XCTAssertEqual(double(view, "v"), 75, accuracy: 0.5)
    }

    func testALineSliderAndAKnobSliderMapClicksFromTheRight() throws {
        let line = try view(sliders(", lineWidth: 3"), rtl: true)
        try click(line, "s", x: 50)
        XCTAssertEqual(double(line, "v"), 75, accuracy: 1)
        let knob = try view(sliders(", knob: 17"), rtl: true)
        try click(knob, "s", x: 8.5 + 183 * 0.25)
        XCTAssertEqual(double(knob, "v"), 75, accuracy: 1)
    }

    func testAProgressBarReusingASliderLayerHasNoKnob() throws {
        let view = try view("""
        state slider = true
        state bar = false
        state v = 0.5
        VStack(spacing: 10) {
            if slider { Slider(v).frame(width: 200, height: 20).id("s") }
            if bar { ProgressBar(value: 0.5).frame(width: 200, height: 4).id("p") }
        }
        """, rtl: false)
        let used = try XCTUnwrap(view.element(id: "s")?.renderObject as? BarLayer)
        view.runtime.set("slider", .bool(false))
        view.updateNow()
        view.runtime.set("bar", .bool(true))
        view.updateNow()
        let layer = try XCTUnwrap(view.element(id: "p")?.renderObject as? BarLayer)
        XCTAssertTrue(layer === used)
        XCTAssertNil(layer.knob.superlayer)
    }

    func testArrowKeysMoveTheKnobTheWayTheyPoint() throws {
        let view = try view(sliders(", step: 10"), rtl: true)
        view.focus(try XCTUnwrap(view.element(id: "s")))
        key(view, 123)
        XCTAssertEqual(double(view, "v"), 60, accuracy: 0.001, "left moves the knob left, towards the maximum")
        key(view, 124)
        key(view, 124)
        XCTAssertEqual(double(view, "v"), 40, accuracy: 0.001)
    }

    func testLeftToRightAndVerticalSlidersKeepTheirDirection() throws {
        let ltr = try view(sliders(""), rtl: false)
        let e = try XCTUnwrap(ltr.element(id: "s"))
        XCTAssertFalse(e.style.flipsForRightToLeft)
        try click(ltr, "s", x: 50)
        XCTAssertEqual(double(ltr, "v"), 25, accuracy: 0.5)
        let vertical = try view("""
        state v = 0.5
        VStack { Slider(v, step: 0.1, vertical: true).frame(width: 30, height: 120).id("s") }
        """, rtl: true)
        XCTAssertFalse(try XCTUnwrap(vertical.element(id: "s")).style.flipsForRightToLeft)
        let timeline = try view("""
        state v = 50.0
        VStack { Slider(value: $v, min: 0, max: 100).frame(width: 200, height: 20).layoutDirection(.leftToRight).id("s") }
        """, rtl: true)
        XCTAssertFalse(try XCTUnwrap(timeline.element(id: "s")).style.flipsForRightToLeft)
        try click(timeline, "s", x: 50)
        XCTAssertEqual(double(timeline, "v"), 25, accuracy: 0.5)
    }

    func testAStepSliderPutsTheFirstStepOnTheRightWithReadableTitles() throws {
        let view = try view("""
        state v = 1
        VStack {
            StepSlider(value: v, steps: ["1h", "1d", "1w", "Never"]).padding(h: 14, v: 12).fillWidth().onChange { v = newValue }.id("slider")
        }.frame(width: 400)
        """, rtl: true)
        let e = try XCTUnwrap(view.element(id: "slider"))
        XCTAssertTrue(e.style.flipsForRightToLeft)
        let physical = view.rect(of: e).width - 30
        view.mouseDown(with: mouse(.leftMouseDown, view, e, x: physical))
        view.mouseUp(with: mouse(.leftMouseUp, view, e, x: physical))
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(0), "the physical right end is the first step")
        view.focus(e)
        key(view, 123)
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(1), "left steps towards the last step")
    }
}

final class ControlPaddingTests: StepSliderTestCase {
    private func view(_ source: String, rtl: Bool = false) throws -> LoomView {
        let view = try loomView(source, width: 400, height: 500)
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        return shown(view)
    }

    private func click(_ view: LoomView, _ point: CGPoint) throws {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 0, windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
        }
        view.updateNow()
    }

    private func value(_ view: LoomView) -> Double { view.runtime.value(of: "v")?.asDouble ?? -1 }

    func testPaddingInsetsWhatAControlDrawsInsteadOfStretchingIt() throws {
        let view = try view("""
        state on = true
        state v = 50.0
        VStack(alignment: .center) {
            Toggle(isOn: $on).padding(10).id("toggle")
            Slider(value: $v, min: 0, max: 100).padding(10).frame(width: 220).id("slider")
            Progress(0.5).padding(10).frame(width: 220).id("progress")
            ColorPicker(color: "#2481cc").padding(10).frame(width: 220).id("color")
        }
        """)
        let toggle = try XCTUnwrap(view.element(id: "toggle"))
        XCTAssertEqual(toggle.frame.size, CGSize(width: 64, height: 44))
        XCTAssertEqual((toggle.renderObject as? CALayer)?.bounds.size, CGSize(width: 44, height: 24))
        let slider = try XCTUnwrap(view.element(id: "slider")?.renderObject as? BarLayer)
        XCTAssertEqual(slider.knob.frame, CGRect(x: 89, y: 0, width: 22, height: 22))
        XCTAssertEqual(slider.track.frame.width, 200)
        let progress = try XCTUnwrap(view.element(id: "progress")?.renderObject as? BarLayer)
        XCTAssertEqual(progress.track.frame, CGRect(x: 0, y: 0, width: 200, height: 6))
        XCTAssertEqual(progress.fill.frame, CGRect(x: 0, y: 0, width: 100, height: 6))
        XCTAssertEqual((view.element(id: "color")?.renderObject as? CALayer)?.bounds.size, CGSize(width: 200, height: 122))
    }

    func testAClickOnAPaddedSliderFollowsItsTrack() throws {
        for (arguments, track) in [("", 200.0), (", knob: 20", 180.0), (", lineWidth: 3", 200.0)] {
            for rtl in [false, true] {
                let view = try view("""
                state v = 50.0
                VStack { Slider(value: $v, min: 0, max: 100\(arguments)).padding(leading: 40, trailing: 10).frame(width: 250).id("slider") }
                """, rtl: rtl)
                let frame = view.absoluteFrame(try XCTUnwrap(view.element(id: "slider")))
                let leading = 40 + (200 - track) / 2 + track / 4
                try click(view, CGPoint(x: rtl ? frame.maxX - leading : frame.minX + leading, y: frame.midY))
                XCTAssertEqual(value(view), 25, accuracy: 0.5, "\(arguments) rtl \(rtl)")
            }
        }
    }

    func testARotatedSliderWithPaddingOnOneSideTakesClicksOnItsTrack() throws {
        let view = try view("""
        state v = 50.0
        VStack { Slider(value: $v, min: 0, max: 100).padding(leading: 40).frame(width: 240).rotation(90).margin(120).id("slider") }
        """)
        let slider = try XCTUnwrap(view.element(id: "slider")?.renderObject as? BarLayer)
        try click(view, slider.convert(CGPoint(x: 50, y: slider.bounds.midY), to: view.layer))
        XCTAssertEqual(value(view), 25, accuracy: 0.5)
    }

    func testAMirroredSliderLeavesClicksBesideItsFrameToTheNextView() throws {
        let view = try view("""
        state v = 50.0
        HStack(spacing: 0) {
            Rect().frame(width: 60, height: 22).onTap { v = 1 }.id("next")
            Slider(value: $v, min: 0, max: 100).padding(trailing: 40).frame(width: 200)
        }
        """, rtl: true)
        let next = view.absoluteFrame(try XCTUnwrap(view.element(id: "next")))
        try click(view, CGPoint(x: next.minX + 10, y: next.midY))
        XCTAssertEqual(value(view), 1)
    }
}
