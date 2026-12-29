@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import XCTest

final class PanelRaster3DTests: XCTestCase {
    private let side = 100
    private var driver = SceneDriver3D(trust: .app)
    private var shown: LoomTestPage?

    private func stage(_ nodes: String, _ arguments: String = "", camera: String = "position: [0, 0, 10], target: [0, 0, 0]", look: String = "") throws -> LoomTestPage {
        LoomTestPage(document: try LoomCompiler.compile("""
        state shown = true
        state x = 0.0
        Scene3D(camera: .ortho(size: 4, \(camera)), background: "#000000"\(arguments)) {
            \(nodes)
        }\(look).frame(width: 100, height: 100)
        """), trust: .app)
    }

    private func panel(_ look: String = "", _ arguments: String = "width: 2") -> String {
        "Panel3D(.texture, \(arguments)) { Rect() }.frame(width: 100, height: 100)\(look)"
    }

    private func draw(_ runtime: LoomTestPage, _ texels: [SIMD4<UInt8>] = [SIMD4(255, 0, 0, 255)], width: Int = 1, sprite: SceneSprite3D? = nil) throws -> Bool {
        shown = runtime
        let scene = try runtime.scene3D(CGFloat(side))
        scene.forEachDescendant { if $0.style.panel3d != .null { $0.frame = CGRect(x: 0, y: 0, width: 100, height: 100) } }
        driver.holdsPanels = true
        driver.sync(scene)
        let height = texels.count / width
        for view in driver.panelViews(backing: 1) {
            driver.show(PanelPicture3D(width: width, height: height, extent: CGSize(width: width, height: height), texels: texels), for: view.element)
        }
        return driver.draw(width: side, height: side) { _ in sprite }
    }

    private func pixel(_ x: Int, _ y: Int) -> [UInt8] { Array(driver.pixels[(y * side + x) * 4..<(y * side + x) * 4 + 4]) }

    func testAPanelIsDrawnAtItsWidthAndTheRightWayUp() throws {
        let colors = [SIMD4<UInt8>(255, 0, 0, 255), SIMD4(0, 255, 0, 255), SIMD4(0, 0, 255, 255), SIMD4(255, 255, 255, 255)]
        XCTAssertTrue(try draw(try stage(panel(".material(.unlit)")), colors, width: 2))
        XCTAssertEqual([pixel(28, 28), pixel(71, 28), pixel(28, 71), pixel(71, 71)], colors.map { [$0.x, $0.y, $0.z, $0.w] })
        XCTAssertEqual([pixel(24, 50), pixel(75, 50), pixel(50, 24), pixel(50, 75)], Array(repeating: [0, 0, 0, 255], count: 4))
    }

    func testAMeshHidesAPanelAndAPanelHidesAMesh() throws {
        let box = "Mesh(.box).size([1, 1, 0.2]).material(.unlit(\"#00ff00\"))"
        XCTAssertTrue(try draw(try stage(box + ".position([-0.5, 0, 1]); " + box + ".position([0.5, 0, -1]); " + panel(".material(.unlit)"))))
        XCTAssertEqual([pixel(40, 50), pixel(60, 50)], [[0, 255, 0, 255], [255, 0, 0, 255]])
    }

    func testAClearPartShowsWhatIsBehindAndAThinOneMixesWithIt() throws {
        let box = "Mesh(.box).size([4, 4, 0.2]).position([0, 0, -1]).material(.unlit(\"#0000ff\"))"
        XCTAssertTrue(try draw(try stage(box + "; " + panel(".material(.unlit)")), [SIMD4(0, 0, 0, 0), SIMD4(128, 0, 0, 128)], width: 2))
        XCTAssertEqual([pixel(28, 50), pixel(71, 50)], [[0, 0, 255, 255], [128, 0, 127, 255]])
    }

