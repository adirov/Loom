@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import LoomSIMD
import XCTest

final class LinearRaster3DTests: XCTestCase {
    private static let side = 80

    private final class Stage {
        let runtime: LoomTestPage
        let driver: SceneDriver3D
        var pictures: [String: SceneSprite3D] = [:]
        private(set) var asked: [String] = []

        init(_ source: String, pictures: [String: SceneSprite3D] = [:], trust: LoomTrust = .app, model: Model3DAsset? = nil) throws {
            runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: trust)
            driver = SceneDriver3D(trust: trust)
            if let model { driver.scene.modelResolver = { _, _ in model } }
            self.pictures = pictures
            sync()
        }

        func sync() {
            let found = try? runtime.scene3D(40)
            if let found { driver.sync(found) }
        }

        @discardableResult
        func draw() -> Bool {
            driver.draw(width: LinearRaster3DTests.side, height: LinearRaster3DTests.side) { name in
                asked.append(name)
                return pictures[name]
            }
        }

        func at(_ x: Int, _ y: Int) -> [Int] { (0..<4).map { Int(driver.pixels[(y * LinearRaster3DTests.side + x) * 4 + $0]) } }

        var centre: [Int] { at(LinearRaster3DTests.side / 2, LinearRaster3DTests.side / 2) }
    }

    private static func picture(_ side: Int, _ color: (_ x: Int, _ y: Int) -> SIMD4<UInt8>) throws -> SceneSprite3D {
        let bytes = (0..<side * side).flatMap { at -> [UInt8] in
            let c = color(at % side, at / side)
            return [c.z, c.y, c.x, c.w]
        }
        return try XCTUnwrap(SceneSprite3D(width: side, height: side, bgra: bytes))
    }

    private static func half() throws -> SceneSprite3D { try picture(32) { x, _ in x < 16 ? SIMD4(255, 0, 0, 255) : SIMD4(0, 0, 255, 255) } }

    private func source(_ nodes: String, _ arguments: String = "") -> String {
        "Scene3D(camera: .perspective(fov: 45, position: [0, 0, 5], target: [0, 0, 0]), shadows: false, linear: true\(arguments)) { \(nodes) }.frame(width: 40, height: 40)"
    }

    private func shot(_ nodes: String, _ arguments: String = "", trust: LoomTrust = .app, model: Model3DAsset? = nil) throws -> Stage {
        let stage = try Stage(source(nodes, arguments), pictures: ["half": Self.half()], trust: trust, model: model)
        XCTAssertTrue(stage.draw())
        return stage
    }

    private func assertNear(_ a: [Int], _ b: [Int], _ tolerance: Int = 1, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(zip(a, b).allSatisfy { abs($0 - $1) <= tolerance }, "\(a) is not \(b)", file: file, line: line)
    }

    private let facing = ".size(3).rotation([90, 0, 0])"

    func testAmbientLightAndUnlitColorsAreExactInLinearLight() throws {
        XCTAssertEqual(try shot("Light(.ambient, intensity: 1) Mesh(.box).size(1).material(.unlit(\"#336699\"))").centre, [0x33, 0x66, 0x99, 255])
        assertNear(try shot("Light(.ambient, intensity: 0.5) Mesh(.box).size(1).material(.gloss(\"#ffffff\", roughness: 1))").centre, [188, 188, 188, 255])
        XCTAssertEqual(try shot("Mesh(.box).size(1)").at(2, 2), [0, 0, 0, 0])
        XCTAssertEqual(try shot("Mesh(.box).size(1)", ", background: \"#336699\"").at(2, 2), [0x33, 0x66, 0x99, 255])
    }

    func testAPointLightFallsWithTheSquareOfTheDistance() throws {
        func level(_ distance: Int) throws -> Float {
            let value = try shot("Light(.point, intensity: 4, range: 1000).position([0, 0, \(distance)]) Mesh(.plane)\(facing).material(.gloss(\"#ffffff\", roughness: 1))").centre[0]
            return SceneLight3D.linear(Float(value) / 255)
        }
        XCTAssertEqual(try level(4) / level(8), 4, accuracy: 0.3)
        XCTAssertGreaterThan(try shot("Light(.point, intensity: 2000, range: 1000).position([0, 0, 40]) Mesh(.plane)\(facing).material(.gloss(\"#808080\", roughness: 1))").centre[0], 120)
    }

    func testPicturesLieAndMoveOverASurfaceAndGlow() throws {
        func surface(_ map: String) throws -> Stage { try shot("Light(.ambient, intensity: 1) Mesh(.plane)\(facing).material(.gloss(\"#ffffff\", roughness: 1, \(map)))") }
        let still = try surface("texture: [\"asset\": \"half\", \"wrap\": \"repeat\"]")
        assertNear(still.at(30, 40), [255, 0, 0, 255])
        assertNear(still.at(50, 40), [0, 0, 255, 255])
        let slid = try surface("texture: [\"asset\": \"half\", \"wrap\": \"repeat\", \"offset\": [0.5, 0]]")
        assertNear(slid.at(30, 40), [0, 0, 255, 255])
        let glow = try shot("Light(.ambient, intensity: 0) Mesh(.plane)\(facing).material(.gloss(\"#000000\", emissive: \"half\", emission: 0.5, roughness: 1))")
        assertNear(glow.at(30, 40), [188, 0, 0, 255])
        assertNear(glow.at(50, 40), [0, 0, 188, 255])
    }

    func testAGlossySurfaceFollowsTheFormulaOfTheMetalShader() throws {
        typealias D3 = SIMD3<Double>
        func dot(_ a: D3, _ b: D3) -> Double { (a * b).sum() }
        func unit(_ a: D3) -> D3 { a / dot(a, a).squareRoot() }
        func linear(_ c: Double) -> Double { c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
        func encoded(_ c: Double) -> Int { Int(((c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - 0.055) * 255).rounded()) }
        let albedo = D3(linear(0x8A / 255), linear(0x6C / 255), 1), metal = 0.3, rough = 0.35, coat = 0.7, coatRough = 0.2, fill = 0.4
        let n = D3(0, 0, 1), eye = D3(0, 0, 5), f0 = D3(repeating: 0.04) * (1 - metal) + albedo * metal, a = rough * rough, ca = coatRough * coatRough
        func lobes(_ at: D3, _ towards: D3, _ power: Double) -> (D3, D3) {
            let view = unit(eye - at), nl = dot(n, towards), nv = dot(n, view), h = unit(towards + view), nh = dot(n, h), lh = dot(towards, h)
            func peak(_ spread: Double) -> Double { let s = spread * spread, d = nh * nh * (s - 1) + 1; return s / (d * d) }
            let visibility = 0.5 / (nl * (nv * nv * (1 - a * a) + a * a).squareRoot() + nv * (nl * nl * (1 - a * a) + a * a).squareRoot()), f = pow(1 - lh, 5)
            let layer = (0.04 + 0.96 * f) * coat
            let mirror: D3 = f0 + (D3(repeating: 1) - f0) * f, under: Double = peak(a) * visibility * (1 - layer) * (1 - layer), over: Double = layer * peak(ca) * 0.25 / (lh * lh)
            let base: D3 = mirror * under + D3(repeating: over)
            return (D3(repeating: power * nl), base * (power * nl))
        }
        let stage = try shot("""
        Light(.ambient, intensity: 0.2) Light(.directional, intensity: 0.4, direction: [0.3, -0.4, -1]) Light(.point, intensity: 3, range: 9).position([1, 1.5, 3])
        Mesh(.plane)\(facing).material(.gloss("#8a6cff", metalness: \(metal), roughness: \(rough), clearcoat: \(coat), coatRoughness: \(coatRough), fill: \(fill)))
        """)
        let reach = 5 * tan(22.5 * Double.pi / 180)
        for (x, y) in [(40, 40), (24, 30), (55, 28), (50, 60), (62, 52)] {
            let at = D3((Double(x) + 0.5) / 40 - 1, 1 - (Double(y) + 0.5) / 40, 0) * reach, to = D3(1, 1.5, 3) - at, squared = dot(to, to)
            let sun = lobes(at, -unit(D3(0.3, -0.4, -1)), 0.4), window = 1 - squared * squared / pow(9, 4), point = lobes(at, unit(to), 3 * window * window / squared)
            let matte = albedo * (1 - metal), nv = dot(n, unit(eye - at))
            let soft: D3 = D3(repeating: 1 - 0.2772 * a) + matte * (0.3631 * a), rim: Double = fill * (1 - (1 - 1.1 * a) * pow(1 - nv, 5))
            var color: D3 = matte * (sun.0 + point.0)
            color += sun.1 + point.1
            color += albedo * 0.2
            color += matte * soft * rim
            assertNear(stage.at(x, y), [encoded(min(color.x, 1)), encoded(min(color.y, 1)), encoded(min(color.z, 1)), 255])
        }
    }

    func testAnEdgeIsAveragedInLinearLight() throws {
        let camera = "camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: \"#000000\", linear: true"
        let stage = try Stage("Scene3D(\(camera)) { Mesh(.box).size([1.05, 2, 1]).material(.unlit(\"#ffffff\")) }.frame(width: 40, height: 40)")
        stage.draw()
        XCTAssertEqual(stage.at(49, 40), [255, 255, 255, 255])
        XCTAssertEqual(stage.at(50, 40), [188, 188, 188, 255])
        XCTAssertEqual(stage.at(51, 40), [0, 0, 0, 255])
    }

    func testASlidingPictureAsksForFramesAndAStillOneDoesNot() throws {
        func stage(_ slide: String, _ arguments: String = "") throws -> Stage {
            try shot("Light(.ambient, intensity: 1) Mesh(.plane)\(facing).material(.gloss(\"#ffffff\", texture: [\"asset\": \"half\", \"wrap\": \"repeat\"\(slide)]))", arguments)
        }
        let slide = ", \"slide\": [\"by\": [0.5, 0], \"span\": 0.4, \"every\": 9]"
        let still = try stage("")
        XCTAssertFalse(still.driver.wantsClock)
        XCTAssertFalse(still.draw())
        let sliding = try stage(slide)
        XCTAssertTrue(sliding.driver.wantsClock)
        assertNear(sliding.at(30, 40), [255, 0, 0, 255])
        for _ in 0..<5 { sliding.driver.advance(0.1) }
        XCTAssertTrue(sliding.draw())
        assertNear(sliding.at(30, 40), [0, 0, 255, 255])
        sliding.driver.advance(0.1)
        XCTAssertTrue(sliding.driver.wantsClock)
        XCTAssertFalse(sliding.draw(), "nothing moves until the next round")
        XCTAssertFalse(try stage(slide, ", paused: true").driver.wantsClock)
    }

    func testASurfaceWaitsForItsPicture() throws {
        let stage = try Stage(source("Light(.ambient, intensity: 1) Mesh(.plane)\(facing).material(.gloss(\"#ffffff\", texture: \"late\", emissive: \"half\"))"), pictures: ["half": Self.half()])
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.centre, [0, 0, 0, 0])
        XCTAssertFalse(stage.draw())
        stage.pictures["late"] = try Self.picture(4) { _, _ in SIMD4(0, 255, 0, 255) }
        XCTAssertTrue(stage.draw())
        assertNear(stage.at(30, 40), [255, 255, 0, 255])
        XCTAssertFalse(stage.draw())
        stage.driver.release()
        XCTAssertTrue(stage.draw())
        assertNear(stage.at(30, 40), [255, 255, 0, 255])
    }

    func testOnlyAppDocumentsGetPictures() throws {
        let stage = try shot("Light(.ambient, intensity: 1) Mesh(.plane)\(facing).material(.gloss(\"#ffffff\", texture: \"half\"))", trust: .untrusted)
        XCTAssertEqual(stage.centre, [0, 0, 0, 0])
        XCTAssertEqual(stage.asked, [])
    }

    func testAnOrdinarySceneDrawsGlossAsPbrAndReadsNoPicture() throws {
        func picture(_ material: String) throws -> Stage {
            let camera = "camera: .perspective(fov: 45, position: [0, 0, 5], target: [0, 0, 0])"
            let stage = try Stage("Scene3D(\(camera)) { Mesh(.sphere).size(2).material(\(material)) }.frame(width: 40, height: 40)", pictures: ["half": Self.half()])
            stage.draw()
            return stage
        }
        let gloss = try picture(".gloss(\"#8a6cff\", texture: [\"asset\": \"half\", \"slide\": [\"by\": [1, 0]]], roughness: 0.3, metalness: 0.2, clearcoat: 1, fill: 1)")
        XCTAssertEqual(gloss.driver.pixels, try picture(".pbr(\"#8a6cff\", roughness: 0.3, metalness: 0.2)").driver.pixels)
        XCTAssertEqual(gloss.asked, [])
        XCTAssertFalse(gloss.driver.wantsClock)
    }

    func testALinearSceneLeavesOutTerrainGlyphsAndFog() throws {
        let box = "Light(.ambient, intensity: 1) Mesh(.box).size(1).material(.unlit(\"#336699\"))"
        let plain = try shot(box).driver.pixels
        XCTAssertEqual(try shot(box + " Terrain(size: [16, 16], cell: 1, height: .flat(-1))").driver.pixels, plain)
        XCTAssertEqual(try shot(box, ", fog: [1, 2], fogColor: \"#ff0000\"").driver.pixels, plain)
    }

    func testAModelKeepsItsMaterialTextureAndBindPose() throws {
        let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                            texcoords: [0, 0, 1, 0, 1, 1, 0, 1], indices: [0, 1, 2, 0, 2, 3], material: 0)
        let material = ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: 0, lighting: .physicallyBased, isDoubleSided: false)
        let pixels = Data([200, 0, 0, 255, 0, 200, 0, 255, 0, 0, 0, 255, 200, 200, 200, 255])
        let sign = try Model3DAsset(id: "sign", payload: ModelPreviewPayload(meshes: [mesh], materials: [material], textures: [ModelPreviewPayload.Texture(width: 2, height: 2, pixels: pixels)]))
        let own = try shot("Light(.ambient, intensity: 1) Model(\"sign\")", model: sign)
        assertNear(own.at(30, 30), [200, 0, 0, 255], 30)
        assertNear(own.at(49, 30), [0, 200, 0, 255], 30)
        let ordinary = try Stage(source("Light(.ambient, intensity: 1) Model(\"sign\")").replacingOccurrences(of: "linear: true", with: "linear: false"), pictures: [:], model: sign)
        XCTAssertTrue(ordinary.draw())
        assertNear(ordinary.at(30, 30), [200, 0, 0, 255], 60)
        assertNear(ordinary.at(49, 30), [0, 200, 0, 255], 60)
        let covered = try shot("Light(.ambient, intensity: 1) Model(\"sign\").material(.gloss(\"#ffffff\", texture: \"half\"))", model: sign)
        assertNear(covered.at(32, 40), [255, 0, 0, 255])
        assertNear(covered.at(48, 40), [0, 0, 255, 255])

        let rig = try Model3DAsset(id: "rig", payload: DemoRig3D.payload()), clip = try XCTUnwrap(rig.clips.first)
        let moving = try shot("Model(\"rig\").play(\"\(clip.name)\")", model: rig), first = moving.driver.pixels
        XCTAssertTrue(first.contains { $0 != 0 })
        for _ in 0..<4 { moving.driver.advance(0.05) }
        moving.draw()
        XCTAssertEqual(moving.driver.pixels, first)
    }

    func testTheBackOfADoubleSidedModelIsLitFromItsOwnSide() throws {
        func shown(_ isDoubleSided: Bool, _ turn: Int) throws -> [Int] {
            let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1], texcoords: [0, 0, 1, 0, 1, 1, 0, 1], indices: [0, 1, 2, 0, 2, 3], material: 0)
            let material = ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: -1, lighting: .physicallyBased, isDoubleSided: isDoubleSided)
            let card = try Model3DAsset(id: "card", payload: ModelPreviewPayload(meshes: [mesh], materials: [material], textures: []))
            return try shot("Light(.directional, intensity: 0.5, direction: [0, 0, -1]) Model(\"card\").rotation([0, \(turn), 0])", model: card).centre
        }
        let front = try shown(true, 0)
        XCTAssertGreaterThan(front[0], 150)
        assertNear(try shown(true, 180), front)
        XCTAssertEqual(try shown(false, 180), [0, 0, 0, 0])
    }

    func testOnlyFourPointLightsCount() throws {
        func level(_ count: Int) throws -> Int {
            let lamps = (0..<count).map { _ in "Light(.point, intensity: 0.5, range: 9).position([0, 0, 2])" }.joined(separator: "\n")
            return try shot("\(lamps)\nMesh(.plane)\(facing).material(.gloss(\"#808080\", roughness: 1))").centre[0]
        }
        XCTAssertGreaterThan(try level(4), try level(3))
        XCTAssertEqual(try level(5), try level(4))
    }

    func testAPictureWrapsAndIsFilteredAsItsRecordSays() throws {
        let picture = try Self.picture(2) { x, _ in x == 0 ? SIMD4(255, 0, 0, 255) : SIMD4(0, 255, 0, 255) }
        func sample(_ u: Float, wrap: String, filter: String = "linear") throws -> F4 {
            let map = GlossMap3D(.record(LoomRecord(["asset": .string("a"), "wrap": .string(wrap), "filter": .string(filter)])))
            return RasterSampler3D(picture, try XCTUnwrap(map.picture), decodes: false).sample(SIMD2(u, 0.5))
        }
        let red = F4(1, 0, 0, 1), green = F4(0, 1, 0, 1), both = F4(0.5, 0.5, 0, 1)
        for (wrap, colors) in [("clamp", [red, red, both, green, green]), ("repeat", [red, both, both, both, red]), ("mirror", [green, red, both, green, green])] {
            XCTAssertEqual(try [-0.75, 0, 0.5, 1, 1.25].map { try sample($0, wrap: wrap) }, colors, wrap)
        }
        XCTAssertEqual(try sample(-0.75, wrap: "zero"), .zero)
        XCTAssertEqual(try sample(0, wrap: "zero"), red / 2)
        XCTAssertEqual(try sample(0.49, wrap: "clamp", filter: "nearest"), red)
        XCTAssertEqual(try sample(0.51, wrap: "clamp", filter: "nearest"), green)
        for u in [Float.nan, .infinity, -.greatestFiniteMagnitude, .greatestFiniteMagnitude] {
            for wrap in ["clamp", "repeat", "mirror", "zero"] { XCTAssertLessThanOrEqual(try sample(u, wrap: wrap).max(), 1) }
        }
    }

    func testAPictureMuchLargerThanItsSurfaceIsReduced() throws {
        let stripes = try Self.picture(64) { x, _ in x % 2 == 0 ? SIMD4(255, 255, 255, 255) : SIMD4(0, 0, 0, 255) }
        func picture(_ filter: String) throws -> Stage {
            let stage = try Stage(source("Light(.ambient, intensity: 1) Mesh(.plane)\(facing).material(.gloss(\"#ffffff\", texture: [\"asset\": \"stripes\", \"wrap\": \"repeat\", \"scale\": 8, \"filter\": \"\(filter)\"]))"), pictures: ["stripes": stripes])
            stage.draw()
            return stage
        }
        let smooth = try picture("trilinear")
        for x in 25..<55 { assertNear(smooth.at(x, 40), [128, 128, 128, 255]) }
        let sharp = try picture("linear")
        XCTAssertGreaterThan(Set((25..<55).map { sharp.at($0, 40)[0] }).count, 1)
    }

    func testSparksBlendOverAGlossySurfaceAndLeaveTheRestAlone() throws {
        let surface = "Light(.ambient, intensity: 0.2) Mesh(.sphere).size(3).material(.gloss(\"#8a6cff\", texture: \"half\", roughness: 0.3, fill: 0.5))"
        let plain = try shot(surface), sparkling = try Stage(source(surface + " Emitter3D(image: \"spark\", rate: 1, life: 9, velocity: 0, size: 0.2, warmUp: 1.5).position([0.5, 0, 2])", ", paused: true"),
                                                             pictures: ["half": Self.half(), "spark": Self.picture(4) { _, _ in SIMD4(0, 255, 0, 255) }])
        sparkling.draw()
        let changed = (0..<Self.side * Self.side).filter { sparkling.at($0 % Self.side, $0 / Self.side) != plain.at($0 % Self.side, $0 / Self.side) }
        XCTAssertTrue((40..<400).contains(changed.count))
        XCTAssertTrue(changed.allSatisfy { (40..<72).contains($0 % Self.side) && (24..<56).contains($0 / Self.side) })
        XCTAssertEqual(sparkling.at(56, 40), [0, 255, 0, 255])
    }
}
