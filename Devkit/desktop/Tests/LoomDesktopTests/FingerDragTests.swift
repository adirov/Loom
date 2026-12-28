@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class FingerDragTests: ScreenTestCase {
    override var holdsClock: Bool { true }

    override func tearDown() {
        _ = finger(4, 0, 0)
        (Desktop.screen, Desktop.stage) = (nil, nil)
        super.tearDown()
    }

    @discardableResult
    private func open(_ source: String) throws -> Screen {
        let screen = try make(source)
        Desktop.screen = screen
        settle()
        return screen
    }

    private func settle() {
        time += 1
        Desktop.screen?.frame(size, scale: 1, time: time)
    }

    private func value(_ screen: Screen) -> Double { screen.runtime.value(of: "v")?.asDouble ?? -1 }

    private func scrolling(_ rows: String) -> String { "ScrollView { VStack(spacing: 0) { \(rows); Rect().frame(width: 200, height: 400).id(\"rest\") } }.frame(width: 200, height: 200)" }

    func testASliderInAListFollowsAFingerAtOnce() throws {
        let screen = try open("state v = 0.0\n" + scrolling("Slider(value: $v, min: 0, max: 100).frame(width: 200, height: 20)"))
        XCTAssertTrue(finger(0, 50, 10))
        XCTAssertEqual(value(screen), 25, accuracy: 6)
        XCTAssertTrue(finger(2, 150, 90))
        XCTAssertEqual(value(screen), 75, accuracy: 6)
        XCTAssertFalse(finger(3, 100, 90))
        XCTAssertEqual(value(screen), 50, accuracy: 1)
        XCTAssertFalse(finger(2, 20, 10))
        XCTAssertEqual(value(screen), 50, accuracy: 1)
        for kind: UInt32 in 0...1 { XCTAssertFalse(finger(kind, 50, 100)) }
    }

    func testAFingerEndsTheGlideThatRuns() throws {
        let kept = HostWindow.glidesAfterLift, point = CGPoint(x: 100, y: 100)
        HostWindow.glidesAfterLift = true
        defer { HostWindow.glidesAfterLift = kept }
        for touches in [false, true] {
            var now = 1.0
            let screen = try open("ScrollView { Rect().frame(width: 200, height: 9000) }.id(\"list\")")
            screen.clock.uptime = { now }
            screen.frame(size, scale: 1, time: now)
            for _ in 0..<12 {
                now += 0.008
                Desktop.window.scrolled(point, dx: 0, dy: -16, precise: true)
                _ = screen.scroll(point, dx: 0, dy: -16, precise: true)
            }
            now += 0.008
            XCTAssertFalse(Desktop.window.lift())
            func offset() -> CGFloat { LoomInputLookup.element(id: "list", in: screen.runtime.root)?.scrollOffset.y ?? -1 }
            let lifted = offset()
            if touches { XCTAssertFalse(finger(0, 100, 100)) }
            for _ in 0..<30 {
                now += 1.0 / 60
                Desktop.window.glide(at: now)
                screen.frame(size, scale: 1, time: now)
            }
            XCTAssertEqual(offset() > lifted + 50, !touches)
        }
    }

    func testAPressedWheelScrollsOnlyWhereThePageDoes() throws {
        try open(scrolling("Rect().frame(width: 200, height: 40)"))
        XCTAssertTrue(scrolls(at: CGPoint(x: 100, y: 100)))
        try open("Rect().frame(width: 200, height: 200)")
        XCTAssertFalse(scrolls(at: CGPoint(x: 100, y: 100)))
    }

    func testEveryControlThatSlidesFollowsAFingerInAList() throws {
        let sized = ".frame(width: 200, height: 40)"
        for (state, control) in [
            ("i = 0", "StepSlider(value: i, steps: [\"S\", \"M\", \"L\"])\(sized).onChange { i = newValue }"), ("c = \"#2481cc\"", "ColorPicker(color: c)\(sized).onChange { c = newValue }"),
            ("r = [0, 1]", "ChartPreview(type: .line, series: [[\"id\": \"a\", \"name\": \"A\", \"color\": \"#ff0000\", \"values\": [1, 2, 3, 4]]], x: [1, 2, 3, 4], range: $r)\(sized)"),
        ] {
            try open("state \(state)\n" + scrolling(control))
            XCTAssertTrue(finger(0, 100, 20), control)
            XCTAssertFalse(finger(3, 100, 20), control)
        }
    }

    func testASeekBarHearsTheStartAndTheEndOfAFinger() throws {
        try open("Slider(20.0, min: 0, max: 100, lineWidth: 4).frame(width: 200, height: 20).onScrub { emit(\"scrub\", phase) }.onChange { emit(\"seek\", round(newValue)) }")
        XCTAssertTrue(finger(0, 50, 10))
        XCTAssertTrue(finger(2, 100, 10))
        XCTAssertFalse(finger(3, 100, 10))
        for phase in ["start", "end"] { XCTAssertEqual(events.filter { $0 == "scrub \(phase)" }.count, 1, "\(events)") }
        XCTAssertEqual(events.last { $0.hasPrefix("seek") }, "seek 50", "\(events)")
    }

    func testARowIsMovedByAHeldFingerAndScrollsWithoutTheHold() throws {
        let rows = "for row in [\"a\", \"b\", \"c\"] key row { Rect().frame(width: 200, height: 40).id(row).onTap { emit(\"tap\", row) }.onMenu { emit(\"menu\", row) } }"
        for hold in [false, true] {
            try open(scrolling("\(rows).onMove(hold: \(hold)) { emit(\"move\", from, to) }"))
            XCTAssertFalse(finger(0, 100, 10))
            XCTAssertTrue(finger(1, 100, 10))
            XCTAssertTrue(finger(2, 100, 60))
            settle()
            XCTAssertTrue(finger(2, 100, 95))
            XCTAssertFalse(finger(3, 100, 95))
            settle()
            settle()
            XCTAssertEqual(take(), ["move 0 2"], "hold \(hold)")
            XCTAssertTrue(finger(1, 100, 10))
            XCTAssertTrue(finger(2, 103, 10))
            XCTAssertFalse(finger(3, 103, 10))
            settle()
            XCTAssertEqual(events.count, 1, "hold \(hold) \(events)")
            XCTAssertEqual(events.first?.hasPrefix("menu"), true, "hold \(hold) \(events)")
        }
    }

    func testACancelledFingerPutsTheRowBack() throws {
        try open(scrolling("for row in [\"a\", \"b\", \"c\"] key row { Rect().frame(width: 200, height: 40).id(row).onTap { emit(\"tap\") } }.onMove { emit(\"move\", from, to) }"))
        XCTAssertTrue(finger(1, 100, 10))
        XCTAssertTrue(finger(2, 100, 60))
        settle()
        XCTAssertFalse(finger(4, 100, 60))
        settle()
        settle()
        XCTAssertEqual(events, [])
        XCTAssertNil(Desktop.screen?.reorder)
    }

    func testADraggedViewWaitsForTheHoldOnlyWhereTheFingerHasAnotherUse() throws {
        let drag = "Rect().frame(width: 200, height: 40).onDrag { emit(\"drag\", round(dx), ended) }"
        for (source, atOnce) in [(drag, true), ("\(drag).onMenu { emit(\"menu\") }", false), ("\(drag).onMenu { emit(\"menu\") }.onLongPress { emit(\"hold\") }", true), (scrolling(drag), false)] {
            try open("ZStack(alignment: .topLeading) { \(source) }.frame(width: 200, height: 200)")
            XCTAssertEqual(finger(0, 50, 20), atOnce, source)
            if !atOnce { XCTAssertTrue(finger(1, 50, 20), source) }
            XCTAssertTrue(finger(2, 90, 20), source)
            XCTAssertFalse(finger(3, 90, 20), source)
            XCTAssertEqual(events, ["drag 40 false", "drag 40 true"], source)
        }
    }

    func testADragWithMenuAndLongPressHoldsThroughAHeldFinger() throws {
        defer { LoomHostPointerButtons.followMouse(kind: 4, button: 0) }
        let body = "Rect().frame(width: 200, height: 40).onDrag { emit(\"drag\", round(dx), ended) }.onMenu { emit(\"menu\") }.onLongPress { emit(\"hold\") }.onTap { emit(\"tap\") }"
        try open("ZStack(alignment: .topLeading) { \(body) }.frame(width: 200, height: 200)")
        XCTAssertTrue(finger(0, 50, 20))
        XCTAssertTrue(finger(1, 50, 20))
        settle()
        XCTAssertFalse(finger(3, 50, 20))
        XCTAssertEqual(events.filter { $0 == "hold" }.count, 1)
        XCTAssertFalse(take().contains { $0 == "menu" || $0 == "tap" })
        XCTAssertEqual(LoomHostPointerButtons.pressed, 0)
        XCTAssertTrue(finger(0, 50, 20))
        XCTAssertFalse(finger(3, 50, 20))
        XCTAssertEqual(events.last, "tap")
        XCTAssertEqual(LoomHostPointerButtons.pressed, 0)
    }

    func testAHeldFingerRunsTheLongPressOfADraggedViewAndNotItsMenu() throws {
        let box = "Rect().frame(width: 200, height: 40).onTap { emit(\"tap\") }.onLongPress { emit(\"hold\") }.onDrag { emit(\"drag\", round(dx), ended) }"
        for source in ["\(box).onMenu { emit(\"menu\") }", "ZStack(alignment: .topLeading) { \(box) }.frame(width: 200, height: 200).onMenu { emit(\"menu\") }"] {
            try open(source)
            for (holds, x, heard) in [(false, 56, ["tap"]), (true, 56, ["hold"]), (true, 90, ["hold", "drag 40 false", "drag 40 true"])] as [(Bool, Float, [String])] {
                XCTAssertTrue(finger(0, 50, 20), source)
                XCTAssertTrue(finger(2, 56, 20), source)
                if holds {
                    XCTAssertTrue(finger(1, 56, 20), source)
                    settle()
                }
                XCTAssertTrue(finger(2, x, 20), source)
                XCTAssertFalse(finger(3, x, 20), source)
                XCTAssertEqual(take(), heard, source)
            }
        }
    }

    func testControlsAndDisabledViewsLeaveTheFingerToTapsAndScrolls() throws {
        let row = "Rect().frame(width: 200, height: 40)"
        for source in [
            "\(row).onTap { }", "\(row).onDrag { }.disabled()", "Slider(0.5).frame(width: 200, height: 40)", "Toggle(true).frame(width: 200, height: 40).onChange { }",
            "state v = 0.5\nSlider(value: $v).frame(width: 200, height: 40).disabled()",
            "state v = 0.5\nSlider(value: $v).frame(width: 200, height: 40).disabled().onTap { }", "state t = \"\"\nVStack { TextField(\"Name\", text: $t).frame(width: 200, height: 40) }.onDrag { }",
            "ZStack { \(row).onDrag { }.yieldsToControls(); \(row).onTap { } }", "VStack { for i in [1, 2] key i { \(row).moveDisabled() }.onMove { } }",
        ] {
            let lines = source.split(separator: "\n"), body = lines.last ?? "", state = lines.dropLast().map { $0 + "\n" }.joined()
            try open("\(state)ZStack(alignment: .topLeading) { \(body) }.frame(width: 200, height: 200)")
            for kind: UInt32 in 0...1 { XCTAssertFalse(finger(kind, 100, 20), "\(kind) \(source)") }
        }
    }

    func testAnOpenMenuKeepsTheFinger() throws {
        let screen = try open("state v = 0.0\nstate t = \"\"\nVStack(spacing: 0) { Slider(value: $v, min: 0, max: 100).frame(width: 200, height: 20); TextField(\"Name\", text: $t).frame(width: 200, height: 30); Spacer() }")
        screen.down(CGPoint(x: 100, y: 35), button: 1, clicks: 1, modifiers: 0)
        XCTAssertTrue(screen.showsMenu)
        XCTAssertFalse(finger(0, 100, 10))
        XCTAssertEqual(value(screen), 0)
        screen.key("escape", modifiers: 0)
        XCTAssertTrue(finger(0, 100, 10))
    }

    func testAnEmbeddedScreenIsAskedAtItsOwnPlace() throws {
        let window = try open("VStack(spacing: 0) { Rect().frame(width: 200, height: 50); Media(\"screen:child\").frame(width: 200, height: 150) }")
        let child = try make("state v = 0.0\nVStack { Slider(value: $v, min: 0, max: 100).frame(width: 200, height: 20); Spacer() }")
        window.embedded = { _ in child }
        settle()
        XCTAssertFalse(finger(0, 100, 10))
        XCTAssertTrue(finger(0, 100, 60))
        XCTAssertFalse(finger(3, 100, 60))
        XCTAssertEqual(value(child), 50, accuracy: 1)
    }

    func testAListAroundAnEmbeddedScreenStillScrolls() throws {
        let window = try open("ScrollView { VStack(spacing: 0) { Media(\"screen:child\").frame(width: 200, height: 50); Rect().frame(width: 200, height: 400) } }.frame(width: 200, height: 200)")
        let child = try make("Rect().frame(width: 200, height: 50).onDrag { }")
        window.embedded = { _ in child }
        settle()
        XCTAssertFalse(finger(0, 100, 10))
        XCTAssertTrue(finger(1, 100, 10))
    }

    func testAViewOfTheAppIsAskedAtItsOwnPlace() throws {
        let drew = Desktop.drawsFrames, before = LoomView.makeSurface, window = LoomViewWindow(size: size)
        addTeardownBlock { (LoomView.makeSurface, Desktop.drawsFrames) = (before, drew) }
        prepareDesktopText()
        DesktopStage.install()
        Desktop.drawsFrames = true
        func view(_ source: String, _ frame: CGRect) throws -> LoomView {
            LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app)
        }
        let slider = try view("state v = 0.0\nSlider(value: $v, min: 0, max: 100).frame(width: 100, height: 20)", CGRect(x: 60, y: 10, width: 100, height: 20))
        let drag = "Rect().frame(width: 100, height: 40).onDrag { emit(\"drag\", round(dx), ended) }"
        let card = try view(drag, CGRect(x: 60, y: 40, width: 100, height: 40)), row = try view(drag, CGRect(x: 0, y: 0, width: 100, height: 40))
        let list = try view("ScrollView { Rect().frame(width: 100, height: 300) }.fillWidth().fillHeight()", CGRect(x: 60, y: 100, width: 100, height: 60))
        list.addSubview(row)
        for part in [slider, card, list] as [LoomHostView] { window.root.addSubview(part) }
        for view in [card, row] { view.onEmit = { [unowned self] name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) } }
        let stage = try DesktopStage(window, title: "Fingers")
        stage.show()
        for step in 1...3 { frame(200, 200, 1, Double(step)) }

        XCTAssertFalse(finger(0, 30, 20))
        XCTAssertTrue(finger(0, 110, 20))
        XCTAssertFalse(finger(3, 110, 20))
        XCTAssertEqual(slider.runtime.value(of: "v")?.asDouble ?? -1, 50, accuracy: 1)

        XCTAssertTrue(finger(0, 80, 60))
        XCTAssertTrue(finger(2, 100, 60))
        XCTAssertFalse(finger(3, 100, 60))
        XCTAssertEqual(take(), ["drag 20 false", "drag 20 true"])
        XCTAssertFalse(finger(0, 80, 120))
        XCTAssertTrue(finger(1, 80, 120))
        XCTAssertTrue(finger(2, 100, 120))
        XCTAssertFalse(finger(3, 100, 120))
        XCTAssertEqual(events, ["drag 20 false", "drag 20 true"])
    }
}
