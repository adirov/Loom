@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import LoomSIMD
import LoomUI
import XCTest

final class TextureLaneTests: XCTestCase {
    private func texture(_ seed: Int, side: Int = 16) throws -> RasterTexture3D {
        try XCTUnwrap(RasterTexture3D(ModelTexture3D(ModelPreviewPayload.Texture(width: side, height: side, pixels: pixels(seed, side: side)))))
    }

    private func pixels(_ seed: Int, side: Int) -> Data {
        Data((0..<side * side * 4).map { $0 & 3 == 3 ? 255 : UInt8(truncatingIfNeeded: ($0 &* 73 &+ seed &* 151) >> 2) })
    }

    func testALaneReadsTexturesOfItsOwn() throws {
        let shared = [try texture(1), try texture(2)], first = RasterLane3D(), second = RasterLane3D()
        let own = first.ownTextures(shared), others = second.ownTextures(shared)
        XCTAssertEqual(own.map(\.texels), shared.map(\.texels))
        XCTAssertEqual(own.map { [$0.width, $0.height] }, [[16, 16], [16, 16]])
        for i in shared.indices {
            XCTAssertFalse(own[i] === shared[i])
            XCTAssertFalse(own[i] === others[i])
            XCTAssertTrue(own[i] === first.ownTextures(shared)[i])
        }
    }

    func testALaneFollowsTheTexturesOfTheFrame() throws {
        let lane = RasterLane3D(), kept = try texture(1)
        weak var gone: RasterTexture3D?
        func drawsOld() throws {
            let old = try texture(2)
            gone = old
            XCTAssertEqual(lane.ownTextures([kept, old]).map(\.texels), [kept.texels, old.texels])
        }
        try drawsOld()
        let new = try texture(3, side: 8), own = lane.ownTextures([kept, new])
        XCTAssertEqual(own.map(\.texels), [kept.texels, new.texels])
        XCTAssertNil(gone)
        XCTAssertEqual(lane.ownTextures([new]).map(\.texels), [new.texels])
        XCTAssertEqual(lane.ownTextures([]).count, 0)
    }

    func testFourPixelsReadWhatEachOfThemReads() throws {
        let texture = try texture(4), u = F4(0.1, -0.7, 2.35, .nan), v = F4(0.9, 0.2, -1.6, 0.5)
        let all = texture.sample(u, v, SIMDMask(repeating: true)), some = texture.sample(u, v, SIMD4(0, 1, 2, 3) .< Int32(2))
        for i in 0..<4 {
            let one = texture.sample(SIMD2(u[i], v[i]))
            XCTAssertEqual(all[i], F3(one.x, one.y, one.z))
            XCTAssertEqual(some[i], i < 2 ? all[i] : F3(1, 1, 1))
        }
    }

    func testAPictureShowsEveryModelWithItsTextureInAllBands() throws {
        let side = 256, mesh = ModelPreviewPayload.Mesh(positions: [-1, -2, 0, 1, -2, 0, 1, 2, 0, -1, 2, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                                        texcoords: [0, 1, 1, 1, 1, 0, 0, 0], indices: [0, 1, 2, 0, 2, 3], material: 0)
        let material = ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: 0, lighting: .constant, isDoubleSided: false)
        func sign(_ color: [UInt8]) throws -> Model3DAsset {
            let texture = ModelPreviewPayload.Texture(width: 1, height: 1, pixels: Data(color))
            return try Model3DAsset(id: "sign", payload: ModelPreviewPayload(meshes: [mesh], materials: [material], textures: [texture]))
        }
        let red = try sign([255, 0, 0, 255]), green = try sign([0, 255, 0, 255])
        let source = "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Model(\"red\").position([-1, 0, 0]) Model(\"green\").position([1, 0, 0]) }.frame(width: \(side), height: \(side))"
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app), driver = SceneDriver3D(trust: .app)
        driver.scene.modelResolver = { name, _ in name == "red" ? red : green }
        let scene = try runtime.scene3D(CGFloat(side))
        driver.sync(scene)
        XCTAssertTrue(driver.draw(width: side, height: side))
        for y in stride(from: 4, to: side, by: 8) {
            for (x, color) in [(40, [255, 0, 0, 255]), (200, [0, 255, 0, 255])] as [(Int, [UInt8])] {
                let at = (y * side + x) * 4
                XCTAssertEqual(Array(driver.pixels[at..<at + 4]), color, "\(x) \(y)")
            }
        }
    }
}
