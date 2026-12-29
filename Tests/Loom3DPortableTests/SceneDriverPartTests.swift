@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import LoomSIMD
import XCTest

final class SceneDriverPartTests: XCTestCase {
    private enum Slide { case none, baked, morph }

    private func asset(quads: Int, scattered: Bool, slide: Slide = .none) throws -> Model3DAsset {
        func mesh(_ card: Bool) -> ModelPreviewPayload.Mesh {
            var positions: [Float] = [], offsets: [Float] = [], weights: [Float] = []
            var joints: [UInt16] = [], indices: [UInt32] = []
            let corners: [(Float, Float)] = [(-0.4, -0.4), (0.4, -0.4), (0.4, 0.4), (-0.4, 0.4)]
            for i in 0..<(4 * quads) {
                let row = scattered ? i % quads : i / 4
                let (dx, dy) = corners[scattered ? i / quads : i % 4]
                let selected = row == quads - 1
                let x: Float = selected ? 0 : -1.25
                if card {
                    positions += [x, 1, 0.5]
                    offsets += [dx, dy]
                } else {
                    positions += [x + dx, 1, -0.5 - dy]
                }
                joints += [selected ? (card ? 3 : 2) : 1, 0, 0, 0]
                weights += [1, 0, 0, 0]
            }
            for row in 0..<quads {
                for corner in [0, 1, 2, 0, 2, 3] {
                    indices.append(UInt32(scattered ? corner * quads + row : 4 * row + corner))
                }
            }
            let move = positions.indices.map { $0 % 3 == 0 ? Float(0.5) : 0 }
            if slide == .baked { positions = zip(positions, move).map { $0 + $1 } }
            return .init(positions: positions, normals: [], texcoords: [], indices: indices, material: card ? 1 : 0,
                         jointIndices: joints, jointWeights: weights, name: card ? "top" : "base", cards: offsets,
                         morphTargets: slide == .morph ? [.init(positions: move)] : [], morphWeights: slide == .morph ? [0] : [])
        }
        let materials = [F4(1, 0, 0, 1), F4(0, 1, 0, 1)].map {
            ModelPreviewPayload.Material(color: $0, metalness: 0, roughness: 1, texture: -1, lighting: .constant, isDoubleSided: true)
        }
        let skeleton = ModelPreviewPayload.Skeleton(joints: [
            .init(name: "root", parentIndex: -1), .init(name: "entry.a", parentIndex: 0),
            .init(name: "entry.c", parentIndex: 0), .init(name: "entry.c.top", parentIndex: 2)
        ])
        let tracks = (0..<2).map { ModelPreviewPayload.MorphTrack(meshIndex: $0, times: [0, 1], weights: [0, 1]) }
        return try Model3DAsset(id: "parts", payload: .init(meshes: [mesh(false), mesh(true)], materials: materials, textures: [], skeleton: skeleton,
                                                            morphClips: slide == .morph ? [.init(name: "slide", duration: 1, tracks: tracks)] : []))
    }

    private func draw(_ asset: Model3DAsset, _ modifiers: String) throws -> SceneDriver3D {
        let doc = try LoomCompiler.compile("""
        Scene3D(camera: .ortho(size: 4, position: [0, 8, 0]), shadows: true, contactShadows: false) {
            Light(.ambient, intensity: 0.2)
            Light(.directional, intensity: 0.9, direction: [1, -1, 0], shadow: true)
            Mesh(.plane).size([4, 1, 4]).material(.lambert("#ffffff")).castShadow(false)
            Model("parts.glb")\(modifiers)
        }.frame(width: 100, height: 100)
        """)
        let runtime = LoomTestPage(document: doc, trust: .app)
        let container = try runtime.scene3D(100)
        let driver = SceneDriver3D(trust: .app)
        driver.scene.modelResolver = { _, _ in asset }
        driver.sync(container)
        return try XCTUnwrap(driver.draw(width: 100, height: 100) ? driver : nil)
    }

    func testPartTransformsOnlyItsReferencedVerticesInEachSubmesh() throws {
        for scattered in [false, true] {
            let model = try asset(quads: 256, scattered: scattered)
            let driver = try draw(model, #".part("entry.c")"#)
            var view = SceneView3D()
            view.viewProj = M3D.ortho(halfWidth: 2, halfHeight: 2, near: 0.1, far: 20) * M3D.lookAt(eye: F3(0, 8, 0), target: .zero)
            var frame = RasterFrame3D()
            frame.begin(view, width: 100, height: 100)
            frame.add(driver.scene, view, RasterMaterials3D(), nil, nil)
            XCTAssertEqual(frame.drawnTriangles, 6)
            XCTAssertEqual(frame.vertices.count, 12, "Four plane vertices and four per part piece, scattered: \(scattered)")
        }
    }

    func testPartAndChildKeepTheirColorsAndCardShadowWithScatteredIndices() throws {
        let reference = try draw(asset(quads: 1, scattered: false), "").pixels
        func red(_ x: Int, _ y: Int) -> Int { Int(reference[(100 * y + x) * 4]) }
        XCTAssertEqual(red(50, 37), 255)
        XCTAssertEqual(reference[(100 * 62 + 50) * 4 + 1], 255)
        XCTAssertLessThan(red(87, 62), red(25, 62) - 60)
        XCTAssertEqual(red(87, 37), red(25, 37), accuracy: 1)
        for scattered in [false, true] {
            let model = try asset(quads: 256, scattered: scattered)
            XCTAssertTrue(try draw(model, #".part("entry.c")"#).pixels == reference)
            let child = try draw(model, #".part("entry.c.top")"#).pixels
            XCTAssertFalse(child == reference)
            XCTAssertTrue(try draw(model, #".part("entry.c").meshes(hide: ["base"])"#).pixels == child)
        }
    }

    func testAPartFollowsTheMorphsOfItsModel() throws {
        let still = try draw(asset(quads: 1, scattered: false), "").pixels
        let moved = try draw(asset(quads: 1, scattered: false, slide: .baked), "").pixels
        XCTAssertFalse(moved == still)
        for scattered in [false, true] {
            let model = try asset(quads: 256, scattered: scattered, slide: .morph)
            XCTAssertTrue(try draw(model, #".part("entry.c").play("slide", loop: false).time(0).speed(0)"#).pixels == still)
            XCTAssertTrue(try draw(model, #".part("entry.c").play("slide", loop: false).time(1).speed(0)"#).pixels == moved)
        }
    }
}
