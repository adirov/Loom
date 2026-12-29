import XCTest
import AppKit
@testable import Loom2D
import LoomCompiler
import LoomCore
import LoomUI

final class BoundedPhysicsTests: Loom2DTestCase {
    func bounded(_ source: String, size: CGSize = CGSize(width: 400, height: 600)) throws -> (LoomView, LoomPhysicsPlugin) {
        let doc = try LoomCompiler.compile(source)
        let v = LoomView(document: doc, frame: NSRect(origin: .zero, size: size), trust: .user, rendersInitially: false)
        v.effectBudget = .plugin
        v.updateNow()
        return (v, try XCTUnwrap(v.plugin(LoomPhysicsPlugin.self)))
    }

    func run(_ p: LoomPhysicsPlugin, seconds: Double, fps: Double = 30) {
        for _ in 0..<Int((seconds * fps).rounded()) { p.tick(1 / fps) }
    }

    let falling = """
    import p2d
    state shown = true
    on go() { }
    if shown {
        Physics(gravity: [0, 300], hz: 240, substeps: 8, maxBodies: 4000) {
            Rect().frame(width: 20, height: 20).offset(x: 100, y: 0).body(.dynamic).id("a")
        }.frame(width: 400, height: 6000)
    }
    """

    func testBoundedWorldsCapBodiesFramesAndSteps() throws {
        let (_, p) = try bounded("""
        state n = range(400)
        Physics(hz: 240, substeps: 8) { for i in n key i { Rect().frame(width: 4, height: 4).offset(x: (i % 80) * 5, y: (i / 80) * 5).body(.dynamic) } }.frame(width: 400, height: 600)
        """)
        XCTAssertEqual(p.bodies.count, LoomEffectBudget.plugin.bodies)
        XCTAssertEqual(p.config.displayHz, LoomEffectBudget.plugin.framesPerSecond)
        XCTAssertLessThanOrEqual(Double(p.config.hz), LoomEffectBudget.plugin.stepHz)
        XCTAssertLessThanOrEqual(p.config.substeps, 4)
        XCTAssertLessThanOrEqual(p.game.clock.maxSteps, LoomEffectBudget.plugin.stepsPerFrame)
    }

    func testARunFreezesByItselfAtTheDurationCap() throws {
        let (_, p) = try bounded(falling)
        XCTAssertTrue(p.stats.running, "the first run of a surface is free")
        XCTAssertEqual(p.stats.runs, 1)
        run(p, seconds: 1)
        XCTAssertTrue(p.stats.running)
        XCTAssertFalse(p.stats.frozen)
        run(p, seconds: 1.2)
        XCTAssertTrue(p.stats.frozen, "the world stops stepping after two seconds")
        XCTAssertFalse(p.stats.running)
        XCTAssertLessThanOrEqual(p.stats.runSeconds, LoomEffectBudget.plugin.runSeconds + 0.04)
        XCTAssertLessThanOrEqual(p.stats.steps, LoomEffectBudget.plugin.runSteps)
        let y = p.world.position(p.bodies[0].id).y
        p.perform("p2d.push", [.string("a"), .int(0), .int(-900)])
        XCTAssertFalse(p.stats.running, "a document can't restart the clock on its own")
        run(p, seconds: 0.5)
        XCTAssertEqual(p.world.position(p.bodies[0].id).y, y, "a frozen world doesn't step")
        XCTAssertGreaterThan(p.stats.refusedRuns, 0)
    }

    func testEveryNewRunNeedsAUserAction() throws {
        let (v, p) = try bounded(falling)
        run(p, seconds: 2.2)
        XCTAssertTrue(p.stats.frozen)
        v.runtime.set("shown", .bool(false))
        v.updateNow()
        v.runtime.set("shown", .bool(true))
        v.updateNow()
        XCTAssertFalse(p.stats.running, "showing the container again from a timer or source doesn't start a run")
        XCTAssertTrue(v.handle("go", directInput: true))
        p.perform("p2d.push", [.string("a"), .int(0), .int(-900)])
        XCTAssertTrue(p.stats.running, "a click or key starts the next run")
        XCTAssertEqual(p.stats.runs, 2)
        XCTAssertTrue(v.handle("go"))
        run(p, seconds: 2.2)
        XCTAssertTrue(p.stats.frozen, "a handler run without user input doesn't extend the run")
        XCTAssertEqual(p.stats.runs, 2)
    }

