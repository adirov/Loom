@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import LoomUI
import XCTest

final class SceneDriverGameTests: XCTestCase {
    private final class Stage {
        let runtime: LoomTestPage
        let driver: SceneDriver3D

        init(_ source: String, trust: LoomTrust = .app) throws {
            let document = try LoomCompiler.compile(source)
            weak var receiver: LoomTestPage?
            let driver = SceneDriver3D(trust: trust, handlers: Set(document.handlers.map(\.name))) { _ = receiver?.handle($0, $1) }
            runtime = LoomTestPage(document: document, libraries: SceneDriver3D.installingPhysics(in: .standard, for: document, scenes: { [driver] }, redraw: {}), trust: trust)
            self.driver = driver
            receiver = runtime
            sync()
            draw()
        }

        func sync() {
            let scene = try? runtime.scene3D(60)
            guard let scene else { return }
            driver.sync(scene)
        }

        func draw() { driver.draw(width: 60, height: 60) }

        func send(_ event: String, _ args: Value...) {
            _ = runtime.handle(event, args)
            sync()
            draw()
        }

        func run(_ seconds: Double) {
            for _ in 0..<Int((seconds * 60).rounded()) where driver.wantsClock {
                driver.advance(1.0 / 60)
                sync()
                draw()
            }
        }

        var eye: F3 { driver.view.eye }
        func place(_ id: String) throws -> F3 { try XCTUnwrap(driver.scene.node(id)).worldPosition }
        func numbers(_ name: String) -> [Double] { (runtime.value(of: name)?.asList ?? []).compactMap(\.asDouble) }
    }

    private var installed: [String: ([Value], AnyObject?) -> Value] = [:]

    override func setUp() {
        installed = LoomStandardLibrary.scopedPluginQueries
        LoomStandardLibrary.scopedPluginQueries = [:]
    }

    override func tearDown() { LoomStandardLibrary.scopedPluginQueries = installed }

    private func following(_ options: String) throws -> Stage {
        try Stage("""
        import g3d
        on place(x) { g3d.place("hero", x, 0, 0) }
        on push(x) { g3d.setVelocity("hero", x, 0, 0) }
        on shake() { g3d.cameraShake(1) }
        VStack {
            Scene3D(camera: .follow("hero", offset: [0, 5, 5], \(options)), gravity: [0, 0, 0], shadows: false) {
                Mesh(.box).body3d(.dynamic).id("hero")
            }.frame(width: 60, height: 60)
        }
        """)
    }

    func testTheFollowCameraKeepsItsDeadZoneAndItsBounds() throws {
        let stage = try following("smoothing: 0, deadZone: [2, 0, 2], bounds: [[-5, 0, -5], [5, 0, 5]]")
        for (x, camera) in [(0.5, 0), (3, 2), (30, 5), (4, 5), (2, 3)] as [(Double, Float)] {
            stage.send("place", .double(x))
            stage.run(2)
            XCTAssertEqual(stage.eye.x, camera, accuracy: 0.0001, "\(x)")
            XCTAssertEqual(stage.eye.y, 5)
            XCTAssertFalse(stage.driver.wantsClock)
        }
    }

    func testTheFollowCameraCatchesUpWhenTheDocumentMovesItsTarget() throws {
        for (options, camera) in [("", 4), ("deadZone: [1, 1, 1],", 3.5), ("lookAhead: 0.3,", 4), ("bounds: [[-3, 0, -3], [3, 0, 3]],", 3)] as [(String, Float)] {
            let stage = try Stage("""
            state x = 0
            on move(to) { x = to }
            VStack {
                Scene3D(camera: .follow("hero", \(options) offset: [0, 5, 5]), shadows: false) { Mesh(.box).position([x, 0, 0]).id("hero") }.frame(width: 60, height: 60)
            }
            """)
            XCTAssertFalse(stage.driver.wantsClock, options)
            stage.send("move", .int(4))
            stage.driver.draw(width: 40, height: 40)
            XCTAssertTrue(stage.driver.wantsClock, options)
            stage.run(20)
            XCTAssertEqual(stage.eye.x, camera, accuracy: 0.002, options)
            XCTAssertFalse(stage.driver.wantsClock, options)
        }
    }

