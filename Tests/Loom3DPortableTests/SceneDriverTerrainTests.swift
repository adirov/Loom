@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import XCTest

final class SceneDriverTerrainTests: XCTestCase {
    private final class Stage {
        let document: Document
        lazy var runtime = LoomTestPage(document: document, libraries: libraries, trust: .app)
        var drivers: [SceneDriver3D] = []
        var redraws = 0
        lazy var libraries = SceneDriver3D.installingPhysics(in: .standard, for: document, scenes: { [weak self] in
            self?.drivers ?? []
        }, redraw: { [weak self] in self?.redraws += 1 })

        init(_ body: String) throws {
            document = try LoomCompiler.compile("""
            import g3d
            on tap3d(id, x, y, z) { g3d.sculpt(id, x, z, 3, 2) }
            on key(code) {
                emit("hit", g3d.pick(60, 40, true), g3d.height(0, 0), g3d.normal(0, 0))
                emit("physics", g3d.raycast(1, 5, 0, 1, -5, 0), g3d.time(), g3d.fixedTime())
            }
            \(body)
            """)
            sync()
        }

        func sync() {
            var nodes: [Element] = []
            runtime.sceneRoot.forEachInSubtree { if $0.kind == .scene3D { nodes.append($0) } }
            for (i, node) in nodes.enumerated() {
                if drivers.count == i { drivers.append(SceneDriver3D(trust: .app)) }
                node.frame = CGRect(x: 0, y: 0, width: 120, height: 80)
                drivers[i].sync(node, primary: i == 0)
            }
        }

        func sculpt(_ id: String, _ amount: Double) {
            libraries.callAction("g3d.sculpt", [.string(id), .int(0), .int(0), .int(5), .double(amount)], LoomCall { _, _ in })
        }
    }

