@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import XCTest

final class SceneDriverEmitterTests: XCTestCase {
    private final class Stage {
        let runtime: LoomTestPage
        let driver: SceneDriver3D
        var sprites: [String: SceneSprite3D] = [:]

        init(_ nodes: String, states: String = "", paused: Bool = true, linear: Bool = false, trust: LoomTrust = .app) throws {
            driver = SceneDriver3D(trust: trust)
            let source = """
            state still = \(paused)
            \(states)
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#0000ff", shadows: false, linear: \(linear), paused: still) {
                \(nodes)
            }.frame(width: 96, height: 96)
            """
            runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: trust)
            try sync()
        }

        func sync() throws {
            let element = try runtime.scene3D(96)
            driver.sync(element)
        }

        func draw() -> Bool {
            driver.draw(width: 96, height: 96) { [sprites] in sprites[$0] }
        }

        func pixel(_ x: Int) -> SIMD4<UInt8> {
            let i = (48 * driver.width + x) * 4
            let pixels = driver.pixels
            guard pixels.indices.contains(i + 3) else { XCTFail("No rendered frame"); return .zero }
            return SIMD4(pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3])
        }
    }

    private let red = SIMD4<UInt8>(255, 0, 0, 255)
    private let green = SIMD4<UInt8>(0, 255, 0, 255)
    private let blue = SIMD4<UInt8>(0, 0, 255, 255)

    private func spark() throws -> SceneSprite3D {
        try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 0, 255, 255]))
    }

    func testAPausedSceneRedrawsWhenAnImageArrivesAndDropsTheOldImage() throws {
        let stage = try Stage("""
        Emitter3D(image: picture, rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6).visible(shown)
        """, states: "state picture = \"spark\"\nstate shown = true")
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), blue)
        XCTAssertFalse(stage.driver.wantsClock)

        let original = try spark()
        stage.sprites["spark"] = original
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), red)
        XCTAssertEqual(stage.pixel(24), blue)
        XCTAssertFalse(stage.draw())

        stage.runtime.set("picture", .string("leaf"))
        try stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), blue)
        stage.sprites["leaf"] = try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 255, 0, 255]))
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), green)
        stage.sprites["leaf"] = original
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), red)

        stage.runtime.set("shown", .bool(false))
        stage.runtime.set("still", .bool(false))
        try stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), blue)
        XCTAssertFalse(stage.driver.wantsClock)
        stage.runtime.set("shown", .bool(true))
        try stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), red)
        XCTAssertTrue(stage.driver.wantsClock)
    }

    func testTheClockPausesResumesAndStopsAfterTheLastParticle() throws {
        let stage = try Stage("""
        Emitter3D(image: "spark", rate: births, life: 0.6, velocity: 2, direction: [1, 0, 0], size: 0.18, warmUp: 0.6)
        """, states: "state births = 2", paused: false)
        stage.sprites["spark"] = try spark()
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
        XCTAssertEqual(stage.pixel(53), red)

        stage.runtime.set("still", .bool(true))
        stage.runtime.set("births", .int(0))
        try stage.sync()
        _ = stage.draw()
        XCTAssertFalse(stage.driver.wantsClock)
        stage.driver.advance(0.1)
        XCTAssertFalse(stage.draw())
        XCTAssertEqual(stage.pixel(53), red)

        stage.runtime.set("still", .bool(false))
        try stage.sync()
        _ = stage.draw()
        XCTAssertTrue(stage.driver.wantsClock)
        for _ in 0..<3 { stage.driver.advance(0.1) }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(53), blue)
        XCTAssertEqual(stage.pixel(67), red)
        for _ in 0..<3 { stage.driver.advance(0.1) }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(67), blue)
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testOnlyAppScenesAskTheHostForPictures() throws {
        for trust in [LoomTrust.user, .untrusted] {
            let stage = try Stage("""
            Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)
            """, paused: false, trust: trust)
            XCTAssertTrue(stage.driver.draw(width: 96, height: 96) { name in
                XCTFail("Unexpected request for \(name)")
                return nil
            })
            XCTAssertEqual(stage.pixel(48), blue)
            XCTAssertFalse(stage.driver.wantsClock)
        }
    }

    func testInactiveSpritesDoNotKeepMissingImagesTicking() throws {
        let stage = try Stage("""
        Emitter3D(image: "spark", rate: 0, life: 3)
        Emitter3D(image: "missing", rate: 2, life: 3, warmUp: 0.6)
        """, paused: false)
        let image = try spark()
        XCTAssertTrue(stage.driver.draw(width: 96, height: 96) { name in
            XCTAssertEqual(name, "missing")
            return name == "spark" ? image : nil
        })
        XCTAssertFalse(stage.driver.wantsClock)
        stage.sprites["missing"] = image
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
    }

    func testClippedParticlesLeaveRoomForVisibleOnes() throws {
        let stage = try Stage("""
        Emitter3D(image: "spark", rate: 20, life: 3, velocity: 0, size: 0.5, warmUp: 0.6).position([100, 0, 0])
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)
        """)
        stage.sprites["spark"] = try spark()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(48), red)
    }

    func testParticlesBehindGlyphsShowThroughTheHolesOnly() throws {
        let stage = try Stage("""
        Light(.ambient, intensity: 1.25)
        Mesh(.box).size([2, 2, 0.1]).position([0, 0, 1]).material(.glyphs("#00ff00", alphabet: "A", ink: 1, grain: 0, cutout: 0.5, scale: 4))
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)
        """)
        stage.sprites["spark"] = try spark()
        stage.driver.glyphProvider = { _, w, h, _ in (0..<(w * h)).map { $0 % w < w / 2 ? 255 : 0 } }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(46), red)
        XCTAssertEqual(stage.pixel(50), green)
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testLinearEmittersAddLightBeforeEncoding() throws {
        let stage = try Stage("""
        Emitter3D(image: "spark", rate: 2, life: 9, velocity: 0, size: 0.5, intensity: 0.25, blend: .additive, warmUp: 1.2)
        """, linear: true)
        stage.sprites["spark"] = try spark()
        XCTAssertTrue(stage.draw())
        let result = stage.pixel(48)
        XCTAssertEqual(Int(result.x), 188, accuracy: 2)
        XCTAssertEqual(result.z, 255)
    }

    func testLinearEmittersAverageLightAtTheEdgeOfASprite() throws {
        for linear in [false, true] {
            let stage = try Stage("""
            Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.4375, warmUp: 0.6)
            """, linear: linear)
            stage.sprites["spark"] = try spark()
            XCTAssertTrue(stage.draw())
            XCTAssertEqual(stage.pixel(57), red)
            let edge = stage.pixel(58)
            XCTAssertEqual(Int(edge.x), linear ? 188 : 128, accuracy: 1)
            XCTAssertEqual(Int(edge.z), linear ? 188 : 128, accuracy: 1)
            XCTAssertEqual(edge.w, 255)
            XCTAssertEqual(stage.pixel(59), blue)
        }
    }

    func testOnlyAlphaBlendingAttenuatesTheBackground() throws {
        let stage = try Stage("""
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6, blend: .alpha).position([-1, 0, 0])
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6, blend: .additive).position([1, 0, 0])
        """)
        stage.sprites["spark"] = try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 0, 128, 128]))
        XCTAssertTrue(stage.draw())
        let alpha = stage.pixel(24), additive = stage.pixel(72)
        XCTAssertEqual(alpha.x, 128, accuracy: 1)
        XCTAssertEqual(alpha.z, 127, accuracy: 1)
        XCTAssertEqual(additive.x, 128, accuracy: 1)
        XCTAssertEqual(additive.z, 255)
        XCTAssertEqual(alpha.w, 255)
        XCTAssertEqual(additive.w, 255)
    }

    func testOnlyTheNearerBoxOccludesTheSprite() throws {
        let stage = try Stage("""
        Mesh(.box).material(.unlit("#00ff00")).position([-0.5, 0, 2])
        Mesh(.box).material(.unlit("#00ff00")).position([0.5, 0, -2])
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.8, warmUp: 0.6)
        """)
        stage.sprites["spark"] = try spark()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(36), green)
        XCTAssertEqual(stage.pixel(60), red)
        XCTAssertEqual(stage.pixel(70), green)
    }

    func testParticlesChangeNoColorBesideThem() throws {
        let stage = try Stage("""
        Light(.directional, direction: [-0.4, -0.6, -1])
        Light(.point, color: "#ffb070", range: 8).position([1, 1, 3])
        Mesh(.sphere).size(3).material(.pbr("#5f8fb0", roughness: 0.4))
        for i in range(6) key i {
            Mesh(.box).size(0.5).position([i * 0.4 - 0.6, i * 0.5 - 1.3, 2]).rotation([20, i * 15, i * 10]).material(.pbr("#b07a43", roughness: 0.2))
        }
        Emitter3D(image: "left", rate: 2, life: 3, velocity: 0, size: 2, warmUp: 0.6).position([0, 0, 5])
        """)
        XCTAssertTrue(stage.draw())
        let without = stage.driver.pixels
        stage.sprites["left"] = try XCTUnwrap(SceneSprite3D(width: 4, height: 1, bgra: [0, 0, 255, 255] + [UInt8](repeating: 0, count: 12)))
        XCTAssertTrue(stage.draw())
        let with = stage.driver.pixels
        XCTAssertEqual(stage.pixel(8), red)
        var colors: Set<[UInt8]> = [], changed = 0
        for y in 0..<96 {
            for x in 40..<96 {
                let i = (y * 96 + x) * 4
                colors.insert(Array(without[i..<i + 4]))
                if with[i..<i + 4] != without[i..<i + 4] { changed += 1 }
            }
        }
        XCTAssertGreaterThan(colors.count, 1000)
        XCTAssertEqual(changed, 0)
    }

    func testTheClockAdvancesThroughTheCellsOfOneImage() throws {
        let stage = try Stage("""
        Emitter3D(image: "sheet", frames: [2, 1], fps: 2, rate: 1, life: 3, velocity: 0, size: 0.5, warmUp: 1.05)
        """, paused: false)
        stage.sprites["sheet"] = try XCTUnwrap(SceneSprite3D(width: 4, height: 1, bgra: [
            0, 0, 255, 255, 0, 0, 255, 255, 0, 255, 0, 255, 0, 255, 0, 255
        ]))
        XCTAssertTrue(stage.draw())
        XCTAssertGreaterThan(stage.pixel(48).x, 200)
        XCTAssertLessThan(stage.pixel(48).y, 60)
        for _ in 0..<5 { stage.driver.advance(0.1) }
        XCTAssertTrue(stage.draw())
        XCTAssertGreaterThan(stage.pixel(48).y, 200)
        XCTAssertLessThan(stage.pixel(48).x, 60)
    }
}
