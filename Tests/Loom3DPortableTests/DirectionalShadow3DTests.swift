@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import XCTest

final class DirectionalShadow3DTests: XCTestCase {
    private let driver = SceneDriver3D(trust: .app)

    private func stage(_ caster: String = "Mesh(.box).size([0.8, 1, 0.8]).position([boxX, 1, 0]).color(\"#e5484d\").castShadow(casts)") throws -> LoomTestPage {
        let document = try LoomCompiler.compile("""
        state sunX = 1.0
        state boxX = 0.0
        state shadowsOn = true
        state sunShadows = true
        state casts = true
        state receives = true
        state linearLight = false
        state strength = 0.65
        state ambient = 1.0
        Scene3D(camera: .ortho(size: 4, position: [0, 8, 0]), shadows: shadowsOn, linear: linearLight,
                shadowStrength: strength, shadowAmbient: ambient) {
            Light(.ambient, intensity: 0.2)
            Light(.directional, intensity: 0.9, direction: [sunX, -1, 0], shadow: sunShadows)
            Mesh(.plane).size([4, 1, 4]).material(.lambert("#ffffff")).castShadow(false).receiveShadow(receives)
            \(caster)
        }.frame(width: 100, height: 100)
        """)
        return LoomTestPage(document: document, trust: .app)
    }

    private func draw(_ runtime: LoomTestPage) throws {
        let container = try runtime.scene3D(100)
        driver.sync(container)
        XCTAssertTrue(driver.draw(width: 100, height: 100))
    }

    private func brightness(_ x: Int, _ y: Int = 50) -> Int {
        Int(driver.pixels[(y * driver.width + x) * 4])
    }

