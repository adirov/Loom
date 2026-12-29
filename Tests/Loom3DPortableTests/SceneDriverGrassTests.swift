@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import XCTest

final class SceneDriverGrassTests: XCTestCase {
    private let driver = SceneDriver3D(trust: .user)

    private func stage(_ nodes: String, states: String = "", eye: String = "[0, 0, 10]", lights: String = "Light(.ambient, intensity: 1)", trust: LoomTrust = .user) throws -> LoomTestPage {
        let document = try LoomCompiler.compile("""
        state stopped = false
        state linearLight = false
        state gustLevel = 1
        \(states)
        Scene3D(camera: .ortho(size: 4, position: \(eye), target: [0, 0, 0]), background: "#000000", paused: stopped, linear: linearLight, gust: gustLevel) {
            \(lights)
            \(nodes)
        }.frame(width: 96, height: 96)
        """)
        return LoomTestPage(document: document, trust: trust)
    }

    private func draw(_ runtime: LoomTestPage, on target: SceneDriver3D? = nil, sprite: SceneSprite3D? = nil) throws {
        let element = try runtime.scene3D(96)
        let active = target ?? driver
        active.sync(element)
        XCTAssertTrue(active.draw(width: 96, height: 96) { _ in sprite })
    }

    private func pixel(_ x: Int, _ y: Int, on target: SceneDriver3D? = nil) -> SIMD3<UInt8> {
        let pixels = (target ?? driver).pixels, i = (y * 96 + x) * 4
        guard pixels.indices.contains(i + 2) else { XCTFail("No image"); return .zero }
        return SIMD3(pixels[i], pixels[i + 1], pixels[i + 2])
    }

    private let solid: SceneGlyph3D = { _, w, h, _ in Array(repeating: 255, count: w * h) }

