@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import XCTest

final class ContactShadow3DTests: XCTestCase {
    private let driver = SceneDriver3D(trust: .app)

    override func setUpWithError() throws {
        let rig = try Model3DAsset(id: "rig.glb", payload: DemoRig3D.payload())
        driver.scene.modelResolver = { name, _ in name == "rig.glb" ? rig : nil }
    }

    private func draw(_ runtime: LoomTestPage, width: Int = 100, height: Int = 100) throws -> [UInt8] {
        let container = try runtime.scene3D(CGFloat(width), CGFloat(height))
        driver.sync(container)
        XCTAssertTrue(driver.draw(width: width, height: height))
        return driver.pixels
    }

    func testShadowStrengthAmbientAndContactShadowsDarkenShade() throws {
        func scene(_ extra: String) throws -> [UInt8] {
            let source = """
            Scene3D(camera: .perspective(fov: 40, position: [0, 9, 9], target: [0, 0, 0]), background: "#000000"\(extra)) {
                Light(.ambient, intensity: 0.5)
                Light(.directional, intensity: 1, direction: [1, -1, 0])
                Mesh(.plane).size([30, 1, 30]).color("#707070")
                Mesh(.box).size([2, 2, 2]).position([-3, 1, 0]).color("#707070")
                Model("rig.glb").play("idle").speed(0).position([3, 0, 0]).id("hero")
            }.frame(width: 240, height: 180)
            """
            return try draw(LoomTestPage(document: LoomCompiler.compile(source), trust: .app), width: 240, height: 180)
        }
        let plain = try scene(", contactShadows: false")
        let strong = try scene(", shadowStrength: 1, shadowAmbient: 0.3")
        let contact = try scene("")
        let eye = F3(0, 9, 9)
        let projection = SceneCamera3D().projection(distance: simd_length(eye), aspect: 240 / 180, fov: 40)
        let viewProj = projection * M3D.lookAt(eye: eye, target: .zero)
        func luma(_ pixels: [UInt8], _ world: F3) -> Int {
            let c = viewProj * F4(world, 1)
            let x = Int((c.x / c.w + 1) * 120), y = Int((1 - c.y / c.w) * 90)
            let i = (y * 240 + x) * 4
            return Int(pixels[i]) + Int(pixels[i + 1]) + Int(pixels[i + 2])
        }
        let shade = F3(-1.1, 0, 0.3), open = F3(0, 0, 3), foot = F3(2.72, 0, 0.1)
        XCTAssertLessThan(luma(plain, shade), luma(plain, open) * 9 / 10)
        XCTAssertLessThan(luma(strong, shade) * 10, luma(plain, shade) * 6)
        XCTAssertEqual(Double(luma(strong, open)), Double(luma(plain, open)), accuracy: 6)
        XCTAssertLessThan(luma(contact, foot), luma(plain, foot) * 19 / 20)
    }

