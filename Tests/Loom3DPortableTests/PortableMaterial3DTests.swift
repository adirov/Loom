import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import XCTest

final class PortableMaterial3DTests: XCTestCase {
    private static let source = """
    shader sides \"\"\"
    LOOM_MATERIAL(sides) {
        float3 tint = surface.local.x < 0 ? float3(1, 0, 0) : loom_color(u.args[0]).rgb;
        float facing = dot(surface.localNormal, float3(0, 0, 1));
        float3 axis = surface.model * float3(1, 0, 0);
        return half4(half3(tint * facing * axis.x), 1);
    }
    \"\"\"
    Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000") {
        Mesh(geometry: ["positions": [-1, -1, 0, -0.2, -1, 0, -0.2, 1, 0, -1, 1, 0, 0.2, -1, 0, 1, -1, 0, 1, 1, 0, 0.2, 1, 0], "indices": [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]])
            .material(.shader("sides", args: ["#00FF00"]))
    }.frame(width: 100, height: 100)
    """

    private func draw(_ trust: LoomTrust, _ source: String = source) throws -> SceneDriver3D {
        let document = try LoomCompiler.compile(source, trust: trust)
        let runtime = LoomTestPage(document: document, trust: trust)
        let scene = try runtime.scene3D(100)
        let driver = SceneDriver3D(trust: trust, materials: SceneDriver3D.materials(in: document))
        driver.sync(scene)
        XCTAssertTrue(driver.draw(width: 100, height: 100))
        return driver
    }

    private func pixel(_ driver: SceneDriver3D, _ x: Int, _ y: Int) -> SIMD4<UInt8> { driver.pixel(x, y) }

    func testLoomShaderMaterialsShadeCustomGeometryOnTheCPUAtEveryTrust() throws {
        for trust in [LoomTrust.untrusted, .user, .app] {
            let driver = try draw(trust)
            XCTAssertEqual(pixel(driver, 35, 50), SIMD4(255, 0, 0, 255), "\(trust)")
            XCTAssertEqual(pixel(driver, 65, 50), SIMD4(0, 255, 0, 255), "\(trust)")
            XCTAssertEqual(pixel(driver, 5, 5), SIMD4(0, 0, 0, 255), "\(trust)")
        }
    }

    private static func material(_ body: String, _ nodes: String, camera: String = ".ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])") -> String {
        """
        shader made \"\"\"
        LOOM_MATERIAL(made) {
        \(body)
        }
        \"\"\"
        Scene3D(camera: \(camera), background: "#000000") {
            \(nodes)
        }.frame(width: 100, height: 100)
        """
    }

    private static let square = "[\"positions\": [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], \"indices\": [0, 1, 2, 0, 2, 3]]"

    func testAPatternStaysSharpInsideALargeFace() throws {
        let driver = try draw(.user, Self.material("return half4(half3(step(0.5, fract(surface.local.x * 2.5)), 0, 1), 1);", "Mesh(geometry: \(Self.square)).material(.shader(\"made\"))"))
        for x in 26 ..< 74 {
            let place: Double = ((Double(x) + 0.5) / 25 - 2) * 2.5, part = place - place.rounded(.down)
            for y in [30, 49, 70] { XCTAssertEqual(pixel(driver, x, y), SIMD4(part < 0.5 ? 0 : 255, 0, 255, 255), "\(x)") }
        }
    }