    func testReversingTheSunMovesTheShadowAcrossThePlane() throws {
        let runtime = try stage()
        try draw(runtime)
        let lit = brightness(25), shaded = brightness(75)
        XCTAssertGreaterThan(lit - shaded, 60)
        XCTAssertEqual(brightness(75, 35), lit, accuracy: 1)
        runtime.set("sunX", .double(-1))
        try draw(runtime)
        XCTAssertEqual(brightness(25), shaded, accuracy: 1)
        XCTAssertEqual(brightness(75), lit, accuracy: 1)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: 100, height: 100))
    }

    func testGlyphCutoutsAlsoCutTheirDirectionalShadow() throws {
        let runtime = try stage("Mesh(.box).size([0.8, 1, 0.8]).position([boxX, 1, 0]).material(.glyphs(\"#ffffff\", alphabet: \"X\", cutout: 0.5))")
        driver.glyphProvider = { _, w, h, _ in [UInt8](repeating: 255, count: w * h) }
        try draw(runtime)
        let shaded = brightness(75)
        XCTAssertGreaterThan(brightness(25) - shaded, 60)
        driver.glyphProvider = { _, w, h, _ in [UInt8](repeating: 0, count: w * h) }
        try draw(runtime)
        XCTAssertEqual(brightness(25), brightness(75), accuracy: 1)
        XCTAssertGreaterThan(brightness(75) - shaded, 60)
    }

    func testShadowSwitchesClearTheShadowAndRestoreIt() throws {
        let runtime = try stage()
        try draw(runtime)
        let shaded = brightness(75)
        for flag in ["shadowsOn", "sunShadows", "casts", "receives", "linearLight"] {
            let offValue = flag == "linearLight"
            runtime.set(flag, .bool(offValue))
            try draw(runtime)
            XCTAssertEqual(brightness(75), brightness(25), accuracy: 1, flag)
            XCTAssertGreaterThan(brightness(75) - shaded, 60, flag)
            runtime.set(flag, .bool(!offValue))
            try draw(runtime)
            XCTAssertEqual(brightness(75), shaded, accuracy: 1, flag)
        }
    }

    func testStrengthAndAmbientAffectOnlyTheShadowOnThePlane() throws {
        let runtime = try stage()
        runtime.set("strength", .double(1))
        try draw(runtime)
        XCTAssertEqual(brightness(75), 51, accuracy: 1)
        let lit = brightness(25)
        runtime.set("ambient", .double(0.5))
        try draw(runtime)
        XCTAssertEqual(brightness(75), 26, accuracy: 1)
        XCTAssertEqual(brightness(25), lit)
    }

    func testAPlaneWithNoCastersNeedsNoDepthMap() throws {
        let runtime = try stage("")
        try draw(runtime)
        XCTAssertLessThan(driver.bufferBytes, 4 << 20)
        let image = driver.pixels
        runtime.set("shadowsOn", .bool(false))
        try draw(runtime)
        XCTAssertEqual(driver.pixels, image)
    }

    func testVisibleGeometryGetsTheTriangleBudgetBeforeOffscreenCasters() throws {
        driver.scene.limits.triangles = 12
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 8])) {
            Mesh(.box).position([3, 0, 0])
            Mesh(.box).color("#ffffff")
        }.frame(width: 100, height: 100)
        """), trust: .app)
        try draw(runtime)
        XCTAssertGreaterThan(brightness(50), 90)
    }

    func testModelCardsCastTowardsTheLightInsteadOfTheCamera() throws {
        let mesh = ModelPreviewPayload.Mesh(positions: Array(repeating: [Float(0), 1, 0], count: 4).flatMap { $0 },
                                            normals: Array(repeating: [Float(0), 1, 0], count: 4).flatMap { $0 },
                                            texcoords: [], indices: [0, 1, 2, 0, 2, 3], material: 0,
                                            cards: [-0.4, -0.4, 0.4, -0.4, 0.4, 0.4, -0.4, 0.4])
        let material = ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: -1, lighting: .constant, isDoubleSided: false)
        let asset = try Model3DAsset(id: "card", payload: ModelPreviewPayload(meshes: [mesh], materials: [material], textures: []))
        driver.scene.modelResolver = { _, _ in asset }
        try draw(stage("Model(\"card\")"))
        XCTAssertLessThan(brightness(87), brightness(25) - 60)
        XCTAssertEqual(brightness(92), brightness(25), accuracy: 1)
    }

    func testMovingTheBoxJustOutsideTheViewStillCastsOntoThePlane() throws {
        let runtime = try stage()
        try draw(runtime)
        let lit = brightness(10), shaded = brightness(75)
        runtime.set("boxX", .double(-2.6))
        try draw(runtime)
        XCTAssertLessThan(brightness(10), lit - 60)
        XCTAssertEqual(brightness(75), lit, accuracy: 1)
        XCTAssertEqual(brightness(10), shaded, accuracy: 1)
        driver.release()
        XCTAssertLessThan(driver.bufferBytes, 1000)
    }

    private func filteredVisibility(_ depth: [Float], _ p: F4, _ bias: Float) -> Float {
        let side = Float(SceneShadows3D.mapSize)
        guard p.x > 0, p.x < side, p.y > 0, p.y < side, p.z < 1 else { return 1 }
        let fade = min(1, min(min(p.x, side - p.x), min(p.y, side - p.y)) * (24 / side))
        return 1 + (RasterShadow3D.filtered(depth, p.x, p.y, p.z - bias) - 1) * fade
    }

    private func block(_ depth: [Float], _ x: Float, _ y: Float, _ z: Float) -> Int32? {
        RasterShadow3D.nearer(depth, x, y, z).map(RasterShadow3D.bits)
    }

    func testBlockLookupsGiveTheFilteredVisibilityBitForBit() {
        let side = SceneShadows3D.mapSize
        let depth = (0..<side * side).map { i -> Float in
            let block = i / side / 5 * 31 + i % side / 7 * 17
            return Float(block % 4) / 4 + (block % 3 == 0 ? Float(i % 8) / 64 : 0)
        }
        var places: [Float] = [-1, 0, 1.25, 1.75, 2, 3.75, 20, 24, 255.75, 511.75, 1020, 1021.25, 1022.25, 1023, 1024, .nan, .infinity]
        places += places.flatMap { [$0.nextUp, $0.nextDown] }
        let depths: [Float] = [.nan, -.infinity, -1, -0.0, 0, 0.125, 0.25, 0.5, 0.75, 0.875, Float(1).nextDown, 1, 2, .infinity]
        var seed: UInt64 = 0x9e3779b97f4a7c15
        func next(_ count: Int) -> Int {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            return Int(seed >> 33) % count
        }
        func coordinate(_ kind: Int) -> Float {
            switch kind {
            case 0: return places[next(places.count)]
            case 1: return Float(next(1 << 9)) / 16
            case 2: return Float(side) - Float(next(1 << 9)) / 16
            default: return Float(next(1 << 30)) / Float(1 << 20)
            }
        }
        var lit = 0, shaded = 0, mixed = 0, edge = 0, faded = 0, outside = 0
        for step in 0..<200_000 {
            let x = coordinate(next(8)), y = coordinate(next(8))
            let z = step % 5 == 0 ? depths[next(depths.count)] : Float(next(1 << 24)) / Float(1 << 24)
            let p = F4(x, y, z, 0), bias: Float = step % 2 == 0 ? 0 : 0.001
            let expected = filteredVisibility(depth, p, bias), visibility = RasterShadow3D.visibility(depth, p, bias)
            XCTAssertEqual(visibility.bitPattern, expected.bitPattern, "\(p)")
            guard x > 0, x < Float(side), y > 0, y < Float(side), z < 1 else {
                outside += 1
                continue
            }
            if min(x, y, Float(side) - x, Float(side) - y) * 24 < Float(side) { faded += 1 }
            switch block(depth, x - 1.25, y - 1.25, z - bias) {
            case 0xffff?: lit += 1
            case 0?: shaded += 1
            case nil: edge += 1
            default: mixed += 1
            }
        }
        XCTAssertGreaterThan(min(min(lit, shaded, mixed), min(edge, faded, outside)), 5000)
    }

    func testBlockLookupsReadOnlyWholeBlocksInsideTheMap() {
        let side = SceneShadows3D.mapSize, last = Float(side - 4)
        var depth = [Float](repeating: 0.5, count: side * side)
        let all: Int32 = 0xffff
        XCTAssertEqual(block(depth, 0, 0, 0.25), all)
        XCTAssertEqual(block(depth, last, last, 0.25), all)
        XCTAssertEqual(block(depth, last.nextUp, 0.75, 0.25), all)
        XCTAssertEqual(block(depth, last, last, 0.5), 0)
        XCTAssertEqual(block(depth, 4, 4, .nan), 0)
        XCTAssertNil(block(depth, last + 1, 4, 0.25))
        XCTAssertNil(block(depth, 4, last + 1, 0.25))
        XCTAssertNil(block(depth, -0.5, 4, 0.25))
        XCTAssertNil(block(depth, 4, -0.5, 0.25))
        XCTAssertNil(block(Array(depth.dropLast()), last, last, 0.25))
        XCTAssertNil(block([], 0, 0, 0.25))
        for texel in 0..<16 {
            depth[(side - 4 + texel / 4) * side + side - 4 + texel % 4] = 0
            XCTAssertEqual(block(depth, last, last, 0.25), (all >> (texel + 1)) << (texel + 1))
        }
    }
}
