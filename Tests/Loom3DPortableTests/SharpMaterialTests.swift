import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import XCTest

final class SharpMaterialTests: XCTestCase {
    private final class Stage {
        let runtime: LoomRuntime
        let driver: SceneDriver3D
        private let scene: Element

        init(turns: Int, color: String = "surface.local.x * 0.5 + 0.5", options: String = "", rules: String = "", nodes: String = "", trust: LoomTrust = .user) throws {
            let source = """
            shader made \"\"\"
            LOOM_MATERIAL(made) {
                float sum = 0;
                for (int i = 0; i < \(turns); i++) { for (int k = 0; k < \(turns); k++) { sum = sum * 0.5 + 0.25; } }
                return half4(half3((\(color)) * sum * 2), 1);
            }
            \"\"\"
            state side = 1
            \(rules)
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000"\(options)) {
                Mesh(geometry: ["positions": [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], "indices": [0, 1, 2, 0, 2, 3]]).scale(side).material(.shader("made"))
                \(nodes)
            }.frame(width: 100, height: 100)
            """
            let document = try LoomCompiler.compile(source, trust: trust)
            runtime = LoomRuntime(document: document, trust: trust)
            _ = runtime.flush()
            var found: Element? = runtime.root.kind == .scene3D ? runtime.root : nil
            runtime.root.forEachDescendant { if $0.kind == .scene3D { found = $0 } }
            scene = try XCTUnwrap(found)
            scene.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
            driver = SceneDriver3D(trust: trust, materials: SceneDriver3D.materials(in: document), handlers: Set(document.handlers.map(\.name))) { _, _ in }
            driver.sync(scene)
        }

        func draw() -> Bool { driver.draw(width: 100, height: 100) }

        func frame() -> Bool {
            driver.advance(1.0 / 60)
            return draw()
        }

        func change(_ side: Double) { set("side", .double(side)) }

        func set(_ name: String, _ value: Value) {
            runtime.set(name, value)
            _ = runtime.flush()
            driver.sync(scene)
        }

        func red(_ x: Int, _ y: Int) -> Int { Int(driver.pixels[(y * 100 + x) * 4]) }

        func roughest() -> Double {
            var worst = 0.0
            for y in 28..<72 {
                for x in 28..<72 {
                    let ideal: Double = ((Double(x) + 0.5) / 25 - 1) * 127.5
                    worst = max(worst, abs(Double(red(x, y)) - ideal))
                }
            }
            return worst
        }
    }

    func testAPictureAtRestGetsSharpInFramesOfLimitedWorkAndThenAsksForNoMore() throws {
        let stage = try Stage(turns: 90)
        XCTAssertTrue(stage.draw())
        XCTAssertGreaterThan(stage.roughest(), 2)
        var frames = 0
        while stage.driver.wantsClock, frames < 100 {
            let time = stage.driver.scene.time
            XCTAssertTrue(stage.frame())
            XCTAssertEqual(stage.driver.scene.time, time)
            let materials = stage.driver.raster.materials
            XCTAssertLessThanOrEqual(Double(materials.runs) * materials.machines[0].cost, RasterMaterials3D.work * 2)
            frames += 1
        }
        XCTAssertGreaterThan(frames, 1)
        XCTAssertLessThan(frames, 20)
        XCTAssertLessThanOrEqual(stage.roughest(), 1)
        XCTAssertFalse(stage.frame())
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testAPictureThatIsSharpFromTheStartAsksForNoFrames() throws {
        let stage = try Stage(turns: 8)
        XCTAssertTrue(stage.draw())
        XCTAssertLessThanOrEqual(stage.roughest(), 1)
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertFalse(stage.draw())
    }

    func testAChangeStartsAgainWithinTheLimitOfOneFrame() throws {
        let stage = try Stage(turns: 90)
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.frame())
        for i in 0..<4 {
            stage.change(0.99 - Double(i) / 100)
            XCTAssertTrue(stage.draw())
            let materials = stage.driver.raster.materials
            XCTAssertLessThanOrEqual(Double(materials.runs) * materials.machines[0].cost, RasterMaterials3D.work)
        }
        while stage.driver.wantsClock { XCTAssertTrue(stage.frame()) }
        let whole = try Stage(turns: 90)
        whole.change(0.96)
        XCTAssertTrue(whole.draw())
        while whole.driver.wantsClock { XCTAssertTrue(whole.frame()) }
        XCTAssertTrue(stage.driver.pixels == whole.driver.pixels)
    }

