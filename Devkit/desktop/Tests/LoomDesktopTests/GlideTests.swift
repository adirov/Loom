@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class GlideTests: ScreenTestCase {
    private let point = CGPoint(x: 100, y: 50)
    private var now = 0.0

    private func open(_ source: String) throws -> Screen {
        let screen = try make(source)
        now = 0
        screen.clock.uptime = { [unowned self] in self.now }
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func flick(_ screen: Screen, dx: Double = 0, dy: Double = 0) -> Bool {
        for _ in 0..<4 {
            now += 0.01
            _ = screen.scroll(point, dx: dx / 4, dy: dy / 4, precise: true)
        }
        return screen.lift()
    }

    private func glide(_ screen: Screen, dx: Double = 0, dy: Double = 0, steps: Int = 60) -> Int {
        for step in 1...steps {
            now += 1.0 / 60
            guard screen.glide(point, dx: dx, dy: dy) else { return step }
        }
        return steps
    }

    private func offset(_ screen: Screen, _ id: String) -> CGFloat { find(screen, id).map { screen.shownOffset(of: $0).y } ?? -1 }

    private let nested = """
    ScrollView { VStack(spacing: 0) {
        ScrollView { Rect().frame(width: 200, height: 250) }.id("inner").frame(width: 200, height: 100)
        Rect().frame(width: 200, height: 600)
    } }.id("outer")
    """

    func testAGlideStopsAtTheEndOfTheContent() throws {
        let screen = try open("ScrollView { Rect().frame(width: 200, height: 300) }.id(\"list\")")
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(glide(screen, dy: -25), 3)
        XCTAssertEqual(offset(screen, "list"), 100)
        XCTAssertFalse(screen.glide(point, dx: 0, dy: 25))
        XCTAssertEqual(offset(screen, "list"), 100)
    }

    func testAGlideStaysInTheViewOfItsGesture() throws {
        let screen = try open(nested)
        XCTAssertFalse(flick(screen, dy: -100))
        XCTAssertEqual(glide(screen, dy: -20), 3)
        XCTAssertEqual(offset(screen, "inner"), 150)
        XCTAssertEqual(offset(screen, "outer"), 0)
        now += 1
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(glide(screen, dy: -10, steps: 5), 5)
        XCTAssertEqual(offset(screen, "outer"), 90)
    }

    func testAViewThatArrivesUnderThePointerGetsNoGlide() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 200, height: 100)
            Rect().frame(width: 200, height: 300).onScroll { emit("wheel", phase + "/" + momentumPhase, momentum) }
            Rect().frame(width: 200, height: 600)
        } }.id("list")
        """)
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(glide(screen, dy: -10, steps: 10), 10)
        XCTAssertEqual(events, [])
        XCTAssertEqual(offset(screen, "list"), 140)
        now += 1
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(glide(screen, dy: -10, steps: 2), 2)
        XCTAssertFalse(screen.glide(point, dx: 0, dy: 0))
        XCTAssertFalse(screen.glide(point, dx: 0, dy: 0))
        let fingers = ["wheel began/ false"] + Array(repeating: "wheel changed/ false", count: 3) + ["wheel ended/ false"], inertia = ["wheel /began true", "wheel /changed true", "wheel /ended true"]
        XCTAssertEqual(take(), fingers + inertia)
        XCTAssertEqual(offset(screen, "list"), 140)
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(glide(screen, dy: -10, steps: 2), 2)
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(events, fingers + inertia + fingers)
    }

    func testFingersThatCrossIntoTheOuterListGlideThere() throws {
        let screen = try open(nested)
        XCTAssertFalse(flick(screen, dy: -200))
        XCTAssertEqual(offset(screen, "inner"), 150)
        XCTAssertEqual(offset(screen, "outer"), 50)
        XCTAssertEqual(glide(screen, dy: -10, steps: 5), 5)
        XCTAssertEqual(offset(screen, "outer"), 100)
    }

    func testAGlideEndsWhenItsViewIsGone() throws {
        let screen = try open("""
        state gone = false
        on hide() { gone = true }
        VStack { Rect().frame(width: 200, height: 200).onScroll { emit("wheel") } }.hidden(gone)
        """)
        XCTAssertFalse(flick(screen, dy: -40))
        XCTAssertEqual(glide(screen, dy: -10, steps: 2), 2)
        XCTAssertEqual(events.count, 7)
        screen.send("hide")
        screen.frame(size, scale: 1, time: now)
        XCTAssertFalse(screen.glide(point, dx: 0, dy: -10))
        XCTAssertEqual(events.count, 7)

        let window = try open("Media(\"screen:child\").frame(width: 200, height: 200)")
        let child = try open("ScrollView { Rect().frame(width: 200, height: 900) }.id(\"inner\")")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        XCTAssertFalse(flick(window, dy: -40))
        XCTAssertEqual(glide(window, dy: -10, steps: 2), 2)
        window.embedded = { _ in nil }
        window.frame(size, scale: 1, time: now)
        XCTAssertFalse(window.glide(point, dx: 0, dy: -10))
        XCTAssertEqual(offset(child, "inner"), 60)
    }

    func testAnEmbeddedScreenKeepsItsGlide() throws {
        let window = try open("ScrollView { VStack(spacing: 0) { Media(\"screen:child\").frame(width: 200, height: 100)\nRect().frame(width: 200, height: 600) } }.id(\"outer\")")
        let child = try open("ScrollView { Rect().frame(width: 200, height: 250) }.id(\"inner\")")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        window.scroll(point, dx: 0, dy: -50, precise: true)
        window.scroll(CGPoint(x: 100, y: 102), dx: 0, dy: -50, precise: true)
        XCTAssertEqual(offset(child, "inner"), 100)
        XCTAssertFalse(window.lift())
        XCTAssertEqual(glide(window, dy: -20), 3)
        XCTAssertEqual(offset(child, "inner"), 150)
        XCTAssertEqual(offset(window, "outer"), 0)
    }

    private func fling(_ screen: Screen, dx: Double = 0, dy: Double) -> HostWindow {
        let host = HostWindow(id: 9)
        host.screen = screen
        HostWindow.glidesAfterLift = true
        move(host, dx: dx, dy: dy)
        XCTAssertFalse(host.lift())
        return host
    }

    private func move(_ host: HostWindow, dx: Double = 0, dy: Double, times: Int = 12) {
        for _ in 0..<times {
            now += 0.008
            host.scrolled(point, dx: dx, dy: dy, precise: true)
            _ = host.screen?.scroll(point, dx: dx, dy: dy, precise: true)
        }
        now += 0.008
    }

    private func run(_ host: HostWindow, frames: Int = 90) {
        for _ in 0..<frames {
            now += 1.0 / 60
            host.glide(at: now)
            host.screen?.frame(size, scale: 1, time: now)
        }
    }

    private let long = "ScrollView { Rect().frame(width: 200, height: 9000) }.id(\"list\")"

    private func glides(_ element: Element, in screen: Screen) -> Bool { screen.glideOwner.map { $0.element === element && $0.time != nil } ?? false || screen.glidesInRustPage }

    func testAFlickRunsOnAsOnTheMac() throws {
        for (dy, way) in [(-8.0, 158.0), (-16, 397), (-32, 1000)] {
            let screen = try open(long), host = fling(screen, dy: dy)
            run(host, frames: 18)
            XCTAssertTrue(glides(try element(screen, "list"), in: screen) || way < 200)
            run(host)
            XCTAssertEqual(offset(screen, "list"), -12 * dy + way, accuracy: 2)
            XCTAssertFalse(glides(try element(screen, "list"), in: screen))
        }
    }

    func testAWheelDoesNotGlide() throws {
        let screen = try open(long), host = HostWindow(id: 9)
        host.screen = screen
        HostWindow.glidesAfterLift = true
        for _ in 0..<5 {
            now += 0.016
            host.scrolled(point, dx: 0, dy: -40, precise: false)
            _ = screen.scroll(point, dx: 0, dy: -40, precise: false)
        }
        run(host)
        XCTAssertEqual(offset(screen, "list"), 200)
        move(host, dy: -16)
        run(host)
        XCTAssertEqual(offset(screen, "list"), 200 + 12 * 16)
        XCTAssertFalse(host.lift())
        run(host)
        XCTAssertEqual(offset(screen, "list"), 200 + 12 * 16)
    }

    func testAGlideThatIsCaughtOrTurnedStaysThere() throws {
        let screen = try open(long), host = fling(screen, dy: -32)
        run(host, frames: 6)
        let caught = offset(screen, "list")
        XCTAssertGreaterThan(caught, 12 * 32 + 200)
        host.stopGlide()
        run(host)
        XCTAssertEqual(offset(screen, "list"), caught)
        move(host, dy: -32)
        XCTAssertFalse(host.lift())
        run(host, frames: 6)
        let turned = offset(screen, "list")
        move(host, dy: 4, times: 6)
        XCTAssertEqual(offset(screen, "list"), turned - 24)
        XCTAssertFalse(host.lift())
        run(host)
        XCTAssertLessThan(offset(screen, "list"), turned - 24 - 50)
    }

    func testAScrollOfTheDocumentEndsAGlide() throws {
        let screen = try open("""
        import scroll
        on top() { scroll.toOffset("list", 50, false) }
        \(long)
        """), host = fling(screen, dy: -32)
        run(host, frames: 6)
        XCTAssertGreaterThan(offset(screen, "list"), 600)
        screen.send("top")
        run(host)
        XCTAssertEqual(offset(screen, "list"), 50)
    }

    func testAGlideRunsIntoRowsThatArrive() throws {
        let screen = try open("""
        state rows = 20
        on more() { rows = 60 }
        ScrollView { VStack(spacing: 0) { for row in range(rows) { Rect().frame(width: 200, height: 40) } } }.id("list")
        """)
        let host = fling(screen, dy: -32)
        run(host, frames: 3)
        screen.send("more")
        var steps: [CGFloat] = []
        for _ in 0..<90 {
            let before = offset(screen, "list")
            run(host, frames: 1)
            steps.append(offset(screen, "list") - before)
        }
        XCTAssertEqual(steps[0], 56, accuracy: 2)
        XCTAssertTrue(zip(steps, steps.dropFirst()).allSatisfy { $1 <= $0 + 1 && $1 >= 0 })
        XCTAssertEqual(offset(screen, "list"), 12 * 32 + 1000, accuracy: 2)
    }

    func testAFlickBouncesAtTheEnd() throws {
        let screen = try open("ScrollView { Rect().frame(width: 200, height: 700) }.id(\"list\")"), host = fling(screen, dy: -32)
        var furthest: CGFloat = 0
        for _ in 0..<90 {
            run(host, frames: 1)
            furthest = max(furthest, offset(screen, "list"))
        }
        XCTAssertGreaterThan(furthest, 515)
        XCTAssertLessThan(furthest, 540)
        XCTAssertEqual(offset(screen, "list"), 500)
    }

    func testAFlickWithReducedMotionStops() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open(long), host = HostWindow(id: 9)
        host.screen = screen
        move(host, dy: -32)
        XCTAssertTrue(host.lift())
        run(host)
        XCTAssertEqual(offset(screen, "list"), 12 * 32)
    }

    func testAFlickTellsAViewItsMomentumAndItsEnd() throws {
        let screen = try open("Rect().frame(width: 200, height: 200).onScroll { emit(\"wheel\", phase + \"/\" + momentumPhase) }"), host = fling(screen, dy: -16)
        run(host)
        XCTAssertEqual(events.filter { $0 == "wheel ended/" }.count, 1)
        XCTAssertEqual(events.filter { $0 == "wheel /began" }.count, 1)
        XCTAssertGreaterThan(events.filter { $0 == "wheel /changed" }.count, 20)
        XCTAssertEqual(events.last, "wheel /ended")
    }

    func testAPagerSettlesWhenTheFingersLift() throws {
        let source = """
        state page = 0
        Pager(selection: $page) { Rect()\nRect()\nRect() }.frame(width: 200, height: 200).onChange { emit("page", newValue) }
        """
        for (dx, page) in [(-30.0, ["page 1"]), (-3, []), (30, [])] {
            let screen = try open(source)
            XCTAssertFalse(screen.scrolls(at: point))
            XCTAssertEqual(flick(screen, dx: dx), dx < 0)
            XCTAssertEqual(events, page)
            XCTAssertFalse(screen.glide(point, dx: dx, dy: 0))
            now += 1
            screen.frame(size, scale: 1, time: now)
            XCTAssertEqual(events, page)
        }
    }

    func testReducedMotionHasNoGlide() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open(nested)
        XCTAssertTrue(flick(screen, dy: -40))
        XCTAssertFalse(screen.glide(point, dx: 0, dy: -20))
        XCTAssertEqual(offset(screen, "inner"), 40)
    }

    func testALiftStartsTheNextGestureOnItsOwnAxis() throws {
        let screen = try open(tabs)
        XCTAssertFalse(flick(screen, dy: -8))
        XCTAssertFalse(flick(screen, dx: -40))
        XCTAssertEqual(find(screen, "tabs").map { screen.shownOffset(of: $0).x }, 40)
    }

    private func drag(_ screen: Screen, dx: Double, dy: Double, steps: Int, size: CGSize, scale: CGFloat) {
        for _ in 0..<steps {
            now += 0.016
            screen.scroll(point, dx: dx, dy: dy, precise: true)
            screen.frame(size, scale: scale, time: now)
        }
    }

    private let tabs = """
    state shown = true
    ScrollView { VStack(spacing: 0) {
        if shown { ScrollView(.horizontal, wheel: "horizontal") { Rect().frame(width: 300, height: 100) }.id("tabs").fillWidth().frame(height: 100) }
        Rect().frame(width: 200, height: 900)
    } }.id("list")
    """

    func testTheStripKeepsBothTheMovementAndTheAxisAcrossItsEdge() throws {
        let screen = try open(tabs), below = CGPoint(x: 100, y: 102)
        screen.scroll(CGPoint(x: 100, y: 97), dx: -48, dy: 0, precise: true)
        screen.scroll(below, dx: -48, dy: -32, precise: true)
        XCTAssertEqual(find(screen, "tabs").map { screen.shownOffset(of: $0).x }, 96)
        screen.scroll(below, dx: 0, dy: -48, precise: true)
        XCTAssertEqual(offset(screen, "list"), 0)
        XCTAssertFalse(screen.lift())
        XCTAssertTrue(screen.glide(below, dx: -2, dy: 0))
        XCTAssertEqual(find(screen, "tabs").map { screen.shownOffset(of: $0).x }, 98)
    }

    func testOneGestureAndItsGlideStayInOnePane() throws {
        let pane = "ScrollView { Rect().frame(width: 100, height: 500) }.frame(width: 100, height: 200)"
        let screen = try open("HStack(spacing: 0) { \(pane).id(\"left\"); \(pane).id(\"right\") }")
        let left = CGPoint(x: 98, y: 50), right = CGPoint(x: 102, y: 50)
        func offsets() -> [CGFloat] { [offset(screen, "left"), offset(screen, "right")] }
        screen.scroll(left, dx: 0, dy: -48, precise: true)
        screen.scroll(right, dx: 0, dy: -48, precise: true)
        XCTAssertEqual(offsets(), [96, 0])
        XCTAssertFalse(screen.lift())
        XCTAssertTrue(screen.glide(right, dx: 0, dy: -10))
        XCTAssertEqual(offsets(), [106, 0])
        screen.scroll(right, dx: 0, dy: -20, precise: true)
        XCTAssertEqual(offsets(), [106, 20])
        screen.scroll(left, dx: 0, dy: -40, precise: false)
        screen.scroll(right, dx: 0, dy: -40, precise: false)
        XCTAssertEqual(offsets(), [146, 60])
        screen.scroll(left, dx: 0, dy: -10, precise: true)
        now += 0.3
        screen.scroll(right, dx: 0, dy: -10, precise: true)
        XCTAssertEqual(offsets(), [156, 70])
    }

    func testAListInAStripKeepsItsGestureOnlyWhileItOverflows() throws {
        let source = """
        state height = 400
        ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 0) {
            ScrollView { Rect().frame(width: 100, height: height) }.frame(width: 100, height: 200).id("list")
            Rect().frame(width: 400, height: 200)
        } }.id("strip")
        """
        let first = try open(source), second = try open(source)
        let inside = CGPoint(x: 98, y: 50), outside = CGPoint(x: 102, y: 50)
        first.scroll(inside, dx: 0, dy: -20, precise: true)
        second.scroll(outside, dx: -10, dy: 0, precise: true)
        first.scroll(outside, dx: -30, dy: -5, precise: true)
        XCTAssertEqual(offset(first, "list"), 25)
        XCTAssertEqual(first.shownOffset(of: try element(first, "strip")).x, 0)
        first.runtime.set("height", .int(80))
        first.frame(size, scale: 1, time: now)
        first.scroll(outside, dx: -30, dy: -5, precise: true)
        XCTAssertEqual(first.shownOffset(of: try element(first, "strip")).x, 30)
        second.scroll(inside, dx: -5, dy: -20, precise: true)
        XCTAssertEqual(second.shownOffset(of: try element(second, "strip")).x, 15)
    }

    func testTheListTakesAGestureWhenItsTabsGoAway() throws {
        for scale in [CGFloat(1), 2] {
            let screen = try open(tabs)
            drag(screen, dx: -8, dy: 0, steps: 2, size: size, scale: scale)
            let removed = try element(screen, "tabs")
            XCTAssertEqual(screen.shownOffset(of: removed).x, 16)
            screen.runtime.set("shown", .bool(false))
            screen.frame(size, scale: scale, time: now)
            XCTAssertNil(find(screen, "tabs"))
            drag(screen, dx: -1, dy: -12, steps: 3, size: size, scale: scale)
            XCTAssertEqual(offset(screen, "list"), 36)
            XCTAssertEqual(screen.shownOffset(of: removed).x, 16)
        }
    }

    func testAStretchedShortListKeepsItsGestureFromThePages() throws {
        let screen = try open("""
        Pager {
            ScrollView { Rect().frame(width: 200, height: 100) }.elastic("both").frame(width: 200, height: 200)
            Rect()
        }.id("pages").frame(width: 200, height: 200)
        """)
        for (dx, dy) in [(0, 30), (0, 30), (-2, -20), (-3, -20), (-3, -20), (-3, -2), (-4, -1), (-6, -1), (-20, -1), (-20, 0)] as [(Double, Double)] {
            drag(screen, dx: dx, dy: dy, steps: 1, size: size, scale: 1)
        }
        XCTAssertEqual(find(screen, "pages").map { screen.shownOffset(of: $0).x }, 0)
    }

    func testTheListTakesAGestureWhenItsTabsFitAfterAResize() throws {
        let wide = CGSize(width: 320, height: 200)
        for scale in [CGFloat(1), 2] {
            let screen = try open(tabs)
            drag(screen, dx: -8, dy: 0, steps: 2, size: size, scale: scale)
            screen.frame(wide, scale: scale, time: now)
            drag(screen, dx: -1, dy: -12, steps: 3, size: wide, scale: scale)
            XCTAssertEqual(offset(screen, "list"), 36)
        }
    }

    private func turn(_ screen: Screen, _ notches: Double = 1) {
        hold(Screen.rollsWheel, true) { Screen.rollsWheel = $0 }
        screen.scroll(point, dx: 0, dy: -120 * notches, precise: false)
    }

    private func rest(_ screen: Screen, _ rate: Double = 60) -> Int {
        (1...200).first { _ in
            now += 1 / rate
            let rolls = screen.rollWheel(), pixels = offset(screen, "list") * screen.scale
            XCTAssertEqual(pixels, pixels.rounded(), accuracy: 1e-6)
            return !rolls
        } ?? 0
    }

    func testANotchTravelsItsWholeWayOverSeveralFrames() throws {
        for (rate, scale) in [(30.0, 1.0), (60, 1), (144, 1.5), (165, 1), (500, 1.25)] {
            let screen = try open(long)
            screen.frame(size, scale: scale, time: now)
            turn(screen)
            XCTAssertEqual(offset(screen, "list"), 5.4, accuracy: 0.5)
            let frames = rest(screen, rate)
            XCTAssertEqual(offset(screen, "list"), 120, accuracy: 0.001)
            XCTAssertEqual(Double(frames) / rate, 0.33, accuracy: 0.02)
        }
    }

    func testNotchesAddUpAndTheOtherWayDropsTheRest() throws {
        let screen = try open(long)
        turn(screen, 2)
        turn(screen)
        _ = rest(screen)
        XCTAssertEqual(offset(screen, "list"), 360, accuracy: 0.001)
        turn(screen)
        let turned = offset(screen, "list")
        turn(screen, -1)
        _ = rest(screen)
        XCTAssertEqual(offset(screen, "list"), turned - 120, accuracy: 0.001)
    }

    func testTheRollEndsAtTheEdgeAndWhenItIsStopped() throws {
        let screen = try open("ScrollView { Rect().frame(width: 200, height: 260) }.id(\"list\")")
        let limit = find(screen, "list").map { screen.shownEnd(of: $0) } ?? 0
        turn(screen, 5)
        _ = rest(screen)
        XCTAssertEqual(offset(screen, "list"), limit)
        turn(screen, -1)
        let held = offset(screen, "list")
        screen.stopWheel()
        XCTAssertFalse(screen.rollWheel())
        XCTAssertEqual(offset(screen, "list"), held)
    }

    func testAListJumpsWithReducedMotionAndAnActionHearsOneNotch() throws {
        let still = try make(long + ".opacity(env.reduceMotion ? 1 : 0.9)", ["env.reduceMotion": .bool(true)])
        still.frame(size, scale: 1, time: 0)
        turn(still)
        XCTAssertEqual(offset(still, "list"), 120)
        let screen = try open("state heard = 0\nZStack { Rect().frame(width: 200, height: 100).onScroll { heard = heard + 1 } }")
        turn(screen)
        _ = rest(screen)
        XCTAssertEqual(screen.runtime.value(of: "heard"), .int(1))
    }
}
