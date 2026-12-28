@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class PressTests: DesktopTextTestCase {
    func testDisablingAPressedButtonOnlyReleasesThePress() throws { try releasesOnly("disabled") }

    func testAPressedButtonThatTurnsBusyOnlyReleasesThePress() throws { try releasesOnly("busy") }

    private func releasesOnly(_ modifier: String) throws {
        let document = try LoomCompiler.compile("""
        state locked = false
        Button { Text("Send") }.frame(width: 100, height: 100).\(modifier)(locked)
            .onPress { emit("press", pressed) }.onTap { emit("tap") }
            .onDoubleTap { emit("double") }.onLongPress { emit("hold") }
        """)
        let size = CGSize(width: 100, height: 100)
        let point = CGPoint(x: 50, y: 50)
        let cases = [(1, 0.2, false), (2, 0.2, false), (1, 0.4, false), (1, 0.2, true), (1, 0.4, true)]
        for (clicks, delay, reenable) in cases {
            let screen = try Screen(document: document, title: "", size: size, state: [:])
            var events: [String] = []
            screen.hear { name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) }
            screen.clock.uptime = { 0 }
            screen.frame(size, scale: 1, time: 0)
            screen.down(point, button: 0, clicks: clicks, modifiers: 0)
            screen.change(0) { $0.set("locked", .bool(true)) }
            screen.frame(size, scale: 1, time: 0.1)
            XCTAssertNil(screen.painter.pressed)
            if reenable {
                screen.change(0) { $0.set("locked", .bool(false)) }
                screen.frame(size, scale: 1, time: 0.15)
            }
            screen.frame(size, scale: 1, time: delay)
            screen.up(point, button: 0, clicks: clicks, modifiers: 0)
            XCTAssertEqual(events, ["press true", "press false"])
            screen.change(0) { $0.set("locked", .bool(false)) }
            screen.frame(size, scale: 1, time: 1)
            screen.click(point)
            XCTAssertEqual(events.suffix(3), ["press true", "press false", "tap"])
        }
    }

    func testADisabledViewDoesNotDoubleTapOrLongPress() throws {
        let size = CGSize(width: 100, height: 100), point = CGPoint(x: 50, y: 50)
        let screen = try open("""
        HStack { Text("Details") }.frame(width: 100, height: 100).disabled(true)
            .onTap { emit("explain") }.onDoubleTap { emit("double") }.onLongPress { emit("hold") }
        """, size: size, held: true)
        screen.down(point, button: 0, clicks: 2, modifiers: 0)
        screen.frame(size, scale: 1, time: 0.4)
        screen.up(point, button: 0, clicks: 2, modifiers: 0)
        XCTAssertEqual(events, ["explain"])
    }

    func testARightClickHonoursYieldsToControls() throws {
        let size = CGSize(width: 200, height: 200)
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200).onMenu { emit("menu") }.yieldsToControls()
            Rect().frame(width: 60, height: 60).onTap { emit("tap") }
        }
        """, size: size)
        screen.down(CGPoint(x: 30, y: 30), button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, [])
        screen.down(CGPoint(x: 100, y: 100), button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["menu"])

        prepareDesktopText()
        let nested = try open("""
        state text = "hello"
        VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .topLeading) {
                VStack(alignment: .leading) {
                    Text("Copyable").selectable().frame(width: 200, height: 100)
                }.frame(width: 200, height: 100).onMenu { emit("rowMenu") }.yieldsToControls()
                Rect().frame(width: 80, height: 40).onTap { emit("tap") }
            }.frame(width: 200, height: 100)
            TextField(text: $text).frame(width: 120, height: 40).yieldsToControls()
            Spacer()
        }.frame(width: 200, height: 200)
        """, size: size)
        nested.down(CGPoint(x: 20, y: 20), button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, [])
        nested.down(CGPoint(x: 150, y: 20), button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["rowMenu"])
        nested.down(CGPoint(x: 20, y: 120), button: 1, clicks: 1, modifiers: 0)
        XCTAssertNotNil(nested.openMenu)
    }

    func testADoubleTapOrPressOnlyViewDoesNotSwallowTheTapAroundIt() throws {
        let size = CGSize(width: 100, height: 100)
        let screen = try open("""
        VStack(spacing: 0) {
            Rect().frame(width: 100, height: 50).onDoubleTap { emit("like") }
            Rect().frame(width: 100, height: 50).onPress { emit("press", pressed) }
        }.onTap { emit("open") }
        """, size: size)
        screen.click(CGPoint(x: 50, y: 25))
        screen.click(CGPoint(x: 50, y: 75))
        XCTAssertEqual(events, ["open", "press true", "press false", "open"])
    }

    func testDisabledRowCanStillExplainWhyItIsDisabled() throws {
        let size = CGSize(width: 100, height: 100)
        let screen = try open("""
        HStack { Text("Details") }.frame(width: 100, height: 100)
            .disabled(true).onTap { emit("explain") }
        """, size: size)
        let point = CGPoint(x: 50, y: 50)
        screen.click(point)
        XCTAssertEqual(events, ["explain"])
    }

    func testADisabledRowRunsOnlyItsTap() throws {
        let size = CGSize(width: 100, height: 100), point = CGPoint(x: 50, y: 50)
        let screen = try open("""
        VStack {
            HStack { Text("Details") }.frame(width: 100, height: 100).disabled(true)
                .onTap { emit("explain") }.onPress { emit("press") }.onMenu { emit("menu") }
                .onDoubleTap { emit("double") }.onLongPress { emit("hold") }
        }.onMenu { emit("outer") }
        """, size: size, held: true)
        screen.click(point, clicks: 2)
        XCTAssertEqual(take(), ["explain"])
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 1)
        screen.up(point, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(take(), ["explain"])
        XCTAssertEqual(screen.holdDelay(point), 0.5)
        screen.hold(point)
        screen.click(point, button: 1)
        XCTAssertEqual(events, ["outer", "outer"])
        XCTAssertFalse(screen.accessNodes().contains { $0.allowed.contains(.menu) })
    }

    func testFilterPreservesTypingButAControlAboveItTakesFocus() throws {
        let screen = try open("""
        state query = ""
        VStack(spacing: 0) {
            TextField("Search", text: $query).fillWidth().frame(height: 40)
            ZStack(alignment: .topLeading) {
                Rect().fillWidth().frame(height: 40).takesFocus(false).onTap { emit("filter") }
                Rect().frame(width: 40, height: 40).onTap { emit("above") }
            }
            Rect().fillWidth().frame(height: 40).onTap { emit("query", query) }
        }
        """, size: CGSize(width: 200, height: 120))
        screen.click(CGPoint(x: 100, y: 20))
        screen.type("ab")
        screen.click(CGPoint(x: 100, y: 60))
        screen.type("cd")
        screen.click(CGPoint(x: 20, y: 60))
        screen.type("ef")
        screen.click(CGPoint(x: 100, y: 100))
        XCTAssertEqual(events, ["filter", "above", "query abcd"])
    }

    func testEmbeddedFilterPreservesTheOuterField() throws {
        let size = CGSize(width: 200, height: 80)
        let window = try Screen(document: LoomCompiler.compile("""
        VStack(spacing: 0) {
            TextField("Search").fillWidth().frame(height: 40)
            Media("screen:filters").fillWidth().frame(height: 40)
        }
        """), title: "", size: size, state: [:])
        let filters = try Screen(document: LoomCompiler.compile("Rect().fillWidth().fillHeight().takesFocus(false).onTap { emit(\"filter\") }"), title: "", size: size, state: [:])
        var taps = 0
        filters.hear { _, _ in taps += 1 }
        window.embedded = { $0 == "screen:filters" ? filters : nil }
        window.frame(size, scale: 1, time: 0)
        for y in [20, 60] {
            window.click(CGPoint(x: 100, y: y))
        }
        XCTAssertEqual(taps, 1)
        XCTAssertTrue(window.editing)
    }

    func testPressesAndDoubleTapsReportThePoint() throws {
        let size = CGSize(width: 100, height: 100), inside = CGPoint(x: 40, y: 30), outside = CGPoint(x: 90, y: 5)
        let screen = try open("""
        Rect().frame(width: 40, height: 40).margin(leading: 30, top: 10)
            .onPress { emit("press", pressed, x, y) }
            .onDoubleTap { emit("double", x, y) }
        """, size: size)
        screen.down(inside, button: 0, clicks: 1, modifiers: 0)
        screen.move(outside, held: true)
        screen.up(outside, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(take(), ["press true 10 20", "press false 60 -5"])
        screen.click(inside, clicks: 2)
        XCTAssertEqual(take(), ["press true 10 20", "press false 10 20", "double 10 20"])
        screen.down(inside, button: 0, clicks: 1, modifiers: 0)
        screen.move(outside, held: true)
        screen.move(inside, held: false)
        screen.down(inside, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["press true 10 20", "press false 60 -5", "press true 10 20"])
    }

    func testPressIsReleasedAfterALongPress() throws {
        let size = CGSize(width: 100, height: 100), point = CGPoint(x: 50, y: 50)
        let screen = try open("""
        Rect().frame(width: 100, height: 100)
            .onPress { emit("press", pressed) }
            .onLongPress { emit("hold") }
            .onTap { emit("tap") }
        """, size: size, held: true)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        let edge = CGPoint(x: 52, y: 52)
        screen.move(edge, held: true)
        screen.frame(size, scale: 1, time: 0.349)
        XCTAssertEqual(events, ["press true"])
        screen.frame(size, scale: 1, time: 0.35)
        XCTAssertEqual(events, ["press true", "hold"])
        screen.up(edge, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["press true", "hold", "press false"])
    }

    func testAPressOnALinkStartsNoLongPress() throws {
        let size = CGSize(width: 100, height: 40), point = CGPoint(x: 10, y: 20)
        let screen = try open("""
        VStack { Text("[Terms](terms)").markdown().frame(width: 100, height: 40).onLink { emit("link") } }
            .onLongPress { emit("hold") }
        """, size: size, held: true)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 1)
        screen.up(point, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["link"])
    }

    func testShiftClickDoesNotFollowALinkInAnotherParagraph() throws {
        let link = CGPoint(x: 10, y: 60)
        let screen = try open("""
        VStack(spacing: 0) {
            Text("Article").selectable().frame(width: 100, height: 40)
            Text("[Terms](terms)").markdown().selectable().frame(width: 100, height: 40).onLink { emit("link", url) }
        }
        """, size: CGSize(width: 100, height: 80))
        screen.click(CGPoint(x: 10, y: 20), clicks: 2)
        XCTAssertEqual(screen.selectedText, "Article")
        screen.click(link, modifiers: 1)
        XCTAssertEqual(screen.selectedText, "Article")
        XCTAssertTrue(events.isEmpty)
        screen.click(link)
        XCTAssertNil(screen.selectedText)
        XCTAssertEqual(events, ["link terms"])
    }

    func testClickRequiresTheSameLinkOnPressAndRelease() throws {
        let document = try LoomCompiler.compile("""
        state message = ""
        Text(message).markdown().frame(width: 100, height: 40).onLink { emit("link", url) }
        """)
        let size = CGSize(width: 100, height: 40), point = CGPoint(x: 10, y: 20)
        let cases = [
            ("[Terms](one)", "[Terms](two)", "two"),
            ("Terms", "[Terms](two)", "two"),
            ("[Terms](café)", "[Terms](cafe\u{301}) updated", "cafe\u{301}"),
        ]
        for (before, after, target) in cases {
            let screen = try Screen(document: document, title: "", size: size, state: ["message": .string(before)])
            var links: [[UInt8]] = []
            screen.hear { _, args in links.append(args.flatMap { $0.text.utf8 }) }
            screen.frame(size, scale: 1, time: 0)
            screen.down(point, button: 0, clicks: 1, modifiers: 0)
            screen.change(0) { $0.set("message", .string(after)) }
            screen.frame(size, scale: 1, time: 1)
            screen.up(point, button: 0, clicks: 1, modifiers: 0)
            XCTAssertTrue(links.isEmpty, "\(before) → \(after)")
            links = []
            for clicks in 1...2 {
                screen.click(point, clicks: clicks)
            }
            XCTAssertEqual(links, [Array(target.utf8)])
        }
    }

    func testRemovingAPressedLinkReleasesThePressWithoutTappingItsParent() throws {
        let size = CGSize(width: 100, height: 40), point = CGPoint(x: 10, y: 20)
        let screen = try open("""
        state message = "[Terms](terms)"
        VStack { Text(message).markdown().frame(width: 100, height: 40).onLink { emit("link") } }
            .onPress { emit("press", pressed) }.onTap { emit("tap") }
        """, size: size)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.change(0) { $0.set("message", .string("Terms")) }
        screen.frame(size, scale: 1, time: 1)
        screen.up(point, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["press true", "press false"])
    }

    func testAViewIsPressedWithTheControlInsideIt() throws {
        let controls = [
            ("Rect().onTap { emit(\"tap\") }", ["press true", "press false", "tap"]),
            ("Button(\"Open\") { emit(\"tap\") }", ["press true", "press false", "tap"]),
            ("Toggle(false).onChange { emit(\"on\", newValue) }", ["press true", "press false", "on true"]),
            ("Slider(0, min: 0, max: 100).onChange { emit(\"slide\", newValue) }", ["press true", "slide 50", "press false"]),
            ("Rect().onTap { emit(\"tap\") }.busy(true)", ["press true", "press false"]),
            ("Rect().onTap { emit(\"explain\") }.onPress { emit(\"off\") }.disabled(true)", ["press true", "press false", "explain"]),
            ("Rect().onPress { emit(\"inner\", pressed) }", ["inner true", "inner false"]),
            ("TextField(\"Name\")", []),
        ]
        let size = CGSize(width: 100, height: 100), point = CGPoint(x: 50, y: 50)
        for (control, expected) in controls {
            let screen = try open("VStack { \(control).frame(width: 100, height: 100) }.onPress { emit(\"press\", pressed) }", size: size)
            screen.click(point)
            XCTAssertEqual(events, expected, control)
        }
    }

    func testAPressThatLeavesAControlIsReleasedOnTheViewAroundIt() throws {
        let size = CGSize(width: 80, height: 80), inside = CGPoint(x: 30, y: 40), outside = CGPoint(x: 70, y: 5)
        let screen = try open("""
        VStack { Rect().frame(width: 40, height: 40).onTap { emit("tap") } }.padding(20)
            .onPress { emit("press", pressed, x, y) }
        """, size: size)
        screen.down(inside, button: 0, clicks: 1, modifiers: 0)
        screen.move(outside, held: true)
        screen.up(outside, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["press true 30 40", "press false 70 5"])
    }

    func testAPressYieldsOnlyToAControlAboveTheView() throws {
        let size = CGSize(width: 100, height: 100)
        for (modifier, above) in [("", ["press true", "press false", "above"]), (".yieldsToControls()", ["above"])] {
            let screen = try open("""
            ZStack(alignment: .topLeading) {
                VStack { Rect().frame(width: 100, height: 100).onTap { emit("inside") } }.onPress { emit("press", pressed) }\(modifier)
                Rect().frame(width: 40, height: 40).onTap { emit("above") }
            }
            """, size: size)
            for (point, expected) in [(CGPoint(x: 20, y: 20), above), (CGPoint(x: 70, y: 70), ["press true", "press false", "inside"])] {
                events = []
                screen.click(point)
                XCTAssertEqual(events, expected, modifier)
            }
        }
    }

    func testSelectingOrRevealingTextPressesTheViewAroundIt() throws {
        let size = CGSize(width: 200, height: 60), point = CGPoint(x: 100, y: 30)
        for (text, clicks, selected, expected) in [
            ("Text(\"MMMM\").selectable()", 2, "MMMM", ["press true", "press false"]),
            ("Text { Span(\"MMMM\").spoiler() }", 1, nil, ["press true", "press false", "text reveal"]),
        ] {
            let screen = try open("""
            VStack { \(text).font(size: 40).frame(width: 200, height: 60).textAlign(.center) }
                .onPress { emit("press", pressed) }.onTextAction { emit("text", phase) }
            """, size: size)
            screen.click(point, clicks: clicks)
            XCTAssertEqual(events, expected, text)
            XCTAssertEqual(screen.selectedText, selected)
        }
    }

    func testAPressIsReleasedOnItsOwnRowAfterTheListScrolls() throws {
        let size = CGSize(width: 100, height: 200), point = CGPoint(x: 50, y: 20)
        let screen = try open("""
        ScrollView { List(spacing: 0) { for row in range(200) key row {
            VStack { Rect().frame(width: 100, height: 40).onLongPress { emit("hold", row) } }.onPress { emit("press", row, pressed) }
        } } }
        """, size: size, held: true)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 1)
        screen.scroll(point, dx: 0, dy: -4000, precise: true)
        screen.frame(size, scale: 1, time: 2)
        screen.up(point, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["press 0 true", "hold 0", "press 0 false"])
    }

    func testMovingThreePointsCancelsALongPress() throws {
        let size = CGSize(width: 100, height: 100)
        let screen = try open("""
        Rect().frame(width: 100, height: 100).onLongPress { emit("hold") }
        """, size: size, held: true)
        screen.down(CGPoint(x: 50, y: 50), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 50, y: 53), held: true)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(events.isEmpty)
    }

    func testASecondPressStartsItsOwnDelay() throws {
        let size = CGSize(width: 100, height: 100), point = CGPoint(x: 50, y: 50)
        let screen = try open("""
        Rect().frame(width: 100, height: 100).onLongPress(delay: 0.5) { emit("hold") }
        """, size: size, held: true)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0.25)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0.6)
        XCTAssertTrue(events.isEmpty)
        screen.frame(size, scale: 1, time: 0.75)
        XCTAssertEqual(events, ["hold"])
    }

    func testTapListsTheHeldModifiers() throws {
        let size = CGSize(width: 100, height: 100), point = CGPoint(x: 50, y: 50)
        let screen = try make("""
        Rect().frame(width: 100, height: 100)
            .onTap { emit("tap", contains(modifiers, "shift"), join(modifiers, "+")) }
        """, size: size)
        var taps: [[String]] = []
        screen.hear { _, args in taps.append(args.map(\.text)) }
        screen.frame(size, scale: 1, time: 0)
        for mask: UInt32 in [0, 1, 4, 8, 13] {
            screen.click(point, modifiers: mask)
        }
        XCTAssertEqual(taps, [["false", ""], ["true", "shift"], ["false", "option"], ["false", "cmd"], ["true", "shift+cmd+option"]])
    }

    func testDoubleClickPassesThePointAndStillTaps() throws {
        let size = CGSize(width: 140, height: 140), point = CGPoint(x: 50, y: 60)
        let screen = try open("""
        VStack {
            Rect().frame(width: 100, height: 100)
                .onDoubleTap { emit("double", x, y) }
                .onTap { emit("tap") }
        }.padding(20)
        """, size: size)
        for clicks in 1...2 {
            screen.click(point, clicks: clicks)
        }
        XCTAssertEqual(events, ["tap", "double 30 40", "tap"])
    }

    func testADoubleClickInAControlIsNotADoubleTapOfTheViewAroundIt() throws {
        let size = CGSize(width: 200, height: 190)
        let screen = try open("""
        state name = "Alice"
        state tab = 0
        state size = 0
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onTap { emit("tap") }
            TextField("Name", text: $name).frame(width: 200, height: 40)
            Segments(titles: ["One", "Two"], binding: $tab).frame(width: 200, height: 40)
            StepSlider(value: size, steps: ["S", "M", "L"]).padding(h: 14, v: 12).frame(width: 200, height: 70).onChange { size = newValue; emit("size", newValue) }
        }
        .onDoubleTap { emit("double", x, y) }
        """, size: size)
        func doubleClick(_ y: CGFloat) -> [String] {
            events = []
            let point = CGPoint(x: 100, y: y)
            for clicks in 1...2 {
                screen.click(point, clicks: clicks)
            }
            screen.frame(size, scale: 1, time: screen.clock.now + 0.42)
            return events
        }
        XCTAssertEqual(doubleClick(20), ["tap", "double 100 20", "tap"])
        XCTAssertEqual(doubleClick(60), [])
        XCTAssertEqual(doubleClick(100), [])
        XCTAssertEqual(doubleClick(167), ["size 1"])
    }
}