    func testSpritesAreDrawnAfterThePanelsAndHideBehindThem() throws {
        let sprite = try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 128, 0, 128]))
        func spark(_ x: Double, _ z: Double) -> String {
            "Emitter3D(image: \"spark\", rate: 2, life: 3, velocity: 0, size: 0.4, warmUp: 0.6).position([\(x), 0, \(z)])"
        }
        XCTAssertTrue(try draw(try stage([spark(-0.5, 1), spark(0.5, -1), spark(1.5, -1), panel(".material(.unlit)")].joined(separator: "; ")), sprite: sprite))
        XCTAssertEqual([pixel(37, 50), pixel(62, 50), pixel(87, 50)], [[127, 128, 0, 255], [255, 0, 0, 255], [0, 128, 0, 255]])
    }

    func testPlacedInstancesAreDrawnBehindAndInFrontOfAPanel() throws {
        let document = try LoomCompiler.compile(#"""
        shader paint """
        LOOM_INSTANCE(paint) { return half4(half3(instance.args.rgb), 1.0h); }
        """
        shader paintPlace """
        LOOM_PLACE(paintPlace) {
            return float4x4(float4(u.size * u.args[0].xy, u.size.y * u.args[0].z, 0.0), u.args[1], float4(0.0), float4(1.0, 0.0, 0.0, 0.0));
        }
        """
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "clear") {
            Panel3D(.texture, width: 2) { Rect() }.frame(width: 100, height: 100).material(.unlit)
            Sprites3D("paint", [0.5, 0.5, 0.8, 0], [0, 0, 1, 1], instances: 1, place: "paintPlace", depth: .back)
            Sprites3D("paint", [0.5, 0.5, 0.1, 0], [0, 1, 0, 1], instances: 1, place: "paintPlace", depth: .front)
        }.frame(width: 100, height: 100)
        """#, trust: .app)
        driver = SceneDriver3D(trust: .app, materials: SceneDriver3D.materials(in: document))
        XCTAssertTrue(try draw(LoomTestPage(document: document, trust: .app), [SIMD4(255, 0, 0, 255), SIMD4(128, 0, 0, 128)], width: 2))
        XCTAssertEqual([pixel(15, 50), pixel(30, 50), pixel(70, 50), pixel(50, 50)],
                       [[0, 0, 255, 255], [255, 0, 0, 255], [128, 0, 127, 255], [0, 255, 0, 255]])
    }

    func testGrassShowsThroughAThinPanel() throws {
        let grass = "GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: [\"#00ff00\"]).position([0.5, -0.5, 0.5])"
        driver.glyphMask = { _, width, height, _ in Array(repeating: 255, count: width * height) }
        XCTAssertTrue(try draw(try stage("Light(.ambient, intensity: 1); " + panel(".position([0, 0, 2]).material(.unlit)") + "; " + grass), [SIMD4(128, 0, 0, 128)]))
        XCTAssertEqual(pixel(28, 50), [128, 0, 0, 255])
        XCTAssertEqual(pixel(50, 50)[0], 128)
        XCTAssertGreaterThan(pixel(50, 50)[1], 60)
    }

    func testAPanelShowsThroughTheGapsOfAGlyphMeshAndMixesWithItsStrokes() throws {
        let glyphs = "Mesh(.box).size([2, 2, 0.1]).position([0, 0, 1]).material(.glyphs(\"#ff0000\", alphabet: \"B\", scale: 8, cutout: 0.5, grain: 0, ink: 1)); "
        func draw(_ z: Int, _ texel: SIMD4<UInt8>) throws -> [[UInt8]] {
            driver = SceneDriver3D(trust: .app)
            driver.glyphProvider = { _, width, height, _ in (0..<(width * height)).map { $0 % width < width / 2 ? 255 : 0 } }
            XCTAssertTrue(try self.draw(try stage("Light(.ambient, intensity: 1.25); " + glyphs + panel(".position([0, 0, \(z)]).material(.unlit)")), [texel]))
            return [pixel(54, 55), pixel(66, 55)]
        }
        XCTAssertEqual(try draw(0, SIMD4(0, 0, 255, 255)), [[255, 0, 0, 255], [0, 0, 255, 255]])
        XCTAssertEqual(try draw(2, SIMD4(0, 0, 128, 128)), [[127, 0, 128, 255], [0, 0, 128, 255]])
    }

    func testAPanelWithoutADepthIsDrawnWithoutItsLight() throws {
        XCTAssertTrue(try draw(try stage("Light(.directional, intensity: 1, direction: [0, 0, -1]); " + panel(".scale([1, 1, 0])"))))
        XCTAssertEqual(pixel(50, 50), [0, 0, 0, 255])
    }

    private func centers() throws -> SceneRaster3D {
        var view = driver.view
        view.ascii = true
        let raster = SceneRaster3D(), quads = try XCTUnwrap(driver.panels).quads(driver.scene)
        XCTAssertTrue(raster.draw(driver.scene, view, width: side, height: side, panels: quads))
        return raster
    }

    func testAPanelIsPartOfTheAsciiPictureWithItsOwnLook() throws {
        let nodes = ["Mesh(.box).size([4, 4, 0.2]).position([0, 0, -1]).material(.unlit(\"#0000ff\"))",
                     "Mesh(.box).size([1, 1, 0.2]).position([-0.5, 0, 1]).material(.unlit(\"#00ff00\"))",
                     panel(".material(.unlit).ascii(.glow, fill: 0.5)")].joined(separator: "; ")
        let texels = [SIMD4<UInt8>(255, 0, 0, 255), SIMD4(128, 0, 0, 128)]
        XCTAssertTrue(try draw(try stage(nodes), texels, width: 2))
        let raster = try centers()
        let places = [(10, 50), (28, 50), (28, 30), (71, 50)].map { $1 * side + $0 }
        XCTAssertEqual(places.map { Array(raster.pixels[$0 * 4..<$0 * 4 + 4]) }, [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [128, 0, 127, 255]])
        XCTAssertEqual(places.map { [raster.asciiInfo[$0].y, raster.asciiInfo[$0].z] }, [[0, 0], [0, 0], [3, 1], [3, 1]])
        XCTAssertEqual(raster.asciiSets[1], F4(1, 0.5, 0, 1))
        let depths = places.map { raster.asciiDepth[$0] }
        XCTAssertLessThan(depths[1], depths[2])
        XCTAssertLessThan(depths[2], depths[0])
        XCTAssertEqual(depths[2], depths[3], accuracy: 1e-5)

        let whole = try stage(panel(".material(.unlit)"), look: ".ascii(true, cell: [10, 10], ramp: \"#\", edges: false, crisp: true)")
        driver = SceneDriver3D(trust: .app)
        driver.glyphMask = { _, width, height, _ in Array(repeating: 255, count: width * height) }
        XCTAssertTrue(try draw(whole))
        XCTAssertGreaterThan(Int(pixel(50, 50)[0]), Int(pixel(10, 50)[0]) + 60)
        XCTAssertFalse(driver.draw(width: side, height: side))
    }

    func testAnEdgeOverAnEdgeKeepsBothColors() throws {
        let front = "Mesh(.box).size([1.02, 4, 0.2]).position([-1.5, 0, 2]).material(.unlit(\"#00ff00\"))"
        XCTAssertTrue(try draw(try stage(front + "; " + panel(".material(.unlit)"))))
        let edge = pixel(25, 50)
        XCTAssertEqual(edge[2], 0)
        XCTAssertGreaterThan(edge[1], 0)
        XCTAssertGreaterThan(edge[0], 0)
        XCTAssertEqual(Int(edge[0]) + Int(edge[1]), 255, accuracy: 2)
    }

    func testTheBackOfAPanelTakesTheLightThatFallsOnIt() throws {
        func light(_ z: Int) -> String { "Light(.ambient, intensity: 0.2); Light(.directional, intensity: 0.6, direction: [0, 0, \(z)]); " + panel() }
        let behind = "position: [0, 0, -10], target: [0, 0, 0]", inside = (25..<75).flatMap { y in (25..<75).map { SIMD2($0, y) } }
        XCTAssertTrue(try draw(try stage(light(-1))))
        let bright = pixel(50, 50)
        XCTAssertTrue(try draw(try stage(light(1))))
        XCTAssertGreaterThan(Int(bright[0]), Int(pixel(50, 50)[0]) + 60)
        for camera in ["position: [0, 0, 10], target: [0, 0, 0]", behind] {
            driver = SceneDriver3D(trust: .app)
            XCTAssertTrue(try draw(try stage(light(camera == behind ? 1 : -1), camera: camera)))
            let ascii = try centers()
            for at in inside {
                XCTAssertEqual(pixel(at.x, at.y), bright, "\(camera) \(at)")
                let i = (at.y * side + at.x) * 4
                XCTAssertEqual(Array(ascii.pixels[i..<i + 4]), bright, "\(camera) \(at)")
            }
        }
    }

    func testAPictureTooFaintToSeeIsNotDrawn() throws {
        for (alpha, red) in [(UInt8(1), UInt8(0)), (2, 2)] {
            driver = SceneDriver3D(trust: .app)
            XCTAssertTrue(try draw(try stage(panel(".material(.unlit)")), [SIMD4(alpha, 0, 0, alpha)]))
            let ascii = try centers().pixels, i = (50 * side + 50) * 4
            XCTAssertEqual([pixel(50, 50)[0], pixel(74, 50)[0], ascii[i]], [red, red, red])
        }
    }

    func testAClearPanelHidesNothingBehindIt() throws {
        let sprite = try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 128, 0, 128]))
        let spark = "Emitter3D(image: \"spark\", rate: 2, life: 3, velocity: 0, size: 0.4, warmUp: 0.6).position([0.5, 0, -1])"
        XCTAssertTrue(try draw(try stage(spark), sprite: sprite))
        let bare = driver.pixels
        XCTAssertEqual(pixel(62, 50), [0, 128, 0, 255])
        for shift in 0..<4 {
            driver = SceneDriver3D(trust: .app)
            let clear = panel(".position([\(Double(shift) * 0.04), 0, 1]).material(.unlit)")
            XCTAssertTrue(try draw(try stage(spark + "; " + clear), [.zero], sprite: sprite))
            XCTAssertTrue(driver.pixels == bare, "\(shift)")
        }
    }

    func testTheAsciiPictureHasTheColorsOfThePlainOneInsideEveryTriangle() throws {
        let texels = (UInt8(0)..<49).map { i -> SIMD4<UInt8> in
            let alpha: UInt8 = i % 7 == 0 ? 245 : 255
            return i % 5 == 0 ? SIMD4<UInt8>.zero : SIMD4<UInt8>(i * 5, 120 - i * 2, i * 3, alpha)
        }
        let light = "Light(.ambient, intensity: 0.4); Light(.directional, intensity: 0.6, direction: [0.3, -0.2, -1]); "
        for look in ["", ", bevel: 0.2"] {
            driver = SceneDriver3D(trust: .app)
            let nodes = [panel(".position([-0.6, 0.2, 0]).rotation([20, 35, 10])", "width: 2" + look), panel(".position([0.7, -0.4, 1]).rotation([10, 200, 0])", "width: 1.6" + look)]
            XCTAssertTrue(try draw(try stage(light + nodes.joined(separator: "; ")), texels, width: 7))
            let ascii = try centers()
            var drawn = [0, 0, 0, 0], same = [0, 0, 0, 0]
            for y in 0..<side {
                for x in 0..<side where ascii.asciiDepth[y * side + x] < 1 {
                    let i = (y * side + x) * 4
                    drawn[x % 4] += 1
                    if Array(ascii.pixels[i..<i + 4]) == pixel(x, y) { same[x % 4] += 1 }
                }
            }
            XCTAssertGreaterThan(drawn.min() ?? 0, 500, look)
            for x in 0..<4 { XCTAssertGreaterThan(same[x] * 10, drawn[x] * 8, "\(look) \(same) \(drawn)") }
        }
    }

    func testLightFogShadeAndMaterialReachAPanel() throws {
        let light = "Light(.ambient, intensity: 0.5); "
        func red(_ nodes: String, _ arguments: String = "") throws -> UInt8 {
            driver = SceneDriver3D(trust: .app)
            XCTAssertTrue(try draw(try stage(nodes, arguments)))
            return pixel(50, 50)[0]
        }
        XCTAssertEqual(try red(light + panel()), 102)
        XCTAssertEqual(try red(light + panel(".material(.unlit)")), 255)
        XCTAssertEqual(try red(light + panel("", "width: 2, shade: 0")), 255)
        XCTAssertEqual(try red(light + panel("", "width: 2, shade: 0.5")), 179)
        XCTAssertEqual(try red(light + panel(".material(.unlit)"), ", fog: [5, 15]"), 127)
    }

    func testAPanelCastsAndReceivesShadows() throws {
        let light = "Light(.ambient, intensity: 0.2); Light(.directional, intensity: 0.8, direction: [1, -1, 0]); ", above = "position: [0, 8, 0], target: [0, 0, 0]"
        func shades(_ nodes: String, ink: UInt8 = 255) throws -> (lit: Int, shaded: Int) {
            driver = SceneDriver3D(trust: .app)
            driver.glyphProvider = { _, width, height, _ in Array(repeating: ink, count: width * height) }
            XCTAssertTrue(try draw(try stage(light + nodes, camera: above), [SIMD4(255, 255, 255, 255)]))
            return (Int(pixel(25, 50)[0]), Int(pixel(75, 50)[0]))
        }
        let plane = "Mesh(.plane).size([4, 1, 4]).castShadow(false)", flat = ".rotation([-90, 0, 0])"
        let cast = try shades(plane + "; " + panel(flat + ".position([0, 1, 0])", "width: 1"))
        XCTAssertGreaterThan(cast.lit - cast.shaded, 60)
        let still = try shades(plane + "; " + panel(flat + ".position([0, 1, 0]).castShadow(false)", "width: 1"))
        XCTAssertEqual(still.lit, still.shaded)
        let box = "; Mesh(.box).size([0.8, 1, 0.8]).position([0, 1, 0])"
        let taken = try shades(panel(flat, "width: 4") + box)
        XCTAssertGreaterThan(taken.lit - taken.shaded, 60)
        let refused = try shades(panel(flat + ".receiveShadow(false)", "width: 4") + box)
        XCTAssertEqual(refused.lit, refused.shaded)
        let letters = box + ".material(.glyphs(\"#ffffff\", alphabet: \"B\", cutout: 0.5))"
        for (ink, isShaded) in [(UInt8(255), true), (0, false)] {
            let written = try shades(panel(flat, "width: 4") + letters, ink: ink)
            XCTAssertEqual(written.lit - written.shaded > 60, isShaded)
        }
    }

    func testMovingCloudsShadeALitPanelAndKeepItDrawing() throws {
        let light = "Light(.ambient, intensity: 0.2); Light(.directional, intensity: 0.8, direction: [0, -1, 0]); "
        func shades(_ look: String) throws -> Set<UInt8> {
            driver = SceneDriver3D(trust: .app)
            XCTAssertTrue(try draw(try stage(light + panel(".rotation([-90, 0, 0])" + look, "width: 4"), #", cloudShadows: ["scale": 3, "darkness": 1]"#, camera: "position: [0, 8, 0], target: [0, 0, 0]")))
            return Set((0..<side).map { pixel($0, 50)[0] })
        }
        XCTAssertGreaterThan(try shades("").count, 5)
        XCTAssertTrue(driver.wantsClock)
        XCTAssertEqual(try shades(".material(.unlit)"), [255])
        XCTAssertFalse(driver.wantsClock)
    }

    func testSixBevelledPanelsCloseACube() throws {
        let turns = ["[0, 0, 0]", "[0, 90, 0]", "[0, 180, 0]", "[0, -90, 0]", "[-90, 0, 0]", "[90, 0, 0]"]
        let places = ["[0, 0, 1]", "[1, 0, 0]", "[0, 0, -1]", "[-1, 0, 0]", "[0, 1, 0]", "[0, -1, 0]"]
        let faces = zip(turns, places).map { panel(".position(\($1)).rotation(\($0))", "width: 2, bevel: 0.3") }.joined(separator: "; ")
        XCTAssertTrue(try draw(try stage("Light(.ambient, intensity: 0.4); Light(.directional, intensity: 0.6, direction: [0, 0, -1]); Group { \(faces) }.rotation([25, 35, 0])")))
        var spans = 0
        for y in 0..<side {
            let covered = (0..<side).filter { pixel($0, y)[0] > 0 }
            guard let first = covered.first, let last = covered.last else { continue }
            spans += 1
            XCTAssertEqual(covered.count, last - first + 1, "row \(y)")
        }
        XCTAssertGreaterThan(spans, 60)
    }

    func testABevelRoundsTheCornersAndBendsTheLight() throws {
        let light = "Light(.ambient, intensity: 0.2); Light(.directional, intensity: 0.8, direction: [0, 0, -1]); "
        XCTAssertTrue(try draw(try stage(light + panel("", "width: 2, bevel: 0.5"))))
        XCTAssertEqual(pixel(26, 26)[0], 0)
        XCTAssertGreaterThan(pixel(50, 26)[0], 0)
        XCTAssertLessThan(pixel(50, 27)[0], pixel(50, 50)[0])
    }

    private func texel(_ picture: PanelPicture3D, _ uv: SIMD2<Float>) -> F4 {
        guard uv.x.isFinite, uv.y.isFinite else { return .zero }
        func color(_ x: Int, _ y: Int) -> F4 { F4(picture.texels[y * picture.width + x]) }
        let x = min(max(uv.x * Float(picture.width) - 0.5, 0), Float(picture.width - 1)), y = min(max(uv.y * Float(picture.height) - 0.5, 0), Float(picture.height - 1))
        let x0 = Int(x), y0 = Int(y), x1 = min(x0 + 1, picture.width - 1), y1 = min(y0 + 1, picture.height - 1), across = x - Float(x0), down = y - Float(y0)
        let upper = color(x0, y0) * (1 - across) + color(x1, y0) * across, lower = color(x0, y1) * (1 - across) + color(x1, y1) * across
        return (upper * (1 - down) + lower * down) / 255
    }

    func testFourPixelsReadAPictureLikeOne() throws {
        var random = SeededRandom(seed: 41)
        for _ in 0..<200 {
            let width = Int.random(in: 1...9, using: &random), height = Int.random(in: 1...9, using: &random)
            let texels = (0..<width * height).map { _ in SIMD4<UInt8>.random(in: 0...255, using: &random) }
            let picture = try XCTUnwrap(PanelPicture3D(width: width, height: height, extent: CGSize(width: width, height: height), texels: texels))
            for _ in 0..<100 {
                var u = F4.random(in: -0.3...1.3, using: &random), v = F4.random(in: -0.3...1.3, using: &random)
                let odd = Int.random(in: 0..<16, using: &random)
                if odd < 4 { u[odd] = [.nan, .infinity, -.infinity, 1e30][Int.random(in: 0..<4, using: &random)] }
                if odd > 11 { v[odd - 12] = [.nan, .infinity, -.infinity, -1e30][Int.random(in: 0..<4, using: &random)] }
                let seen = SIMD4<Int32>.random(in: 0...3, using: &random) .> 0, made = picture.sample(RasterPoint3D(u, v), seen: seen)
                for i in 0..<4 {
                    XCTAssertEqual(F4(made.color[i], made.alpha[i]), seen[i] ? texel(picture, SIMD2(u[i], v[i])) : .zero, "\(u) \(v) \(i)")
                }
            }
        }
    }

    func testFourPixelsOfABevelBendLikeOne() {
        var random = SeededRandom(seed: 43), kept = 0, dropped = 0
        for _ in 0..<200 {
            let turn = F3.random(in: -180...180, using: &random), size = F3.random(in: 0.2...2, using: &random)
            let bend = PanelBend3D(M3D.trs(.random(in: -1...1, using: &random), turn, size), bevel: .random(in: 0.01...0.6, using: &random))
            let eye = F3.random(in: -4...4, using: &random)
            for _ in 0..<50 {
                let points = (0..<4).map { _ -> F3 in
                    let at = F3.random(in: -1...1, using: &random)
                    let across: F3 = bend.sides.0 * (at.x * size.x * 0.5), down: F3 = bend.sides.1 * (at.y * size.y * 0.5)
                    let out: F3 = bend.sides.2 * (size.x * 0.5 * abs(at.z))
                    return bend.centre + across + down + out
                }
                let world = RasterQuad3D(F4(points[0].x, points[1].x, points[2].x, points[3].x), F4(points[0].y, points[1].y, points[2].y, points[3].y),
                                         F4(points[0].z, points[1].z, points[2].z, points[3].z))
                let made = bend.normal(at: world, eye: F4(eye, 0))
                for i in 0..<4 {
                    let offset: F3 = points[i] - bend.centre, sides: [F3] = [bend.sides.0, bend.sides.1, bend.sides.2]
                    let local = F3(simd_dot(offset, sides[0]), simd_dot(offset, sides[1]), simd_dot(offset, sides[2]))
                    let out: F3 = local - simd_max(-bend.core, simd_min(bend.core, local)), length: Float = simd_length(out)
                    let n: F3 = length > 1e-6 ? F3(out.x / length, out.y / length, out.z / length) : F3(0, 0, 1)
                    let view: F3 = simd_normalize(eye - points[i]), own: Float = n.z + simd_dot(sides[2], view) + PanelBend3D.sharedEdge
                    let others: [(Float, F3)] = [(n.x, sides[0]), (-n.x, -sides[0]), (n.y, sides[1]), (-n.y, -sides[1])]
                    let toOthers: [Float] = others.compactMap { other in other.0 > PanelBend3D.facing ? other.0 + simd_dot(other.1, view) - own : nil }
                    if toOthers.contains(where: { abs($0) < 1e-4 }) { continue }
                    let isOwn = !toOthers.contains { $0 > 0 }
                    XCTAssertEqual(made.own[i], isOwn)
                    if isOwn { kept += 1 } else { dropped += 1 }
                    let bent: F3 = sides[0] * n.x + sides[1] * n.y + sides[2] * n.z
                    XCTAssertLessThan(simd_length(made.normal[i] - bent), 1e-5)
                }
            }
        }
        XCTAssertGreaterThan(kept, 1000)
        XCTAssertGreaterThan(dropped, 1000)
    }

    func testPixelsBetweenBarsAreThoseOfTheWholePanel() throws {
        let texels = (UInt8(0)..<49).map { i -> SIMD4<UInt8> in SIMD4<UInt8>(i * 5, 120 - i * 2, i * 3, i % 5 == 0 ? 0 : 255) }
        for look in ["", ".rotation([20, 35, 10])"] {
            let light = "Light(.ambient, intensity: 0.4); Light(.directional, intensity: 0.6, direction: [0.3, -0.2, -1]); ", shown = panel(look, "width: 3, bevel: 0.2")
            XCTAssertTrue(try draw(try stage(light + shown), texels, width: 7))
            let whole = driver.pixels
            for shift in 0..<4 {
                driver = SceneDriver3D(trust: .app)
                let bars = (0..<14).map { bar -> String in
                    let x = Double(bar * 7 + shift - 50) * 0.04 + 0.02
                    return "Mesh(.box).size([0.04, 4, 0.1]).position([\(x), 0, 4]).material(.unlit(\"#00ff00\"))"
                }
                XCTAssertTrue(try draw(try stage(light + bars.joined(separator: "; ") + "; " + shown), texels, width: 7))
                for y in 0..<side {
                    for x in 0..<side {
                        let at = (y * side + x) * 4, isBar = x % 7 == shift && x < 98
                        XCTAssertEqual(pixel(x, y), isBar ? [0, 255, 0, 255] : Array(whole[at..<at + 4]), "\(look) \(shift) \(x) \(y)")
                    }
                }
            }
            driver = SceneDriver3D(trust: .app)
        }
    }

    func testARunOfPixelsIsLaidLikeOnePixelOfOneTriangleAtATime() throws {
        _ = try draw(try stage("Light(.directional, intensity: 0.6, direction: [0.3, -0.2, -1]); " + panel()))
        let node = try XCTUnwrap(driver.scene.panelNodes.values.first { $0.panelMode == 1 })
        let side = 24
        var random = SeededRandom(seed: 47), changed = 0
        for round in 0..<64 {
            let texels = (0..<64).map { _ -> SIMD4<UInt8> in
                let alpha = UInt8([0, 90, 255, 255][Int.random(in: 0..<4, using: &random)])
                return SIMD4(.random(in: 0...alpha, using: &random), .random(in: 0...alpha, using: &random), .random(in: 0...alpha, using: &random), alpha)
            }
            let picture = try XCTUnwrap(PanelPicture3D(width: 8, height: 8, extent: CGSize(width: 8, height: 8), texels: texels))
            let turn = F3(.random(in: -80...80, using: &random), .random(in: -80...80, using: &random), .random(in: -180...180, using: &random))
            let world = M3D.trs(.zero, turn, F3(.random(in: 1...3, using: &random), .random(in: 1...3, using: &random), 1))
            var view = SceneView3D()
            view.eye = F3(0, 0, 3)
            view.lighting = SceneLighting3D(driver.scene.nodes)
            view.viewProj = M3D.perspective(fovY: 1, aspect: 1, near: 0.05, far: 100) * M3D.lookAt(eye: view.eye, target: .zero)
            var frame = RasterFrame3D()
            frame.begin(view, width: side, height: side)
            let nearer = round % 4 == 1 ? M3D.trs(F3(12, 0, 1), .zero, F3(40, 40, 1)) : M3D.trs(F3(0.1, 0.05, 0.4), turn, F3(1, 1.3, 1))
            frame.addPanels([world, nearer].map { PanelQuad3D(node: node, world: $0, bevel: round % 8 == 7 ? 0.3 : 0, picture: picture) }, view)
            var samples = (0..<side * side).map { _ -> SIMD4<UInt32> in
                let one = UInt32.random(in: 0...UInt32.max, using: &random)
                return Bool.random(using: &random) && round % 2 == 0 ? SIMD4(one, ~one, one &* 3, one &* 5) : SIMD4(repeating: one)
            }
            var depth = (0..<side * side).map { _ in round % 4 != 1 && Int.random(in: 0..<40, using: &random) == 0 ? F4(0, .infinity, .infinity, 0) : F4(repeating: .infinity) }
            let before = samples
            var single = (depth: depth, samples: samples), brush = frame.panelBrush(try XCTUnwrap(frame.triangles.first).surface)
            let fresh = brush
            for t in frame.triangles {
                brush.lay(frame, t, top: 0, bottom: side, &depth, &samples)
                for part in 0..<4 {
                    var kept = single.depth
                    for i in kept.indices where i % 4 != part { kept[i] = F4(repeating: -.infinity) }
                    var alone = fresh
                    alone.lay(frame, t, top: 0, bottom: side, &kept, &single.samples)
                    alone.flush(frame, &kept, &single.samples)
                    for i in stride(from: part, to: kept.count, by: 4) { single.depth[i] = kept[i] }
                }
            }
            brush.flush(frame, &depth, &samples)
            XCTAssertTrue(samples == single.samples, "\(round)")
            XCTAssertTrue(depth == single.depth, "\(round)")
            if samples != before { changed += 1 }
        }
        XCTAssertGreaterThan(changed, 50)
    }

    func testAPanelAtRestIsNotDrawnAgainAndLeavesWithItsPicture() throws {
        let runtime = try stage("if shown { \(panel(".position([x, 0, 0])")) }")
        XCTAssertTrue(try draw(runtime))
        driver.sync(try runtime.scene3D(CGFloat(side)))
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: side, height: side))
        let bytes = driver.bufferBytes
        runtime.set("shown", .bool(false))
        XCTAssertTrue(try draw(runtime))
        XCTAssertEqual(pixel(50, 50), [0, 0, 0, 255])
        XCTAssertLessThan(driver.bufferBytes, bytes)
    }

    func testHitsAreInThePanelNearestFirstAndStopAtAMesh() throws {
        let near = panel(".position([0.5, 0, 1]).id(\"near\")"), far = panel(".id(\"far\")")
        let runtime = try stage(near + "; " + far)
        XCTAssertTrue(try draw(runtime))
        let both = driver.panelHits(at: CGPoint(x: 60, y: 40))
        XCTAssertEqual(both.map { $0.element.style.id }, ["near", "far"])
        XCTAssertEqual(try XCTUnwrap(both.last).point.x, 70, accuracy: 0.01)
        XCTAssertEqual(try XCTUnwrap(both.last).point.y, 30, accuracy: 0.01)
        XCTAssertEqual(driver.panelHits(at: CGPoint(x: 30, y: 40)).map { $0.element.style.id }, ["far"])
        XCTAssertTrue(driver.panelHits(at: CGPoint(x: 10, y: 40)).isEmpty)
        let covered = try stage(far + "; Mesh(.box).size(0.2).position([0, 0, 1])")
        XCTAssertTrue(try draw(covered))
        XCTAssertTrue(driver.panelHits(at: CGPoint(x: 60, y: 40)).isEmpty)
    }

    func testAPointGoesThroughThePerspectiveAndBack() throws {
        var world = M3D.trs(F3(0.4, 0.2, -1), F3(20, 40, 10), F3(repeating: 1))
        world.columns.3.w = 1
        let camera = M3D.perspective(fovY: 0.9, aspect: 2, near: 0.1, far: 50) * M3D.lookAt(eye: F3(0, 1, 5), target: .zero)
        let frame = CGRect(x: 10, y: 20, width: 200, height: 100)
        let projection = PanelProjection3D(PanelPlacement.panelMatrix(size: CGSize(width: 400, height: 200), panelWidth: 3, frame: frame, viewProj: camera, world: world), frame: frame)
        for point in [CGPoint(x: 0, y: 0), CGPoint(x: 200, y: 0), CGPoint(x: 37, y: 81), CGPoint(x: 200, y: 100)] {
            let placed = try XCTUnwrap(projection.project(point)).point, back = try XCTUnwrap(projection.unproject(placed)), tangent = try XCTUnwrap(projection.tangent(at: point))
            XCTAssertEqual(back.x, point.x, accuracy: 1e-6)
            XCTAssertEqual(back.y, point.y, accuracy: 1e-6)
            XCTAssertEqual(tangent.a * Double(point.x) + tangent.c * Double(point.y) + tangent.tx, Double(placed.x), accuracy: 1e-6)
            let near = try XCTUnwrap(projection.project(CGPoint(x: point.x + 0.001, y: point.y))).point
            XCTAssertEqual(tangent.a, Double(near.x - placed.x) / 0.001, accuracy: 1e-3)
        }
    }

    func testAPictureKeepsToTheMemoryOfItsTrust() throws {
        let sizes = [CGSize(width: 2000, height: 2000), CGSize(width: 1000, height: 1000)]
        for (trust, megabytes) in [(LoomTrust.untrusted, 8), (.user, 32), (.app, 64)] {
            var budget = PanelBudget3D(trust, backing: 2, sizes: sizes)
            let bytes = try sizes.reduce(0) { total, size in
                let (width, height) = try XCTUnwrap(budget.take(size))
                return total + width * height * 8
            }
            XCTAssertEqual(bytes, megabytes << 20, accuracy: 6000 * 8)
        }
        XCTAssertEqual(PanelBudget3D(.untrusted, backing: 2, sizes: [CGSize(width: 100, height: 100)]).scale, 2)
        XCTAssertEqual([CGFloat.nan, 0, 100].map { PanelBudget3D(.app, backing: $0, sizes: []).scale }, [1, 0.25, 8])
        var long = PanelBudget3D(.app, backing: 1, sizes: [CGSize(width: 20_000, height: 1)])
        XCTAssertNil(long.take(CGSize(width: 20_000, height: 1)))
    }

    func testPanelsPastTheMemoryLimitKeepNoPicture() {
        let sizes = Array(repeating: CGSize(width: 2000, height: 2000), count: 10)
        var budget = PanelBudget3D(.untrusted, backing: 2, sizes: sizes)
        XCTAssertEqual(budget.scale, 0.25)
        XCTAssertEqual(sizes.map { budget.take($0) != nil }, Array(repeating: true, count: 4) + Array(repeating: false, count: 6))
        XCTAssertNotNil(budget.take(CGSize(width: 100, height: 100)))
    }
}

private struct SeededRandom: RandomNumberGenerator {
    var seed: UInt64

    mutating func next() -> UInt64 {
        seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return seed ^ seed >> 31
    }
}
