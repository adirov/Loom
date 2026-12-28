@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class ScrollEventTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 80) }
    override var holdsClock: Bool { true }
    private let point = CGPoint(x: 100, y: 40)
    private let input = "on windowInput(kind, dx, dy, phase, precise, over, momentum) { emit(\"input\", kind, dy, phase, over, momentum) }\n"
    private let live = "import scroll\non liveScroll(phase, y, id, t) { emit(\"live\", phase, y, id) }\n"

    private func open(_ source: String) throws -> Screen {
        let screen = try make(source)
        screen.hear { [unowned self] _, args in events.append(args.map { $0.text.isEmpty ? "-" : $0.text }.joined(separator: " ")) }
        screen.frame(size, scale: 1, time: 0)
        events = []
        return screen
    }

    private func hears(_ name: String) -> String {
        "on windowInput(kind, dx, dy, phase, precise, over) { emit(\"input\", \"\(name)\", kind, phase, over) }\n"
    }

    func testAWheelPassesTheLinesOfOnScroll() throws {
        let screen = try open(input + "Rect().fillWidth().fillHeight().onScroll { emit(\"view\", \"view\", dy) }")
        screen.scroll(point, dx: 0, dy: -80, precise: false)
        XCTAssertEqual(events, ["scroll -2 - true false", "view -2"])
    }

    func testATrackpadGesturePassesItsPhases() throws {
        hold(Screen.endsScrollAtRest, false) { Screen.endsScrollAtRest = $0 }
        let screen = try open(input + "ScrollView { Rect().frame(height: 900) }")
        func seen(_ steps: () -> Void) -> [String] {
            events = []
            steps()
            return events
        }
        func scroll() { screen.scroll(point, dx: 0, dy: -20, precise: true) }
        func rest() { screen.frame(size, scale: 1, time: screen.clock.now + 0.5) }
        let start = "scroll -20 began true false", step = "scroll -20 changed true false", end = "scroll 0 ended true false"
        for ends in [true, false] {
            Screen.endsScrollAtRest = ends
            XCTAssertEqual(seen { scroll(); scroll(); _ = screen.lift(); _ = screen.glide(point, dx: 0, dy: -5) }, [start, step, end, "scroll -5 - true true"])
            XCTAssertEqual(seen { scroll(); screen.cancelScroll() }, [start, "scroll 0 cancelled true false"])
            XCTAssertEqual(seen { scroll(); rest(); scroll(); _ = screen.lift() }, ends ? [start, end, start, end] : [start, step, end])
            XCTAssertEqual(seen { scroll(); screen.click(point) }, [start, end, "press 0 - true false"])
        }
    }

    func testEmbeddedScreensHearOneGestureBeforeTheirViews() throws {
        hold(Screen.endsScrollAtRest, false) { Screen.endsScrollAtRest = $0 }
        let halves = "VStack(spacing: 0) { Media(\"screen:feed\").frame(width: 200, height: 40); Rect().frame(width: 200, height: 40) }"
        let upper = CGPoint(x: 100, y: 20), lower = CGPoint(x: 100, y: 60)
        func opened(_ source: String) throws -> Screen {
            let screen = try open(source), feed = try open(hears("feed") + "Rect().fillWidth().fillHeight().onScroll { emit(\"view\", \"view\", phase) }")
            screen.embedded = { _ in feed }
            screen.frame(size, scale: 1, time: 0)
            events = []
            return screen
        }
        let window = try opened(hears("window") + halves)
        window.scroll(upper, dx: 0, dy: -20, precise: true)
        window.scroll(lower, dx: 0, dy: -20, precise: true)
        window.scroll(upper, dx: 0, dy: -20, precise: true)
        _ = window.lift()
        XCTAssertEqual(events, [
            "window scroll began true", "feed scroll began true", "view began",
            "window scroll changed true", "feed scroll changed false", "view cancelled",
            "window scroll changed true", "feed scroll changed true", "view began",
            "window scroll ended true", "feed scroll ended true", "view ended",
        ])
        Screen.endsScrollAtRest = true
        let resting = try opened(hears("window") + halves)
        for (time, p) in [(0.0, lower), (0.15, upper), (0.3, upper)] {
            resting.frame(size, scale: 1, time: time)
            resting.scroll(p, dx: 0, dy: -20, precise: true)
        }
        resting.frame(size, scale: 1, time: 1)
        XCTAssertEqual(events.filter { !$0.hasPrefix("feed") }, [
            "window scroll began true", "window scroll changed true", "view began", "window scroll changed true", "view changed", "window scroll ended true", "view ended",
        ])
        Screen.endsScrollAtRest = false
        let silent = try opened(halves)
        silent.scroll(lower, dx: 0, dy: -20, precise: true)
        silent.move(CGPoint(x: 120, y: 60), held: false)
        silent.scroll(CGPoint(x: 120, y: 60), dx: 0, dy: -20, precise: true)
        XCTAssertEqual(events, ["feed scroll began false", "feed scroll ended false", "feed scroll began false"])
    }

    func testAnEmbeddedScreenHearsTheWindowAsItsHandlerLeavesIt() throws {
        let sources = [
            ("state hint = true\non windowInput(kind) { hint = false }\nZStack { Media(\"screen:feed\").fillWidth().fillHeight(); if hint { Rect().fillWidth().fillHeight().onTap { emit(\"tap\", \"hint\") } } }", ["feed press - true"]),
            ("state shown = true\non windowInput(kind) { shown = false }\nVStack { if shown { Media(\"screen:feed\").fillWidth().fillHeight() } }", []),
            ("state shown = true\non windowInput(kind) { shown = false }\nMedia(\"screen:feed\").fillWidth().fillHeight().hidden(!shown)", []),
        ]
        for (source, expected) in sources {
            let screen = try open(source), feed = try open(hears("feed") + "Rect().fillWidth().fillHeight()")
            screen.embedded = { _ in feed }
            screen.frame(size, scale: 1, time: 0)
            screen.click(point)
            XCTAssertEqual(events, expected)
        }
    }

    func testWhatTheHandlerChangesAppliesBeforeTheClick() throws {
        let screen = try open("""
        state hint = true
        on windowInput(kind) { hint = false }
        ZStack {
            Rect().fillWidth().fillHeight().onTap { emit("tap", "page") }
            if hint { Rect().fillWidth().fillHeight().onTap { emit("tap", "hint") } }
        }
        """)
        screen.click(point)
        XCTAssertEqual(events, ["page"])
    }

    func testAMenuKeepsItsClicks() throws {
        let screen = try open(input + "TextField(\"Name\")"), corner = CGPoint(x: 5, y: 5)
        screen.frame(CGSize(width: 600, height: 400), scale: 1, time: 0)
        screen.down(CGPoint(x: 300, y: 200), button: 1, clicks: 1, modifiers: 0)
        XCTAssertNotNil(screen.openMenu)
        screen.click(corner)
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(events, ["menu 0 - true false"])
        screen.click(corner)
        XCTAssertEqual(events.dropFirst(), ["press 0 - true false"])
    }

    func testAMenuOfAnEmbeddedScreenKeepsOnlyItsClicks() throws {
        let window = try open(hears("window") + "VStack(spacing: 0) { Media(\"screen:feed\").frame(width: 600, height: 200); Rect().frame(width: 600, height: 200) }")
        let feed = try open("TextField(\"Name\")"), field = CGPoint(x: 300, y: 100)
        window.embedded = { _ in feed }
        window.frame(CGSize(width: 600, height: 400), scale: 1, time: 0)
        for p in [CGPoint(x: 5, y: 5), CGPoint(x: 590, y: 390)] {
            events = []
            window.down(field, button: 1, clicks: 1, modifiers: 0)
            XCTAssertNotNil(feed.openMenu)
            window.click(p)
            XCTAssertNil(feed.openMenu)
            XCTAssertEqual(events, ["window menu - true"])
        }
    }

    func testAnEmbeddedScreenThatLeavesEndsItsScroll() throws {
        let sources = [
            (live + "ScrollView { Rect().frame(height: 600) }.id(\"feed\")", ["began 0 feed", "changed 20 feed", "ended 20 feed"]),
            ("Rect().fillWidth().fillHeight().onScroll { emit(\"view\", phase, dy) }", ["began -20", "cancelled 0"]),
        ]
        for (source, expected) in sources {
            let screen = try open("state shown = true\nVStack { if shown { Media(\"screen:feed\").frame(width: 200, height: 80) } }")
            let feed = try open(source)
            screen.embedded = { _ in feed }
            screen.frame(size, scale: 1, time: 0)
            screen.scroll(point, dx: 0, dy: -20, precise: true)
            screen.change(0) { $0.set("shown", .bool(false)) }
            screen.frame(size, scale: 1, time: 0.125)
            screen.frame(size, scale: 1, time: 1)
            XCTAssertEqual(events, expected)
        }
    }

    func testEveryOffsetOfAScrollIsReportedBeforeItsEnd() throws {
        let moves: [(name: String, offset: Int, move: (Screen) -> Void)] = [
            ("action", 300, { _ = $0.send("jump") }), ("key", 520, { $0.key("end", modifiers: 32) }), ("layout", 10, { $0.change(0) { $0.set("tall", .bool(false)) } })
        ]
        for (name, offset, move) in moves {
            for times in [[0.125, 1], [1]] {
                let screen = try open("""
                import scroll
                state tall = true
                state seen = 0.0
                on liveScroll(phase, y, id, t) {
                    seen = y
                    emit("live", phase, y, id)
                }
                on jump() { scroll.toOffset("feed", 300, false) }
                ScrollView { Rect().frame(height: tall ? 600 : 90).opacity(seen > 0 ? 1 : 0.5) }.id("feed")
                """)
                screen.scroll(point, dx: 0, dy: -20, precise: true)
                move(screen)
                for time in times {
                    screen.frame(size, scale: 1, time: time)
                    XCTAssertEqual(screen.runtime.value(of: "seen")?.asDouble, Double(offset), name)
                    XCTAssertFalse(screen.runtime.hasPendingChanges, name)
                }
                XCTAssertEqual(events, ["began 0 feed", "changed 20 feed", "changed \(offset) feed", "ended \(offset) feed"], name)
            }
        }
    }

    func testTheEndKnowsWhatTheLastStepLaidOut() throws {
        let screen = try open("""
        import scroll
        state tall = true
        on liveScroll(phase, y) {
            if phase == "changed" && y >= 200 { tall = false }
            emit("live", phase, y)
        }
        on jump() { scroll.toOffset("feed", 300, false) }
        ScrollView { Rect().frame(height: tall ? 600 : 120) }.id("feed")
        """)
        screen.scroll(point, dx: 0, dy: -20, precise: true)
        _ = screen.send("jump")
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(events, ["began 0", "changed 20", "changed 300", "changed 40", "ended 40"])
    }

    func testTheFirstStepStaysInsideWhatItsHandlerLaysOut() throws {
        let screen = try open("""
        state tall = true
        on liveScroll(phase, y) {
            if phase == "began" { tall = false }
            emit("live", phase, y)
        }
        ScrollView { Rect().frame(height: tall ? 600 : 100) }
        """)
        screen.scroll(point, dx: 0, dy: -50, precise: true)
        XCTAssertEqual(events, ["began 0", "changed 20"])
    }
}
