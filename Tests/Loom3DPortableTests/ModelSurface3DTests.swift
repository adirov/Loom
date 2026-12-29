@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import XCTest

final class ModelSurface3DTests: XCTestCase {
    private typealias Payload = ModelPreviewPayload
    private let driver = SceneDriver3D(trust: .app)

    private func quad(z: Float, side: Float = 1, material: Int32, flipped: Bool = false, reach: Float = 1) -> Payload.Mesh {
        Payload.Mesh(positions: [-side, -side, z, side, -side, z, side, side, z, -side, side, z], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                     texcoords: [0, 0, reach, 0, reach, 1, 0, 1], indices: flipped ? [2, 1, 0, 3, 2, 0] : [0, 1, 2, 0, 2, 3], material: material)
    }

    private func paint(_ color: SIMD4<Float>, texture: Int32 = -1, doubleSided: Bool = false, coverage: Payload.Coverage = .opaque,
                       wrap: Payload.Wrap = .init(), emission: Payload.Emission = .init(), lighting: Payload.Lighting = .constant) -> Payload.Material {
        Payload.Material(color: color, metalness: 0, roughness: 1, texture: texture, lighting: lighting, isDoubleSided: doubleSided,
                         coverage: coverage, wrap: wrap, emission: emission)
    }

    private func draw(_ meshes: [Payload.Mesh], _ materials: [Payload.Material], _ pixels: [UInt8] = [], skeleton: Payload.Skeleton? = nil, clips: [Payload.AnimationClip] = [], modifiers: String = "", fog: String = "",
                      lights: String = "Light(.ambient, intensity: 0) Light(.directional, intensity: 0, direction: [0, 0, -1])",
                      camera: String = ".ortho(size: 4, position: [0, 0, 5], target: [0, 0, 0])", shadows: Bool = false) throws {
        let textures = pixels.isEmpty ? [] : [Payload.Texture(width: pixels.count / 4, height: 1, pixels: Data(pixels))]
        let asset = try Model3DAsset(id: "model", payload: Payload(meshes: meshes, materials: materials, textures: textures, skeleton: skeleton, animations: clips))
        driver.scene.modelResolver = { _, _ in asset }
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        Scene3D(camera: \(camera), background: "#0000ff", shadows: \(shadows)\(fog)) {
            \(lights.replacingOccurrences(of: ") Light", with: ")\n            Light"))
            Model("model")\(modifiers)
        }.frame(width: 100, height: 100)
        """), trust: .app)
        let container = try runtime.scene3D(100)
        driver.sync(container)
        XCTAssertTrue(driver.draw(width: 100, height: 100))
    }

    private func pixel(_ x: Int, _ y: Int = 50) -> [UInt8] {
        let at = (y * driver.width + x) * 4
        return Array(driver.pixels[at..<at + 4])
    }

    private func assertPixel(_ x: Int, _ color: [Int], accuracy: Int = 2, line: UInt = #line) {
        for (part, wanted) in zip(pixel(x), color) { XCTAssertEqual(Int(part), wanted, accuracy: accuracy, "\(pixel(x))", line: line) }
    }

    func testACutoutLeavesHolesWhereItsTextureIsClear() throws {
        let pixels: [UInt8] = [255, 0, 0, 255, 0, 0, 0, 0]
        try draw([quad(z: 0, material: 0)], [paint([1, 1, 1, 1], texture: 0, coverage: .mask(cutoff: 0.5))], pixels)
        assertPixel(38, [255, 0, 0, 255])
        assertPixel(62, [0, 0, 255, 255])
        try draw([quad(z: 0, material: 0)], [paint([1, 1, 1, 1], texture: 0)], pixels)
        assertPixel(62, [0, 0, 0, 255])
    }

    func testAnEdgeOfACutoutKeepsTheColorOfItsTexture() throws {
        try draw([quad(z: 0, material: 0)], [paint([1, 1, 1, 1], texture: 0, coverage: .mask(cutoff: 0.1))], [255, 0, 0, 255, 0, 0, 0, 0])
        assertPixel(52, [255, 0, 0, 255])
    }

    func testBlendedSurfacesMixWithWhatIsBehindThemInAnyOrder() throws {
        let red = paint([1, 0, 0, 0.5], coverage: .blend), green = paint([0, 1, 0, 0.5], coverage: .blend), white = paint([1, 1, 1, 1])
        for meshes in [[quad(z: 1, material: 0), quad(z: 0, material: 1)], [quad(z: 0, material: 1), quad(z: 1, material: 0)]] {
            try draw(meshes, [red, green, white])
            assertPixel(50, [128, 64, 64, 255])
            try draw(meshes + [quad(z: 0.5, material: 2)], [red, green, white])
            assertPixel(50, [255, 128, 128, 255])
        }
    }

    func testTheBackOfABlendedSurfaceIsDrawnOnlyWhenItHasTwoSides() throws {
        try draw([quad(z: 0, material: 0, flipped: true)], [paint([1, 0, 0, 0.5], coverage: .blend)])
        assertPixel(50, [0, 0, 255, 255])
        try draw([quad(z: 0, material: 0, flipped: true)], [paint([1, 0, 0, 0.5], doubleSided: true, coverage: .blend)])
        assertPixel(50, [128, 0, 128, 255])
        try draw([quad(z: 0, material: 0)], [paint([1, 0, 0, 0.5], doubleSided: true, coverage: .blend)])
        assertPixel(50, [128, 0, 128, 255])
    }

    func testEmissionShinesWithoutLight() throws {
        let pixels: [UInt8] = [255, 255, 255, 255, 0, 0, 0, 255]
        try draw([quad(z: 0, material: 0)], [paint([1, 1, 1, 1], lighting: .physicallyBased)])
        assertPixel(50, [0, 0, 0, 255])
        try draw([quad(z: 0, material: 0)], [paint([1, 1, 1, 1], emission: .init(color: [1, 0.5, 0], texture: 0), lighting: .physicallyBased)], pixels)
        assertPixel(37, [255, 128, 0, 255], accuracy: 4)
        assertPixel(62, [0, 0, 0, 255], accuracy: 4)
        try draw([quad(z: 0, material: 0)], [paint([1, 1, 1, 1], emission: .init(color: [0, 0.5, 0]), lighting: .lambert)])
        assertPixel(50, [0, 128, 0, 255])
    }

    func testVertexColorsTintTheMaterial() throws {
        var mesh = quad(z: 0, material: 0)
        mesh.colors = [255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255]
        try draw([mesh], [paint([1, 0.5, 1, 1])])
        assertPixel(27, [245, 5, 0, 255], accuracy: 8)
        assertPixel(50, [128, 64, 0, 255], accuracy: 4)
        mesh.colors = [UInt8](repeating: 128, count: 16)
        try draw([mesh], [paint([1, 0, 0, 1], coverage: .blend)])
        assertPixel(50, [64, 0, 127, 255])
        try draw([mesh], [paint([1, 0, 0, 1], coverage: .mask(cutoff: 0.6))])
        assertPixel(50, [0, 0, 255, 255])
    }

    func testTexturesClampAndMirror() throws {
        let pixels: [UInt8] = [255, 0, 0, 255, 0, 255, 0, 255]
        for (wrap, color) in [(Payload.Wrap.Mode.repeat, [255, 0, 0, 255]), (.clamp, [0, 255, 0, 255]), (.mirror, [0, 255, 0, 255])] {
            try draw([quad(z: 0, material: 0, reach: 2)], [paint([1, 1, 1, 1], texture: 0, wrap: .init(u: wrap))], pixels)
            assertPixel(56, color, accuracy: 6)
        }
        try draw([quad(z: 0, material: 0, reach: 2)], [paint([1, 1, 1, 1], texture: 0, wrap: .init(u: .mirror))], pixels)
        assertPixel(70, [255, 0, 0, 255], accuracy: 6)
    }

    func testOnlyTheNearestSixteenLayersAreBlendedAndTheRestIsSolid() throws {
        let layers = (0..<3000).map { quad(z: Float($0) / 1500, side: 1.99, material: $0 < 2000 ? 1 : 0) }
        try draw(layers, [paint([1, 0, 0, 0.05], coverage: .blend), paint([0, 1, 0, 0.05], coverage: .blend)])
        assertPixel(50, [255, 0, 0, 255])
        try draw(Array(layers[1990..<2010]), [paint([1, 0, 0, 0.05], coverage: .blend), paint([0, 1, 0, 0.05], coverage: .blend)])
        assertPixel(50, [105, 150, 0, 255], accuracy: 14)
    }

    func testABlendedModelThatIsOpaqueHidesItsOwnBack() throws {
        let near = quad(z: 1, side: 0.5, material: 0), far = quad(z: -1, material: 0)
        var both = joined(near, far)
        both.colors = [UInt8](repeating: 255, count: 16) + (0..<4).flatMap { _ in [0, 255, 0, 255] as [UInt8] }
        try draw([both], [paint([1, 0, 0, 1], coverage: .blend)])
        assertPixel(50, [255, 0, 0, 255])
        both.colors[19] = 0
        try draw([both], [paint([1, 0, 0, 1], coverage: .blend)])
        assertPixel(50, [255, 0, 0, 255])
        try draw([both], [paint([1, 1, 1, 1], texture: 0, coverage: .blend)], [255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 128, 255, 0, 0, 128])
        assertPixel(44, [255, 0, 0, 255])
    }

    private func joined(_ first: Payload.Mesh, _ second: Payload.Mesh) -> Payload.Mesh {
        var both = first
        both.positions += second.positions
        both.normals += second.normals
        both.texcoords += second.texcoords
        both.indices += second.indices.map { $0 + UInt32(first.vertexCount) }
        return both
    }

    func testTheTrianglesOfABlendedMeshAreSorted() throws {
        let near = quad(z: 1, material: 0), far = quad(z: -1, material: 0)
        let red = (0..<4).flatMap { _ in [255, 0, 0, 255] as [UInt8] }, green = (0..<4).flatMap { _ in [0, 255, 0, 255] as [UInt8] }
        var nearFirst = joined(near, far), farFirst = joined(far, near)
        (nearFirst.colors, farFirst.colors) = (red + green, green + red)
        for mesh in [nearFirst, farFirst] {
            for camera in [".ortho(size: 4, position: [0, 0, 5], target: [0, 0, 0])", ".perspective(fov: 40, position: [0, 0, 5], target: [0, 0, 0])"] {
                try draw([mesh], [paint([1, 1, 1, 0.9], coverage: .blend)], camera: camera)
                assertPixel(50, [230, 23, 2, 255])
            }
        }
    }

    func testATurnedPaneMixesItsBackBeforeItsFront() throws {
        for angle in stride(from: Float(5), through: 45, by: 10) {
            var pane = Payload.Mesh(positions: [], normals: [], texcoords: [], indices: [], material: 0)
            let c = cos(angle * .pi / 180), s = sin(angle * .pi / 180)
            for (axis, sign) in [(0, Float(1)), (0, -1), (1, 1), (1, -1), (2, 1), (2, -1)] {
                let first = UInt32(pane.vertexCount)
                for (u, v) in [(Float(-1), Float(-1)), (1, -1), (1, 1), (-1, 1)] {
                    var point = SIMD3<Float>(repeating: sign), normal = SIMD3<Float>(repeating: 0)
                    (point[(axis + 1) % 3], point[(axis + 2) % 3], normal[axis]) = (u * sign, v, sign)
                    point.z *= 0.025
                    pane.positions += [point.x * c + point.z * s, point.y, point.z * c - point.x * s]
                    pane.normals += [normal.x * c + normal.z * s, normal.y, normal.z * c - normal.x * s]
                    pane.colors += normal.z > 0.5 ? [255, 0, 0, 255] : [0, 255, 0, 255]
                }
                pane.indices += [0, 1, 2, 0, 2, 3].map { first + $0 }
            }
            try draw([pane], [paint([1, 1, 1, 0.5], doubleSided: true, coverage: .blend)])
            var wrong = 0
            for x in 35..<65 { for y in 30..<70 where abs(Int(pixel(x, y)[0]) - 128) > 3 { wrong += 1 } }
            XCTAssertEqual(wrong, 0, "\(angle)")
        }
    }

    func testAnimatedMeshesAreSortedWhereTheyAre() throws {
        func bound(_ mesh: Payload.Mesh, _ joint: UInt16) -> Payload.Mesh {
            var mesh = mesh
            mesh.jointIndices = [joint, 0, 0, 0, joint, 0, 0, 0, joint, 0, 0, 0, joint, 0, 0, 0]
            mesh.jointWeights = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]
            return mesh
        }
        let meshes = [bound(quad(z: 1, material: 0), 0), bound(quad(z: -1, material: 1), 1)]
        let paints = [paint([1, 0, 0, 0.5], coverage: .blend), paint([0, 1, 0, 0.5], coverage: .blend)]
        let skeleton = Payload.Skeleton(joints: [.init(name: "a", parentIndex: -1), .init(name: "b", parentIndex: -1)])
        let swap = Payload.AnimationClip(name: "swap", duration: 1, tracks: [.init(jointIndex: 0, times: [0, 1], translations: [0, 0, -2, 0, 0, -2]),
                                                                             .init(jointIndex: 1, times: [0, 1], translations: [0, 0, 2, 0, 0, 2])])
        try draw(meshes, paints, skeleton: skeleton, clips: [swap])
        assertPixel(50, [128, 64, 64, 255])
        try draw(meshes, paints, skeleton: skeleton, clips: [swap], modifiers: ".play(\"swap\")")
        assertPixel(50, [64, 128, 64, 255])
    }

    func testAGlyphMaterialReplacesTheSurfaceOfTheModel() throws {
        driver.glyphProvider = { _, w, h, _ in (0..<w * h).map { $0 % w < w / 2 ? 255 : 0 } }
        for coverage in [Payload.Coverage.blend, .mask(cutoff: 0.9)] {
            let glyphs = ".material(.glyphs(\"#ffffff\", alphabet: \"X\", cutout: 0.5))"
            try draw([quad(z: 0, material: 0)], [paint([1, 0, 0, 0.5])], modifiers: glyphs)
            let plain = driver.pixels
            try draw([quad(z: 0, material: 0)], [paint([1, 0, 0, 0.5], coverage: coverage)], modifiers: glyphs)
            XCTAssertTrue(driver.pixels == plain)
        }
    }

    func testFogCoversWhatIsBlended() throws {
        try draw([quad(z: 0, material: 0)], [paint([1, 0, 0, 0.5], coverage: .blend)], fog: ", fog: [0, 1], fogColor: \"#00ff00\"")
        assertPixel(50, [0, 128, 128, 255])
    }

    func testACutoffOfOneKeepsWhatIsSolid() throws {
        try draw([quad(z: 0, material: 0)], [paint([1, 0, 0, 1], coverage: .mask(cutoff: 1))])
        for y in 27..<73 { for x in 27..<73 { guard pixel(x, y) == [255, 0, 0, 255] else { return XCTFail("\(x), \(y): \(pixel(x, y))") } } }
        try draw([quad(z: 0, material: 0)], [paint([1, 0, 0, 0.99], coverage: .mask(cutoff: 1))])
        assertPixel(50, [0, 0, 255, 255])
    }

    func testABlendedFloorThatReachesBehindTheCameraIsDrawn() throws {
        let floor = Payload.Mesh(positions: [-50, -1, 50, 50, -1, 50, 50, -1, -50, -50, -1, -50], normals: [0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0], texcoords: [],
                                 indices: [0, 1, 2, 0, 2, 3], material: 0)
        let glass = paint([1, 0, 0, 0.3], doubleSided: true, coverage: .blend)
        try draw([Payload.Mesh](repeating: floor, count: 9), [glass], camera: ".perspective(fov: 60, position: [0, 0, 5], target: [0, 0, 0])")
        XCTAssertGreaterThan(pixel(50, 90)[0], 230)
        XCTAssertGreaterThan(pixel(50, 90)[2], 3)
        XCTAssertEqual(pixel(50, 20), [0, 0, 255, 255])
    }

    func testHolesOfACutoutLetTheSunThrough() throws {
        func flat(_ y: Float, side: Float, material: Int32) -> Payload.Mesh {
            var mesh = quad(z: 0, side: side, material: material)
            mesh.positions = [-side, y, side, side, y, side, side, y, -side, -side, y, -side]
            mesh.normals = [0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0]
            return mesh
        }
        let pixels: [UInt8] = [255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0], floor = flat(0, side: 2, material: 1), card = flat(1, side: 0.5, material: 0)
        func shaded(_ coverage: Payload.Coverage) throws -> (Int, Int) {
            try draw([floor, card], [paint([1, 1, 1, 1], texture: 0, coverage: coverage, lighting: .lambert), paint([1, 1, 1, 1], lighting: .lambert)], pixels,
                     lights: "Light(.ambient, intensity: 0.2) Light(.directional, intensity: 0.8, direction: [1, -1, 0], shadow: true)", camera: ".ortho(size: 4, position: [0, 8, 0])", shadows: true)
            return (Int(pixel(69)[0]), Int(pixel(81)[0]))
        }
        let solid = try shaded(.opaque), cut = try shaded(.mask(cutoff: 0.5)), blended = try shaded(.blend)
        let lit = Int(pixel(20)[0])
        XCTAssertLessThan(max(solid.0, solid.1), lit - 30)
        XCTAssertLessThan(cut.0, lit - 30)
        XCTAssertEqual(cut.1, lit, accuracy: 3)
        XCTAssertLessThan(blended.0, lit - 30)
        XCTAssertEqual(blended.1, lit, accuracy: 3)
    }
}