    func testAPickSeesTheNextPictureAndLeavesTheCameraWhereItIs() throws {
        for options in ["smoothing: 0.3", "smoothing: 0.3, deadZone: [1, 0, 1], shake: 0.4"] {
            let stages = try (0..<2).map { _ in
                try Stage("""
                import g3d
                state seen = nil
                on place(x) { g3d.place("hero", x, 0, 0); g3d.cameraShake(1) }
                on pick() { seen = g3d.pick(30, 30, true) }
                on turn() { g3d.setCamera([20, 5, 1], [20, 0, 0]); seen = g3d.pick(30, 30, true) }
                VStack {
                    Scene3D(camera: .follow("hero", offset: [0, 5, 5], \(options)), gravity: [0, 0, 0], shadows: false) {
                        Mesh(.box).body3d(.dynamic).id("hero")
                        Mesh(.box).size([100, 1, 100]).position([0, -2, 0]).id("ground")
                    }.frame(width: 60, height: 60)
                }
                """)
            }
            let stage = stages[0], start = stage.eye
            func pick(_ event: String = "pick") throws -> LoomRecord {
                _ = stage.runtime.handle(event, [])
                return try XCTUnwrap(stage.runtime.value(of: "seen")?.asRecord)
            }
            for stage in stages {
                _ = stage.runtime.handle("place", [.int(6)])
                stage.sync()
                stage.driver.advance(0.1)
            }
            let seen = try pick()
            XCTAssertEqual(try pick(), seen, options)
            XCTAssertEqual(stage.eye, start, options)
            for stage in stages { stage.draw() }
            XCTAssertNotEqual(stage.eye, start, options)
            XCTAssertEqual(stage.eye, stages[1].eye, options)
            XCTAssertEqual(try pick(), seen, options)
            XCTAssertEqual(try XCTUnwrap(pick("turn")["x"]?.asDouble), 20, accuracy: 0.01, options)
        }
    }

    func testTheFollowCameraLooksAheadAndComesBack() throws {
        let direct = try following("smoothing: 0, lookAhead: 0.5, lookAheadSmoothing: 0")
        let eased = try following("smoothing: 0, lookAhead: 0.5, lookAheadSmoothing: 0.5")
        for stage in [direct, eased] {
            stage.send("push", .int(4))
            stage.run(0.5)
        }
        XCTAssertEqual(direct.eye.x - (try direct.place("hero").x), 2, accuracy: 0.05)
        XCTAssertEqual(eased.eye.x - (try eased.place("hero").x), 2 * (1 - exp(-1)), accuracy: 0.05)
        for stage in [direct, eased] {
            stage.send("push", .int(0))
            stage.run(20)
            XCTAssertEqual(stage.eye.x, try stage.place("hero").x, accuracy: 0.001)
            XCTAssertFalse(stage.driver.wantsClock)
        }
    }

    func testAShakeFadesAndAsksForNoFramesAfterwards() throws {
        let fixed = try Stage("""
        import g3d
        on shake() { g3d.cameraShake(1) }
        VStack { Scene3D(camera: .perspective(position: [0, 5, 5]), shadows: false) { Mesh(.box) }.frame(width: 60, height: 60) }
        """)
        for (stage, reach, seconds) in [(fixed, 0.25, 1 / 1.6), (try following("shake: 0.4"), 0.4, 1 / 1.6), (try following("deadZone: [1, 1, 1], shake: 2, shakeDecay: 4"), 2, 0.25)] as [(Stage, Float, Double)] {
            stage.run(2)
            XCTAssertFalse(stage.driver.wantsClock)
            let eye = stage.eye, still = stage.driver.pixels
            stage.send("shake")
            var strongest: Float = 0
            for _ in 0..<Int(seconds * 60) - 1 {
                XCTAssertTrue(stage.driver.wantsClock)
                stage.run(1.0 / 60)
                strongest = max(strongest, simd_abs(stage.eye - eye).max())
            }
            XCTAssertGreaterThan(strongest, reach * 0.4)
            XCTAssertLessThanOrEqual(strongest, reach)
            stage.run(0.1)
            XCTAssertFalse(stage.driver.wantsClock)
            XCTAssertEqual(stage.eye, eye)
            XCTAssertTrue(stage.driver.pixels == still)
        }
    }