    func testEveryPixelOfASlantedFaceGetsItsOwnPlaceOnTheRayOfTheCamera() throws {
        let slanted = "Mesh(geometry: [\"positions\": [-1, -1, -1, 1, -1, 1, 1, 1, 1, -1, 1, -1], \"indices\": [0, 1, 2, 0, 2, 3]]).material(.shader(\"made\"))"
        let camera = ".perspective(fov: 40, position: [0, 0, 6], target: [0, 0, 0])"
        func shot(_ value: String) throws -> SceneDriver3D { try draw(.user, Self.material("float3 v = \(value); return half4(half3(v * v), 1);", slanted, camera: camera)) }
        let world = try shot("surface.world * 0.5 + 0.5"), local = try shot("surface.local * 0.5 + 0.5")
        let view = try shot("surface.view * 0.5 + 0.5"), localView = try shot("surface.localView * 0.5 + 0.5"), screen = try shot("float3(surface.screen, 0)")
        let slope = tan(20 * Double.pi / 180)
        var seen = 0
        for y in 0 ..< 100 {
            for x in 0 ..< 100 {
                let u = (Double(x) + 0.5) / 100, v = (Double(y) + 0.5) / 100
                let a: Double = (2 * u - 1) * slope, b: Double = (1 - 2 * v) * slope
                let away: Double = 6 / (1 + a)
                let place = SIMD3<Double>(a * away, b * away, a * away)
                guard abs(place.x) < 0.95, abs(place.y) < 0.95 else { continue }
                seen += 1
                let back = SIMD3<Double>(0, 0, 6) - place, length = (back * back).sum().squareRoot()
                let middle = place * 0.5 + 0.5, towards = back / length * 0.5 + 0.5
                let expected: [(SceneDriver3D, SIMD3<Double>)] = [(world, middle), (local, middle), (view, towards), (localView, towards), (screen, SIMD3<Double>(u, v, 0))]
                for (driver, value) in expected {
                    let shown = pixel(driver, x, y)
                    for i in 0 ..< 3 {
                        let level: Double = value[i] * value[i] * 255
                        XCTAssertEqual(Double(shown[i]), level, accuracy: 0.6, "\(x) \(y) \(i)")
                    }
                }
            }
        }
        XCTAssertGreaterThan(seen, 1000)
    }

    func testAValueThatIsTheSameAtAllCornersIsTheSameInsideTheFace() throws {
        let face = "Mesh(geometry: [\"positions\": [-1.1, -0.9, 0.3, 1.2, -1, 0.3, 0.9, 1.1, 0.3, -1, 1, 0.3], \"indices\": [0, 1, 2, 0, 2, 3]]).material(.shader(\"made\"))"
        for turns in [1, 64] {
            let body = "float sum = 0; for (int i = 0; i < \(turns); i++) { for (int k = 0; k < \(turns); k++) { sum = sum * 0.5 + 0.25; } } float z = surface.local.z; return half4(half3(z == 0.3 ? 1 : 0, z == 0.3 ? 0 : 1, sum), 1);"
            let driver = try draw(.user, Self.material(body, face, camera: ".perspective(fov: 40, position: [1.3, 0.7, 4], target: [0, 0, 0])"))
            let shown = (0 ..< 10_000).map { pixel(driver, $0 % 100, $0 / 100) }
            XCTAssertEqual(shown.count { $0.y > 0 }, 0)
            XCTAssertGreaterThan(shown.count { $0.x == 255 }, 1500)
        }
    }

    func testAPatternThatEndsExactlyAtTheSidesOfABoxHasNoStrayPixels() throws {
        for turns in [1, 64] {
            let body = "float sum = 0; for (int i = 0; i < \(turns); i++) { for (int k = 0; k < \(turns); k++) { sum = sum * 0.5 + 0.25; } } float3 side = step(0.9, abs(surface.localNormal)); float place = dot(abs(surface.local), side); return half4(half3(fract(place * 6) > 0 ? 1 : 0, sum * 2, dot(side, float3(0.25, 0.5, 1))), 1);"
            let driver = try draw(.user, Self.material(body, "Mesh(.box).size(2).rotation([25, 35, 10]).material(.shader(\"made\"))", camera: ".perspective(fov: 40, position: [0.4, 0.3, 5], target: [0, 0, 0])"))
            let shown = (0 ..< 10_000).map { pixel(driver, $0 % 100, $0 / 100) }
            XCTAssertEqual(shown.count { $0.x > 0 }, 0, "\(turns) turns")
            for level in [64, 128, 255] { XCTAssertGreaterThan(shown.count { abs(Int($0.z) - level) <= 1 }, 200, "\(turns) turns, side \(level)") }
        }
    }

    func testNormalsHaveLengthOneBetweenTheVertices() throws {
        let bent = "[\"positions\": [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], \"normals\": [-1, 0, 1, 1, 0, 1, 1, 0, 1, -1, 0, 1], \"indices\": [0, 1, 2, 0, 2, 3]]"
        for name in ["normal", "localNormal"] {
            let driver = try draw(.user, Self.material("return half4(half3(surface.\(name).z, length(surface.\(name)) * 0.5, 0), 1);", "Mesh(geometry: \(bent)).material(.shader(\"made\"))"))
            for x in 26 ..< 74 {
                let side: Double = (Double(x) + 0.5) / 25 - 2, level: Double = 255 / (1 + side * side).squareRoot(), shown = pixel(driver, x, 40)
                XCTAssertEqual(Double(shown.x), level, accuracy: 2, "\(name) \(x)")
                XCTAssertEqual(Double(shown.y), 127.5, accuracy: 1, "\(name) \(x)")
            }
        }
    }

