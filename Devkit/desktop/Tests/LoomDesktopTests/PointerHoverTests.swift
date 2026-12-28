import CLoomHost
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

final class PointerHoverTests: ScreenTestCase {
    private func shape(_ screen: Screen, _ p: CGPoint) -> UInt32? {
        time += 1
        screen.move(p, held: false)
        screen.frame(size, scale: 1, time: time)
        return (screen.shownCursor ?? nil) ?? CursorName.kind("")
    }

    func testTheStepsOfASliderShowAHand() throws {
        func open(_ modifier: String) throws -> Screen {
            try self.open("state size = 0\nVStack { StepSlider(value: size, steps: [\"S\", \"M\", \"L\"]).frame(width: 200, height: 60).id(\"steps\")\(modifier).onChange { size = newValue } }")
        }
        let screen = try open(""), steps = try element(screen, "steps"), track = screen.painter.track(steps)
        let origin = screen.window(steps).apply(.zero)
        func over(_ screen: Screen, _ x: CGFloat) -> UInt32? { shape(screen, CGPoint(x: origin.x + x, y: origin.y + track.stepRects[1].midY)) }
        XCTAssertEqual(over(screen, track.center(1)), UInt32(LOOM_CURSOR_POINTING_HAND))
        XCTAssertEqual(over(screen, (track.center(1) + track.center(2)) / 2), UInt32(LOOM_CURSOR_ARROW))
        XCTAssertEqual(over(try open(".disabled(true)"), track.center(1)), UInt32(LOOM_CURSOR_ARROW))
    }

    func testABusyViewShowsNoShapeOfItsOwn() throws {
        let screen = try open("state busy = false\nRect().frame(width: 200, height: 200).cursor(\"crosshair\").busy(busy)")
        XCTAssertEqual(shape(screen, CGPoint(x: 20, y: 20)), UInt32(LOOM_CURSOR_CROSSHAIR))
        screen.show(["busy": .bool(true)])
        XCTAssertEqual(shape(screen, CGPoint(x: 21, y: 20)), UInt32(LOOM_CURSOR_ARROW))
    }

    func testSelectableTextShowsTheBeamInsideAViewWithAShape() throws {
        prepareDesktopText()
        let screen = try open("VStack(alignment: .leading, spacing: 0) { Text(\"Readable text\").selectable().frame(height: 20); Rect().frame(width: 200, height: 180) }.cursor(\"pointingHand\")")
        XCTAssertEqual(shape(screen, CGPoint(x: 10, y: 8)), UInt32(LOOM_CURSOR_I_BEAM))
        XCTAssertEqual(shape(screen, CGPoint(x: 10, y: 150)), UInt32(LOOM_CURSOR_POINTING_HAND))
    }

    func testAChartFollowsThePointerBelowALabel() throws {
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            Chart(type: .line, series: [["id": "y", "name": "Joined", "color": "#34C759", "values": [1.0, 2.0, 3.0]]], x: [1704067200.0, 1704153600.0, 1704240000.0]).frame(width: 200, height: 200).id("chart")
            Text("Label").frame(width: 200, height: 100)
        }
        """)
        let chart = try element(screen, "chart")
        for y in [150.0, 50] {
            screen.move(CGPoint(x: 60, y: y), held: false)
            XCTAssertEqual(PointerLook(screen.painter, at: nil, tooltip: nil).chart, ObjectIdentifier(chart), "\(y)")
        }
        screen.exit()
        XCTAssertNil(PointerLook(screen.painter, at: nil, tooltip: nil).chart)
    }

    func testASeekBarDisabledUnderThePointerReportsThatItEnded() throws {
        let screen = try open("""
        state off = false
        VStack(spacing: 0) {
            Slider(0, min: 0, max: 100, lineWidth: 3).frame(width: 200, height: 40).onScrub { emit("scrub", phase, value) }.disabled(off)
            Rect().frame(width: 200, height: 160)
        }
        """)
        screen.hear { [unowned self] name, args in events.append(([name] + args.map { $0 == .null ? "null" : $0.text }).joined(separator: " ")) }
        screen.move(CGPoint(x: 50, y: 20), held: false)
        screen.show(["off": .bool(true)])
        screen.frame(size, scale: 1, time: 1)
        screen.move(CGPoint(x: 60, y: 20), held: false)
        screen.move(CGPoint(x: 60, y: 120), held: false)
        XCTAssertEqual(events, ["scrub hover 25", "scrub hover null"])
    }

    func testADragThatPressesNoViewLightsUpNoOther() throws {
        let screen = try open("""
        state gone = false
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40)
            for name in gone ? ["b"] : ["a", "b"] key name { Rect().frame(width: 200, height: 40).id(name).hoverColor(.highlight).onTap {} }
            Rect().frame(width: 200, height: 80)
        }
        """)
        func press(_ y: Double) {
            screen.move(CGPoint(x: 20, y: y), held: false)
            screen.down(CGPoint(x: 20, y: y), button: 0, clicks: 1, modifiers: 0)
        }
        func drag(_ y: Double) -> String? {
            screen.move(CGPoint(x: 20, y: y), held: true)
            return screen.highlighted?.style.id
        }
        press(20)
        XCTAssertNil(drag(60))
        screen.up(CGPoint(x: 20, y: 60), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 21, y: 60), held: false)
        XCTAssertEqual(screen.highlighted?.style.id, "a")
        press(60)
        XCTAssertEqual(drag(100), "b")
        press(20)
        XCTAssertNil(drag(60))
        screen.show(["gone": .bool(true)])
        for step in 1...3 { screen.frame(size, scale: 1, time: Double(step)) }
        XCTAssertNil(screen.highlighted)
        screen.up(CGPoint(x: 20, y: 60), button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 4)
        XCTAssertEqual(screen.highlighted?.style.id, "b")
    }

    func testBusyFieldsAndChartPreviewsKeepTheArrowCursor() throws {
        let field = try open("""
        state wait = false
        state text = ""
        VStack(spacing: 0) { TextField("Name", text: $text).id("field").frame(width: 200, height: 40).busy(wait) }
        """)
        let fieldPoint = field.window(try element(field, "field")).apply(CGPoint(x: 50, y: 20))
        XCTAssertEqual(shape(field, fieldPoint), UInt32(LOOM_CURSOR_I_BEAM))
        field.show(["wait": .bool(true)])
        XCTAssertEqual(shape(field, fieldPoint), UInt32(LOOM_CURSOR_ARROW))
        let chart = try open("""
        state wait = false
        state days = [1704067200.0, 1704153600.0, 1704240000.0, 1704326400.0]
        state series = [["id": "y0", "name": "Joined", "color": "#34C759", "values": [10.0, 50.0, 20.0, 30.0]]]
        state range = [0.2, 0.8]
        state visible = ["y0"]
        VStack(spacing: 0) { ChartPreview(type: .line, series: series, x: days, range: $range, visible: $visible).id("chart").frame(width: 200, height: 48).busy(wait) }
        """)
        let preview = try element(chart, "chart"), area = ChartPreview.area(preview.frame.size)
        let edge = chart.window(preview).apply(CGPoint(x: area.minX + area.width * 0.2, y: area.midY))
        XCTAssertEqual(shape(chart, edge), UInt32(LOOM_CURSOR_RESIZE_LEFT_RIGHT))
        chart.show(["wait": .bool(true)])
        XCTAssertEqual(shape(chart, edge), UInt32(LOOM_CURSOR_ARROW))
    }
}