    func testAVignetteCoversThePictureOnceWhileItGetsSharp() throws {
        func sharp(_ turns: Int, _ options: String) throws -> Stage {
            let stage = try Stage(turns: turns, options: options, trust: .app)
            XCTAssertTrue(stage.draw())
            while stage.driver.wantsClock { XCTAssertTrue(stage.frame()) }
            return stage
        }
        let slow = try sharp(90, ", vignette: 0.8"), quick = try sharp(8, ", vignette: 0.8"), plain = try sharp(8, "")
        XCTAssertFalse(quick.driver.pixels == plain.driver.pixels)
        XCTAssertTrue(zip(slow.driver.pixels, quick.driver.pixels).allSatisfy { abs(Int($0) - Int($1)) <= 1 })
    }

    private func snowy(_ turns: Int) throws -> Stage {
        let stage = try Stage(turns: turns, options: ", paused: held", rules: "state held = false",
                              nodes: "Particles3D(count: 40, area: 2, life: 60, size: 0.3, velocity: [0, -1, 0], lit: false, color: \"#0000ff\", glyphs: \"o\")")
        stage.driver.glyphMask = { _, width, height, _ in [UInt8](repeating: 255, count: width * height) }
        return stage
    }

    private func flakes(_ stage: Stage) -> [Int: UInt8] {
        let pixels = stage.driver.pixels
        return Dictionary(uniqueKeysWithValues: (0..<100 * 100).compactMap { i in
            pixels[i * 4] == 0 && pixels[i * 4 + 1] == 0 && pixels[i * 4 + 2] > 0 ? (i, pixels[i * 4 + 2]) : nil
        })
    }

    func testParticlesFallOverAMaterialInBlocksAsOverASharpOne() throws {
        let slow = try snowy(90), quick = try snowy(8)
        var last: [Int: UInt8] = [:]
        for _ in 0..<5 {
            XCTAssertTrue(slow.frame())
            XCTAssertTrue(quick.frame())
            let shown = flakes(slow), materials = slow.driver.raster.materials
            XCTAssertGreaterThan(shown.count, 100)
            XCTAssertNotEqual(shown, last)
            XCTAssertEqual(shown, flakes(quick))
            XCTAssertLessThanOrEqual(Double(materials.runs) * materials.machines[0].cost, RasterMaterials3D.work)
            last = shown
        }
    }

    func testParticlesStandStillWhileTheMaterialBehindThemGetsSharp() throws {
        let slow = try snowy(90), quick = try snowy(8)
        for stage in [slow, quick] {
            for _ in 0..<3 { XCTAssertTrue(stage.frame()) }
            stage.set("held", .bool(true))
            _ = stage.draw()
        }
        let shown = flakes(slow)
        var frames = 0
        while slow.driver.wantsClock, frames < 100 {
            XCTAssertTrue(slow.frame())
            XCTAssertEqual(flakes(slow), shown)
            frames += 1
        }
        XCTAssertGreaterThan(frames, 1)
        XCTAssertFalse(slow.driver.wantsClock)
        XCTAssertFalse(quick.driver.wantsClock)
        XCTAssertTrue(zip(slow.driver.pixels, quick.driver.pixels).allSatisfy { abs(Int($0) - Int($1)) <= 1 })
    }

    func testAllBandsShowTheTimeOfTheFirstDrawThoughTheClockRuns() throws {
        let stage = try Stage(turns: 90, color: "u.time * 0.25", rules: "on tick(seconds) { }")
        stage.driver.advance(1)
        XCTAssertTrue(stage.draw())
        let first = stage.red(50, 50)
        XCTAssertGreaterThan(first, 0)
        for _ in 0..<40 { _ = stage.frame() }
        XCTAssertGreaterThan(stage.driver.scene.time, 0.6)
        XCTAssertEqual(Set((28..<72).map { stage.red(50, $0) }), [first])
    }