    func testAFaceThatGoesBehindTheCameraKeepsItsPattern() throws {
        let floor = "Mesh(geometry: [\"positions\": [-9, -1, 9, 9, -1, 9, 9, -1, -9, -9, -1, -9], \"indices\": [0, 1, 2, 0, 2, 3]]).material(.shader(\"made\"))"
        let driver = try draw(.user, Self.material("return half4(half3(fract(surface.local.x), fract(surface.local.z), surface.world.y * -0.5), 1);", floor, camera: ".perspective(fov: 90, position: [0, 0, 2], target: [0, 0, 0])"))
        var seen = 0
        for y in 60 ..< 100 {
            for x in 0 ..< 100 {
                let down: Double = (Double(y) + 0.5) / 50 - 1, across: Double = (Double(x) + 0.5) / 50 - 1, away = 1 / down
                let place = SIMD2<Double>(across * away, 2 - away), part = place - place.rounded(.down)
                guard part.min() > 0.03, part.max() < 0.97, abs(place.x) < 8.9 else { continue }
                seen += 1
                XCTAssertEqual(Double(pixel(driver, x, y).x), part.x * 255, accuracy: 1.5, "\(x) \(y)")
                XCTAssertEqual(Double(pixel(driver, x, y).y), part.y * 255, accuracy: 1.5, "\(x) \(y)")
                XCTAssertEqual(Double(pixel(driver, x, y).z), 127.5, accuracy: 1, "\(x) \(y)")
            }
        }
        XCTAssertGreaterThan(seen, 1000)
    }

    func testAShaderSeesWhetherTheSceneCastsShadows() throws {
        for (shadows, expected) in [("true", 191.0), ("false", 64.0)] {
            let source = Self.material("return half4(half3(0.25 + 0.5 * u.light.w), 1);", "Mesh(geometry: \(Self.square)).material(.shader(\"made\"))")
            let driver = try draw(.user, source.replacingOccurrences(of: "background: \"#000000\"", with: "background: \"#000000\", shadows: \(shadows)"))
            XCTAssertEqual(Double(pixel(driver, 50, 50).x), expected, accuracy: 1, shadows)
        }
    }

    func testNodesWithOneShaderKeepTheirArgumentsAndColors() throws {
        let nodes = (0 ..< 10).map { i in
            "Mesh(geometry: [\"positions\": [-2, 0, 0, 2, 0, 0, 2, 0.2, 0, -2, 0.2, 0], \"indices\": [0, 1, 2, 0, 2, 3]]).position([0, \(Double(i) * 0.4 - 2), 0]).color(\"\(i % 2 == 0 ? "#FF0000" : "#00FF00")\").material(.shader(\"made\", args: [\(Double(i) / 10)]))"
        }
        let driver = try draw(.user, Self.material("return half4(half3(surface.color.xy, u.args[0].x), 1);", nodes.joined(separator: "\n")))
        for i in 0 ..< 10 {
            for x in [0, 37, 99] {
                let shown = pixel(driver, x, 97 - i * 10)
                XCTAssertEqual(SIMD2(shown.x, shown.y), i % 2 == 0 ? SIMD2(255, 0) : SIMD2(0, 255), "\(i)")
                XCTAssertEqual(Double(shown.z), Double(i) * 25.5, accuracy: 0.6, "\(i)")
            }
        }
    }

