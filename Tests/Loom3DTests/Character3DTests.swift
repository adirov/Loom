import XCTest
import AppKit
import simd
@testable import Loom3D
@testable import LoomUI
import LoomCompiler
import LoomCore
import LoomTools

final class Character3DTests: Headless3DTestCase {
    static let course = """
    import g3d
    Scene3D(camera: .perspective(fov: 50, position: [0, 6, 10])) {
        Mesh(.plane).size([40, 1, 40]).body3d(.static).id("floor")
        Mesh(.box).size([2, 0.2, 4]).position([3, 0.1, 0]).body3d(.static).id("step")
        Mesh(.box).size([1, 3, 4]).position([9, 1.5, 0]).body3d(.static).id("wall")
        Mesh(.box).size([3, 0.2, 3]).position([0, 0.1, 8]).body3d(.kinematic, velocity: [1, 0, 0]).id("platform")
        Mesh(.box).size([0.6, 1.8, 0.6]).position([0, 2, 0]).body3d(.character, step: 0.3, jump: 5).id("hero")
        Mesh(.box).size([0.6, 1.8, 0.6]).position([0, 2, 8]).body3d(.character).id("rider")
    }.frame(height: 300)
    """

    func make(_ source: String = Character3DTests.course) throws -> LoomScenePlugin { try loadScene(source, trust: .user).1 }

    func pos(_ p: LoomScenePlugin, _ id: String) -> F3 { p.scene.node(id)?.bodyPos ?? F3(repeating: .nan) }

    func testCharacterLandsStepsUpStopsAtWallsJumpsAndRides() throws {
        let p = try make()
        run(p, 1.5)
        XCTAssertEqual(p.query("g3d.grounded", [.string("hero")]), .bool(true))
        XCTAssertEqual(pos(p, "hero").y, 0.9, accuracy: 0.06)
        p.perform("g3d.walk", [.string("hero"), .int(3), .int(0)])
        run(p, 1.2)
        XCTAssertGreaterThan(pos(p, "hero").x, 2.4)
        XCTAssertEqual(pos(p, "hero").y, 1.1, accuracy: 0.08, "stepped onto the 0.2 step")
        run(p, 3)
        XCTAssertLessThan(pos(p, "hero").x, 8.5 - 0.3 + 0.05, "the wall stops it")
        XCTAssertGreaterThan(pos(p, "hero").x, 8.0)
        XCTAssertEqual(pos(p, "hero").y, 0.9, accuracy: 0.08)
        p.perform("g3d.walk", [.string("hero"), .int(0), .int(0)])
        p.perform("g3d.jump", [.string("hero")])
        run(p, 0.3)
        XCTAssertGreaterThan(pos(p, "hero").y, 1.6)
        XCTAssertEqual(p.query("g3d.grounded", [.string("hero")]), .bool(false))
        run(p, 2)
        XCTAssertEqual(p.query("g3d.grounded", [.string("hero")]), .bool(true))
        XCTAssertEqual(pos(p, "hero").y, 0.9, accuracy: 0.06)
        let rider = pos(p, "rider"), platform = pos(p, "platform")
        run(p, 1)
        XCTAssertEqual(pos(p, "rider").x - rider.x, pos(p, "platform").x - platform.x, accuracy: 0.05, "the platform carries its rider")
        XCTAssertGreaterThan(pos(p, "rider").x, 3)
        XCTAssertEqual(pos(p, "rider").y, 1.1, accuracy: 0.08)
        XCTAssertEqual(p.query("g3d.grounded", [.string("floor")]), .null)
    }

    func testCharacterRidesARisingPlatform() throws {
        let p = try make("""
        import g3d
        Scene3D(camera: .perspective(fov: 50, position: [0, 6, 10])) {
            Mesh(.box).size([3, 0.2, 3]).position([0, 0.1, 0]).body3d(.kinematic, velocity: [0, 1, 0]).id("lift")
            Mesh(.box).size([0.6, 1.8, 0.6]).position([0, 1.2, 0]).body3d(.character).id("rider")
        }.frame(height: 300)
        """)
        run(p, 2)
        XCTAssertEqual(pos(p, "rider").y - pos(p, "lift").y, 1.02, accuracy: 0.05)
        XCTAssertEqual(p.query("g3d.grounded", [.string("rider")]), .bool(true))
    }

    func testCharacterWithLayerJumpsFromStanding() throws {
        let p = try make("""
        import g3d
        Scene3D(layers: ["hero", "ground"]) {
            Mesh(.plane).size([40, 1, 40]).body3d(.static, layer: "ground")
            Mesh(.box).size([0.6, 1.8, 0.6]).position([0, 1, 0]).body3d(.character, layer: "hero").id("hero")
        }.frame(height: 300)
        """)
        run(p, 1.5)
        XCTAssertEqual(p.query("g3d.grounded", [.string("hero")]), .bool(true))
        XCTAssertEqual(pos(p, "hero").y, 0.9, accuracy: 0.06)
        p.perform("g3d.jump", [.string("hero")])
        run(p, 0.3)
        XCTAssertGreaterThan(pos(p, "hero").y, 1.6)
        XCTAssertEqual(p.query("g3d.grounded", [.string("hero")]), .bool(false))
    }

    func testPlacedCharacterDropsItsFallSpeed() throws {
        let p = try make("""
        import g3d
        Scene3D(camera: .perspective(fov: 50, position: [0, 6, 10])) {
            Mesh(.box).size([0.6, 1.8, 0.6]).position([0, 5, 0]).body3d(.character).id("hero")
        }.frame(height: 300)
        """)
        run(p, 1)
        p.perform("g3d.place", [.string("hero"), .int(0), .int(5), .int(0)])
        run(p, 0.1)
        XCTAssertGreaterThan(pos(p, "hero").y, 4.8)
    }

    func testGalleryCharacterPageRuns() throws {
        let page = try XCTUnwrap(GalleryFixtures.page("physics-character-3d"))
        let v = try loomView(page.source, width: 600, height: 600, trust: .user)
        v.startSources()
        v.updateNow()
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        p.perform("g3d.walk", [.string("hero"), .int(3), .int(0)])
        var times: [Double] = []
        for _ in 0..<240 {
            let t0 = DispatchTime.now().uptimeNanoseconds
            p.tick(1 / 60)
            times.append(Double(DispatchTime.now().uptimeNanoseconds - t0) / 1e6)
        }
        times.sort()
        print("physics3-bench physics-character-3d median=\(times[120]) ms p95=\(times[228]) ms")
        XCTAssertGreaterThan(p.scene.node("hero")?.bodyPos.x ?? 0, 3, "climbed the stairs")
    }
}