    func testThePictureIsTheSameInEveryRun() throws {
        func shots() throws -> [[UInt8]] {
            let stage = try Stage(turns: 90)
            return (0..<3).map { _ in
                XCTAssertTrue(stage.frame())
                return stage.driver.pixels
            }
        }
        XCTAssertEqual(try shots(), try shots())
    }

    func testAtRestTheCheapestGetSharpFirstAndNoneGetsCoarser() {
        let work = RasterMaterials3D.work, still = RasterMaterials3D.stillWork, nodes = (0..<3).map { _ in NSObject() }
        func detail(_ works: [Double], _ now: [RasterDetail3D]) -> [RasterDetail3D]? {
            let made = zip(nodes, zip(works, now)).map { node, one in
                RasterMaterial3D(node: ObjectIdentifier(node), slot: 0, arguments: [], model: (.zero, .zero, .zero), eye: .zero, localEye: .zero, light: .zero, viewport: .zero,
                                 time: 0, scale: 1, cost: 1, plain: RasterSurface3D(material: 1, roughness: 0, metalness: 0),
                                 blocks: SIMD8((0..<8).map { one.0 / Double(1 << (2 * $0)) }), detail: one.1)
            }
            return RasterMaterials3D.sharpened(made)
        }
        func blocks(_ steps: Int...) -> [RasterDetail3D] { steps.map { RasterDetail3D(step: $0) } }
        let plain = RasterDetail3D(step: 1, isPlain: true)
        XCTAssertNil(detail([work / 2, work / 2], blocks(1, 1)))
        XCTAssertEqual(detail([work * 3, work], blocks(4, 2)), blocks(1, 1))
        XCTAssertEqual(detail([still * 0.99, still * 1.5], blocks(16, 16)), blocks(1, 16))
        XCTAssertEqual(detail([still * 3], blocks(16)), blocks(2))
        XCTAssertEqual(detail([work * 9, .infinity, .nan], [plain, plain, plain]), [RasterDetail3D(), plain, plain])
        XCTAssertNil(detail([still * 300], blocks(16)))
    }

    func testNeighborsAreOnePixelApartInsideAFaceAndAtItsEdges() throws {
        let slope = "float2(fwidth(surface.local.x), abs(dfdx(surface.local.y - surface.local.x * 0.5)) + dfdy(surface.local.y) * -1.0)"
        for (turns, step) in [(10, 1), (90, 2)] {
            let stage = try Stage(turns: turns, color: "dot(\(slope), float2(5, 2.5))")
            XCTAssertTrue(stage.draw())
            XCTAssertEqual(stage.driver.raster.isRough, step > 1)
            var right = 0, flat = 0
            for y in 26..<74 {
                for x in 26..<74 {
                    let red = stage.red(x, y)
                    if abs(red - 89) <= 1 { right += 1 } else if red == 0 { flat += 1 }
                }
            }
            XCTAssertEqual(right + flat, 48 * 48)
            XCTAssertLessThanOrEqual(flat, step == 1 ? 0 : 48 * 5)
        }
    }

    private final class Painter: SceneMaterialRunner3D {
        let color: SIMD3<Float>
        init(_ color: SIMD3<Float>) { self.color = color }
        func bind(_ textures: [SceneMaterialTexture3D?]) -> Bool { true }
        func colors(_ batch: SceneMaterialBatch3D) -> [SIMD3<Float>] { Array(repeating: color, count: batch.lanes) }
    }

    func testAMaterialOfTheHostGetsFinerBlocksInTheSameShareOfWork() throws {
        let stage = try Stage(turns: 90)
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.raster.isRough)
        stage.driver.materialRunner = { _ in Painter(SIMD3(1, 0, 0)) }
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.raster.isRough)
    }

    func testARunnerOfTheHostShadesMaterialsAndTheMachineTheOthers() throws {
        let stage = try Stage(turns: 10)
        stage.driver.materialRunner = { $0.kind == .material ? Painter(SIMD3(1, 0, 0)) : nil }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(Set((28..<72).map { stage.red($0, 50) }), [255])
        stage.driver.release()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(Set((28..<72).map { stage.red($0, 50) }), [255])
        stage.driver.materialRunner = { _ in nil }
        XCTAssertTrue(stage.draw())
        XCTAssertLessThanOrEqual(stage.roughest(), 1)
    }
}