    func testInkWritesDepthBetweenGeometryAndSpritesButEmptyTexelsDoNot() throws {
        let active = SceneDriver3D(trust: .app)
        let runtime = try stage("""
        Mesh(.box).size([1, 0.3, 0.2]).position([0, 0.45, 2]).material(.unlit("#0000ff"))
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"], glyphs: "↑", weight: "bold").position([0.5, -0.5, 0.5])
        Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.8, warmUp: 0.6).position([0, 0, -1])
        """, trust: .app)
        active.glyphMask = { text, w, h, bold in
            XCTAssertEqual(text, "↑")
            XCTAssertTrue(bold)
            return (0..<(w * h)).map { $0 % w < w / 2 ? 255 : 0 }
        }
        let red = try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 0, 255, 255]))
        try draw(runtime, on: active, sprite: red)
        XCTAssertEqual(pixel(43, 37, on: active), SIMD3(0, 0, 255))
        XCTAssertGreaterThan(pixel(43, 48, on: active).y, 120)
        XCTAssertEqual(pixel(53, 48, on: active), SIMD3(255, 0, 0))
        runtime.set("linearLight", .bool(true))
        try draw(runtime, on: active, sprite: red)
        XCTAssertEqual(pixel(43, 48, on: active), SIMD3(255, 0, 0))
        runtime.set("linearLight", .bool(false))
        try draw(runtime, on: active, sprite: red)
        XCTAssertGreaterThan(pixel(43, 48, on: active).y, 120)
    }

    func testAsciiGrassOnlyReplacesTheDepthAndStyleOfVisibleInk() throws {
        let stage = try SceneStage(nodes: """
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"], glyphs: "|").position([0.5, -0.5, 0.5]).ascii(.grass, exposure: 0.75, fill: 0.25, edges: false, tint: "#00ff00", tintMix: 0.5)
        Mesh(.box).size([3, 3, 0.2]).position([0, 0, -1]).material(.unlit("#ff0000")).ascii(.water, fill: 0.5)
        Mesh(.box).size([1, 0.3, 0.2]).position([0, 0.45, 2]).material(.unlit("#0000ff")).ascii(.plain)
        """)
        stage.step(0)
        var view = SceneView3D()
        view.eye = F3(0, 0, 8)
        view.viewProj = M3D.ortho(halfWidth: 2, halfHeight: 2, near: 1, far: 17) * M3D.lookAt(eye: view.eye, target: .zero)
        view.ascii = true
        let raster = SceneRaster3D()
        raster.glyphMask = { _, w, h, _ in (0..<(w * h)).map { $0 % w < w / 2 ? 255 : 0 } }
        XCTAssertTrue(raster.draw(stage.scene, view, width: 96, height: 96))
        let front = 37 * 96 + 43, ink = 48 * 96 + 43, gap = 48 * 96 + 53
        XCTAssertEqual(raster.pixels[front * 4 + 2], 255)
        XCTAssertGreaterThan(raster.pixels[ink * 4 + 1], 120)
        XCTAssertEqual(raster.pixels[gap * 4], 255)
        XCTAssertLessThan(raster.asciiDepth[front], raster.asciiDepth[ink])
        let heightAboveRoot: Float = 0.5 - 0.5 * 4 / 96
        let z = -heightAboveRoot * 0.5 / view.eye.z
        XCTAssertEqual(raster.asciiDepth[ink], (view.eye.z - z - 1) / 16, accuracy: 1e-5)
        XCTAssertGreaterThan(raster.asciiDepth[gap], raster.asciiDepth[ink])
        XCTAssertEqual(raster.asciiInfo[front].y, AsciiNodeStyle.plain.rawValue)
        XCTAssertEqual(raster.asciiInfo[ink], SIMD4(128, AsciiNodeStyle.grass.rawValue, 2, 230))
        XCTAssertEqual(raster.asciiInfo[gap].y, AsciiNodeStyle.water.rawValue)
        XCTAssertEqual(raster.asciiInfo[gap].z, 1)
        XCTAssertEqual(raster.asciiSets[2], F4(0.75, 0.25, 1, 1))
        XCTAssertEqual(raster.asciiTints[2], F4(AsciiColor.oklab(F3(0, 1, 0)), 0.5))
    }

    func testSwitchingAsciiOnAndOffKeepsTheGrassAndRestoresTheOriginalPicture() throws {
        let document = try LoomCompiler.compile("""
        state effect = false
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), background: "#000000", shadows: false) {
            Light(.ambient, intensity: 1)
            GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"]).position([0.5, -0.5, 0.5]).ascii(.plain, exposure: 0.5)
        }.ascii(effect, cell: [4, 6], animate: false).frame(width: 96, height: 96)
        """)
        let runtime = LoomTestPage(document: document, trust: .user)
        driver.glyphMask = solid
        try draw(runtime)
        let original = driver.pixels, green = pixel(48, 48).y
        runtime.set("effect", .bool(true))
        try draw(runtime)
        XCTAssertEqual(Int(pixel(48, 48).y), Int(green) / 2, accuracy: 3)
        XCTAssertGreaterThan(pixel(48, 48).y, 60)
        XCTAssertFalse(driver.wantsClock)
        runtime.set("effect", .bool(false))
        try draw(runtime)
        XCTAssertEqual(driver.pixels, original)
    }

    func testVisibleSwayAndLiveHeightReuseTheMaskAndPause() throws {
        let runtime = try stage("""
        GlyphGrass(area: [3, 3], density: 6, height: 0.7, patches: 0, sway: breeze, glyphs: "|", live: ["rate": rate, "wind": 0]).visible(shown)
        """, states: "state breeze = 3\nstate shown = true\nstate rate = 0")
        var requests = 0
        driver.glyphMask = { _, w, h, _ in
            requests += 1
            return Array(repeating: 255, count: w * h)
        }
        for live in [false, true] {
            if live {
                runtime.set("breeze", .int(0))
                runtime.set("rate", .int(2))
            }
            try draw(runtime)
            XCTAssertTrue(driver.wantsClock)
            let first = driver.pixels
            driver.advance(0.1)
            XCTAssertTrue(driver.draw(width: 96, height: 96))
            XCTAssertNotEqual(first, driver.pixels)
        }
        XCTAssertEqual(requests, 1)
        runtime.set("stopped", .bool(true))
        try draw(runtime)
        XCTAssertFalse(driver.wantsClock)
        driver.advance(0.1)
        XCTAssertFalse(driver.draw(width: 96, height: 96))
        runtime.set("stopped", .bool(false))
        runtime.set("shown", .bool(false))
        try draw(runtime)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertEqual(pixel(48, 48), .zero)
        driver.release()
        XCTAssertEqual(driver.bufferBytes, 0)
    }

    func testClosingAHoleRevealsABladeWhoseTipBendsAwayFromAPusher() throws {
        let runtime = try stage("""
        Mesh(.box).size(0.1).position([x, -1.5, 0]).id("runner")
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, holes: holes, push: ["runner"]).position([0.5, -0.5, 0.5])
        """, states: "state holes = [[-0.5, -0.5, 1]]\nstate x = -0.1")
        driver.glyphMask = solid
        try draw(runtime)
        XCTAssertEqual(pixel(48, 58), .zero)
        runtime.set("holes", .list([]))
        try draw(runtime)
        XCTAssertGreaterThan(pixel(48, 58).y, 0)
        XCTAssertGreaterThan(pixel(66, 45).y, 0)
        XCTAssertEqual(pixel(29, 45), .zero)
        runtime.set("x", .double(0.1))
        try draw(runtime)
        XCTAssertGreaterThan(pixel(48, 58).y, 0)
        XCTAssertGreaterThan(pixel(29, 45).y, 0)
        XCTAssertEqual(pixel(66, 45), .zero)
        XCTAssertFalse(driver.wantsClock)
    }

    func testDenseGrassCoversEveryQuadrantAndLeavesRoomForAnotherField() throws {
        let runtime = try stage("""
        GlyphGrass(area: [4, 4], density: 100, height: 1, patches: 0, sway: 0, colors: ["#00ff00"])
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#ff0000"]).position([0.5, 2, 0.5])
        """, eye: "[0, 8, 0]")
        driver.glyphMask = solid
        try draw(runtime)
        let first = driver.pixels
        for y in [0, 48] {
            for x in [0, 48] {
                var green = 0
                for row in y..<y + 48 {
                    for column in x..<x + 48 where pixel(column, row).y > 40 { green += 1 }
                }
                XCTAssertGreaterThan(green, 250)
            }
        }
        XCTAssertGreaterThan(pixel(48, 38).x, 100)
        driver.release()
        try draw(runtime)
        XCTAssertEqual(driver.pixels, first)
    }

    func testCalmGrassAndSwayingMeshesUseTheSameGust() throws {
        let runtime = try stage("""
        Mesh(.box).size([0.2, 1, 0.2]).position([-1, 0, 0]).sway().id("plant")
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0).position([0.5, -0.5, 0.5])
        """)
        runtime.set("gustLevel", .int(0))
        driver.glyphMask = solid
        try draw(runtime)
        let calm = driver.pixels
        let plant = try XCTUnwrap(driver.scene.node("plant"))
        driver.advance(0.1)
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertEqual(plant.sway.tilt, .zero)
        XCTAssertEqual(driver.pixels, calm)
        runtime.set("gustLevel", .int(2))
        try draw(runtime)
        for _ in 0..<4 {
            driver.advance(0.1)
            XCTAssertTrue(driver.draw(width: 96, height: 96))
        }
        XCTAssertGreaterThan(plant.sway.tilt.x, 0)
        XCTAssertLessThan(driver.scene.gust, 2)
        XCTAssertNotEqual(driver.pixels, calm)
    }

    func testMovingADenseStripReleasesItsOldBand() throws {
        let runtime = try stage("""
        GlyphGrass(area: [8, 8], density: 100, height: 0.02, patches: 0, sway: 0).scale([0.02, 1, 0.02]).position([0, y, 0])
        """, states: "state y = 1.0")
        driver.glyphMask = solid
        try draw(runtime)
        runtime.set("y", .double(-1))
        try draw(runtime)
        let moved = driver.bufferBytes
        runtime.set("y", .double(-0.9))
        try draw(runtime)
        XCTAssertLessThan(driver.bufferBytes + 4096 * 4, moved)
    }

    func testUserBudgetIsSharedAndSkipsHiddenFields() throws {
        let runtime = try stage("""
        GlyphGrass(area: [200, 400], density: 1, patches: 0, glyphs: "a").visible(first)
        GlyphGrass(area: [1, 1], density: 1, patches: 0, height: 1, glyphs: "b").position([0.5, -0.5, 0.5])
        """, states: "state first = true")
        var requests: [String] = []
        driver.glyphMask = { text, w, h, _ in
            requests.append(text)
            return text == "a" ? [0] : Array(repeating: 255, count: w * h)
        }
        try draw(runtime)
        XCTAssertEqual(driver.scene.nodes.compactMap { $0.grass?.cards.count }, [80_000, 1])
        XCTAssertEqual(requests, ["a"])
        XCTAssertEqual(pixel(48, 48), .zero)
        XCTAssertFalse(driver.wantsClock)
        runtime.set("first", .bool(false))
        try draw(runtime)
        XCTAssertEqual(requests, ["a", "b"])
        XCTAssertGreaterThan(pixel(48, 48).y, 0)
        XCTAssertTrue(driver.wantsClock)
    }

    func testOnlyInkReceivesTheDirectionalShadow() throws {
        let runtime = try stage("""
        Mesh(.box).size([1.2, 0.5, 2]).position([-1.5, 1.5, 0]).material(.unlit("#ff0000")).receiveShadow(false)
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"]).position([0.5, 0, 0.5]).receiveShadow(receives)
        """, states: "state receives = true", eye: "[0, 8, 0]", lights: "Light(.ambient, intensity: 0.1) Light(.directional, intensity: 0.9, direction: [1, -1, 0], shadow: true)")
        driver.glyphMask = solid
        try draw(runtime)
        let inShade = pixel(48, 38).y
        runtime.set("receives", .bool(false))
        try draw(runtime)
        XCTAssertGreaterThan(Int(pixel(48, 38).y) - Int(inShade), 50)
        XCTAssertFalse(driver.wantsClock)
    }
}
