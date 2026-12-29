import XCTest
import AppKit
import simd
@testable import Loom3D
@testable import LoomUI
import LoomCompiler
import LoomCore
import LoomTools

final class FlightModuleTests: Headless3DTestCase {
    static func doc(preset: String, y: Double, speed: Double, input: String, pilot: String = "nil", windSpeed: Double = 0) -> String {
        """
        import g3d
        import flight from "loom:flight"
        import wind from "loom:wind"
        state s = flight.start
        state seen = []
        state air = wind.field([1, 0, 0], \(windSpeed), 0.3, 0.5)
        on fixedTick(dt) {
            let b = g3d.body("f")
            let c = g3d.contacts("f")
            let target = \(pilot)
            let hit = g3d.shapeCast(0.3, b.position[0], b.position[1], b.position[2], flight.feeler(b, 1)[0], flight.feeler(b, 1)[1], flight.feeler(b, 1)[2], ["world"])
            let pilotInput = target == nil ? nil : flight.autopilot(flight.\(preset), s, b, target, hit, true)
            let input = pilotInput ?? \(input)
            s = flight.step(flight.\(preset), s, b, c, input, wind.at(air, b.position, g3d.fixedTime()), 9.81, dt)
            g3d.force("f", s.force)
            g3d.setSpin("f", s.spin)
            if s.impulse[1] != 0 { g3d.applyImpulse("f", s.impulse) }
            if pilotInput != nil && pilotInput.arrived && !s.landed {
                g3d.place("f", target[0], target[1] + 0.2, target[2])
                s = flight.step(flight.\(preset), s, g3d.body("f"), [["normal": [0, 1, 0]]], flight.still, [0, 0, 0], 9.81, dt)
            }
            if !contains(seen, s.state) { seen.append(s.state) }
        }
        Scene3D(tickHz: 60, layers: ["world", "flyer"]) {
            Mesh(.plane).size([4000, 1, 4000]).body3d(.static, layer: "world").id("ground")
            Mesh(.box).size([4, 4, 4]).position([0, 2, -40]).body3d(.static, layer: "world").id("house")
            Mesh(.box).size([0.4, 0.4, 0.6]).position([0, \(y), 0]).body3d(.custom, mass: 1, layer: "flyer", collidesWith: ["world"], velocity: [0, 0, \(-speed)], linearDamping: 0, angularDamping: 0).id("f")
        }.frame(height: 300)
        """
    }

    func make(_ source: String) throws -> (LoomView, LoomScenePlugin) { try loadScene(source, trust: .user) }

    func run(_ p: LoomScenePlugin, _ seconds: Double) { run(p, seconds, hz: 60) }

    func pos(_ p: LoomScenePlugin) -> F3 { p.scene.node("f")?.bodyPos ?? F3(repeating: .nan) }

    func state(_ v: LoomView) -> LoomRecord { v.runtime.value(of: "s")?.asRecord ?? [:] }

    func testGliderGlidesWithAHighLiftToDragRatio() throws {
        let (v, p) = try make(Self.doc(preset: "glider", y: 300, speed: 13, input: "flight.still"))
        run(p, 4)
        let a = pos(p)
        run(p, 10)
        let b = pos(p)
        let lost = a.y - b.y, travelled = simd_length(SIMD2(b.x - a.x, b.z - a.z))
        XCTAssertGreaterThan(lost, 1)
        XCTAssertGreaterThan(travelled / lost, 8, "glide ratio \(travelled / lost)")
        XCTAssertEqual(state(v)["stalled"], .bool(false))
    }

    func testSlowNoseUpBirdStallsAndDrops() throws {
        let (v, p) = try make(Self.doc(preset: "bird", y: 100, speed: 3, input: "flight.controls(1, 0, 0, 0, false)"))
        run(p, 3)
        XCTAssertTrue(v.runtime.value(of: "seen")?.asList?.contains(.string("stalled")) ?? false)
        XCTAssertLessThan(pos(p).y, 97)
    }

    func testFlappingClimbsAndBankingTurns() throws {
        let (_, p) = try make(Self.doc(preset: "bird", y: 50, speed: 8, input: "flight.controls(0.3, 0.6, 0, 0, true)"))
        run(p, 5)
        let q = pos(p)
        XCTAssertGreaterThan(q.y, 52, "flapping climbs")
        XCTAssertGreaterThan(q.x, 3, "a right bank turns right")
    }