    func testTheSeedChoosesTheShake() throws {
        func shaken(_ seed: Int) throws -> F3 {
            let stage = try Stage("""
            import g3d
            on shake() { g3d.cameraShake(1) }
            VStack { Scene3D(camera: .perspective(position: [0, 5, 5]), seed: \(seed)) { Mesh(.box) }.frame(width: 60, height: 60) }
            """)
            stage.send("shake")
            stage.run(0.1)
            return stage.eye
        }
        XCTAssertEqual(try shaken(7), try shaken(7))
        XCTAssertNotEqual(try shaken(7), try shaken(8))
    }

    func testTheDocumentPlacesTheCameraAndGivesItBack() throws {
        let stage = try Stage("""
        import g3d
        on set() { g3d.setCamera([4, 9, 3], [4, 0, 0], [1, 0, 0], 90) }
        on free() { g3d.setCamera() }
        VStack { Scene3D(camera: .perspective(position: [0, 5, 5]), shadows: false) { Mesh(.box) }.frame(width: 60, height: 60) }
        """)
        let still = stage.driver.pixels, distance = simd_length(F3(0, 9, 3))
        stage.send("set")
        XCTAssertEqual(stage.eye, F3(4, 9, 3))
        XCTAssertEqual(stage.driver.view.viewProj, SceneCamera3D().projection(distance: distance, aspect: 1, fov: 90) * M3D.lookAt(eye: F3(4, 9, 3), target: F3(4, 0, 0), up: F3(1, 0, 0)))
        XCTAssertEqual(stage.driver.spatialListener(), LoomAudioListener(position: F3(4, 9, 3), forward: F3(0, -9, -3) / distance, up: F3(0, 1, 0)))
        XCTAssertFalse(stage.driver.pixels == still)
        XCTAssertFalse(stage.driver.wantsClock)
        stage.send("free")
        XCTAssertTrue(stage.driver.pixels == still)
        XCTAssertFalse(stage.driver.wantsClock)
    }

    private let level = """
    import g3d
    state corners = 0
    state end = []
    state nearest = []
    state route = 0
    state reachable = false
    state free = []
    state arrived = []
    on arrive3d(id) { arrived = arrived + [id] }
    on ask() {
        let path = g3d.navPath(-2, 0, -2, 9, 0, 2) ?? []
        corners = count(path)
        end = last(path) ?? []
        nearest = g3d.navNearest(20, 3, 0) ?? []
        route = count(g3d.path("grid", [1, 5], [9, 5]) ?? [])
        reachable = g3d.reachable("grid", [1, 5], [9, 5]) ?? false
        free = g3d.nearestFree("grid", [5, 5]) ?? []
    }
    on go(x, z) { g3d.navigate("hero", x, 0, z, 4) }
    VStack {
        Scene3D(shadows: false) {
            Mesh(.box).size([6, 1, 6]).position([0, -0.5, 0]).body3d(.static).navmesh()
            Mesh(.box).size([2, 1, 2]).position([4, -0.5, 2]).body3d(.static).navmesh()
            Mesh(.box).size([6, 1, 6]).position([8, -0.5, 0]).body3d(.static).navmesh()
            Mesh(.box).size([6, 1, 6]).position([0, -0.5, 12]).body3d(.static).navmesh()
            Mesh(.box).size([0.6, 1.8, 0.6]).position([-2, 1, -2]).body3d(.character).id("hero")
            NavGrid("grid", size: [10, 10], blocked: [[5, 5, 2]])
        }.frame(width: 60, height: 60)
    }
    """

