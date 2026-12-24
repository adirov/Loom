import LoomCompiler
import LoomCore
import XCTest
@testable import LoomDesktop

final class ScreenTimersTests: XCTestCase {
    private var folder = URL(fileURLWithPath: "/")
    private var time = 1.0
    private var capturing = false

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        LoomStandardLibrary.reduceMotionOverride = true
        (capturing, GlassHost.capturing) = (GlassHost.capturing, false)
        try write("next", #"title "Next" Text("Next")"#)
        try write("card", """
        meta presentation = "modal"
        Text("Card").frame(width: 100, height: 40)
        """)
        try write("popover", """
        meta presentation = "popover"
        Text("Popover").frame(width: 100, height: 40)
        """)
    }

    override func tearDown() {
        Desktop.finishTurn()
        for (id, window) in Desktop.windows where id != 0 {
            window.perform { (Desktop.layers, Desktop.screen, Desktop.back) = ([], nil, nil) }
            Desktop.windows[id] = nil
        }
        Desktop.window = Desktop.main
        (Desktop.layers, Desktop.screen, Desktop.back) = ([], nil, nil)
        LoomStandardLibrary.reduceMotionOverride = nil
        GlassHost.capturing = capturing
        try? FileManager.default.removeItem(at: folder)
    }

    private func path(_ name: String) -> String { folder.appendingPathComponent(name + ".loom").path }

    private func write(_ name: String, _ source: String) throws { try source.write(toFile: path(name), atomically: true, encoding: .utf8) }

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
        let page = try XCTUnwrap(Desktop.layers.first?.document)
        XCTAssertTrue(page.runtime.handle("run", []))
        return page
    }

    private func draw(after seconds: Double = 0.01) {
        time += seconds
        frame(400, 300, 1, time)
    }

    private func spin(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    private func open(_ name: String, from page: Screen) {
        XCTAssertTrue(page.runtime.handle("open", [.string(name)]))
        draw()
        draw()
    }

    private func back() {
        XCTAssertTrue(Desktop.goBack())
        draw()
        draw()
    }

    private func ticks(_ page: Screen) -> Int { page.runtime.value(of: "ticks")?.asInt ?? -1 }
    private func fired(_ page: Screen) -> Bool { page.runtime.value(of: "fired") == .bool(true) }

    func testTimersFollowTheFramesOfAShownScreen() throws {
        let page = try show(keeps: false)
        spin(0.05)
        XCTAssertEqual(ticks(page), 0)
        draw(after: 0.05)
        XCTAssertGreaterThan(ticks(page), 0)
        draw(after: 0.1)
        XCTAssertTrue(fired(page))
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
        XCTAssertTrue(Desktop.isTurning)
        XCTAssertGreaterThan(ticks(page), 0)
        XCTAssertTrue(page.isAttached)
        draw(after: 1)
        draw()
        XCTAssertFalse(Desktop.isTurning)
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
        child.clock.advance(to: time + 1)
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
        let page = try show(keeps: true, every: 0.1)
        Thread.sleep(forTimeInterval: 0.45)
        spin(0.02)
        XCTAssertEqual(ticks(page), 1)
        spin(0.3)
        XCTAssertGreaterThanOrEqual(ticks(page), 3)
        XCTAssertLessThanOrEqual(ticks(page), 5)
    }

    func testKeptTimersRunAfterTheirWindowClosedUntilTheScreenIsReleased() throws {
        _ = try show(keeps: true)
        weak var released: Screen?
        var probe: LoomRuntime?
        func runWithoutAWindow() throws {
            let held = try timed(keeps: true), window = try Desktop.openWindow(held)
            window.perform { draw() }
            (released, probe) = (held, held.runtime)
            XCTAssertTrue(held.runtime.handle("run", []))
            window.ended()
            Desktop.windows[window.id] = nil
            Desktop.stopLeftTimers()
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
        Desktop.stopLeftTimers()
        held.clock.advance(to: time + 1)
        XCTAssertFalse(fired(held))
        XCTAssertEqual(ticks(held), 0)
    }

    func testAKeptTimerActsInTheWindowOfItsScreen() throws {
        let page = try show(keeps: true), other = try Desktop.openWindow(Screen(Options([path("next")])))
        Desktop.window = other
        defer { Desktop.window = Desktop.main }
        var acted: HostWindow?
        page.emitted = { name, _ in
            if name == "openWindow" { acted = Desktop.window }
            return true
        }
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