    func testAUserActionDuringARunReplacesIt() throws {
        let (v, p) = try bounded(falling)
        run(p, seconds: 1.5)
        XCTAssertTrue(v.handle("go", directInput: true))
        run(p, seconds: 1.5)
        XCTAssertTrue(p.stats.running, "the new run starts its own two seconds")
        XCTAssertFalse(p.stats.frozen)
        XCTAssertEqual(p.stats.runs, 2)
        run(p, seconds: 0.7)
        XCTAssertTrue(p.stats.frozen)
    }

    func testSlowFramesEndTheRun() throws {
        let (_, p) = try bounded(falling)
        var now: UInt64 = 1_000_000_000
        p.uptimeNanoseconds = {
            now &+= UInt64((LoomEffectBudget.plugin.frameMilliseconds * LoomPhysicsPlugin.unoptimizedSlowdown + 1) * 1_000_000)
            return now
        }
        for _ in 0..<(LoomEffectBudget.plugin.slowFramesToStop - 1) { p.tick(1 / 30.0) }
        XCTAssertTrue(p.stats.running)
        p.tick(1 / 30.0)
        XCTAssertTrue(p.stats.frozen, "eight frames over 4 ms in a row end the run")
        XCTAssertFalse(p.stats.paused, "the world isn't paused for good; the next user action may run it again")
    }

    func testConfettiIsCappedAndNeedsARun() throws {
        let (v, p) = try bounded(falling)
        p.perform("p2d.burst", [.double(200), .double(300), .double(5000), .double(900), .list([.string("#ff0000"), .string("accent")])])
        XCTAssertEqual(p.stats.particles, LoomEffectBudget.plugin.particles)
        let colors = Set(p.particles!.instances().map(\.color))
        XCTAssertEqual(colors.count, 2, "pieces take only the colours the document names")
        XCTAssertTrue(colors.contains(0xFF00_00FF))
        run(p, seconds: 2.2)
        XCTAssertEqual(p.stats.particles, 0, "a frozen run releases its pieces")
        p.perform("p2d.burst", [.double(200), .double(300), .double(50)])
        XCTAssertEqual(p.stats.particles, 0, "no new pieces without a user action")
        XCTAssertTrue(v.handle("go", directInput: true))
        p.perform("p2d.burst", [.double(200), .double(300), .double(50)])
        XCTAssertEqual(p.stats.particles, 50)
    }

    func testHidingTheSurfaceStopsTheClock() throws {
        let (v, p) = try bounded(falling)
        let previous = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
        defer { LoomView.framesIgnoreOcclusion = previous }
        let window = NSWindow(contentRect: v.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = v
        defer { window.close() }
        XCTAssertTrue(p.stats.running)
        XCTAssertTrue(v.frameClockRunning)
        v.isHidden = true
        XCTAssertFalse(v.frameClockRunning)
        let steps = p.stats.steps
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1))
        XCTAssertEqual(p.stats.steps, steps, "a hidden surface doesn't step")
        v.isHidden = false
        XCTAssertTrue(v.frameClockRunning)
    }

    func testTilemapsAreNotAvailableUnderAnEffectBudget() throws {
        let (_, p) = try bounded(#"""
        pixels tiles(palette: ["g": "#4caf50"], size: [8, 8], data: """
        gggggggg
        gggggggg
        gggggggg
        gggggggg
        gggggggg
        gggggggg
        gggggggg
        gggggggg
        """)
        tilemap level(tileset: "tiles", tile: 8, legend: ["#": 0], data: "#")
        import p2d
        Physics { Tilemap("level") }.frame(width: 100, height: 100)
        """#)
        XCTAssertEqual(p.query("p2d.tile", [.int(4), .int(4)]), .int(0))
        XCTAssertEqual(p.query("p2d.objects", []), .list([]))
        XCTAssertEqual(p.query("p2d.raycast", [.int(4), .int(1), .int(4), .int(9)]), .null)
    }

    func testOnlyOneWorldRunsPerSurface() throws {
        let (_, p) = try bounded("""
        VStack {
            Physics { Rect().frame(width: 20, height: 20).body(.dynamic).id("a") }.frame(width: 400, height: 300)
            Physics { Rect().frame(width: 20, height: 20).body(.dynamic).id("b") }.frame(width: 400, height: 300)
        }
        """)
        XCTAssertEqual(p.bodies.map { $0.element.style.id }, ["a"], "the second container stays an ordinary stack")
    }

    func testUnboundedViewsKeepRunning() throws {
        let doc = try LoomCompiler.compile(falling)
        let v = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 400, height: 600), trust: .user)
        v.updateNow()
        let p = try XCTUnwrap(v.plugin(LoomPhysicsPlugin.self))
        run(p, seconds: 3)
        XCTAssertTrue(p.stats.running)
        XCTAssertFalse(p.stats.frozen)
    }
}
