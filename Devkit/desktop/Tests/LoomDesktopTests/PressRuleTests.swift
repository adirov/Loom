@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class PressRuleTests: ScreenTestCase {
    override var holdsClock: Bool { true }
    private let start = CGPoint(x: 100, y: 100)

    private func press(_ screen: Screen, _ points: CGPoint..., clicks: Int = 1) -> [String] {
        events = []
        screen.down(points[0], button: 0, clicks: clicks, modifiers: 0)
        for p in points.dropFirst() { screen.move(p, held: true) }
        screen.up(points[points.count - 1], button: 0, clicks: clicks, modifiers: 0)
        return events
    }

    func testAPressThatMovedThreePointsDoesNotTap() throws {
        let screen = try open("Rect().frame(width: 200, height: 200).onTap { emit(\"tap\") }.onDoubleTap { emit(\"double\") }")
        let near = CGPoint(x: 102, y: 100), far = CGPoint(x: 112, y: 100)
        XCTAssertEqual(press(screen, start, near), ["tap"])
        XCTAssertEqual(press(screen, start, CGPoint(x: 103, y: 100)), [])
        XCTAssertEqual(press(screen, start, far, start), [])
        XCTAssertEqual(press(screen, start, near, clicks: 2), ["double", "tap"])
        XCTAssertEqual(press(screen, start, far, start, clicks: 2), [])
        XCTAssertEqual(press(screen, start), ["tap"])
        events = []
        screen.click(start, to: far)
        XCTAssertEqual(events, ["tap"])
    }

    func testTheThresholdOfADragViewCountsForTheTapsItCovers() throws {
        let screen = try open("""
        HStack(spacing: 0) {
            VStack { Rect().frame(width: 100, height: 200).onTap { emit("inside") } }.onDrag { emit("drag", ended) }.dragThreshold(10)
            Rect().frame(width: 100, height: 200).onTap { emit("beside") }
        }
        """)
        XCTAssertEqual(press(screen, CGPoint(x: 50, y: 100), CGPoint(x: 56, y: 100)), ["inside"])
        XCTAssertEqual(press(screen, CGPoint(x: 50, y: 100), CGPoint(x: 60, y: 100)), ["drag false", "drag true"])
        XCTAssertEqual(press(screen, CGPoint(x: 150, y: 100), CGPoint(x: 156, y: 100)), [])
    }

    func testAPressIsForgottenOnceItEnds() throws {
        let screen = try open("Rect().frame(width: 200, height: 200).onTap { emit(\"tap\") }.onDoubleTap { emit(\"double\") }")
        let far = CGPoint(x: 120, y: 100)
        XCTAssertEqual(press(screen, start, far), [])
        XCTAssertNil(screen.pointerPress)
        #if os(macOS)
        screen.click(start, clicks: 2, modifiers: 2)
        XCTAssertEqual(events, ["double"])
        #endif
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.move(far, held: true)
        XCTAssertEqual(screen.pointerPress?.isDrag, true)
        screen.move(far, held: false)
        XCTAssertNil(screen.pointerPress)
    }

    func testAViewThatLeavesDuringItsPressSilencesNoOther() throws {
        let screen = try open("state covered = true\nZStack { Rect().onPress { emit(\"below\", pressed) }; if covered { Rect().onPress { covered = false } } }")
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 1)
        screen.up(start, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(press(screen, start), ["below true", "below false"])
    }

    func testADraggedToggleStillTurns() throws {
        let screen = try open("state on = false\nToggle(isOn: $on).frame(width: 200, height: 200).onChange { emit(\"on\", newValue) }")
        XCTAssertEqual(press(screen, CGPoint(x: 40, y: 100), CGPoint(x: 160, y: 100)), ["on true"])
        XCTAssertEqual(press(screen, CGPoint(x: 160, y: 100), CGPoint(x: 40, y: 100)), ["on false"])
    }

    func testALongPressLooksAtThePointerWhenItStarts() throws {
        let away = CGPoint(x: 100, y: 102.5), far = CGPoint(x: 100, y: 105)
        for (moves, expected) in [([away, start], ["hold"]), ([away], []), ([far, start], [])] {
            events = []
            let screen = try open("Rect().frame(width: 200, height: 200).onLongPress { emit(\"hold\") }")
            screen.down(start, button: 0, clicks: 1, modifiers: 0)
            for p in moves { screen.move(p, held: true) }
            screen.frame(size, scale: 1, time: 1)
            XCTAssertEqual(events, expected, "\(moves)")
        }
    }

    func testAViewDisabledOrBusyDuringTheHoldRunsNoLongPress() throws {
        for modifier in ["disabled", "busy"] {
            let screen = try open("state waits = false\nRect().frame(width: 200, height: 200).onLongPress { emit(\"hold\") }.\(modifier)(waits)")
            for (waits, expected) in [(true, []), (false, ["hold"])] {
                events = []
                let time = screen.clock.now
                screen.down(start, button: 0, clicks: 1, modifiers: 0)
                screen.show(["waits": .bool(waits)])
                screen.frame(size, scale: 1, time: time + 0.1)
                screen.frame(size, scale: 1, time: time + 1)
                XCTAssertEqual(events, expected, modifier)
                screen.up(start, button: 0, clicks: 1, modifiers: 0)
                screen.show(["waits": .bool(false)])
                screen.frame(size, scale: 1, time: time + 2)
            }
        }
    }

    func testAHeldViewStaysPressedUntilTheButtonIsReleased() throws {
        let screen = try open("VStack { Rect().frame(width: 100, height: 100).onTap { emit(\"tap\") }.onLongPress { emit(\"hold\") } }")
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertNotNil(screen.painter.pressLook)
        XCTAssertNil(screen.heldElement)
        screen.up(start, button: 0, clicks: 1, modifiers: 0)
        XCTAssertNil(screen.painter.pressLook)
        XCTAssertEqual(events, ["hold"])
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 2)
        screen.move(CGPoint(x: 199, y: 199), held: true)
        XCTAssertNil(screen.painter.pressLook)
        screen.move(start, held: true)
        XCTAssertNotNil(screen.painter.pressLook)
        screen.up(start, button: 0, clicks: 1, modifiers: 0)
        XCTAssertNil(screen.painter.pressLook)
        XCTAssertEqual(events, ["hold", "hold"])
    }

    func testAViewWithOnPressTakesTheGesturesOfTheViewBelow() throws {
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200)
                .onDrag { emit("drag", ended) }.onMenu { emit("menu") }.onMagnify { emit("pinch", ended) }.yieldsToControls()
            Rect().frame(width: 60, height: 60).onPress { emit("press", pressed) }
        }
        """)
        func gestures(at p: CGPoint) -> [String] {
            var seen = press(screen, p, CGPoint(x: p.x + 20, y: p.y))
            events = []
            screen.down(p, button: 1, clicks: 1, modifiers: 0)
            screen.pinch(p, by: 0, .began)
            screen.pinch(p, by: 0, .ended)
            seen += events
            return seen
        }
        XCTAssertEqual(gestures(at: CGPoint(x: 30, y: 30)), ["press true", "press false"])
        XCTAssertEqual(gestures(at: start), ["drag false", "drag true", "menu", "pinch false", "pinch true"])
    }

    func testAViewWithOnPressAboveAFilterTakesTheFocus() throws {
        let screen = try open("""
        state query = ""
        VStack(spacing: 0) {
            TextField("Search", text: $query).fillWidth().frame(height: 40)
            ZStack(alignment: .topLeading) {
                Rect().fillWidth().frame(height: 40).takesFocus(false)
                Rect().frame(width: 40, height: 40).onPress { }
            }
            Rect().fillWidth().frame(height: 120).takesFocus(false).onTap { emit("query", query) }
        }
        """)
        let field = CGPoint(x: 100, y: 20), filter = CGPoint(x: 100, y: 60), handle = CGPoint(x: 20, y: 60), report = CGPoint(x: 100, y: 140)
        _ = press(screen, field)
        screen.type("ab")
        _ = press(screen, filter)
        screen.type("cd")
        XCTAssertEqual(press(screen, report), ["query abcd"])
        _ = press(screen, handle)
        screen.type("ef")
        XCTAssertEqual(press(screen, report), ["query abcd"])
    }

    func testScreenPressHoldScrollYieldAndTextSelectionReleaseParity() throws {
        prepareDesktopText()
        let scroll = try open("ZStack(alignment: .topLeading) { Rect().frame(width: 200, height: 200).onScroll { emit(\"s\") }.yieldsToControls(); ScrollView { Rect().frame(width: 60, height: 400) }.frame(width: 60, height: 60) }")
        XCTAssertNil(scroll.scrollAction(at: CGPoint(x: 30, y: 30), dx: 0, dy: 5, precise: false))
        XCTAssertNotNil(scroll.scrollAction(at: CGPoint(x: 150, y: 150), dx: 0, dy: 5, precise: false))
        XCTAssertEqual(events, ["s"])
        let seg = try open("VStack { Segments(titles: [\"A\", \"B\"], selected: 0).frame(width: 200, height: 40).onLongPress { emit(\"hold\") } }.onMenu { emit(\"menu\") }")
        seg.down(CGPoint(x: 50, y: 20), button: 0, clicks: 1, modifiers: 0)
        seg.frame(size, scale: 1, time: 1)
        seg.up(CGPoint(x: 50, y: 20), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, [])
        seg.hold(CGPoint(x: 50, y: 20))
        XCTAssertEqual(events, ["menu"])
        let flip = try open("state early = true\nRect().frame(width: 200, height: 200).tapOnPress(early).onTap { early = false; emit(\"tap\") }")
        XCTAssertEqual(press(flip, start), ["tap"])
        let sel = try open("VStack { Text(\"Readable text\").font(size: 30).selectable().frame(width: 200, height: 100) }.onPress { emit(\"p\", pressed) }")
        sel.down(CGPoint(x: 40, y: 40), button: 0, clicks: 1, modifiers: 0)
        sel.move(CGPoint(x: 120, y: 40), held: true)
        XCTAssertEqual(events, ["p true"])
        sel.up(CGPoint(x: 120, y: 40), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["p true", "p false"])
    }
}
