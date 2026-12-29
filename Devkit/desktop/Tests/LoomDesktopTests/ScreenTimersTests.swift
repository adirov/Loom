import LoomCompiler
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomNavigation
@testable import LoomRenderer

final class ScreenTimersTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        size = CGSize(width: 400, height: 300)
        LoomStandardLibrary.reduceMotionOverride = true
        hold(GlassHost.capturing, false) { GlassHost.capturing = $0 }
        try write("next", #"title "Next" Text("Next")"#)
        for (name, presentation) in [("card", "modal"), ("popover", "popover")] {
            try write(name, """
            meta presentation = "\(presentation)"
            Text("\(name.capitalized)").frame(width: 100, height: 40)
            """)
        }
    }

    private func timed(keeps: Bool, every interval: Double = 0.02) throws -> Screen {
        try write("page", """
        title "Page"
        \(keeps ? "meta keepsTimers = true" : "")
        state fired = false
        state ticks = 0
        state job = nil
        on run { after(0.1) { fired = true } job = every(\(interval)) { ticks += 1 } }
        on stop { job.cancel() }
        on open(name) { emit("open", name) }
        on window { emit("openWindow", "page") }
        on close { emit("close") }
        on ask { after(0.02) { emit("openWindow", "next") } }
        Text(str(ticks)).id("count")
        """)
        return try Screen(Options([path("page")]))
    }

    private func show(keeps: Bool, every interval: Double = 0.02) throws -> Screen {
        Desktop.screen = try Desktop.start(with: timed(keeps: keeps, every: interval))
        draw()
        let page = try XCTUnwrap(Desktop.layers.first?.screen)
        XCTAssertTrue(page.runtime.handle("run", []))
        return page
    }

    override func draw(after seconds: Double = 0.01) {
        LoomHostMotion.now = { [unowned self] in time }
        super.draw(after: seconds)
    }

    private func spin(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    private func open(_ name: String, from page: Screen) {
        XCTAssertTrue(page.runtime.handle("open", [.string(name)]))
        draw()
        draw()
    }

    private func back() {
        XCTAssertTrue(Desktop.close())
        draw()
        draw()
    }

    private func ticks(_ page: Screen) -> Int { page.runtime.value(of: "ticks")?.asInt ?? -1 }
    private func fired(_ page: Screen) -> Bool { page.runtime.value(of: "fired") == .bool(true) }

    func testATimerAsksForAFrameOnlyWhenThePageNeedsOne() throws {
        let window = TestRenderWindow(), size = size, beat = #"every(0.1) { emit("a") }"#
        hold(RenderWindows.all, [window]) { RenderWindows.all = $0 }
        func run(_ act: String, trust: LoomTrust = .app, hidden: Bool = false) throws -> [(heard: String, asks: Bool)] {
            let document = try LoomCompiler.compile("state text = \"Text\"\nstate job = nil\non run { \(act) }\nText(text)")
            let screen = try Screen(document: document, title: "", size: size, state: [:], trust: trust)
            var heard = ""
            screen.hear { name, _ in heard += name }
            window.screen = screen
            func paint(_ time: Double) throws { _ = try captureData(size) { _ in window.perform { screen.frame(size, scale: 1, time: time) } } }
            try paint(1)
            XCTAssertTrue(screen.runtime.handle("run", []) && screen.drawsRustPage == (RustHostedPage.rustOnly || RustHostedPage.isOn))
            return try [{ window.isOccluded = hidden; self.spin(0.45) }, { window.isOccluded = false; try paint(1.5) }, { self.spin(0.25) }].map { (work: () throws -> Void) in
                (heard, window.redraws) = ("", 0)
                try work()
                return (heard, window.redraws > 0)
            }
        }
        for isHosted in [false, true] {
            hold(RustHostedPage.isOn, isHosted) { RustHostedPage.isOn = $0 }
            let quiet = try run(beat), hidden = try run(beat, hidden: true), often = try run(#"after(0.001) { emit("a") emit("run") }"#)[0]
            XCTAssertTrue(quiet.allSatisfy { !$0.asks } && (3...4).contains(quiet[0].heard.count), "\(quiet)")
            XCTAssertTrue(hidden[0].heard.isEmpty && hidden[1].heard == "a" && !hidden[2].heard.isEmpty, "\(hidden)")
            XCTAssertTrue(!often.asks && (8...28).contains(often.heard.count), "\(often)")
            XCTAssertEqual(try run(#"after(0.02) { text = "Changed" }"#).map(\.asks), [true, false, false])
            XCTAssertTrue(try run(#"after(0.02) { animate(0.3) { emit("a") } }"#)[0] == ("a", true) && run(beat, trust: .user)[0].asks)
            XCTAssertEqual(try run(#"after(0.02) { emit("a") } after(0.02) { emit("b") job.cancel() } job = after(0.02) { emit("c") }"#)[0].heard, "ab")
        }
    }

    func testTimersEndWhenAPageCoversTheirScreen() throws {
        let page = try show(keeps: false)
        draw(after: 0.05)
        open("next", from: page)
        let covered = ticks(page)
        draw(after: 1)
        back()
        XCTAssertTrue(Desktop.document === page)
        draw(after: 1)
        XCTAssertEqual(ticks(page), covered)
        XCTAssertFalse(fired(page))
        XCTAssertTrue(page.runtime.handle("run", []))
        draw(after: 0.2)
        XCTAssertTrue(fired(page))
        XCTAssertGreaterThan(ticks(page), covered)
    }

    func testTimersRunWhileThePageTurns() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        let page = try show(keeps: false)
        XCTAssertTrue(page.runtime.handle("open", [.string("next")]))
        draw()
        draw(after: 0.05)
        XCTAssertNotEqual(Desktop.document?.placement.apply(.zero).x, 0)
        XCTAssertGreaterThan(ticks(page), 0)
        XCTAssertTrue(page.isAttached)
        draw(after: 1)
        draw()
        XCTAssertEqual(Desktop.document?.placement.apply(.zero).x, 0)
        XCTAssertFalse(page.isAttached)
    }

    func testTimersRunUnderModalsAndPopovers() throws {
        for name in ["card", "popover"] {
            let page = try show(keeps: false)
            open(name, from: page)
            XCTAssertEqual(Desktop.layers.count, 2, name)
            draw(after: 0.05)
            draw(after: 0.1)
            XCTAssertTrue(fired(page), name)
            let covered = ticks(page)
            back()
            draw(after: 0.1)
            XCTAssertGreaterThan(ticks(page), covered, name)
        }
    }

    func testAnEmbeddedScreenLosesItsTimersWithItsElement() throws {
        try write("parent", """
        state shows = true
        state below = false
        on hide { shows = false }
        on scrolls { below = true }
        VStack {
            if below { Rect().frame(width: 10, height: 5000) }
            if shows { Media("child").frame(width: 100, height: 50) }
        }
        """)
        let parent = try Screen(Options([path("parent")])), child = try timed(keeps: false)
        child.clock.uptime = { [unowned self] in time }
        parent.embedded = { $0 == "child" ? child : nil }
        Desktop.screen = parent
        draw()
        XCTAssertTrue(child.runtime.handle("run", []))
        draw(after: 0.03)
        XCTAssertGreaterThan(ticks(child), 0)
        XCTAssertTrue(parent.runtime.handle("scrolls", []))
        draw()
        draw()
        XCTAssertTrue(child.isAttached)
        let host = try XCTUnwrap(child.hosting).element
        XCTAssertTrue(parent.runtime.handle("hide", []))
        draw()
        let hidden = ticks(child)
        XCTAssertTrue(child.hosting?.element === host)
        XCTAssertFalse(child.isAttached)
        child.timers.advance(to: time + 1)
        XCTAssertEqual(ticks(child), hidden)
        XCTAssertFalse(fired(child))
    }

    func testKeptTimersRunWithoutFramesUnderAPage() throws {
        let page = try show(keeps: true)
        open("next", from: page)
        XCTAssertFalse(page.isAttached)
        spin(0.3)
        XCTAssertTrue(fired(page))
        let covered = ticks(page)
        XCTAssertGreaterThan(covered, 3)
        back()
        spin(0.15)
        XCTAssertGreaterThan(ticks(page), covered)
        XCTAssertTrue(page.runtime.handle("stop", []))
        let stopped = ticks(page)
        spin(0.1)
        XCTAssertEqual(ticks(page), stopped)
    }

    func testAMissedIntervalRingsOnceAndKeepsItsBeat() throws {
        let page = try show(keeps: true, every: 0.4)
        Thread.sleep(forTimeInterval: 1)
        spin(0.02)
        XCTAssertEqual(ticks(page), 1)
        spin(1)
        XCTAssertGreaterThanOrEqual(ticks(page), 3)
        XCTAssertLessThanOrEqual(ticks(page), 5)
    }

    func testKeptTimersRunAfterTheirWindowClosedUntilTheScreenIsReleased() throws {
        _ = try show(keeps: true)
        weak var released: Screen?
        var probe: LoomListPublisher?
        func runWithoutAWindow() throws {
            let held = try timed(keeps: true), window = try Desktop.openWindow(held)
            window.perform { draw() }
            (released, probe) = (held, held.runtime)
            XCTAssertTrue(held.runtime.handle("run", []))
            window.ended()
            Desktop.windows[window.id] = nil
            LeftTimers.stop()
            spin(0.2)
            XCTAssertTrue(fired(held))
        }
        try runWithoutAWindow()
        spin(0.05)
        XCTAssertNil(released)
        let last = probe?.value(of: "ticks")
        spin(0.1)
        XCTAssertEqual(probe?.value(of: "ticks"), last)
    }

    func testTimersEndWithTheirWindow() throws {
        _ = try show(keeps: true)
        let held = try timed(keeps: false), window = try Desktop.openWindow(held)
        window.perform { draw() }
        XCTAssertTrue(held.runtime.handle("run", []))
        window.ended()
        Desktop.windows[window.id] = nil
        LeftTimers.stop()
        held.timers.advance(to: time + 1)
        XCTAssertFalse(fired(held))
        XCTAssertEqual(ticks(held), 0)
    }

    func testAKeptTimerActsInTheWindowOfItsScreen() throws {
        let page = try show(keeps: true), other = try Desktop.openWindow(Screen(Options([path("next")])))
        Desktop.window = other
        defer { Desktop.window = Desktop.main }
        var acted: HostWindow?
        page.hear { name, _ in if name == "openWindow" { acted = Desktop.window } }
        XCTAssertTrue(page.runtime.handle("ask", []))
        spin(0.1)
        XCTAssertTrue(acted === Desktop.main)
        XCTAssertTrue(Desktop.window === other)
    }

    func testOnlyAppDocumentsKeepTimers() throws {
        let document = try LoomCompiler.compile("""
        meta keepsTimers = true
        Text("x")
        """)
        for trust in [LoomTrust.untrusted, .user, .app] {
            let screen = try Screen(document: document, title: "", size: CGSize(width: 100, height: 100), state: [:], trust: trust)
            XCTAssertEqual(screen.keepsTimers, trust == .app)
            for later in [LoomTrust.app, .user] {
                screen.runtime.trust = later
                XCTAssertEqual(screen.keepsTimers, later == .app)
            }
        }
        XCTAssertFalse(try timed(keeps: false).keepsTimers)
    }

    func testAPictureTakesKeptTimersFromItsFrames() throws {
        GlassHost.capturing = true
        let page = try show(keeps: true)
        spin(0.15)
        XCTAssertFalse(fired(page))
        draw(after: 0.2)
        XCTAssertTrue(fired(page))
    }
}
