import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import LoomUI
import XCTest

final class SceneDriverModelTests: XCTestCase {
    private final class Models: LoomModelAssetSource {
        let modelAssetScope = UUID().uuidString
        let data: Data?

        init(_ data: Data?) { self.data = data }

        func modelPayloadData(named name: String) -> Data? {
            name == "driver-model.glb" ? data : nil
        }
    }

    private let red: [UInt8] = [255, 0, 0, 255]
    private let green: [UInt8] = [0, 255, 0, 255]
    private let blue: [UInt8] = [0, 0, 255, 255]

    private func triangle(_ color: SIMD4<Float> = SIMD4(1, 0, 0, 1)) -> ModelPreviewPayload {
        let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 1, -1, 0, 0, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1],
                                            texcoords: [], indices: [0, 1, 2], material: 0, name: "face")
        let material = ModelPreviewPayload.Material(color: color, metalness: 0, roughness: 1, texture: -1, lighting: .constant, isDoubleSided: false)
        return ModelPreviewPayload(meshes: [mesh], materials: [material], textures: [])
    }

    private func attach(_ driver: SceneDriver3D, modifiers: String = "") throws -> Element {
        let source = """
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#0000ff", shadows: false) {
            Model("driver-model.glb")\(modifiers).id("actor")
        }.frame(width: 64, height: 64)
        """
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: driver.scene.trust)
        let container = try runtime.scene3D(64)
        driver.sync(container)
        return container
    }

    private func pixel(_ trust: LoomTrust, _ models: Models? = nil, modifiers: String = "") throws -> [UInt8] {
        let driver = SceneDriver3D(trust: trust, models: models)
        let container = try attach(driver, modifiers: modifiers)
        XCTAssertTrue(driver.draw(width: 64, height: 64))
        XCTAssertFalse(driver.wantsClock)
        driver.sync(container)
        XCTAssertFalse(driver.draw(width: 64, height: 64))
        XCTAssertEqual(Array(driver.pixels.prefix(4)), blue)
        return Array(driver.pixels.dropFirst((32 * 64 + 32) * 4).prefix(4))
    }

    func testAModelOfTheLoaderIsAskedForOnceAndDrawnWhenItArrives() throws {
        var asked: [String] = [], answer: ((Data?) -> Void)?, arrivals = 0
        Loom3D.modelLoader = { asked.append($0); answer = $1 }
        defer { Loom3D.modelLoader = nil }
        XCTAssertEqual(try pixel(.user), blue)
        XCTAssertEqual(try pixel(.app, Models(nil)), blue)
        XCTAssertEqual(asked, [])

        let driver = SceneDriver3D(trust: .app), arrived = expectation(description: "the model arrives")
        driver.modelsArrived = { arrivals += 1; arrived.fulfill() }
        let container = try attach(driver)
        func middle() -> [UInt8] { Array(driver.pixels.dropFirst((32 * 64 + 32) * 4).prefix(4)) }
        XCTAssertTrue(driver.draw(width: 64, height: 64))
        driver.sync(container)
        XCTAssertEqual(middle(), blue)
        XCTAssertEqual(asked, ["driver-model.glb"])
        try XCTUnwrap(answer)(triangle().encoded())
        wait(for: [arrived], timeout: 5)
        XCTAssertTrue(driver.draw(width: 64, height: 64))
        XCTAssertEqual(middle(), red)
        driver.sync(container)
        XCTAssertFalse(driver.draw(width: 64, height: 64))
        XCTAssertEqual(asked.count, 1)
        XCTAssertEqual(arrivals, 1)
    }

    func testOnlyAppScenesWithoutAnExplicitSourceSeeGlobalModels() throws {
        ModelLibrary.register(name: "driver-model.glb", payload: triangle())
        defer { ModelLibrary.unregister(name: "driver-model.glb") }
        XCTAssertEqual(try pixel(.app), red)
        XCTAssertEqual(try pixel(.app, Models(nil)), blue)
        XCTAssertEqual(try pixel(.user), blue)
        XCTAssertEqual(try pixel(.untrusted), blue)
        let other = Models(triangle(SIMD4(0, 1, 0, 1)).encoded())
        for trust in LoomTrust.allCases { XCTAssertEqual(try pixel(trust, other), green) }
    }

    func testSameNameInDifferentSourcesKeepsItsOwnGeometryAndMaterial() throws {
        let a = Models(triangle().encoded()), b = Models(triangle(SIMD4(0, 1, 0, 1)).encoded())
        XCTAssertEqual(try pixel(.app, a), red)
        XCTAssertEqual(try pixel(.app, b), green)
        XCTAssertEqual(try pixel(.app, a, modifiers: #".meshes(hide: ["*"], show: ["face"])"#), red)
        XCTAssertEqual(try pixel(.app, a, modifiers: #".meshes(hide: ["face"])"#), blue)
    }

    func testReattachingTheSameTreeUsesTheNewSourceAndTrust() throws {
        let first = SceneDriver3D(trust: .app, models: Models(triangle().encoded()))
        let tree = try attach(first)
        let original = try XCTUnwrap(first.scene.node("actor"))
        XCTAssertNotNil(original.modelAsset)

        let other = SceneDriver3D(trust: .user, models: Models(triangle(SIMD4(0, 1, 0, 1)).encoded()))
        other.sync(tree)
        XCTAssertTrue(other.draw(width: 64, height: 64))
        XCTAssertEqual(Array(other.pixels[(32 * 64 + 32) * 4 ..< (32 * 64 + 33) * 4]), green)
        let last = SceneDriver3D(trust: .untrusted)
        last.sync(tree)
        let actor = try XCTUnwrap(last.scene.node("actor"))
        XCTAssertNil(actor.modelAsset)
        XCTAssertNil(actor.animPlayer)
        XCTAssertNotNil(original.modelAsset)
    }

    func testMarkerAtTheStartOfAStillAnimationIsSentOnce() throws {
        let models = Models(DemoCharacter3D.payload().encoded())
        var events: [[Value]] = []
        let driver = SceneDriver3D(trust: .app, models: models, handlers: ["animationEvent"]) { _, args in events.append(args) }
        let tree = try attach(driver, modifiers: #".play("walk").speed(0).events(["walk": [[0, "ready"]]])"#)
        XCTAssertTrue(driver.draw(width: 64, height: 64))
        XCTAssertFalse(driver.wantsClock)
        XCTAssertEqual(events, [["ready"]])
        driver.sync(tree)
        XCTAssertEqual(events, [["ready"]])
    }

    func testCachedModelsRespectTheTrustLimitsOfEachScene() throws {
        var payload = triangle()
        payload.meshes = Array(repeating: payload.meshes[0], count: ModelPreviewLimits.untrusted.maxMeshes + 1)
        let models = Models(payload.encoded())
        XCTAssertEqual(try pixel(.app, models), red)
        XCTAssertEqual(try pixel(.untrusted, models), blue)
        XCTAssertEqual(try pixel(.user, models), red)
    }

    func testMalformedPayloadsNeverReachTheScene() throws {
        var invalid = triangle()
        invalid.meshes[0].indices[2] = 3
        for data in [Data(), Data(triangle().encoded().dropLast()), invalid.encoded()] {
            let models = Models(data)
            let driver = SceneDriver3D(trust: .app, models: models)
            _ = try attach(driver)
            let actor = try XCTUnwrap(driver.scene.node("actor"))
            XCTAssertNil(actor.modelAsset)
            XCTAssertNil(actor.animPlayer)
        }
    }

    func testWalkingModelDeliversEachMarkerOnceWithTheDeclaredArguments() throws {
        let models = Models(DemoCharacter3D.payload().encoded())
        for count in 1...3 {
            var events: [[Value]] = []
            let driver = SceneDriver3D(trust: .app, models: models, handlers: ["animationEvent"], animationEventParameters: count) { name, args in
                XCTAssertEqual(name, "animationEvent")
                events.append(args)
            }
            let container = try attach(driver, modifiers: #".play("walk")"#)
            XCTAssertTrue(driver.draw(width: 64, height: 64))
            XCTAssertTrue(driver.wantsClock)
            let first = driver.pixels
            for _ in 0..<3 { driver.advance(0.1) }
            XCTAssertTrue(driver.draw(width: 64, height: 64))
            XCTAssertNotEqual(driver.pixels, first)
            let left: [Value] = ["footstep_left", "actor", "walk"]
            let right: [Value] = ["footstep_right", "actor", "walk"]
            XCTAssertEqual(events, [Array(left.prefix(count))])
            driver.sync(container)
            for _ in 0..<6 { driver.advance(0.1) }
            XCTAssertEqual(events, [Array(left.prefix(count)), Array(right.prefix(count))])
            XCTAssertTrue(driver.scene.modelEvents.isEmpty)
        }
    }
}