    func testPlaneHoldsAltitudeOnThrottleAndDroneHovers() throws {
        let (_, plane) = try make(Self.doc(preset: "plane", y: 200, speed: 22, input: "flight.controls(0.1, 0, 0, 0.8, false)"))
        run(plane, 6)
        XCTAssertGreaterThan(pos(plane).y, 195)
        XCTAssertLessThan(pos(plane).z, -100)
        let (_, drone) = try make(Self.doc(preset: "drone", y: 10, speed: 0, input: "flight.still"))
        run(drone, 5)
        XCTAssertEqual(pos(drone).y, 10, accuracy: 0.3)
        let (_, climb) = try make(Self.doc(preset: "drone", y: 10, speed: 0, input: "flight.controls(0.5, 0, 0, 0.5, false)"))
        run(climb, 3)
        XCTAssertGreaterThan(pos(climb).y, 12)
        XCTAssertLessThan(pos(climb).z, -2, "forward input tilts and moves it forward")
    }

    func testBirdLandsOnARoofAndTakesOff() throws {
        let (v, p) = try make(Self.doc(preset: "bird", y: 14, speed: 8, input: "flight.still", pilot: "s.landed ? nil : [0, 4, -40]"))
        var landedAt = -1.0
        for i in 0..<(30 * 60) {
            p.tick(1 / 60)
            if state(v)["landed"] == .bool(true) { landedAt = Double(i) / 60; break }
        }
        XCTAssertGreaterThan(landedAt, 0, "perched: \(pos(p)) \(state(v))")
        run(p, 1)
        XCTAssertEqual(state(v)["landed"], .bool(true))
        XCTAssertEqual(simd_distance(pos(p), F3(0, 4.2, -40)), 0, accuracy: 0.5, "at \(pos(p)) after \(landedAt) s")
        XCTAssertEqual(state(v)["state"], .string("landed"))
    }

    func testFlightIsDeterministicAt60And120Hz() throws {
        let src = Self.doc(preset: "bird", y: 30, speed: 8, input: "flight.controls(0.2, 0.4, 0, 0, true)", windSpeed: 3)
        let (_, a) = try make(src)
        let (_, b) = try make(src)
        run(a, 4, hz: 60)
        run(b, 4, hz: 120)
        XCTAssertEqual(a.physics?.clock.steps, b.physics?.clock.steps)
        XCTAssertEqual(pos(a), pos(b))
    }
}

final class FlightGalleryTests: XCTestCase {
    func testFlightPageDeliversTheLetter() throws {
        Loom3D.install()
        Loom3D.headless = true
        defer { Loom3D.headless = false }
        let page = try XCTUnwrap(GalleryFixtures.page("g3d-flight"))
        let v = try loomView(page.source, width: 800, height: 600, trust: .user)
        v.startSources()
        v.updateNow()
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        v.runtime.set("target", .list([.int(18), .double(6.1), .int(-26)]))
        var times: [Double] = []
        for _ in 0..<(40 * 60) {
            let t0 = DispatchTime.now().uptimeNanoseconds
            p.tick(1 / 60)
            times.append(Double(DispatchTime.now().uptimeNanoseconds - t0) / 1e6)
            if v.runtime.value(of: "delivered") == .int(1) { break }
        }
        times.sort()
        print("flight-bench g3d-flight frames=\(times.count) median=\(times[times.count / 2]) ms p95=\(times[times.count * 95 / 100]) ms budgetMax=\(p.game.budget.maxMs) ms")
        XCTAssertEqual(v.runtime.value(of: "delivered"), .int(1), "bird at \(p.scene.node("bird")?.bodyPos as Any)")
        XCTAssertFalse(p.game.budget.frozen)
        let wing = try XCTUnwrap(p.scene.nodes.first { $0.attachTargetId == "bird" })
        XCTAssertLessThan(simd_distance(F3(wing.world.columns.3.x, wing.world.columns.3.y, wing.world.columns.3.z), p.scene.node("bird")!.bodyPos), 1, "attached parts follow the body")
    }
}