    func testAFlatFaceIsShadedOnceWhenItsShaderReadsNoPlace() throws {
        let box = "Mesh(.box).size(2).rotation([20, 30, 0]).color(\"#80C0FF\").material(.shader(\"made\", args: [0.5]))", mist = "Scene3D(mist: 1, fog: [1, 3], "
        let flat = "half3(abs(surface.normal) * 0.5 + abs(surface.localNormal) * 0.25 + surface.color.xyz * u.args[0].x * 0.5)"
        for source in [Self.material("return half4(\(flat), 1);", box), Self.material("return half4(\(flat), 1);", box).replacingOccurrences(of: "Scene3D(", with: mist)] {
            let once = try draw(.user, source), every = try draw(.user, source.replacingOccurrences(of: ", 1);", with: " + half3(surface.screen.x * 0), 1);"))
            XCTAssertGreaterThan(Set(stride(from: 0, to: 100, by: 1).map { pixel(once, $0, 50) }).count, 2)
            XCTAssertTrue(zip(once.pixels, every.pixels).allSatisfy { abs(Int($0) - Int($1)) <= 1 })
        }
        for (value, reads) in [("surface.normal.z", false), ("surface.color.x", false), ("surface.world.x", true), ("surface.local.x", true), ("surface.screen.x", true), ("surface.view.x", true), ("surface.localView.x", true)] {
            let program = SceneDriver3D.materials(in: try LoomCompiler.compile(Self.material("return half4(half3(\(value)), 1);", "Mesh(.box).material(.shader(\"made\"))"), trust: .user))["made"]
            let machine = try LoomShaderMachine(XCTUnwrap(program))
            XCTAssertEqual(RasterMaterials3D.isFlat(machine), !reads, value)
        }
        let ball = Self.material("return half4(half3(surface.normal.z), 1);", "Mesh(.sphere).size(3).material(.shader(\"made\"))"), round = try draw(.user, ball)
        XCTAssertGreaterThan(Set((20 ..< 80).map { pixel(round, $0, 50).x }).count, 20)
    }

    private final class Blocks {
        private let nodes = (0 ..< 60).map { _ in NSObject() }
        private let materials = RasterMaterials3D()

        func settled(_ works: [(pixels: Double, triangles: Double)]) -> [RasterMaterial3D] {
            var made = zip(nodes, works).map { node, work in
                RasterMaterial3D(node: ObjectIdentifier(node), slot: 0, arguments: [], model: (.zero, .zero, .zero), eye: .zero, localEye: .zero, light: .zero, viewport: .zero,
                                 time: 0, scale: 1, cost: 1, plain: RasterSurface3D(material: 1, roughness: 0, metalness: 0),
                                 blocks: SIMD8((0 ..< 8).map { min(work.pixels, work.pixels / Double(1 << (2 * $0)) + work.triangles) }))
            }
            materials.settle(&made)
            return made
        }

        func steps(_ works: [(pixels: Double, triangles: Double)]) -> [Int] { settled(works).map(\.step) }
        func plain(_ works: [(pixels: Double, triangles: Double)]) -> [Bool] { settled(works).map(\.isPlain) }
    }

    func testTheMostCostlyNodesGetTheLargestBlocks() {
        let limit = RasterMaterials3D.work
        XCTAssertEqual(Blocks().steps([]), [])
        XCTAssertEqual(Blocks().steps([(limit / 2, 0), (limit / 2, 0)]), [1, 1])
        XCTAssertEqual(Blocks().steps([(limit * 3, 0), (limit / 100, 0), (0, 0)]), [2, 1, 1])
        XCTAssertEqual(Blocks().steps(Array(repeating: (limit / 40, 0), count: 60)), Array(repeating: 2, count: 60))
        XCTAssertEqual(Blocks().steps([(limit * 240, 0), (limit / 100, 0)]), [16, 1])
        XCTAssertEqual(Blocks().steps([(limit * 9, limit * 0.9), (0, 0)]), [16, 1])
        XCTAssertEqual(Blocks().plain([(limit * 9, limit * 0.9), (limit / 100, limit / 200)]), [false, false])
        XCTAssertEqual(Blocks().plain([(limit * 9, limit * 0.6), (limit * 9, limit * 0.7), (limit / 100, limit / 200)]), [false, true, false])
        XCTAssertEqual(Blocks().plain([(.infinity, 0), (.nan, 0), (limit / 100, 0)]), [true, true, false])
    }

    func testTheWorkOfAllNodesTogetherStaysInTheLimit() {
        let limit = RasterMaterials3D.work
        func total(_ works: [(pixels: Double, triangles: Double)]) -> Double { Blocks().settled(works).reduce(0) { $1.isPlain ? $0 : $0 + $1.work } }
        XCTAssertLessThanOrEqual(total([(limit * 9, limit * 0.9), (limit * 0.9, 0)]), limit * 1.000001)
        var state: UInt64 = 11
        func random() -> Double {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Double(state >> 40) / Double(1 << 24)
        }
        for scene in 0 ..< 3000 {
            let works = (0 ..< 1 + scene % 60).map { _ in (pixels: limit * exp2(random() * 16 - 12), triangles: limit * exp2(random() * 14 - 14)) }
            XCTAssertLessThanOrEqual(total(works), limit * 1.000001, "\(scene)")
        }
    }

