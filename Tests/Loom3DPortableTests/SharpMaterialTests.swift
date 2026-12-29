import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import XCTest

final class SharpMaterialTests: XCTestCase {
    private final class Stage {
        let runtime: LoomTestPage
        let driver: SceneDriver3D
        private let scene: Element

        init(turns: Int, color: String = "surface.local.x * 0.5 + 0.5", options: String = "", rules: String = "", trust: LoomTrust = .user) throws {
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
            }.frame(width: 100, height: 100)
            """
            let document = try LoomCompiler.compile(source, trust: trust)
            runtime = LoomTestPage(document: document, trust: trust)
            scene = try runtime.scene3D(100)
            driver = SceneDriver3D(trust: trust, materials: SceneDriver3D.materials(in: document), handlers: Set(document.handlers.map(\.name))) { _, _ in }
            driver.sync(scene)
        }

        func draw() -> Bool { driver.draw(width: 100, height: 100) }

        func frame() -> Bool {
            driver.advance(1.0 / 60)
            return draw()
        }

        func change(_ side: Double) {
            runtime.set("side", .double(side))
            _ = runtime.sceneRoot
            driver.sync(scene, viewport: CGSize(width: 100, height: 100))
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
}
