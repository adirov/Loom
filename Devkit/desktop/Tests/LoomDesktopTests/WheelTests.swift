@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class WheelTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 100, height: 100) }
    private let point = CGPoint(x: 25, y: 50)
    private let list = "ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100)"

    private func wheel(_ screen: Screen, dx: Double = 0, precise: Bool = true) -> [[String]] {
        var events: [[String]] = []
        screen.emitted = { events.append([$0] + $1.map(\.text)); return true }
        screen.frame(size, scale: 1, time: 0)
        screen.scroll(point, dx: dx, dy: -20, precise: precise)
        return events
    }

    private func isScrolled(_ screen: Screen) throws -> Bool {
        try XCTUnwrap(screen.hit(point) { $0.kind == .scroll }).element.scrollOffset.y > 0
    }

    func testOnScrollReceivesWheelLinesRatherThanScaledPixels() throws {
        let point = CGPoint(x: 50, y: 50)
        let screen = try open("""
        Rect().frame(width: 100, height: 100).onScroll { emit("wheel", dy, precise) }
        """)
        screen.scroll(point, dx: 0, dy: -120, precise: false)
        screen.scroll(point, dx: 0, dy: -20, precise: true)
        XCTAssertEqual(events, ["wheel -3 false", "wheel -20 true"])
    }

    func testOnScrollAndSwallowsScrollStopTheWheel() throws {
        let list = """
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 100, height: 50).onScroll { emit("wheel") }
                Rect().frame(width: 100, height: 400)
            }
        }.frame(width: 100, height: 100)
        """
        func wheel(_ source: String, at y: CGFloat) throws -> (offset: CGFloat?, events: [String]) {
            let point = CGPoint(x: 50, y: y)
            let screen = try open(source)
            screen.scroll(point, dx: 0, dy: -20, precise: true)
            return (screen.hit(point) { $0.kind == .scroll }?.element.scrollOffset.y, events)
        }

        let handled = try wheel(list, at: 25)
        XCTAssertEqual(handled.offset, 0)
        XCTAssertEqual(handled.events, ["wheel"])
        let passed = try wheel(list, at: 75)
        XCTAssertGreaterThan(try XCTUnwrap(passed.offset), 0)

        let covered = "ZStack { \(list)\nRect().frame(width: 100, height: 100).swallowsScroll() }"
        XCTAssertEqual(try wheel(covered, at: 75).offset, 0)

        let below = "ZStack { Rect().frame(width: 100, height: 100).onScroll { emit(\"wheel\") }.yieldsToControls()\n\(list) }"
        let yielded = try wheel(below, at: 75)
        XCTAssertGreaterThan(try XCTUnwrap(yielded.offset), 0)
        XCTAssertEqual(yielded.events, [])
    }

    func testAPlainWheelHasNoPhase() throws {
        let screen = try make("Rect().frame(width: 100, height: 100).onScroll { emit(\"wheel\", phase, x, dx, dy) }")
        XCTAssertEqual(wheel(screen, dx: 3, precise: false), [["wheel", "", "25", "0.075", "-0.5"]])
        XCTAssertEqual(wheel(screen, dx: 3), [["wheel", "began", "25", "3", "-20"]])
    }

    func testABusyViewLetsTheWheelThrough() throws {
        for modifier in ["onScroll { emit(\"wheel\") }", "swallowsScroll()"] {
            for busy in [true, false] {
                let screen = try make("ZStack { \(list)\nRect().frame(width: 100, height: 100).\(modifier).busy(\(busy)) }")
                XCTAssertEqual(wheel(screen).isEmpty, busy || modifier == "swallowsScroll()", modifier)
                XCTAssertEqual(try isScrolled(screen), busy, modifier)
            }
        }
    }

    func testOnScrollYieldsToAListAboveIt() throws {
        for (above, yields) in [("List { Rect().frame(width: 100, height: 400) }", true), ("Rect().frame(width: 100, height: 400).onTap { }", false)] {
            let screen = try make("""
            ScrollView {
                ZStack {
                    Rect().frame(width: 100, height: 400).onScroll { emit("wheel") }.yieldsToControls()
                    \(above)
                }.frame(width: 100, height: 400)
            }.frame(width: 100, height: 100)
            """)
            XCTAssertEqual(wheel(screen).isEmpty, yields, above)
            XCTAssertEqual(try isScrolled(screen), yields, above)
        }
    }

    func testAnEmbeddedScreenGetsTheWheelOnlyWhereNothingAboveTakesIt() throws {
        let media = "Media(\"screen:child\").frame(width: 100, height: 100)", cover = "Rect().frame(width: 100, height: 100)"
        let cases: [(source: String, events: [[String]], reaches: Bool)] = [
            ("ZStack { \(media)\n\(cover) }", [], true),
            ("ZStack { \(media)\n\(cover).onScroll { emit(\"wheel\") } }", [["wheel"]], false),
            ("ZStack { \(media)\n\(cover).swallowsScroll() }", [], false),
            ("ZStack { \(media) }.onScroll { emit(\"wheel\") }", [], true),
            ("ZStack { \(media) }.swallowsScroll()", [], true),
            ("ZStack { \(media)\n\(cover) }.swallowsScroll()", [], true),
            ("ZStack(alignment: .topLeading) { \(media)\nZStack { \(cover) }.frame(width: 10, height: 10).swallowsScroll() }", [], false),
            ("ZStack { \(media)\n\(list) }", [], false),
            ("ZStack { \(media)\nScrollView { \(cover) }.frame(width: 100, height: 100) }", [], true),
            ("ScrollView { \(media)\nRect().frame(width: 100, height: 400) }.frame(width: 100, height: 100)", [], true),
        ]
        for (source, events, reaches) in cases {
            let window = try make(source), child = try make(list)
            window.embedded = { $0 == "screen:child" ? child : nil }
            XCTAssertEqual(wheel(window), events, source)
            XCTAssertEqual(try isScrolled(child), reaches, source)
        }
    }

    func testAScrollViewDrawnOverAnEmbeddedScreenScrolls() throws {
        let strip = "ScrollView(.horizontal) { Rect().frame(width: 400, height: 100) }.frame(width: 100, height: 100)"
        for (above, kind) in [(list, NodeKind.scroll), (strip, .hscroll)] {
            let window = try make("ZStack { Media(\"screen:child\").frame(width: 100, height: 100)\n\(above) }"), child = try make(list)
            window.embedded = { $0 == "screen:child" ? child : nil }
            window.frame(size, scale: 1, time: 0)
            XCTAssertTrue(window.scroll(point, dx: 0, dy: -20, precise: false))
            let offset = try XCTUnwrap(window.hit(point) { $0.kind == kind }).element.scrollOffset
            XCTAssertEqual(offset, kind == .scroll ? CGPoint(x: 0, y: 20) : CGPoint(x: 20, y: 0), above)
            XCTAssertFalse(try isScrolled(child), above)
        }
    }

    func testAPlainWheelMovesAStripTowardsItsEndInBothDirections() throws {
        for rightToLeft in [false, true] {
            let direction = rightToLeft ? "right to left" : "left to right"
            let screen = try make("ScrollView(.horizontal) { Rect().frame(width: 130, height: 100) }.frame(width: 100, height: 100)", rightToLeft: rightToLeft)
            screen.frame(size, scale: 1, time: 0)
            let strip = try XCTUnwrap(screen.hit(point) { $0.kind == .hscroll }).element
            XCTAssertEqual(strip.rightToLeft, rightToLeft)
            func turn(_ dy: Double, dx: Double = 0, precise: Bool = false) -> CGFloat {
                _ = screen.scroll(point, dx: dx, dy: dy, precise: precise)
                return strip.leadingScrollOffset(strip.scrollOffset.x)
            }
            XCTAssertEqual(turn(20), 0, "up at the start, \(direction)")
            XCTAssertEqual(turn(-20), 20, "down at the start, \(direction)")
            XCTAssertEqual(turn(-20), 30, "down to the end, \(direction)")
            XCTAssertEqual(turn(-20), 30, "down at the end, \(direction)")
            XCTAssertEqual(turn(20), 10, "up at the end, \(direction)")
            XCTAssertEqual(turn(0, dx: rightToLeft ? -5 : 5, precise: true), 5, "a trackpad sideways, \(direction)")
        }
    }

    func testAPassingStripGivesThePlainWheelToThePageAtItsEnd() throws {
        for rightToLeft in [false, true] {
            let direction = rightToLeft ? "right to left" : "left to right"
            let screen = try make("""
            ScrollView { VStack(spacing: 0) {
                ScrollView(.horizontal, wheel: "pass") { Rect().frame(width: 130, height: 100) }.frame(width: 100, height: 100)
                Rect().frame(width: 100, height: 400)
            } }.frame(width: 100, height: 100)
            """, rightToLeft: rightToLeft)
            screen.frame(size, scale: 1, time: 0)
            let strip = try XCTUnwrap(screen.hit(point) { $0.kind == .hscroll }).element, page = try XCTUnwrap(screen.hit(point) { $0.kind == .scroll }).element
            XCTAssertEqual(strip.rightToLeft, rightToLeft)
            func travelled() -> CGFloat { strip.leadingScrollOffset(strip.scrollOffset.x) }
            XCTAssertEqual(travelled(), 0, direction)
            XCTAssertTrue(screen.scroll(point, dx: 0, dy: -20, precise: false))
            XCTAssertEqual(travelled(), 20, direction)
            XCTAssertTrue(screen.scroll(point, dx: 0, dy: -20, precise: false))
            XCTAssertEqual(travelled(), 30, direction)
            XCTAssertEqual(page.scrollOffset.y, 0, direction)
            XCTAssertTrue(screen.scroll(point, dx: 0, dy: -20, precise: false))
            XCTAssertEqual(page.scrollOffset.y, 20, direction)
            XCTAssertTrue(screen.scroll(point, dx: 0, dy: -10, precise: true))
            XCTAssertEqual([travelled(), page.scrollOffset.y], [30, 30], direction)
        }
    }

    func testSwallowsScrollStopsTheWheelAnEmbeddedScreenDoesNotUse() throws {
        let window = try make("ZStack { \(list)\nZStack { Media(\"screen:child\").frame(width: 100, height: 100) }.swallowsScroll() }")
        let child = try make("Rect().frame(width: 100, height: 100)")
        window.embedded = { $0 == "screen:child" ? child : nil }
        XCTAssertEqual(wheel(window), [])
        XCTAssertFalse(try isScrolled(window))
    }

    func testAViewMovedByOnScrollFollowsTheFingersInSpiteOfItsAnimation() throws {
        let point = CGPoint(x: 50, y: 50)
        let screen = try make("""
        state pos = 0
        ZStack(alignment: .topLeading) {
            ZStack { Image("face").frame(width: 40, height: 40) }.frame(width: 40, height: 40)
                .offset(y: pos).animation(duration: 1, curve: "linear")
        }.frame(width: 100, height: 100).onScroll { pos = pos + dy }
        """)
        var top: CGFloat?
        screen.draw { _, canvas, rect in
            top = canvas.t.bounds(rect).minY
            return true
        }
        screen.frame(size, scale: 1, time: 0)
        screen.scroll(point, dx: 0, dy: 20, precise: true)
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertEqual(try XCTUnwrap(top), 20, accuracy: 0.001)
        XCTAssertTrue(screen.glide(point, dx: 0, dy: 10))
        screen.frame(size, scale: 1, time: 0.2)
        XCTAssertEqual(try XCTUnwrap(top), 30, accuracy: 0.001)
    }

    func testATrackpadGestureBeginsAndEndsInItsView() throws {
        let screen = try make("""
        VStack(spacing: 0) {
            Rect().frame(width: 100, height: 50).onScroll { emit("scroll", phase, dy, momentum) }
            ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 50)
        }
        """)
        let view = CGPoint(x: 50, y: 25), list = CGPoint(x: 50, y: 75)
        var events: [String] = [], now = 0.0
        screen.clock.uptime = { now }
        screen.hear { _, args in events.append(args.map(\.text).joined(separator: " ")) }
        func seen(_ steps: () -> Void) -> [String] {
            events = []
            steps()
            return events
        }
        func move(_ points: CGPoint..., precise: Bool = true) {
            for p in points {
                now += 0.1
                screen.scroll(p, dx: 0, dy: -8, precise: precise)
            }
        }
        func offset() -> CGFloat? { screen.hit(list) { $0.kind == .scroll }?.element.scrollOffset.y }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(seen { move(view, list, view); _ = screen.lift() }, ["began -8 false", "changed -8 false", "changed -8 false", "ended 0 false"])
        XCTAssertEqual(offset(), 0)
        XCTAssertEqual(seen { move(list, view, list); _ = screen.lift() }, [])
        XCTAssertEqual(offset(), 16)
        hold(Screen.endsScrollAtRest, false) { Screen.endsScrollAtRest = $0 }
        func rest(_ time: Double) {
            now += time
            screen.frame(size, scale: 1, time: now)
        }
        XCTAssertEqual(seen { move(view, view); rest(0.3); move(view); _ = screen.lift() }, ["began -8 false", "changed -8 false", "changed -8 false", "ended 0 false"])
        XCTAssertEqual(seen { move(view); rest(0.3); screen.move(view, held: false) }, ["began -8 false"])
        XCTAssertEqual(seen { screen.move(CGPoint(x: 51, y: 25), held: false); _ = screen.lift() }, ["ended 0 false"])
        Screen.endsScrollAtRest = true
        XCTAssertEqual(seen { move(view); rest(0.2) }, ["began -8 false"])
        XCTAssertEqual(seen { rest(0.1); _ = screen.lift() }, ["ended 0 false"])
        XCTAssertEqual(seen { move(view); screen.exit() }, ["began -8 false", "cancelled 0 false"])
        XCTAssertEqual(seen { move(view); screen.cancelScroll(); _ = screen.lift() }, ["began -8 false", "cancelled 0 false"])
        XCTAssertEqual(seen { move(view, view, precise: false); _ = screen.lift() }, [" -0.2 false", " -0.2 false"])
    }

    func testOnScrollReceivesTheHeldKeysUntilTheGlideEnds() throws {
        let screen = try make("Rect().frame(width: 100, height: 100).onScroll { emit(\"wheel\", momentum, join(modifiers, \"+\")) }")
        var events: [[String]] = []
        screen.emitted = { events.append($1.map(\.text)); return true }
        screen.frame(size, scale: 1, time: 0)
        for held: UInt32 in [0, 2, 1 | 4, 8] { screen.scroll(point, dx: 0, dy: -40, precise: false, modifiers: held) }
        XCTAssertEqual(events, [["false", ""], ["false", "ctrl"], ["false", "shift+option"], ["false", "cmd"]])
        events = []
        screen.scroll(point, dx: 0, dy: -20, precise: true, modifiers: 2)
        XCTAssertTrue(screen.glide(point, dx: 0, dy: -10))
        screen.endGlide()
        screen.scroll(point, dx: 0, dy: -40, precise: false)
        XCTAssertEqual(events, [["false", "ctrl"], ["true", "ctrl"], ["true", "ctrl"], ["false", ""]])
    }

    func testAnEmbeddedDocumentReceivesTheHeldKeys() throws {
        let window = try make("Media(\"screen:child\").frame(width: 100, height: 100)")
        let child = try make("Rect().frame(width: 100, height: 100).onScroll { emit(\"wheel\", join(modifiers, \"+\")) }")
        var events: [[String]] = []
        child.emitted = { events.append($1.map(\.text)); return true }
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        window.scroll(point, dx: 0, dy: -40, precise: false, modifiers: 2)
        window.scroll(point, dx: 0, dy: -40, precise: false)
        XCTAssertEqual(events, [["ctrl"], [""]])
    }
}