    func testANodeThatDrawsAsLambertDoesNotComeAndGo() {
        let limit = RasterMaterials3D.work, blocks = Blocks()
        var last: [Bool] = []
        for frame in 0 ..< 60 {
            let shown = blocks.plain((0 ..< 20).map { (limit * 9, limit * 0.055 * (1 + 0.05 * sin(Double(frame + $0)))) })
            XCTAssertTrue(shown.contains(true) && shown.contains(false))
            XCTAssertFalse(zip(last, shown).contains { $0 && !$1 }, "\(frame)")
            last = shown
        }
        XCTAssertEqual(blocks.plain((0 ..< 20).map { _ in (limit * 0.5, limit * 0.03) }), Array(repeating: false, count: 20))
    }

    func testBlocksDoNotFlickerWhenTheWorkSwaysOrANodeLeaves() {
        let limit = RasterMaterials3D.work
        for level in stride(from: 0.01, through: 0.4, by: 0.005) {
            let blocks = Blocks()
            var last: [Int] = []
            for frame in 0 ..< 60 {
                let sway = 1 + 0.05 * sin(Double(frame)), shown = blocks.steps((0 ..< (frame % 2 == 0 ? 20 : 19)).map { (limit * level * sway * (1 + Double($0) / 40), 0) })
                XCTAssertFalse(zip(shown, last).contains { $0 < $1 }, "\(level) \(frame)")
                last = shown
            }
        }
        let blocks = Blocks()
        XCTAssertEqual(blocks.steps([(limit * 1.1, 0)]), [2])
        XCTAssertEqual(blocks.steps([(limit * 0.9, 0)]), [2])
        XCTAssertEqual(blocks.steps([(limit * 0.7, 0)]), [1])
    }

    func testAFrameRunsItsShadersNoMoreThanTheLimitAllows() throws {
        func check(_ positions: [Double], _ turns: Int, _ name: String, camera: String = ".ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])") throws -> Int {
            let body = "float sum = 0; for (int i = 0; i < \(turns); i++) { for (int k = 0; k < \(turns); k++) { sum = sum * 0.5 + 0.25; } } return half4(half3(surface.local * sum), 1);"
            let driver = try draw(.user, Self.material(body, "Mesh(geometry: [\"positions\": \(positions.map { ($0 * 10_000).rounded() / 10_000 })]).material(.shader(\"made\"))", camera: camera)), materials = driver.raster.materials
            XCTAssertLessThanOrEqual(Double(materials.runs) * (materials.machines.first?.cost ?? 0), RasterMaterials3D.work, name)
            return materials.runs
        }
        let strips = (0 ..< 100).flatMap { i -> [Double] in
            let left = Double(i) / 25 - 2, right = left + 0.04
            return [left, -2, 0, right, -2, 0, right, 2, 0, left, -2, 0, right, 2, 0, left, 2, 0]
        }
        let every = try check(strips, 1, "strips")
        XCTAssertGreaterThan(every, 10_000)
        XCTAssertLessThanOrEqual(every, 20_000)
        XCTAssertGreaterThan(try check(strips, 24, "costly strips"), 0)
        func strip(_ low: Double, _ high: Double) -> [Double] { [-2, low, 0, 2, low, 0, 2, high, 0, -2, low, 0, 2, high, 0, -2, high, 0] }
        let small = (0 ..< 6).flatMap { i -> [Double] in
            let left = Double(i) / 4 - 1, right = left + 0.2
            return [left, 1, 0, right, 1, 0, right, 1.2, 0]
        }
        let halves = [strip(-0.02, 0), small, strip(-0.04, -0.02)].flatMap { $0 }
        let thin = try check(halves, 1, "two strips in one row of pixels")
        XCTAssertGreaterThan(thin, 200)
        XCTAssertLessThanOrEqual(thin, 450)
        for turns in [1, 8, 24] {
            let behind = try check([-9, -1, 9, 9, -1, 9, 9, -1, -9, -9, -1, 9, 9, -1, -9, -9, -1, -9], turns, "a floor behind the camera, \(turns) turns",
                                   camera: ".perspective(fov: 90, position: [0, 0, 2], target: [0, 0, 0])")
            XCTAssertGreaterThan(behind, 0)
        }
        var state: UInt64 = 7
        func random() -> Double {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Double(state >> 40) / Double(1 << 24) * 4 - 2
        }
        for (count, turns) in [(1, 24), (4, 24), (30, 8), (30, 16), (30, 24), (300, 4), (300, 8), (300, 16)] {
            _ = try check((0 ..< count * 3).flatMap { _ in [random(), random(), random()] }, turns, "\(count) triangles, \(turns) turns")
        }
    }