    func testADocumentReadsPathsOverTheMeshAndTheGrid() throws {
        let stage = try Stage(level)
        stage.send("ask")
        XCTAssertGreaterThan(stage.runtime.value(of: "corners")?.asInt ?? 0, 2)
        XCTAssertEqual(stage.numbers("end"), [9, 0, 2])
        XCTAssertEqual(stage.numbers("nearest"), [11, 0, 0])
        XCTAssertGreaterThan(stage.runtime.value(of: "route")?.asInt ?? 0, 2)
        XCTAssertEqual(stage.runtime.value(of: "reachable"), .bool(true))
        let free = stage.numbers("free")
        XCTAssertEqual(free.count, 2)
        XCTAssertGreaterThan(hypot((free.first ?? 5) - 5, (free.last ?? 5) - 5), 1.9)
    }

    func testNavigateWalksAroundTheGapReportsOnceAndRests() throws {
        let stage = try Stage(level)
        stage.run(1)
        XCTAssertFalse(stage.driver.wantsClock)
        stage.send("go", .int(9), .int(2))
        XCTAssertTrue(stage.driver.wantsClock)
        var crossed = false
        for _ in 0..<300 where stage.driver.wantsClock {
            stage.run(1.0 / 60)
            let hero = try stage.place("hero")
            if hero.x > 3.1, hero.x < 4.9 {
                crossed = true
                XCTAssertGreaterThan(hero.z, 0.95)
            }
        }
        XCTAssertTrue(crossed)
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertEqual(stage.runtime.value(of: "arrived"), .list([.string("hero")]))
        let hero = try stage.place("hero")
        XCTAssertEqual(hero.x, 9, accuracy: 0.1)
        XCTAssertEqual(hero.z, 2, accuracy: 0.1)
    }

    func testAPointOutOfReachEndsTheWalk() throws {
        let stage = try Stage(level)
        stage.run(1)
        stage.send("go", .int(0), .int(12))
        XCTAssertFalse(stage.driver.wantsClock)
        stage.send("go", .int(9), .int(2))
        stage.run(0.5)
        stage.send("go", .int(0), .int(12))
        let stopped = try stage.place("hero")
        stage.run(2)
        XCTAssertLessThan(simd_length(try stage.place("hero") - stopped), 0.1)
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertEqual(stage.runtime.value(of: "arrived"), .list([]))
    }

    func testTheTrustOfTheDocumentLimitsItsGrids() throws {
        let source = "VStack { Scene3D { NavGrid(\"grid\", size: [400, 400]) }.frame(width: 60, height: 60) }"
        let args: [Value] = [.string("grid"), .list([.int(1), .int(1)]), .list([.int(9), .int(9)])]
        for (trust, answer) in [(.app, .bool(true)), (.untrusted, .null)] as [(LoomTrust, Value)] {
            let stage = try Stage(source, trust: trust)
            XCTAssertEqual(withExtendedLifetime(stage) { stage.driver.queryGame("g3d.reachable", args) }, answer)
        }
    }

    func testANewFollowTargetStartsTheCameraAfresh() throws {
        let stage = try Stage("""
        state target = "a"
        on choose(id) { target = id }
        VStack {
            Scene3D(camera: .follow(target, offset: [0, 5, 5], deadZone: [1, 1, 1]), shadows: false) {
                Mesh(.box).id("a")
                Mesh(.box).position([8, 0, 0]).id("b")
            }.frame(width: 60, height: 60)
        }
        """)
        XCTAssertEqual(stage.eye.x, 0)
        stage.send("choose", .string("b"))
        XCTAssertEqual(stage.eye.x, 8)
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testNavigateAsksTheHostForAFrame() throws {
        let document = try LoomCompiler.compile(level)
        var redraws = 0
        let driver = SceneDriver3D(trust: .app, handlers: []) { _, _ in }
        let runtime = LoomTestPage(document: document, libraries: SceneDriver3D.installingPhysics(in: .standard, for: document, scenes: { [driver] }, redraw: { redraws += 1 }), trust: .app)
        runtime.root.forEachDescendant { if $0.kind == .scene3D { $0.frame = CGRect(x: 0, y: 0, width: 60, height: 60); driver.sync($0) } }
        _ = runtime.handle("go", [.int(9), .int(2)])
        XCTAssertEqual(redraws, 1)
        _ = runtime.handle("go", [.int(0), .int(12)])
        XCTAssertEqual(redraws, 1)
    }
}
