@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FireTimerTests: XCTestCase {
    private let size = CGSize(width: 50, height: 50)
    private var wall = 1000.0
    private var events: [String] = []

    private func open(_ arguments: String, deadline: String = "1010", timeout: String = "20") throws -> (screen: Screen, timer: FireTimer) {
        let source = """
        state deadline = \(deadline)
        state paused = false
        on hold(value) { paused = value }
        on restart() { deadline = 1030 }
        VStack { FireTimer(deadline: deadline, timeout: \(timeout), paused: paused\(arguments)).onChange { emit("timer", newValue) } }
        """
        return try openDocument(source)
    }

    private func openDocument(_ source: String) throws -> (screen: Screen, timer: FireTimer) {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        screen.hear { [weak self] _, args in self?.events.append(contentsOf: args.map(\.text)) }
        screen.painter.wall = { [unowned self] in wall }
        screen.frame(size, scale: 2, time: 0)
        return (screen, FireTimer.of(try XCTUnwrap(screen.runtime.root.firstTimer)))
    }

    private func frame(_ screen: Screen, at wall: Double) {
        self.wall = wall
        screen.frame(size, scale: 2, time: wall - 1000)
    }

    func testFireTimerWakesThroughPauseResumeAndTimeout() throws {
        for sparksWhilePaused in [true, false] {
            wall = 1000
            events.removeAll()
            let (screen, timer) = try open(", sparksWhilePaused: \(sparksWhilePaused)", deadline: "1020")
            XCTAssertEqual(screen.runtime.trust, .app)
            XCTAssertEqual(try XCTUnwrap(screen.runtime.root.firstTimer).style.markers.isTruthy, sparksWhilePaused)
            XCTAssertEqual(try XCTUnwrap(screen.painter.wake), 0.2, accuracy: 0.000001)

            frame(screen, at: 1002)
            XCTAssertNotNil(screen.painter.paced)
            _ = screen.runtime.handle("hold", [.bool(true)])
            frame(screen, at: 1002)
            let pausedParticles = timer.overlay?.particles
            frame(screen, at: 1002.125)
            XCTAssertEqual(timer.state.remaining(at: wall), 18)
            XCTAssertTrue(events.isEmpty)
            if sparksWhilePaused {
                XCTAssertNotNil(pausedParticles)
                XCTAssertTrue(try XCTUnwrap(timer.overlay).particles.contains { $0.birth == 2.125 })
                XCTAssertEqual(screen.painter.paced, 1.0 / 60)
            } else {
                XCTAssertNil(timer.overlay)
                XCTAssertEqual(screen.painter.wake, 7.875)
            }

            _ = screen.runtime.handle("hold", [.bool(false)])
            frame(screen, at: 1004)
            XCTAssertEqual(timer.state.remaining(at: wall), 18)
            XCTAssertNotNil(screen.painter.paced)
            frame(screen, at: 1010)
            XCTAssertEqual(timer.state.remaining(at: wall), 12)
            XCTAssertEqual(events, ["half"])
            frame(screen, at: 1021.5)
            XCTAssertEqual(timer.state.remaining(at: wall), 0.5)
            XCTAssertNotNil(screen.painter.paced)
            XCTAssertEqual(events, ["half"])

            for wall in [1022.0, 1023.0] {
                frame(screen, at: wall)
                XCTAssertEqual(timer.state.remaining(at: wall), 0)
                XCTAssertEqual(events, ["half", "timeout"])
                XCTAssertNil(timer.overlay)
                XCTAssertNil(screen.painter.wake)
                XCTAssertNil(screen.painter.paced)
                XCTAssertNil(screen.clock.next)
            }
        }
    }

    func testLeavingTimerDoesNotConsumeEvents() throws {
        let (screen, timer) = try openDocument("""
        state visible = true
        ZStack {
            if visible {
                VStack {
                    FireTimer(deadline: 1020, timeout: 20, sparksWhilePaused: true)
                        .onChange { emit("timer", newValue) }
                }.transition("|fade/1/linear")
            }
        }.fillWidth().fillHeight()
        """)
        XCTAssertNotNil(timer.overlay)
        screen.runtime.set("visible", .bool(false))
        frame(screen, at: 1020)

        XCTAssertFalse(screen.painter.transitions.isEmpty)
        XCTAssertNil(screen.runtime.root.firstTimer)
        XCTAssertNil(timer.overlay)
        XCTAssertTrue(events.isEmpty)
        XCTAssertNotEqual(screen.painter.wake, 0)
        var pending = timer.state
        XCTAssertEqual(pending.events(at: wall, hasEvents: true), [.half, .timeout])
    }

    func testSendsHalfAndTimeoutOnce() throws {
        let (screen, timer) = try open("")
        XCTAssertEqual(timer.state.remaining(at: wall), 10)
        XCTAssertEqual(events, ["half"])
        frame(screen, at: 1005)
        XCTAssertEqual(events, ["half"])
        frame(screen, at: 1010)
        frame(screen, at: 1011)
        XCTAssertEqual(events, ["half", "timeout"])
        _ = screen.runtime.handle("restart", [])
        frame(screen, at: 1012)
        XCTAssertEqual(timer.state.remaining(at: wall), 18)
        XCTAssertEqual(events, ["half", "timeout"])
        frame(screen, at: 1020)
        XCTAssertEqual(events, ["half", "timeout", "half"])
    }

    func testVeryLongTimersAreDrawn() throws {
        let long = "1" + String(repeating: "0", count: 30)
        for (deadline, timeout) in [("1010", long), (long, long), (long, "20"), ("1010", "0.000000001")] {
            for arguments in ["", ", colors: [\"#000000\", \"#FFFFFF\"], sparksWhilePaused: true"] {
                let (screen, timer) = try open(arguments, deadline: deadline, timeout: timeout)
                frame(screen, at: 1001)
                XCTAssertTrue(timer.state.counting, "\(deadline) \(timeout)")
            }
        }
    }

    func testPauseHoldsTheRing() throws {
        let (screen, timer) = try open("")
        _ = screen.runtime.handle("hold", [.bool(true)])
        frame(screen, at: 1002)
        frame(screen, at: 1015)
        XCTAssertEqual(timer.state.remaining(at: wall), 8)
        XCTAssertEqual(events, ["half"])
        _ = screen.runtime.handle("hold", [.bool(false)])
        frame(screen, at: 1016)
        XCTAssertEqual(timer.state.remaining(at: 1018), 6)
    }

    func testTheHostBurnsTheTimerWithoutTheScreen() throws {
        hold(RenderWindows.parts, [:]) { RenderWindows.parts = $0 }
        hold(GlassHost.capturing, true) { GlassHost.capturing = $0 }
        for (arguments, due) in [("", 9), (", disc: 36, colors: [\"#00ff00\", \"#ff0000\"]", 9), (", sparksWhilePaused: true", 9), (", paused: true, sparksWhilePaused: true", nil)] as [(String, Double?)] {
            let stages = try (0..<2).map { _ in try PaintStage("FireTimer(deadline: 1010, timeout: 20\(arguments)).onChange { }", size, paper: .clear) }
            stages.forEach { stage in stage.painter.wall = { [unowned self] in wall } }
            wall = 1001
            _ = try stages.map { try $0.shot(1) }
            XCTAssertEqual([stages[1].painter.wake, stages[1].painter.paced], [due, nil], arguments)
            let step = try XCTUnwrap(RenderWindows.parts.values.first?.max { $0.key < $1.key }?.value)
            for time in [1.1, 1.2, 5, 8.9] {
                wall = 1000 + time
                XCTAssertEqual(try paintedData(size) { _ in XCTAssertEqual(step(time - 1), 1.0 / 60) }, try stages[0].shot(time), "\(arguments) \(time)")
            }
        }
    }

    func testColorsBlendOverThePeriod() throws {
        let (screen, timer) = try open(", colors: [\"#000000\", \"#FFFFFF\"]")
        XCTAssertEqual(timer.ink(at: 1000), Ink(0.5, 0.5, 0.5))
        XCTAssertEqual(timer.ink(at: 1010), Ink(1, 1, 1))
        frame(screen, at: 1001)
        XCTAssertEqual(try open("").timer.inks.count, 1)
    }

    func testSparksKeepComingWhilePausedOnlyWhenAsked() throws {
        let (screen, timer) = try open(", sparksWhilePaused: true")
        _ = screen.runtime.handle("hold", [.bool(true)])
        for step in 1...30 { frame(screen, at: 1000 + Double(step) / 60) }
        XCTAssertGreaterThan(try XCTUnwrap(timer.overlay).particles.count, 10)
        let plain = try open("")
        XCTAssertNil(plain.timer.overlay)
        frame(screen, at: 1040)
        _ = screen.runtime.handle("hold", [.bool(false)])
        frame(screen, at: 1041)
        frame(screen, at: 1060)
        XCTAssertNil(timer.overlay)
    }
}

private extension Element {
    var firstTimer: Element? { kind == .fireTimer ? self : children.lazy.compactMap(\.firstTimer).first }
}