    func testPointShadowsFollowTheLightOnlyOnReceivingSurfaces() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state contacts = false
        state receives = true
        state lightX = -1.5
        Scene3D(camera: .ortho(size: 4, position: [0, 8, 0]), shadows: false, contactShadows: contacts) {
            Light(.point, intensity: 1.5, range: 8).position([lightX, 1.8, 0])
            Mesh(.plane).size([3.6, 1, 3.6]).color("#ffffff").receiveShadow(receives)
            Model("rig.glb").material(.unlit("#cccccc")).move([0, 0, 18])
        }.frame(width: 100, height: 100)
        """), trust: .app)
        let plain = try draw(runtime)
        runtime.set("contacts", .bool(true))
        let shaded = try draw(runtime)
        let right = (50 * 100 + 75) * 4, left = (50 * 100 + 24) * 4
        XCTAssertGreaterThan(plain[right], 70)
        XCTAssertEqual(shaded[right], 0)
        let penumbra = (77 * 100 + 75) * 4
        XCTAssertGreaterThan(shaded[penumbra], 10)
        XCTAssertLessThan(shaded[penumbra], plain[penumbra] - 10)
        XCTAssertGreaterThan(shaded[left], 150)
        XCTAssertLessThan(shaded[(50 * 100 + 41) * 4], plain[(50 * 100 + 41) * 4] - 25)
        XCTAssertTrue(stride(from: 3, to: shaded.count, by: 4).allSatisfy { plain[$0] == shaded[$0] })
        runtime.set("receives", .bool(false))
        XCTAssertEqual(try draw(runtime), plain)
        runtime.set("receives", .bool(true))
        runtime.set("lightX", .double(1.5))
        let reversed = try draw(runtime)
        XCTAssertEqual(reversed[left], 0)
        XCTAssertGreaterThan(reversed[right], 150)
        driver.advance(0.1)
        XCTAssertTrue(driver.draw(width: 100, height: 100))
        XCTAssertGreaterThan(driver.pixels[left], 70)
    }

    func testAmbientContactFollowsTheModelAndClearsWhenDisabled() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state x = -1.0
        state contacts = false
        state linearLight = false
        state casts = true
        state shown = true
        Scene3D(camera: .ortho(size: 4, position: [0, 8, 0]), shadows: false, contactShadows: contacts, linear: linearLight) {
            Light(.ambient, intensity: 1)
            Mesh(.plane).size([4, 1, 4]).color("#ffffff").receiveShadow(false)
            Model("rig.glb").position([x, 0, 0]).visible(shown).castShadow(casts)
        }.frame(width: 100, height: 100)
        """), trust: .app)
        let plain = try draw(runtime)
        let left = (50 * 100 + 15) * 4, right = (50 * 100 + 84) * 4
        runtime.set("contacts", .bool(true))
        let shaded = try draw(runtime)
        XCTAssertLessThan(shaded[left], 220)
        XCTAssertEqual(shaded[right], 255)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: 100, height: 100))
        for key in ["contacts", "casts"] {
            runtime.set(key, .bool(false))
            XCTAssertEqual(try draw(runtime), plain, key)
            runtime.set(key, .bool(true))
            XCTAssertEqual(try draw(runtime), shaded, key)
        }
        runtime.set("linearLight", .bool(true))
        let linear = try draw(runtime)
        runtime.set("contacts", .bool(false))
        XCTAssertEqual(try draw(runtime), linear)
        runtime.set("linearLight", .bool(false))
        runtime.set("contacts", .bool(true))
        runtime.set("x", .double(1))
        let moved = try draw(runtime)
        XCTAssertEqual(moved[left], 255)
        XCTAssertEqual(moved[right], shaded[left], accuracy: 1)
        runtime.set("shown", .bool(false))
        let hidden = try draw(runtime)
        XCTAssertTrue(hidden.allSatisfy { $0 == 255 })
        runtime.set("contacts", .bool(false))
        XCTAssertEqual(try draw(runtime), hidden)
        driver.release()
        XCTAssertLessThan(driver.bufferBytes, 1000)
    }

    func testOnlyTheFourClosestEligibleModelsCastAroundTheCameraTarget() throws {
        var payload = DemoRig3D.payload()
        payload.skeleton = nil
        payload.animations = []
        for i in payload.meshes.indices {
            payload.meshes[i].jointIndices = []
            payload.meshes[i].jointWeights = []
        }
        let rigid = try Model3DAsset(id: "rigid", payload: payload)
        let resolve = driver.scene.modelResolver
        driver.scene.modelResolver = { name, trust in name == "rigid" ? rigid : resolve?(name, trust) }
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state center = 0.0
        Scene3D(camera: .ortho(size: 10, position: [center, 10, 0], target: [center, 0, 0])) {
            Light(.ambient, intensity: 1)
            Mesh(.plane).size([20, 1, 10]).color("#ffffff")
            Model("rig.glb").visible(false)
            Model("rig.glb").scale(0.001)
            Model("rig.glb").castShadow(false)
            Model("rigid")
            for i in range(5) key i {
                Model("rig.glb").position([i * 2 - 5, 0, 0])
            }
        }.frame(width: 120, height: 100)
        """), trust: .app)
        func cast(_ start: Int) throws -> [Bool] {
            let pixels = try draw(runtime, width: 120)
            return (0..<5).map { pixels[(50 * 120 + start + $0 * 20 + 3) * 4] < 220 }
        }
        XCTAssertEqual(try cast(10), [false, true, true, true, true])
        runtime.set("center", .double(-2))
        XCTAssertEqual(try cast(30), [true, true, true, true, false])
    }

    func testSunAloneKeepsLambertLightingUniformWithASkinnedModel() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        Scene3D(camera: .ortho(size: 4, position: [0, 8, 0]), shadows: false) {
            Light(.directional, intensity: 1, direction: [0, -1, 0])
            Model("rig.glb")
        }.frame(width: 100, height: 100)
        """), trust: .app)
        _ = try draw(runtime)
        var view = SceneView3D()
        view.lighting = SceneLighting3D(driver.scene.authoredNodes, contactTarget: .zero)
        XCTAssertEqual(view.lighting.contacts.count, 1)
        var frame = RasterFrame3D()
        frame.begin(view, width: 100, height: 100)
        XCTAssertTrue(frame.light.isUniform(RasterSurface3D(material: 1, roughness: 128, metalness: 0)))
    }
}