    func testABufferCountIncludesTheShadersAndEndsWithTheScene() throws {
        let square = "Mesh(geometry: \(Self.square))", shaded = try draw(.user, Self.material("return half4(half3(surface.local), 1);", square + ".material(.shader(\"made\"))"))
        XCTAssertGreaterThan(shaded.raster.materials.bytes, 0)
        XCTAssertGreaterThan(shaded.bufferBytes, try draw(.user, Self.material("return half4(1);", square)).bufferBytes)
        shaded.release()
        XCTAssertEqual(shaded.bufferBytes, 0)
    }

    func testACostlyMaterialIsShadedInBlocksAndATooCostlyOneDrawsAsLambert() throws {
        func body(_ turns: Int) -> String {
            "float sum = 0; for (int i = 0; i < \(turns); i++) { for (int k = 0; k < \(turns); k++) { sum = sum * 0.5 + 0.25; } } return half4(half3((surface.local.xy * 0.5 + 0.5) * sum * 2, 0), 1);"
        }
        func level(_ at: Int) -> Double { ((Double(at) + 0.5) / 25 - 2) * 127.5 + 127.5 }
        let square = "Mesh(geometry: \(Self.square)).material(.shader(\"made\"))"
        let fine = try draw(.user, Self.material(body(8), square)), coarse = try draw(.user, Self.material(body(150), square))
        for y in 28 ..< 72 {
            let row: Int = y / 4 * 4
            for x in 28 ..< 72 {
                let column: Int = x / 4 * 4
                XCTAssertEqual(Double(pixel(fine, x, y).x), level(x), accuracy: 1, "\(x) \(y)")
                XCTAssertEqual(Double(pixel(coarse, x, y).x), level(column + 2), accuracy: 1, "\(x) \(y)")
                XCTAssertEqual(Double(pixel(coarse, x, y).y), 255 - level(row + 2), accuracy: 1, "\(x) \(y)")
            }
        }
        let row = (0 ..< 16).map { "Mesh(geometry: \(Self.square)).scale(0.25).position([\(Double($0 % 4) - 1.5), \(Double($0 / 4) - 1.5), 0]).color(\"#FF0000\").material(.shader(\"made\"))" }.joined(separator: "\n")
        let many = try draw(.user, Self.material(body(44), row))
        for i in 0 ..< 16 {
            let shown = pixel(many, 12 + i % 4 * 25, 87 - i / 4 * 25)
            XCTAssertEqual(Double(shown.x), 127.5, accuracy: 35, "\(i)")
            XCTAssertEqual(Double(shown.y), 127.5, accuracy: 35, "\(i)")
        }
        func spheres(_ side: Int) -> String {
            (0 ..< side * side).map { i in
                let size: Double = 4 / Double(side), column = Double(i % side) + 0.5, row = Double(i / side) + 0.5
                let x: Double = column * size - 2, y: Double = row * size - 2
                return "Mesh(.sphere).size(\(size)).position([\(x), \(y), 0]).material(.shader(\"made\"))"
            }.joined(separator: "\n")
        }
        func whites(_ side: Int, _ turns: Int) throws -> Int {
            let green = body(turns).replacingOccurrences(of: "half3((surface.local.xy * 0.5 + 0.5) * sum * 2, 0)", with: "half3(0, sum * 2, surface.local.x * 0)")
            XCTAssertTrue(green.contains("half3(0, sum"))
            let driver = try draw(.user, Self.material(green, spheres(side))), step = 100 / side, materials = driver.raster.materials
            XCTAssertLessThanOrEqual(Double(materials.runs) * materials.machines[0].cost, RasterMaterials3D.work)
            return (0 ..< side * side).count { i in
                let x: Int = i % side * step + step / 2, y: Int = i / side * step + step / 2
                return pixel(driver, x, y).x > 0
            }
        }
        XCTAssertEqual(try whites(5, 24), 0)
        let squares = (0 ..< 64).map { i -> String in
            let x: Double = Double(i % 8) * 0.5 - 1.75, y: Double = Double(i / 8) * 0.5 - 1.75
            return "Mesh(geometry: \(Self.square)).scale(0.24).position([\(x), \(y), 0]).material(.shader(\"made\"))"
        }.joined(separator: "\n")
        let slow = body(190).replacingOccurrences(of: "half3((surface.local.xy * 0.5 + 0.5) * sum * 2, 0)", with: "half3(0, sum * 2, surface.local.x * 0)")
        let held = try draw(.user, Self.material(slow, squares))
        for i in 0 ..< 64 {
            let x: Int = i % 8 * 25 / 2 + 6, y: Int = i / 8 * 25 / 2 + 6
            let shown = pixel(held, x, y)
            XCTAssertEqual(SIMD3(shown.x, shown.y, shown.z), SIMD3(0, 255, 0), "\(i)")
        }
        let lost = try whites(14, 250)
        XCTAssertGreaterThan(lost, 0)
        XCTAssertLessThan(lost, 196)
    }

