@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import XCTest

final class SceneParticles3DTests: XCTestCase {
    private static let block: SceneGlyph3D = { _, width, height, _ in [UInt8](repeating: 255, count: width * height) }

    private final class Stage {
        let runtime: LoomTestPage
        let driver: SceneDriver3D
        var asked: [String] = []

        init(_ source: String, trust: LoomTrust = .app) throws {
            runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: trust)
            driver = SceneDriver3D(trust: trust)
            driver.glyphMask = { [unowned self] text, width, height, isBold in
                asked.append(text)
                return SceneParticles3DTests.block(text, width, height, isBold)
            }
            sync()
        }

        func sync() {
            if let scene = try? runtime.scene3D(100) { driver.sync(scene) }
        }

        func set(_ name: String, _ value: Value) {
            runtime.set(name, value)
            sync()
        }

        @discardableResult
        func draw() -> Bool { driver.draw(width: 100, height: 100) }

        func pixel(_ x: Int, _ y: Int) -> SIMD4<UInt8> { driver.pixel(x, y) }

        var painted: Int { (0..<100 * 100).count { pixel($0 % 100, $0 / 100) != SIMD4(0, 0, 0, 255) } }
    }

    private let blue = SIMD4<UInt8>(0, 0, 255, 255), black = SIMD4<UInt8>(0, 0, 0, 255)
    private let still = "Particles3D(count: 1, area: 0.1, life: 60, size: 1, lit: false, color: \"#ff0000\", glyphs: \"o\")"

    private func scene(_ nodes: String, _ arguments: String = "", states: String = "") -> String {
        states + "\nScene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: \"#000000\"\(arguments)) { \(nodes) }.frame(width: 100, height: 100)"
    }

    private func placed(_ x: Float, _ y: Float) throws -> String {
        let system = ParticlesSpec3D(.record(LoomRecord(["count": .int(1), "area": .double(0.1), "life": .int(60)])))
        let flight = ParticleFlightProbe(ParticlesGPU(system, count: 1, centre: .zero, windVelocity: .zero, heights: nil), heights: nil, time: 0, eye: F3(0, 0, 10), right: F3(1, 0, 0), up: F3(0, 1, 0))
        var card: ParticleCard3D?
        flight.forEachCard(0) { card = $0 }
        let centre = try XCTUnwrap(card?.centre)
        return still + ".position([\(x - centre.x), \(y - centre.y), 0])"
    }

    func testParticleDiagnosticsWorkForAnEmptyEmitter() {
        let system = ParticlesGPU(ParticlesSpec3D(nil), count: 0, centre: .zero, windVelocity: .zero, heights: nil)
        let flight = ParticleFlightProbe(system, heights: nil, time: 0, eye: F3(0, 0, 10), right: F3(1, 0, 0), up: F3(0, 1, 0))
        let particle = flight.particle(0)
        XCTAssertEqual(particle.hash, 0xb0354bb3)
        XCTAssertEqual(particle.life, 2)
        XCTAssertEqual(flight.position(particle, at: particle.age), particle.start)
        XCTAssertEqual(flight.count, 0)
        flight.forEachCard(0) { _ in XCTFail("An empty emitter returned a card") }
    }

    func testSingleParticleCardsKeepTheRandomHistoryOfTheirFrame() throws {
        var spec = ParticlesSpec3D(nil)
        spec.count = 32
        spec.seed = 0xFFFF_FFFE
        spec.glyphs = Array("abc".utf8)
        spec.wander = 0.3
        spec.spin = SIMD2(-1, 1)
        let system = ParticlesGPU(spec, count: spec.count, centre: .zero, windVelocity: .zero, heights: nil)
        let eye = F3(0, 0, 10), right = F3(1, 0, 0), up = F3(0, 1, 0)
        let time = 4096.25
        let step = ParticleFlight3D()
        step.begin(time: time, eye: eye, right: right, up: up)
        step.append(system)
        var frame: [ParticleCard3D] = []
        step.forEachCard(heights: nil) { card, _ in frame.append(card) }
        XCTAssertEqual(frame.count, spec.count)
        let flight = ParticleFlightProbe(system, heights: nil, time: time, eye: eye, right: right, up: up)
        for (index, expected) in frame.enumerated() {
            var cards: [ParticleCard3D] = []
            flight.forEachCard(index) { cards.append($0) }
            XCTAssertEqual(cards.count, 1)
            let card = try XCTUnwrap(cards.first)
            XCTAssertEqual(card.centre, expected.centre)
            XCTAssertEqual(card.across, expected.across)
            XCTAssertEqual(card.along, expected.along)
            XCTAssertEqual(card.color, expected.color)
            XCTAssertEqual(card.code, expected.code)
            XCTAssertEqual(card.isNarrow, expected.isNarrow)
        }
    }

    func testInvalidCenterDoesNotReplaceTheCachedGrid() {
        let scene = Scene3DModel(), grid = ParticleHeights3D()
        XCTAssertTrue(grid.update(scene: scene, center: .zero, extent: 5))
        let origin = grid.origin
        let oversized = Float(1e15).nextUp
        for center in [SIMD2(oversized, 0), SIMD2(0, -oversized), SIMD2(.nan, 0)] {
            XCTAssertFalse(grid.update(scene: scene, center: center, extent: 5))
            XCTAssertFalse(grid.rebuild(scene: scene, center: center, cell: 1))
            XCTAssertEqual(grid.origin, origin)
            XCTAssertFalse(grid.update(scene: scene, center: .zero, extent: 5))
        }
    }

    func testAnOutlierInTransformedTerrainDoesNotEraseParticleCollisions() throws {
        let side = ParticleHeights3D.side
        let record = LoomRecord(["size": .list([.int(side), .int(side)])])
        let terrain = TerrainInstance(TerrainAsset(.record(record), record, trust: .app))
        let scale: Float = 0x1p44
        var samples = [Float](repeating: 1.5 / scale, count: (side + 1) * (side + 1))
        for index in [0, 1, side + 1, side + 2] { samples[index] = 1024 }
        terrain.grid.useHeights(samples)
        let node = Node3D(Element(node: 0, kind: .rect, scope: .empty))
        node.kind = .terrain
        node.terrain = terrain
        node.size = F3(1, scale, 1)
        let model = Scene3DModel()
        model.terrains = [node]
        let corner = (1 - Float(side)) / 2
        XCTAssertGreaterThan(try XCTUnwrap(model.terrainSurface(node, x: corner, z: corner)).point.y, 1e15)

        let heights = ParticleHeights3D()
        XCTAssertTrue(heights.rebuild(scene: model, center: .zero, cell: 1))
        XCTAssertEqual(heights.height(corner, corner), 0)
        XCTAssertEqual(heights.height(0, 0), 1.5)
        let spec = ParticlesSpec3D(.record(LoomRecord(["count": .int(1), "area": .double(0.1), "life": .int(2), "velocity": .int(-2), "collide": .bool(true)])))
        let system = ParticlesGPU(spec, count: 1, centre: F3(0, 2, 0), windVelocity: .zero, heights: heights)
        let flight = ParticleFlightProbe(system, heights: heights, time: 0.75, eye: F3(0, 0, 10), right: F3(1, 0, 0), up: F3(0, 1, 0))
        let particle = flight.particle(0)
        XCTAssertLessThan(try XCTUnwrap(flight.landing(particle)), particle.age)
        flight.forEachCard(0) { _ in XCTFail("A particle remained visible after landing") }
    }

    func testAParticleIsDrawnAtItsPlaceInItsSizeAndColor() throws {
        let stage = try Stage(scene(try placed(0.5, 0.5)))
        XCTAssertTrue(stage.draw())
        for x in [51, 62, 73] {
            for y in [26, 37, 48] {
                let pixel = stage.pixel(x, y), up = (49.5 - Float(y)) / 25
                XCTAssertEqual(Float(pixel.x), min(255, 255 * (0.7 + 0.4 * up)), accuracy: 2, "\(x) \(y)")
                XCTAssertEqual([pixel.y, pixel.z, pixel.w], [0, 0, 255])
            }
        }
        for (x, y) in [(49, 37), (75, 37), (62, 24), (62, 50)] { XCTAssertEqual(stage.pixel(x, y), black, "\(x) \(y)") }
    }

    func testAnEdgeInFrontOfAParticleHidesHalfOfThePixelItCrosses() throws {
        let stage = try Stage(scene(try placed(0.5, 0.5) + "; Mesh(.box).size([2, 4, 0.1]).position([1.5, 0, 2]).material(.unlit(\"#0000ff\"))"))
        stage.draw()
        XCTAssertEqual(Int(stage.pixel(62, 37).x) * 2, Int(stage.pixel(61, 37).x), accuracy: 2)
        XCTAssertEqual(Int(stage.pixel(62, 37).z) * 2, 255, accuracy: 2)
        XCTAssertEqual(stage.pixel(61, 37).z, 0)
        XCTAssertEqual(stage.pixel(63, 37), blue)
    }

    func testNearerObjectsHideParticlesAndFartherOnesDoNot() throws {
        for (depth, shows) in [(2.0, false), (-2.0, true)] {
            let stage = try Stage(scene(still + "; Mesh(.box).size([4, 4, 0.1]).position([0, 0, \(depth)]).material(.unlit(\"#0000ff\"))"))
            stage.draw()
            XCTAssertEqual(stage.pixel(50, 50) != blue, shows)
            XCTAssertEqual(stage.pixel(5, 5), blue)
        }
    }

    func testLitParticlesTakeTheLightAndFogOfTheScene() throws {
        let lit = still.replacingOccurrences(of: "lit: false, ", with: "")
        let dim = try Stage(scene("Light(.ambient, intensity: 0.4); " + lit)), foggy = try Stage(scene(still, ", fog: [0, 1], fogColor: \"#00ff00\""))
        dim.draw()
        foggy.draw()
        XCTAssertEqual(Int(dim.pixel(50, 50).x), Int(255 * 0.4 * 0.9), accuracy: 14)
        XCTAssertEqual(foggy.pixel(50, 50), SIMD4(0, 255, 0, 255))
    }

    func testParticlesWantTheClockOnlyWhileTheyCanMove() throws {
        let stage = try Stage(scene("Particles3D(count: amount)", ", paused: held", states: "state amount = 5\nstate held = false"))
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
        stage.driver.advance(1 / 60)
        XCTAssertTrue(stage.draw())
        stage.set("held", .bool(true))
        XCTAssertFalse(stage.driver.wantsClock)
        stage.draw()
        XCTAssertFalse(stage.draw())
        stage.set("held", .bool(false))
        stage.set("amount", .int(0))
        stage.draw()
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertFalse(stage.draw())
    }

    func testTheTrustLevelBoundsTheParticlesDrawn() throws {
        let nodes = "for i in range(60) { Particles3D(count: 500, life: 60, size: 0.01, area: 1).position([0, 0, 0 - i * 0.1]) }"
        for (trust, limit) in [(LoomTrust.untrusted, 3000), (.user, 8000), (.app, 20000)] {
            let stage = try Stage(scene(nodes), trust: trust)
            stage.driver.scene.update()
            let scene = stage.driver.scene
            var view = SceneView3D(), ranks = ParticleRanks3D(), systems = 0, total = 0
            view.eye = F3(0, 0, 10)
            view.viewProj = M3D.ortho(halfWidth: 2, halfHeight: 2, near: 0.1, far: 100) * M3D.lookAt(eye: view.eye, target: .zero)
            ranks.rank(scene, camera: view.eye, planes: M3D.frustumPlanes(view.viewProj))
            ranks.forEachSystem(in: scene, heights: nil) { (systems, total) = (systems + 1, total + Int($1.counts.y)) }
            XCTAssertEqual(ranks.draws.count, 48)
            XCTAssertEqual(total, limit)
            XCTAssertEqual(systems, limit / 500)
            XCTAssertEqual(ranks.draws.map(\.rank), ranks.draws.map(\.rank).sorted())
        }
    }

    func testHugeParticlesStopAtTheOverdrawLimit() throws {
        let stage = try Stage(scene("Particles3D(count: 100, area: 0.1, life: 60, size: 5)"))
        stage.driver.scene.update()
        var view = SceneView3D(), frame = RasterFrame3D()
        view.eye = F3(0, 0, 10)
        view.viewProj = M3D.ortho(halfWidth: 1, halfHeight: 1, near: 0.1, far: 100) * M3D.lookAt(eye: view.eye, target: .zero)
        frame.begin(view, width: 2048, height: 2048)
        let cards = RasterCards3D()
        cards.begin(frame)
        cards.addParticles(stage.driver.scene, view, frame, mask: Self.block)
        XCTAssertEqual(cards.count, 32)
    }

    func testTheAsciiPassSeesOnlyTheInkOfAParticle() throws {
        let stage = try Stage(scene(try placed(0, 0)))
        stage.driver.scene.update()
        var view = SceneView3D()
        view.ascii = true
        view.eye = F3(0, 0, 10)
        view.viewProj = M3D.ortho(halfWidth: 1, halfHeight: 1, near: 0.1, far: 100) * M3D.lookAt(eye: view.eye, target: .zero)
        let raster = SceneRaster3D()
        raster.glyphMask = { _, width, height, _ in (0..<width * height).map { $0 % width < width / 2 ? 255 : 0 } }
        XCTAssertTrue(raster.draw(stage.driver.scene, view, width: 100, height: 100))
        for (x, hasInk) in [(10, false), (30, true), (45, true), (55, false), (70, false)] {
            let i = 50 * 100 + x
            XCTAssertEqual(raster.pixels[i * 4] > 200, hasInk, "\(x)")
            XCTAssertEqual(raster.asciiDepth[i] < 1, hasInk, "\(x)")
        }
    }

    func testASceneThatDrawsNoParticlesKeepsNothingForThem() throws {
        let plain = try Stage(scene("Mesh(.box)"))
        plain.draw()
        let linear = try Stage(scene(still, ", linear: true"))
        linear.draw()
        XCTAssertEqual(linear.painted, 0)
        XCTAssertEqual(linear.asked, [])
        XCTAssertFalse(linear.driver.wantsClock)
        let changing = try Stage(scene("Mesh(.box); if shown { \(still) }", states: "state shown = true"))
        changing.draw()
        let grid = ParticleHeights3D.side * ParticleHeights3D.side * MemoryLayout<Float>.stride, kept = changing.driver.bufferBytes
        XCTAssertGreaterThan(kept, plain.driver.bufferBytes + grid)
        changing.set("shown", .bool(false))
        changing.draw()
        XCTAssertLessThan(changing.driver.bufferBytes, kept - grid)
        XCTAssertFalse(changing.driver.wantsClock)
        XCTAssertEqual(changing.driver.pixels, plain.driver.pixels)
    }

    func testParticlesAndGrassHideEachOtherByDepth() throws {
        let grass = "GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: [\"#00ff00\"], glyphs: \"i\").position([0.5, -0.5, 0.5])"
        for (depth, isParticle) in [(3.0, true), (-3.0, false)] {
            let stage = try Stage(scene("Light(.ambient, intensity: 1); \(grass); \(still).position([0, 0, \(depth)])"))
            stage.draw()
            let pixel = stage.pixel(47, 50)
            XCTAssertEqual(pixel.x > 100, isParticle, "\(pixel)")
            XCTAssertEqual(pixel.y > 100, !isParticle, "\(pixel)")
            XCTAssertEqual(Set(stage.asked), ["i", "o"])
        }
    }

    func testStreaksShowOnlyTheMiddleOfTheirGlyph() throws {
        for (stretch, hasInk) in [(0, true), (1, false)] {
            let stage = try Stage(scene("Particles3D(count: 20, area: 1, velocity: [0, -1, 0], life: 1, size: 0.3, stretch: \(stretch), lit: false)"))
            stage.driver.glyphMask = { _, width, height, _ in (0..<width * height).map { abs($0 % width * 2 - width) > width / 2 ? 255 : 0 } }
            stage.draw()
            XCTAssertEqual(stage.painted > 0, hasInk)
        }
    }

    func testEveryGlyphIsAskedForOnce() throws {
        let stage = try Stage(scene("Particles3D(count: 90, life: 60, glyphs: \"*+●\")"))
        for _ in 0..<3 {
            stage.draw()
            stage.driver.advance(1 / 60)
        }
        XCTAssertEqual(stage.asked.sorted(), ["*", "+", "●"])
    }

    func testEndlessPlacesAreLeftOut() throws {
        let heights = ParticleHeights3D()
        heights.rebuild(scene: Scene3DModel(), center: .zero, cell: 0.5)
        for place in [Float.infinity, -.infinity, .nan, 1e30, -1e30] { XCTAssertEqual(heights.height(place, place), 0) }
        let far = try Stage(scene("""
        Group { Group { Group { Mesh(.plane).size([900000, 1, 900000]).position([0, 0, 5]) }.scale(900000) }.scale(900000) }.scale(900000)
        Group { Group { Particles3D(count: 50, life: 60, collide: true, splash: true, velocity: [0, -5, 0]) }.position([900000, 900000, 900000]).scale(900000) }.scale(900000)
        \(still)
        """))
        far.driver.advance(1)
        XCTAssertTrue(far.draw())
        XCTAssertGreaterThan(far.painted, 100)
    }

    func testTheSameTimeDrawsTheSamePictureAndReleaseGivesItsBuffersBack() throws {
        let source = scene("Particles3D(count: 400, area: 4, life: 60, size: 0.3, color: \"#ff8800\")")
        let a = try Stage(source), b = try Stage(source)
        XCTAssertTrue(a.driver.draw(width: 400, height: 400))
        XCTAssertTrue(b.driver.draw(width: 400, height: 400))
        XCTAssertEqual(a.driver.pixels, b.driver.pixels)
        XCTAssertGreaterThan(a.driver.bufferBytes, 400 * 400 * 4)
        a.driver.release()
        XCTAssertLessThan(a.driver.bufferBytes, 1000)
        XCTAssertTrue(a.driver.draw(width: 400, height: 400))
        XCTAssertEqual(a.driver.pixels, b.driver.pixels)
    }

    func testTheWindAndTheGustOfTheSceneReachTheParticles() throws {
        let stage = try Stage(scene(still, ", gust: 2.5, fields: [.wind(vector: [3, 0, 0])]"))
        stage.draw()
        XCTAssertEqual(stage.driver.scene.gust, 2.5)
        XCTAssertEqual(stage.driver.scene.sceneWindVelocity, stage.driver.scene.wind)
        XCTAssertGreaterThan(stage.driver.scene.wind.x, 0)
    }
}