    func testATapRaisesTheSurfaceBeforeItsMeshArrivesEvenWhenPaused() throws {
        let stage = try Stage("""
        Scene3D(camera: .ortho(size: 10, position: [2, 10, -1], target: [2, 0, -1]), paused: true, shadows: false) {
            Terrain(size: [8, 8], colors: [[0, "#00ff00"], [2, "#ff0000"]]).position([2, 0, -1]).id("field")
        }
        """)
        let driver = try XCTUnwrap(stage.drivers.first)
        let center: [Value] = [.int(60), .int(40)]
        XCTAssertEqual(stage.libraries.callPure("g3d.pick", center), .string("field"))
        XCTAssertEqual(stage.libraries.callPure("g3d.pick", [.int(1), .int(1)]), .null)
        driver.finishTerrain(within: 5)
        XCTAssertTrue(driver.draw(width: 240, height: 160))
        let pixel = (80 * 240 + 120) * 4
        XCTAssertGreaterThan(driver.pixels[pixel + 1], driver.pixels[pixel])
        let tap = try XCTUnwrap(driver.tapArguments(at: CGPoint(x: 60, y: 40)))
        XCTAssertTrue(stage.runtime.handle("tap3d", tap))
        XCTAssertEqual(stage.redraws, 1)
        XCTAssertTrue(driver.wantsClock)
        let hit = try XCTUnwrap(stage.libraries.callPure("g3d.pick", center + [.bool(true)]).asRecord)
        XCTAssertEqual(hit["id"], .string("field"))
        XCTAssertEqual(try XCTUnwrap(hit["x"]?.asDouble), 2, accuracy: 0.001)
        XCTAssertEqual(try XCTUnwrap(hit["y"]?.asDouble), 2, accuracy: 0.001)
        XCTAssertEqual(try XCTUnwrap(hit["z"]?.asDouble), -1, accuracy: 0.001)
        driver.advance(0.1)
        driver.finishTerrain(within: 5)
        XCTAssertTrue(driver.draw(width: 240, height: 160))
        XCTAssertGreaterThan(driver.pixels[pixel], driver.pixels[pixel + 1])
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: 240, height: 160))
        XCTAssertEqual(stage.libraries.callPure("g3d.time", []).asDouble, 0)
    }

    func testSurfaceQueriesAndEditsFollowTheNamedTerrainAcrossScenes() throws {
        let stage = try Stage("""
        VStack {
            Scene3D { Terrain(size: [8, 8], height: .flat(1)).id("first") }
            Scene3D { Terrain(size: [8, 8]).position([0, 2, 0]).id("second") }
        }
        """)
        let center: [Value] = [.int(0), .int(0)]
        let named = center + [.string("second")]
        stage.sculpt("second", 3)
        XCTAssertEqual(stage.redraws, 1)
        XCTAssertEqual(stage.libraries.callPure("g3d.height", center).asDouble, 1)
        XCTAssertEqual(stage.libraries.callPure("g3d.height", named).asDouble, 5)
        let normal = try XCTUnwrap(stage.libraries.callPure("g3d.normal", named).asList)
        XCTAssertLessThan(try XCTUnwrap(normal[1].asDouble), 1)
        XCTAssertEqual(stage.libraries.callPure("g3d.height", center + [.string("missing")]), .null)
        stage.drivers.removeAll()
        stage.sculpt("second", 1)
        XCTAssertEqual(stage.redraws, 1)
        XCTAssertEqual(stage.libraries.callPure("g3d.pick", center), .null)
        XCTAssertEqual(stage.libraries.callPure("g3d.height", named), .null)
    }

    func testABrushAcrossASeamRefitsBothPatchesAndKeepsTheOtherMeshes() throws {
        let stage = try Stage("""
        Scene3D { Terrain(size: [128, 32]).body3d(.static).id("ridge") }
        """)
        let driver = try XCTUnwrap(stage.drivers.first)
        driver.finishTerrain(within: 5)
        let terrain = try XCTUnwrap(driver.scene.node("ridge")?.terrain)
        let meshes = try terrain.chunks.map { try XCTUnwrap($0.mesh) }
        let shapes = terrain.colliderShapes
        stage.sculpt("ridge", 2)
        for x in [-1, 1] {
            let ray: [Value] = [.int(x), .int(3), .int(0), .int(x), .int(1), .int(0)]
            let hit = try XCTUnwrap(stage.libraries.callPure("g3d.raycast", ray).asRecord)
            let height = try XCTUnwrap(stage.libraries.callPure("g3d.height", [.int(x), .int(0)]).asDouble)
            XCTAssertEqual(try XCTUnwrap(hit["y"]?.asDouble), height, accuracy: 0.001)
        }
        driver.finishTerrain(within: 5)
        XCTAssertEqual(terrain.colliderShapes, shapes)
        XCTAssertEqual(terrain.chunks.indices.filter { terrain.chunks[$0].mesh !== meshes[$0] }, [1, 2])
    }

    func testTheBrushRefitsCollisionAndWakesASleepingBall() throws {
        let stage = try Stage("""
        Scene3D {
            Terrain(size: [8, 8], height: .flat(1), style: .blocks).body3d(.static).id("floor")
            Mesh(.sphere).size(1).position([0, 4, 0]).body3d(.dynamic).id("ball")
        }
        """)
        let driver = try XCTUnwrap(stage.drivers.first)
        let ball = try XCTUnwrap(driver.scene.node("ball"))
        let ray: [Value] = [.int(1), .int(5), .int(0), .int(1), .int(-5), .int(0)]
        func settle() {
            driver.finishTerrain(within: 5)
            for _ in 0..<420 { driver.advance(1 / 120) }
            XCTAssertFalse(driver.wantsClock)
        }
        settle()
        XCTAssertEqual(ball.worldPosition.y, 1.5, accuracy: 0.03)
        stage.sculpt("missing", 1)
        stage.sculpt("floor", .nan)
        stage.sculpt("floor", 0)
        XCTAssertEqual(stage.redraws, 0)
        XCTAssertFalse(driver.wantsClock)
        let time = stage.libraries.callPure("g3d.fixedTime", [])
        stage.sculpt("floor", -1)
        XCTAssertEqual(stage.libraries.callPure("g3d.raycast", ray).asRecord?["y"]?.asDouble, 0)
        XCTAssertEqual(stage.libraries.callPure("g3d.fixedTime", []), time)
        XCTAssertTrue(driver.wantsClock)
        settle()
        XCTAssertEqual(ball.worldPosition.y, 0.5, accuracy: 0.06)
        stage.sculpt("floor", 2)
        XCTAssertEqual(stage.libraries.callPure("g3d.raycast", ray).asRecord?["y"]?.asDouble, 2)
        settle()
        XCTAssertEqual(ball.worldPosition.y, 2.5, accuracy: 0.08)
        XCTAssertEqual(stage.redraws, 2)
    }

    func testInstallingPickPreservesTheCurrentTickTransformForPosition() throws {
        let stage = try Stage("""
        on tick(dt) { emit("p", g3d.position("box")) }
        Scene3D { Mesh(.box).body3d(.dynamic).id("box") }
        """)
        let driver = try XCTUnwrap(stage.drivers.first)
        driver.advance(0)
        let id = Value.string("box")
        XCTAssertTrue(driver.perform("g3d.place", [id, .int(4), .int(0), .int(0)]))
        XCTAssertEqual(stage.libraries.callPure("g3d.position", [id]).asList?.first?.asDouble, 0)
        XCTAssertTrue(driver.draw(width: 120, height: 80))
        XCTAssertEqual(stage.libraries.callPure("g3d.position", [id]).asList?.first?.asDouble, 4)
    }

    func testPickUsesTheSyncedCameraAndNearestVisibleNode() throws {
        let stage = try Stage("""
        state side = -2
        Scene3D(camera: .perspective(position: [side, 8, 8], target: [side, 0, 0]), shadows: false) {
            Terrain(size: [8, 8]).id("ground")
            Mesh(.box).position([-2, 1, 1]).id("box")
            Mesh(.box).position([2, 1, 1]).visible(false).id("hidden")
        }
        """)
        let driver = try XCTUnwrap(stage.drivers.first)
        driver.finishTerrain(within: 5)
        XCTAssertTrue(driver.draw(width: 120, height: 80))
        let center: [Value] = [.int(60), .int(40)]
        XCTAssertEqual(stage.libraries.callPure("g3d.pick", center), .string("box"))
        stage.runtime.set("side", .int(2))
        stage.sync()
        XCTAssertEqual(stage.libraries.callPure("g3d.pick", center), .string("ground"))
        XCTAssertTrue(driver.draw(width: 120, height: 80))
        XCTAssertEqual(driver.tapArguments(at: CGPoint(x: 60, y: 40))?.first, .string("ground"))
    }
}