    func testCustomMaterialReturnsItsOwnColorInMist() throws {
        for shader in [Self.source, Self.source.replacingOccurrences(of: "tint * facing", with: "tint * abs(surface.local.x) * facing")] {
            let wet = shader.replacingOccurrences(of: "Scene3D(", with: "Scene3D(mist: 1, fog: [1, 3], ")
            let clear = try draw(.app, shader)
            let mist = try draw(.app, wet)
            XCTAssertGreaterThan(pixel(clear, 35, 60).x, 50)
            XCTAssertTrue(clear.pixels == mist.pixels)
        }
    }

    func testSpritesDrawBehindAndInFrontOfMeshesOnTheCPU() throws {
        let source = #"""
        shader paint """
        LOOM_INSTANCE(paint) { return half4(half3(instance.args.rgb), 1.0h); }
        """
        shader paintPlace """
        LOOM_PLACE(paintPlace) {
            float4 at = u.args[0];
            return float4x4(float4(u.size.x * at.x, u.size.y * at.y, u.size.y * at.z, 0.0), u.args[1], float4(0.0), float4(1.0, 0.0, 0.0, 0.0));
        }
        """
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "clear", shadows: false) {
            Sprites3D("paint", [0.5, 0.5, 0.8, 0], [1, 0, 0, 1], instances: 1, place: "paintPlace", depth: .back)
            Mesh(.box).size([1, 1, 1]).material(.unlit).color("#00FF00")
            Sprites3D("paint", [0.5, 0.5, 0.1, 0], [0, 0, 1, 1], instances: 1, place: "paintPlace", depth: .front)
        }.frame(width: 100, height: 100)
        """#
        for trust in [LoomTrust.user, .app] {
            let driver = try draw(trust, source)
            XCTAssertEqual(pixel(driver, 15, 50), SIMD4(255, 0, 0, 255), "\(trust): the back sprite shows around the mesh")
            XCTAssertEqual(pixel(driver, 42, 50), SIMD4(0, 255, 0, 255), "\(trust): the mesh covers the back sprite")
            XCTAssertEqual(pixel(driver, 50, 50), SIMD4(0, 0, 255, 255), "\(trust): the front sprite covers the mesh")
            XCTAssertEqual(pixel(driver, 2, 2), SIMD4(0, 0, 0, 0), "\(trust)")
        }
    }

    func testCameraShiftMovesThePictureWithoutChangingItsPerspective() throws {
        func scene(_ shift: String) -> String {
            """
            Scene3D(camera: .perspective(fov: 40, position: [0, 0, 6], target: [0, 0, 0]\(shift)), background: "#000000") {
                Light(.ambient, intensity: 1)
                Mesh(geometry: ["positions": [-0.4, -0.4, 0, 0.4, -0.4, 0, 0.4, 0.4, 0, -0.4, 0.4, 0], "indices": [0, 1, 2, 0, 2, 3]]).material(.unlit("#FFFFFF"))
            }.frame(width: 100, height: 100)
            """
        }
        func rows(_ driver: SceneDriver3D, at x: Int) -> [Int] { (0 ..< 100).filter { pixel(driver, x, $0).x > 128 } }
        func columns(_ driver: SceneDriver3D, at y: Int) -> [Int] { (0 ..< 100).filter { pixel(driver, $0, y).x > 128 } }
        let centred = try draw(.user, scene(""))
        let raised = try draw(.user, scene(", shift: [0.2, 0.5]"))
        let lit = rows(centred, at: 50), up = rows(raised, at: 60)
        XCTAssertFalse(lit.isEmpty)
        XCTAssertEqual(up.count, lit.count)
        XCTAssertEqual(try XCTUnwrap(lit.first) - XCTUnwrap(up.first), 25)
        let wide = columns(centred, at: 50), moved = columns(raised, at: 25)
        XCTAssertEqual(moved.count, wide.count)
        XCTAssertEqual(try XCTUnwrap(moved.first) - XCTUnwrap(wide.first), 10)
    }

    func testCustomGeometryIsValidatedAndCached() throws {
        XCTAssertNil(CustomMesh3D.data(.record(LoomRecord(["positions": .list([.int(0), .int(0)])]))))
        XCTAssertNil(CustomMesh3D.data(.record(LoomRecord(["positions": .list((0 ..< 9).map { .int($0) }), "indices": .list([.int(0), .int(1), .int(9)])]))))
        XCTAssertNil(CustomMesh3D.data(.record(LoomRecord(["positions": .list((0 ..< 9).map { .int($0) }), "normals": .list([.int(0)])]))))
        XCTAssertNil(CustomMesh3D.data(.record(LoomRecord(["positions": .list([.double(.infinity)] + (0 ..< 8).map { .int($0) })]))))
        let triangle = Value.record(LoomRecord(["positions": .list([0, 0, 0, 1, 0, 0, 0, 1, 0].map { .int($0) }), "colors": .list([1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1].map { .int($0) })]))
        let data = try XCTUnwrap(CustomMesh3D.data(triangle))
        XCTAssertEqual(data.triangles, 1)
        XCTAssertEqual(data.vertices[0].color, 0xFF00_00FF)
        XCTAssertEqual(MeshEntry.unpackedNormal(data.vertices[0].normal).z, 1, accuracy: 0.01)
        XCTAssertTrue(MeshLibrary.custom(triangle) === MeshLibrary.custom(triangle))
    }

    func testConstantGeometryIsPackedOnceAndDecodesToTheSameMesh() throws {
        let triangle = Value.record(LoomRecord(["positions": .list([0, 0, 0, 1, 0, 0, 0, 1, 0].map { .int($0) }), "normals": .list([0, 0, 1, 0, 0, 1, 0, 0, 1].map { .int($0) }), "colors": .list([1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1].map { .int($0) }), "indices": .list([0, 1, 2].map { .int($0) })]))
        let packed = try XCTUnwrap(LoomMeshGeometry(triangle)).packed
        XCTAssertEqual(LoomMeshGeometry(.string(packed)), LoomMeshGeometry(triangle))
        XCTAssertEqual(try XCTUnwrap(CustomMesh3D.data(.string(packed))).vertices, try XCTUnwrap(CustomMesh3D.data(triangle)).vertices)
        XCTAssertNil(LoomMeshGeometry(.string("loom.mesh1:AAAA")))
        XCTAssertNil(LoomMeshGeometry(.string(String(packed.dropLast(8)))))
        XCTAssertNil(LoomMeshGeometry(.string("other:" + packed)))
        var generator = SystemRandomNumberGenerator()
        for length in stride(from: 16, through: 160, by: 4) {
            let bytes = (0 ..< length).map { _ in UInt8.random(in: 0 ... 255, using: &generator) }
            if let mesh = LoomMeshGeometry(.string("loom.mesh1:" + Data(bytes).base64EncodedString())) {
                XCTAssertTrue((mesh.positions + (mesh.normals ?? []) + (mesh.colors ?? [])).allSatisfy(\.isFinite))
                _ = CustomMesh3D.data(.string(mesh.packed))
            }
        }
        let document = try LoomCompiler.compile("Scene3D { Mesh(geometry: [\"positions\": [0, 0, 0, 1, 0, 0, 0, 1, 0]]) }", trust: .user)
        XCTAssertTrue(String(describing: document).contains("loom.mesh1:"))
        XCTAssertFalse(String(describing: document).contains("positions"))
    }

    func testMeshGeometryTakesOnlyItsKeys() {
        XCTAssertThrowsError(try LoomCompiler.compile("Scene3D { Mesh(geometry: [\"points\": [1]]) }"))
    }
}
