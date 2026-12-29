@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import LoomSIMD
import LoomUI
import XCTest

final class SceneDriver3DTests: XCTestCase {
    private final class Stage {
        let runtime: LoomTestPage
        let driver: SceneDriver3D
        var ticks: [Double] = []

        init(_ source: String, ticks: Bool = false, resolver: ((String) -> Model3DAsset?)? = nil) throws {
            runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app)
            var report: (Double) -> Void = { _ in }
            driver = SceneDriver3D(trust: .app, tick: ticks ? { report($0) } : nil)
            if let resolver { driver.scene.modelResolver = { name, _ in resolver(name) } }
            report = { [unowned self] in self.ticks.append($0) }
            sync()
        }

        func sync() {
            if let scene = try? runtime.scene3D(100) { driver.sync(scene) }
        }

        func draw() -> Bool { driver.draw(width: 100, height: 100) }

        func pixel(_ x: Int, _ y: Int) -> SIMD4<UInt8> { driver.pixel(x, y) }
    }

    private func scene(_ nodes: String, _ arguments: String = "camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: \"#0000ff\"") -> String {
        "Scene3D(\(arguments)) { \(nodes) }.frame(width: 100, height: 100)"
    }

    private let red = SIMD4<UInt8>(255, 0, 0, 255), blue = SIMD4<UInt8>(0, 0, 255, 255)

    func testTheCameraIsTheEar() throws {
        let stage = try Stage(scene("Mesh(.box).position([2, 1, 0]).id(\"horn\"); Mesh(.box).id(\"hero\")", "camera: .follow(\"hero\", offset: [0, 9, 0])"))
        let ear = LoomAudioListener(position: F3(0, 9, 0), forward: F3(0, -1, 0), up: F3(0, 0, -1))
        XCTAssertEqual(stage.driver.spatialListener(), ear)
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.driver.spatialListener(), ear)
        var horn: Element?
        stage.runtime.root.forEachDescendant { if $0.style.id == "horn" { horn = $0 } }
        let element = try XCTUnwrap(horn)
        XCTAssertTrue(stage.driver.spatialContains(element))
        XCTAssertEqual(stage.driver.spatialPosition(of: element), F3(2, 1, 0))
        XCTAssertFalse(stage.driver.spatialContains(stage.runtime.root))
    }

    func testAStillSceneIsDrawnOnce() throws {
        let stage = try Stage(scene("Mesh(.box).material(.unlit(\"#ff0000\"))"))
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(50, 50), red)
        XCTAssertEqual(stage.pixel(10, 10), blue)
        XCTAssertFalse(stage.driver.wantsClock)
        stage.sync()
        XCTAssertFalse(stage.draw())
        XCTAssertTrue(stage.driver.draw(width: 50, height: 50))
    }

    func testAStateChangeDrawsAgainAndATweenRunsToItsEnd() throws {
        let stage = try Stage("state x = 0.0\n" + scene("Mesh(.box).material(.unlit(\"#ff0000\")).position([x, 0, 0]).animation(duration: 0.5, curve: \"linear\")"))
        XCTAssertTrue(stage.draw())
        stage.runtime.set("x", .double(1.4))
        stage.sync()
        stage.driver.advance(0)
        XCTAssertTrue(stage.driver.wantsClock)
        for _ in 0..<40 where stage.driver.wantsClock {
            stage.driver.advance(1 / 60)
            XCTAssertTrue(stage.draw())
        }
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertEqual(stage.pixel(97, 50), SIMD4(128, 0, 128, 255))
        XCTAssertEqual(stage.pixel(85, 50), red)
        XCTAssertEqual(stage.pixel(50, 50), blue)
        XCTAssertFalse(stage.draw())
    }

    func testMotionWantsTheClockUnlessPaused() throws {
        let moving = "Mesh(.box).move([1, 0, 0]).material(.unlit(\"#ff0000\"))"
        let stage = try Stage(scene(moving))
        _ = stage.draw()
        XCTAssertTrue(stage.driver.wantsClock)
        for _ in 0..<15 { stage.driver.advance(0.1) }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(87, 50), red)
        let paused = try Stage(scene(moving, "camera: .ortho(size: 4, position: [0, 0, 10]), paused: true"))
        _ = paused.draw()
        paused.driver.advance(0.1)
        XCTAssertFalse(paused.driver.wantsClock)
        XCTAssertFalse(paused.draw())
    }

    func testSwayInTheWindMovesANode() throws {
        let stage = try Stage(scene("Mesh(.box).size(2).material(.unlit(\"#ff0000\")).sway(wind: true)"))
        XCTAssertTrue(stage.draw())
        let first = stage.driver.pixels
        XCTAssertTrue(stage.driver.wantsClock)
        for _ in 0..<20 { stage.driver.advance(1 / 20) }
        XCTAssertTrue(stage.draw())
        XCTAssertNotEqual(stage.driver.pixels, first)
    }

    func testAKickStartsASwayThatComesToRest() throws {
        let stage = try Stage("state hits = 0\n" + scene("Mesh(.box).size(2).sway(wind: false, kick: hits)"))
        _ = stage.draw()
        stage.driver.advance(1 / 60)
        XCTAssertFalse(stage.driver.wantsClock)
        stage.runtime.set("hits", .int(1))
        stage.sync()
        XCTAssertTrue(stage.driver.wantsClock)
        for _ in 0..<600 where stage.driver.wantsClock { stage.driver.advance(1 / 60) }
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testTheWindOfTheSceneReachesSpringBones() throws {
        let asset = try Model3DAsset(id: "rig", payload: DemoRig3D.payload())
        let clip = try XCTUnwrap(asset.clips.first)
        func picture(_ fields: String) throws -> [UInt8] {
            let model = "Model(\"rig\").play(\"\(clip.name)\").springBones([\"scarf_1\", \"scarf_2\", \"scarf_3\", \"scarf_4\", \"scarf_5\"], wind: true)"
            let stage = try Stage(scene(model, "camera: .ortho(size: 2, position: [10, 1, 0], target: [0, 1, 0])\(fields)"), resolver: { _ in asset })
            for _ in 0..<30 { stage.driver.advance(1 / 30) }
            XCTAssertTrue(stage.draw())
            return stage.driver.pixels
        }
        XCTAssertNotEqual(try picture(", fields: [.wind(vector: [0, 0, -30])]"), try picture(""))
    }

    func testAShaderMaterialIsDrawnAsLambert() throws {
        func picture(_ material: String) throws -> [UInt8] {
            let stage = try Stage(scene("Light(.ambient, intensity: 0.4); Light(.directional, intensity: 0.5, direction: [0, 0, -1]); Mesh(.box).size(2).color(\"#e5484d\")\(material)"))
            XCTAssertTrue(stage.draw())
            return stage.driver.pixels
        }
        XCTAssertEqual(try picture(".material(.shader(\"shine\"))"), try picture(".material(.lambert(\"#e5484d\"))"))
    }

    private func ground(_ options: String, light: String = "Light(.directional, intensity: 0.8, direction: [0, -1, 0])", mesh: String = "") throws -> Stage {
        let stage = try Stage(scene("""
        Light(.ambient, intensity: 0.2)
        \(light)
        Mesh(.plane).size([16, 1, 16]).color("#ffffff").receiveShadow(false)\(mesh)
        """, "camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, \(options)"))
        XCTAssertTrue(stage.draw())
        return stage
    }

    func testCloudsShadeTheSunAndDriftEvenWithoutAShadowMap() throws {
        let clear = try ground("cloudShadows: false")
        let clouds = try ground(#"cloudShadows: ["scale": 3, "speed": [3, 0], "darkness": 1]"#)
        let first = clouds.driver.pixels
        XCTAssertTrue(clouds.driver.wantsClock)
        let shades = stride(from: 0, to: first.count, by: 4).map { first[$0] }
        XCTAssertEqual(shades.max(), clear.pixel(50, 50).x)
        XCTAssertEqual(shades.min(), 51)
        XCTAssertGreaterThan(Set(shades).count, 50)
        for _ in 0..<4 { clouds.driver.advance(0.1) }
        XCTAssertTrue(clouds.draw())
        for y in stride(from: 5, to: 96, by: 10) {
            for x in stride(from: 5, to: 85, by: 10) {
                let previous = first[(y * 100 + x) * 4]
                XCTAssertEqual(Int(clouds.pixel(x + 10, y).x), Int(previous), accuracy: 1)
            }
        }
        XCTAssertNotEqual(first, clouds.driver.pixels)
    }

    func testCloudsUseWindUnlessSpeedIsExplicit() throws {
        let wind = try ground("cloudShadows: true, fields: [.wind(vector: [-2, 0, 3])], gust: 2")
        let speed = try ground(#"cloudShadows: ["speed": [-4, 6]], fields: [.wind(vector: [2, 0, 2])], gust: 0"#)
        for stage in [wind, speed] {
            XCTAssertTrue(stage.driver.wantsClock)
            stage.driver.advance(0.1)
            XCTAssertTrue(stage.draw())
        }
        XCTAssertEqual(wind.driver.pixels, speed.driver.pixels)
    }

    func testIdleCloudsDontScheduleFrames() throws {
        let clear = try ground("cloudShadows: false").driver.pixels
        for options in [#"cloudShadows: ["coverage": 0]"#, #"cloudShadows: ["darkness": 0]"#, "cloudShadows: true, linear: true"] {
            let stage = try ground(options)
            XCTAssertFalse(stage.driver.wantsClock)
            XCTAssertEqual(stage.driver.pixels, clear)
        }
        for options in [#"cloudShadows: ["speed": [0, 0]]"#, "cloudShadows: true, paused: true",
                        "cloudShadows: true, fields: [.wind(vector: [1, 0, 1])], gust: 0"] {
            let stage = try ground(options)
            XCTAssertFalse(stage.driver.wantsClock)
            XCTAssertNotEqual(stage.driver.pixels, clear)
            XCTAssertFalse(stage.draw())
        }
        XCTAssertFalse(try ground("cloudShadows: true", light: "").driver.wantsClock)
        XCTAssertFalse(try ground("cloudShadows: true", light: "Light(.directional, direction: [0, 1, 0])").driver.wantsClock)
        XCTAssertFalse(try ground("cloudShadows: true", mesh: ".visible(false)").driver.wantsClock)
        XCTAssertFalse(try ground("cloudShadows: true", mesh: ".material(.unlit(\"#ffffff\"))").driver.wantsClock)
    }

    func testIncreasingGustStartsCloudsFromRestWithoutAnInitialTick() throws {
        let stage = try Stage("""
        state strength = 0
        Scene3D(camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, cloudShadows: true,
                fields: [.wind(vector: [2, 0, 1])], gust: strength) {
            Mesh(.plane).size([16, 1, 16])
        }
        """)
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.wantsClock)
        let first = stage.driver.pixels
        stage.runtime.set("strength", .int(1))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
        stage.driver.advance(0.1)
        XCTAssertTrue(stage.draw())
        XCTAssertNotEqual(first, stage.driver.pixels)
    }

    func testMistFollowsHeightAndCombinesWithDistanceFogOnUnlitFaces() throws {
        let boxes = """
        Mesh(.box).position([0, -1, 0]).material(.unlit("#ff0000"))
        Mesh(.box).position([0, 1, 0]).material(.unlit("#ff0000"))
        """
        let camera = "camera: .ortho(size: 4, position: [0, 0, 10]), background: \"#0000ff\", mist: 1"
        let mist = try Stage(scene(boxes, camera))
        XCTAssertTrue(mist.draw())
        XCTAssertFalse(mist.driver.wantsClock)
        XCTAssertEqual(mist.pixel(50, 75), SIMD4(153, 0, 102, 255))
        XCTAssertEqual(Int(mist.pixel(50, 25).z), 31, accuracy: 1)
        XCTAssertEqual(mist.pixel(10, 75), blue)
        let both = try Stage(scene(boxes, camera + ", fog: [9, 10], fogColor: \"#00ff00\""))
        XCTAssertTrue(both.draw())
        XCTAssertEqual(Int(both.pixel(50, 75).y), 187, accuracy: 2)
        XCTAssertEqual(both.pixel(50, 75).z, 0)
    }

    func testTheFollowCameraEasesToItsNodeAndSettles() throws {
        let stage = try Stage("state x = 0.0\n" + scene("Mesh(.box).position([x, 0, 0]).material(.unlit(\"#ff0000\")).id(\"hero\")", "camera: .follow(\"hero\", offset: [0, 0, 10], smoothing: 0.1, size: 4)"))
        _ = stage.draw()
        XCTAssertFalse(stage.driver.wantsClock)
        stage.runtime.set("x", .double(2))
        stage.sync()
        _ = stage.draw()
        XCTAssertTrue(stage.driver.wantsClock)
        XCTAssertEqual(stage.pixel(50, 50).w, 0)
        for _ in 0..<120 where stage.driver.wantsClock {
            stage.driver.advance(1 / 60)
            _ = stage.draw()
        }
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertEqual(stage.pixel(50, 50), red)
    }

    func testTicksCarryTheElapsedTime() throws {
        let stage = try Stage(scene("Mesh(.box)"), ticks: true)
        XCTAssertTrue(stage.driver.wantsClock)
        stage.driver.advance(0.02)
        stage.driver.advance(0.5)
        XCTAssertEqual(stage.ticks, [0.02, 0.1])
        let still = try Stage("state runs = false\n" + scene("Mesh(.box)", "camera: .ortho(size: 4, position: [0, 0, 10]), ticks: runs"), ticks: true)
        XCTAssertFalse(still.driver.wantsClock)
        still.driver.advance(0.05)
        XCTAssertEqual(still.ticks, [])
        still.runtime.set("runs", .bool(true))
        still.sync()
        still.driver.advance(0.03)
        XCTAssertEqual(still.ticks, [0.03])
    }

    func testReleaseGivesBackTheBuffersAndTheNextFrameDrawsAgain() throws {
        let stage = try Stage(scene("Mesh(.box).material(.unlit(\"#ff0000\"))"))
        _ = stage.draw()
        XCTAssertGreaterThan(stage.driver.bufferBytes, 40_000)
        stage.driver.release()
        XCTAssertLessThan(stage.driver.bufferBytes, 1000)
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(50, 50), red)
    }

    func testTapsNameTheNodeOrTheGround() throws {
        let stage = try Stage(scene("Mesh(.box).id(\"left\").position([-1, 0, 0]); Mesh(.box).id(\"right\").position([1, 0, 0]).hoverable(false)", "camera: .perspective(fov: 60, position: [0, 3, 6], target: [0, 0, 0])"))
        _ = stage.draw()
        XCTAssertEqual(stage.driver.tapArguments(at: CGPoint(x: 35, y: 50))?.first, .string("left"))
        XCTAssertEqual(stage.driver.tapArguments(at: CGPoint(x: 65, y: 50))?.first, .string("right"))
        let ground = try XCTUnwrap(stage.driver.tapArguments(at: CGPoint(x: 50, y: 50)))
        XCTAssertEqual(ground.first, .string(""))
        XCTAssertEqual(try XCTUnwrap(ground[3].asDouble), 0, accuracy: 0.01)
        XCTAssertNil(stage.driver.tapArguments(at: CGPoint(x: 50, y: 0)))
        XCTAssertEqual(stage.driver.hoverArguments(at: CGPoint(x: 35, y: 50)).first, .string("left"))
        XCTAssertEqual(stage.driver.hoverArguments(at: CGPoint(x: 65, y: 50)).first, .string(""))
    }

    func testVoxelsKeepTheirColorsAndHiddenNodesStayOut() throws {
        let voxels = "Voxels(palette: [\"r\": \"#ff0000\", \"g\": \"#00ff00\"], size: [2, 1, 1], data: \"rg\", scale: 1).material(.unlit(\"#ffffff\")).position([0, -0.5, 0])"
        let stage = try Stage(scene(voxels + "; Mesh(.box).size(4).visible(false)"))
        _ = stage.draw()
        XCTAssertEqual(stage.pixel(37, 50), red)
        XCTAssertEqual(stage.pixel(62, 50), SIMD4(0, 255, 0, 255))
    }

    private func glyphMask(_ scalar: String, _ width: Int, _ height: Int, _ style: SceneDriver3D.GlyphStyle) -> [UInt8]? {
        [UInt8](repeating: scalar == "A" ? 0 : 255, count: width * height)
    }

    func testAsciiAndSurfaceGlyphsSwitchWithoutSharingMasks() throws {
        let stage = try Stage("""
        state effect = true
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) {
            Light(.ambient, intensity: 1.25)
            Mesh(.box).size([10, 10, 1]).material(.glyphs("#ff0000", alphabet: "B", grain: 0, fill: 0))
        }.ascii(effect, cell: [8, 12], ramp: "#", edges: false, crisp: true).frame(width: 100, height: 100)
        """)
        var cells = 0, surfaces = 0
        stage.driver.glyphProvider = { text, width, height, style in
            switch style {
            case .ascii:
                cells += 1
                return [UInt8](repeating: 0, count: width * height)
            case .surface:
                surfaces += 1
                XCTAssertEqual(text, "B")
                return [UInt8](repeating: 255, count: width * height)
            }
        }
        XCTAssertTrue(stage.draw())
        let ascii = stage.driver.pixels
        XCTAssertGreaterThan(cells, 0)
        XCTAssertEqual(surfaces, 0)
        stage.runtime.set("effect", .bool(false))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(surfaces, 1)
        XCTAssertNotEqual(stage.driver.pixels, ascii)
        stage.runtime.set("effect", .bool(true))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(surfaces, 1)
        XCTAssertEqual(stage.driver.pixels, ascii)
    }

    private func checks(_ scalar: String, _ width: Int, _ height: Int, _ style: SceneDriver3D.GlyphStyle) -> [UInt8]? {
        let code = Int(scalar.unicodeScalars.first!.value)
        var mask: [UInt8] = []
        for y in 0..<height {
            for x in 0..<width {
                let level = (x / 5 * code + y / 7) % 3
                mask.append(UInt8(level * 127))
            }
        }
        return mask
    }

    func testACutoutKeepsTheInkAboveItsLimitAndNothingElse() throws {
        let stage = try Stage("state limit = 0.0\n" + scene("""
        Light(.ambient, intensity: 1)
        Mesh(.box).size(3).position([0.0123, 0.0171, 0]).material(.glyphs("#ff0000", alphabet: "AB#", scale: 6, grain: 0, fill: 0, ink: 1, inkFloor: 1, cutout: limit))
        """))
        stage.driver.glyphProvider = checks
        XCTAssertTrue(stage.draw())
        let places = (20..<80).flatMap { y in (20..<80).map { x in (x, y) } }, ink = places.map { stage.pixel($0.0, $0.1).x }
        stage.runtime.set("limit", .double(0.5))
        stage.sync()
        XCTAssertTrue(stage.draw())
        var least = UInt8.max, most = UInt8.min, holes = 0
        for (place, ink) in zip(places, ink) {
            if stage.pixel(place.0, place.1) == blue {
                most = max(most, ink)
                holes += 1
            } else {
                least = min(least, ink)
            }
        }
        XCTAssertGreaterThan(holes, 500)
        XCTAssertLessThan(holes, 3000)
        XCTAssertGreaterThanOrEqual(least, 127)
        XCTAssertLessThanOrEqual(most, 128)
    }

    func testBarsInFrontOfGlyphsChangeNoColorBetweenThem() throws {
        try checkBars("""
        Mesh(.sphere).size(2.4).position([-1, 0, 0]).material(.glyphs("#d0a060", alphabet: "AB#", scale: 10, inkFloor: 0.8, live: ["rate": 0, "light": 2]))
        Mesh(.box).size([1.8, 2, 0.6]).position([1, 0, 0]).rotation([10, 30, 0]).material(.glyphs("#50c070", alphabet: "foliage", scale: 2, cutout: 0.4))
        """)
    }

    func testBarsInFrontOfWaterChangeNoColorBetweenThem() throws {
        try checkBars("""
        Light(.point, color: "#ff8040", intensity: 3, range: 8).position([-0.5, 1, -3])
        Mesh(.plane).size([20, 1, 20]).position([0, -0.6, 0]).material(.water("#163080", alphabet: "AB#", ripples: ["buoy"]))
        Mesh(.sphere).size(0.4).position([0.6, -0.5, 1]).material(.pbr("#c04020")).id("buoy")
        """)
    }

    private func checkBars(_ nodes: String) throws {
        let stage = try Stage("""
        state shown = true
        state bars = false
        state shift = 0.0
        Scene3D(camera: .perspective(fov: 45, position: [0, 1, 6], target: [0, 0, 0]), fog: [3, 12], frost: 0.4, wetness: 0.7) {
            Light(.ambient, intensity: 0.4)
            Light(.directional, direction: [-0.5, -1, -0.6])
            Light(.point, color: "#5099ff", range: 6).position([1, 1, 3])
            if shown {
                \(nodes)
            }
            if bars {
                for i in range(14) key i {
                    Mesh(.box).size([0.012, 2, 0.01]).position([i * 0.07 - 0.45 + shift, 1, 5]).rotation([0, 0, i * 1.3 - 8]).material(.unlit("#ff0000")).castShadow(false)
                }
            }
        }.frame(width: 100, height: 100)
        """)
        stage.driver.glyphProvider = checks
        func picture(shown: Bool, bars: Bool) -> [SIMD4<UInt8>] {
            stage.runtime.set("shown", .bool(shown))
            stage.runtime.set("bars", .bool(bars))
            stage.sync()
            XCTAssertTrue(stage.draw())
            return (0..<10_000).map { i in stage.pixel(i % 100, i / 100) }
        }
        let empty = picture(shown: false, bars: false), whole = picture(shown: true, bars: false)
        for shift: Double in [0, 0.013, 0.029] {
            stage.runtime.set("shift", .double(shift))
            let alone = picture(shown: false, bars: true), fenced = picture(shown: true, bars: true)
            var seen = 0, changed = 0
            for i in alone.indices where alone[i] == empty[i] {
                if whole[i] != empty[i] { seen += 1 }
                if fenced[i] != whole[i] { changed += 1 }
            }
            XCTAssertGreaterThan(seen, 1000)
            XCTAssertEqual(changed, 0, "shift \(shift)")
        }
    }

    func testGlyphCellsFollowTheMeshAcrossTheOriginAndReuseTheHostMasks() throws {
        let stage = try Stage("state x = 0.0\n" + scene("""
        Light(.ambient, intensity: 1.25)
        Mesh(.box).size(2).position([x, 0, 0]).material(.glyphs("#ff0000", alphabet: "AA◇◇", weight: "heavy", scale: 4, grain: 0, fill: 0, ink: 1))
        """))
        var masks: [String] = []
        stage.driver.glyphProvider = { scalar, w, h, style in
            guard case let .surface(weight) = style else { XCTFail("Unexpected ASCII pass"); return nil }
            masks.append("\(scalar):\(weight)")
            return self.glyphMask(scalar, w, h, style)
        }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(masks, ["A:2", "◇:2"])
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertFalse(stage.draw())
        let black = SIMD4<UInt8>(0, 0, 0, 255)
        XCTAssertEqual(stage.pixel(54, 54), black)
        XCTAssertEqual(stage.pixel(65, 54), red)
        XCTAssertEqual(stage.pixel(44, 44), red)
        let first = stage.driver.pixels
        stage.runtime.set("x", .double(0.4))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(64, 54), black)
        XCTAssertEqual(stage.pixel(75, 54), red)
        XCTAssertEqual(stage.pixel(54, 44), red)
        XCTAssertNotEqual(first, stage.driver.pixels)
        XCTAssertEqual(masks.count, 2)
        stage.driver.release()
        XCTAssertEqual(stage.driver.bufferBytes, 0)
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(masks.count, 4)
    }

    func testGlyphCutoutDoesNotTakeDepthFromTheBoxBehindIt() throws {
        let front = "Mesh(.box).size([2, 2, 0.1]).position([0, 0, 1]).material(.glyphs(\"#ff0000\", alphabet: \"B\", scale: 8, cutout: 0.5, grain: 0, ink: 1))"
        let back = "Mesh(.box).size(1.9).material(.unlit(\"#00ff00\"))"
        for pair in [[front, back], [back, front]] {
            let stage = try Stage(scene("Light(.ambient, intensity: 1.25); " + pair.joined(separator: "; ")))
            stage.driver.glyphProvider = { _, w, h, _ in (0..<(w * h)).map { $0 % w < w / 2 ? 255 : 0 } }
            XCTAssertTrue(stage.draw())
            XCTAssertEqual(stage.pixel(54, 55), red)
            XCTAssertEqual(stage.pixel(66, 55), SIMD4(0, 255, 0, 255))
        }
    }

    func testGlyphMaterialVariantsPickTheSubmeshSlotAndRespectInkFloor() throws {
        func quad(_ x: Float, _ slot: Int32) -> ModelPreviewPayload.Mesh {
            ModelPreviewPayload.Mesh(positions: [x, -1, 0, x + 1, -1, 0, x + 1, 1, 0, x, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                     texcoords: [0, 0, 1, 0, 1, 1, 0, 1], indices: [0, 1, 2, 0, 2, 3], material: slot)
        }
        let materials = ["cloth", "Trim.001"].map {
            ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: -1, lighting: .physicallyBased, isDoubleSided: false, name: $0)
        }
        let asset = try Model3DAsset(id: "sign", payload: ModelPreviewPayload(meshes: [quad(-1, 0), quad(0, 1)], materials: materials, textures: []))
        let stage = try Stage(scene("""
        Light(.ambient, intensity: 0)
        Model("sign").material(.glyphs("#ffffff", alphabet: "A", grain: 0, inkFloor: 0.5, alphabets: ["trim": "B"])).materialColors(["trim": "#ff0000"])
        """), resolver: { _ in asset })
        stage.driver.glyphProvider = glyphMask
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(37, 50), SIMD4(0, 0, 0, 255))
        XCTAssertEqual(stage.pixel(62, 50), SIMD4(128, 0, 0, 255))
    }

    func testCloudsDimTheSunButNotAmbientLightWhenChoosingAGlyph() {
        var light = RasterLight3D()
        let normal = F4(0, 1, 0, 0)
        light.sun = F4(1, 1, 1, 0)
        light.ambient = F4(0.25, 0.25, 0.25, 0)
        XCTAssertEqual(light.glyphLevel(.zero, normal), 8.5, accuracy: 0.001)
        light.clouds = RasterClouds3D(F4(1, 12, 0, 1), drift: .zero)
        XCTAssertEqual(light.glyphLevel(.zero, normal), 0.5, accuracy: 0.001)
    }

    func testCloudsShadeFourPixelsLikeEachPixelAlone() throws {
        let odd: [Float] = [0, -0.0, 6, -6, 5.9999995, -1e-30, 3e6, -3e6, 1.6e6, 2.5e10, -2.5e10, 1e20, .infinity, .nan]
        let surface = RasterSurface3D(material: 1, roughness: 0, metalness: 0), base = RasterQuad3D(F4(0.4, 0.5, 0.6, 0))
        for (scale, drift) in [(0.5, SIMD2(0, 0)), (6, SIMD2(3, -400.25)), (500, SIMD2(-1e5, 7))] as [(Float, SIMD2<Double>)] {
            var light = RasterLight3D(), colors = Set<UInt32>()
            light.sun = F4(1, 1, 1, 0)
            light.clouds = RasterClouds3D(F4(0.6, scale, 0.4, 0.8), drift: drift)
            func check(_ x: F4, _ z: F4) {
                let world = RasterQuad3D(x, .zero, z), numbers = SIMD4<Int32>(0, 1, 2, 3)
                func color(_ seen: SIMDMask<SIMD4<Int32>>, _ up: F4) -> F4 {
                    light.color(surface, base: base, occlusion: F4(repeating: 1), world: world, normal: RasterQuad3D(.zero, up, .zero), seen: seen).x
                }
                let alone = F4(color(numbers .== 0, F4(repeating: 1)).x, color(numbers .== 1, F4(repeating: 1)).y,
                               color(numbers .== 2, F4(repeating: 1)).z, color(numbers .== 3, F4(repeating: 1)).w)
                for bits in 1..<16 as Range<Int32> {
                    let seen = (SIMD4<Int32>(1, 2, 4, 8) & bits) .!= 0
                    let some = color(seen, F4(repeating: 1)), turned = color(SIMDMask(repeating: true), F4(repeating: -1).replacing(with: 1, where: seen))
                    for i in 0..<4 {
                        if seen[i] { XCTAssertEqual(some[i].bitPattern, alone[i].bitPattern, "pixel \(i) of \(bits) at \(x) \(z), scale \(scale)") }
                        XCTAssertEqual(turned[i].bitPattern, seen[i] ? alone[i].bitPattern : Float(0).bitPattern, "pixel \(i) of \(bits) at \(x) \(z), scale \(scale)")
                    }
                }
                for i in 0..<4 { colors.insert(alone[i].bitPattern) }
            }
            for step in [0, 0.01, 0.7, 40, 900] as [Float] {
                for i in -20..<20 {
                    let start = Float(i) * 6.37
                    check(F4(0, 1, 2, 3) * step + start, F4(3, 1, 0, 2) * step - start * 1.7)
                }
            }
            for i in odd.indices {
                for lane in 0..<4 {
                    var x = F4(1, 1.5, 2, 3)
                    x[lane] = odd[i]
                    check(x, F4(0, 0, 1, 0))
                }
                check(F4(repeating: odd[i]), F4(odd[i], 4, -4, odd[(i + 5) % odd.count]))
            }
            XCTAssertGreaterThan(colors.count, 100)
        }
        let clouds = RasterClouds3D(F4(0.6, 6, 0.4, 0.8), drift: .zero), world = RasterQuad3D(F4(.nan, 1, 2, 3), .zero, F4(0, 1, 2, .infinity))
        let lit = SIMD4<Int32>(0, 1, 1, 0) .== 1, keep = try XCTUnwrap(clouds.sunlight(at: world, lit: lit))
        XCTAssertEqual(keep.y, clouds.sunlight(at: F4(1, 0, 1, 0)))
        XCTAssertEqual(keep.z, clouds.sunlight(at: F4(2, 0, 2, 0)))
        XCTAssertNil(clouds.sunlight(at: world, lit: SIMD4<Int32>(1, 1, 1, 0) .== 1))
    }

    func testCloudsCanDriveGlyphsOnTheBackOfADoubleSidedSign() throws {
        let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                            texcoords: [0, 0, 1, 0, 1, 1, 0, 1], indices: [0, 1, 2, 0, 2, 3], material: 0)
        let material = ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: -1, lighting: .physicallyBased, isDoubleSided: true)
        let asset = try Model3DAsset(id: "sign", payload: ModelPreviewPayload(meshes: [mesh], materials: [material], textures: []))
        let stage = try Stage(scene("""
        Light(.directional, direction: [0, 0, -1])
        Model("sign").material(.glyphs("#ffffff", alphabet: "AB", scale: 8, inkFloor: 1, live: ["rate": 0, "light": 2]))
        """, #"camera: .ortho(size: 4, position: [0, 0, -10]), shadows: false, cloudShadows: ["scale": 1, "speed": [3, 0], "darkness": 1]"#), resolver: { _ in asset })
        stage.driver.glyphProvider = glyphMask
        XCTAssertTrue(stage.draw())
        let before = stage.driver.pixels
        XCTAssertTrue(stage.driver.wantsClock)
        for _ in 0..<4 { stage.driver.advance(0.1) }
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.pixels == before)
    }

    func testGlyphInkFloorGetsDistanceFogButNotMist() throws {
        let stage = try Stage(scene("""
        Light(.ambient, intensity: 0)
        Mesh(.box).size(2).material(.glyphs("#ff0000", alphabet: "B", scale: 4, grain: 0, inkFloor: 0.5))
        """, "camera: .ortho(size: 4, position: [0, 0, 10]), background: \"#0000ff\", fog: [8, 10], mist: 1"))
        stage.driver.glyphProvider = glyphMask
        XCTAssertTrue(stage.draw())
        let stroke = stage.pixel(50, 50)
        XCTAssertEqual(Int(stroke.x), 64, accuracy: 1)
        XCTAssertEqual(Int(stroke.z), 179, accuracy: 1)
    }

    func testLiveGlyphsAdvanceOnlyWhileTheSceneRuns() throws {
        let stage = try Stage("state stop = false\n" + scene("""
        Mesh(.box).size(2).material(.glyphs("#ff0000", alphabet: "AB", live: ["rate": 5, "motion": 0, "wind": 0]))
        """, "camera: .ortho(size: 4, position: [0, 0, 10]), paused: stop"))
        stage.driver.glyphProvider = glyphMask
        XCTAssertTrue(stage.draw())
        let still = stage.driver.pixels
        XCTAssertTrue(stage.driver.wantsClock)
        stage.driver.advance(0.1)
        XCTAssertTrue(stage.draw())
        XCTAssertNotEqual(still, stage.driver.pixels)
        stage.runtime.set("stop", .bool(true))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.wantsClock)
        stage.driver.advance(0.1)
        XCTAssertFalse(stage.draw())
    }

    func testReplacingTheProviderRefreshesGrassAndSurfaceMasksTogether() throws {
        let stage = try Stage(scene("""
        Light(.ambient, intensity: 1)
        Mesh(.box).size([3, 3, 0.1]).position([0, 0, -1]).material(.glyphs("#ff0000", alphabet: "B", grain: 0, fill: 0, weight: "heavy"))
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"], glyphs: "↑", weight: "bold").position([0.5, -0.5, 0.5])
        """))
        var requested: [String] = []
        func install(_ opacity: UInt8) {
            stage.driver.glyphProvider = { text, width, height, style in
                switch style {
                case let .ascii(bold): XCTAssertTrue(bold)
                case let .surface(weight): XCTAssertEqual(weight, 2)
                }
                requested.append(text)
                return [UInt8](repeating: opacity, count: width * height)
            }
        }
        install(255)
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(requested.sorted(), ["B", "↑"])
        XCTAssertGreaterThan(stage.pixel(25, 50).x, 120)
        XCTAssertGreaterThan(stage.pixel(50, 50).y, 120)
        install(0)
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(requested.count, 4)
        XCTAssertEqual(stage.pixel(25, 50).x, 0)
        XCTAssertEqual(stage.pixel(50, 50).y, 0)
    }

    func testWaterReflectsTheLampInItsOwnWeightAndKeepsTheMasksBetweenFrames() throws {
        let stage = try Stage("""
        state stop = false
        state shown = true
        Scene3D(camera: .perspective(fov: 40, position: [0, 4, 8], target: [0, 0, 0]), background: "#0000ff", shadows: false, paused: stop) {
            Light(.ambient, intensity: 0.3)
            Light(.point, color: "#ff4000", intensity: 3, range: 6).position([0, 1.2, -3])
            Mesh(.plane).size([20, 1, 20]).material(.water("#0c2030", alphabet: "◇", weight: "heavy")).visible(shown)
        }.frame(width: 100, height: 100)
        """)
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertEqual(stage.pixel(50, 50), blue)
        var masks: [String] = []
        stage.driver.glyphProvider = { scalar, w, h, style in
            guard case let .surface(weight) = style else { XCTFail("Unexpected ASCII pass"); return nil }
            masks.append("\(scalar):\(weight)")
            return self.glyphMask(scalar, w, h, style)
        }
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
        XCTAssertEqual(masks.sorted(), ["-:2", "=:2", "◇:2"])
        var columns = Set<Int>(), rows = Set<Int>()
        for y in 0..<100 {
            for x in 0..<100 {
                let p = stage.pixel(x, y)
                if Int(p.x) - Int(p.z) > 150 {
                    columns.insert(x)
                    rows.insert(y)
                }
            }
        }
        XCTAssertGreaterThan(rows.count, 10)
        XCTAssertGreaterThan(columns.count, 0)
        XCTAssertTrue(columns.allSatisfy { abs($0 - 50) < 8 })
        let first = stage.driver.pixels
        stage.driver.advance(0.1)
        XCTAssertTrue(stage.draw())
        XCTAssertNotEqual(stage.driver.pixels, first)
        XCTAssertEqual(masks.count, 3)
        stage.runtime.set("stop", .bool(true))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.wantsClock)
        stage.driver.advance(0.1)
        XCTAssertFalse(stage.draw())
        stage.runtime.set("stop", .bool(false))
        stage.runtime.set("shown", .bool(false))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(50, 50), blue)
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testCloudsMoveOverWaterWithoutSunAndMistDoesNotTintIt() throws {
        func water(_ options: String) throws -> Stage {
            let stage = try Stage(scene("""
            Light(.ambient, intensity: 1)
            Mesh(.plane).size([16, 1, 16]).material(.water("#ffffff", alphabet: "A"))
            """, "camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, fogColor: \"#000000\", \(options)"))
            stage.driver.glyphProvider = glyphMask
            XCTAssertTrue(stage.draw())
            return stage
        }
        let clear = try water("mist: 0")
        XCTAssertTrue(try water("mist: 1").driver.pixels == clear.driver.pixels)
        let clouds = try water(#"cloudShadows: ["scale": 3, "speed": [3, 0], "darkness": 1]"#)
        let first = clouds.driver.pixels
        XCTAssertTrue(clouds.driver.wantsClock)
        let shades = stride(from: 0, to: first.count, by: 4).map { first[$0] }
        let full = Int(clear.pixel(50, 50).x)
        XCTAssertEqual(Int(try XCTUnwrap(shades.min())), full * 7 / 10, accuracy: 1)
        XCTAssertEqual(Int(try XCTUnwrap(shades.max())), full, accuracy: 1)
        for _ in 0..<4 { clouds.driver.advance(0.1) }
        XCTAssertTrue(clouds.draw())
        XCTAssertTrue(first != clouds.driver.pixels)
    }

    func testCloudsShadeTheReflectionOfTheSunButNotTheLamp() throws {
        func reflection(_ light: String, covered: Bool) throws -> UInt8 {
            let clouds = covered ? #"["coverage": 1, "darkness": 1, "softness": 0]"# : "false"
            let stage = try Stage(scene("""
            \(light)
            Mesh(.plane).size([20, 1, 20]).material(.water("#000000", alphabet: "A"))
            """, "camera: .perspective(fov: 40, position: [0, 4, 8], target: [0, 0, 0]), shadows: false, fogColor: \"#000000\", cloudShadows: \(clouds)"))
            stage.driver.glyphProvider = glyphMask
            XCTAssertTrue(stage.draw())
            return stage.pixel(50, 50).x
        }
        let sun = ##"Light(.directional, color: "#ff0000", intensity: 1, direction: [0, -1, 2])"##
        let lamp = ##"Light(.point, color: "#ff0000", intensity: 3, range: 6).position([0, 1.2, -3])"##
        XCTAssertGreaterThan(try reflection(sun, covered: false), 200)
        XCTAssertEqual(try reflection(sun, covered: true), 0)
        let clear = try reflection(lamp, covered: false)
        XCTAssertGreaterThan(clear, 200)
        XCTAssertEqual(try reflection(lamp, covered: true), clear)
    }

    func testWaterUsesWorldSpaceAndFadesIntoFog() throws {
        let stage = try Stage("""
        state x = 0.0
        state far = 50.0
        Scene3D(camera: .ortho(size: 3, position: [0, 6, 3], target: [0, 0, 0]), fog: [0, far], fogColor: "#ff0000", shadows: false) {
            Mesh(.plane).size([20, 1, 20]).position([x, 0, 0]).material(.water("#163080", alphabet: "AB"))
        }.frame(width: 100, height: 100)
        """)
        stage.driver.glyphProvider = glyphMask
        XCTAssertTrue(stage.draw())
        let first = stage.driver.pixels
        stage.runtime.set("x", .double(0.8))
        stage.sync()
        XCTAssertTrue(stage.draw())
        let moved = stage.driver.pixels
        XCTAssertLessThan(zip(first, moved).filter { abs(Int($0) - Int($1)) > 1 }.count, 20)
        XCTAssertNotEqual(stage.pixel(50, 50), red)
        stage.runtime.set("far", .double(1))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(50, 50), red)
    }

    func testAsciiAndLinearScenesDoNotUseTheWaterClockOrSurfaceMasks() throws {
        for style in ["linear: true", "linear: false"] {
            let stage = try Stage("""
            Scene3D(camera: .ortho(size: 3, position: [0, 6, 3], target: [0, 0, 0]), \(style)) {
                Mesh(.plane).size([20, 1, 20]).material(.water("#163080", live: true))
            }.ascii(true, cell: [8, 12], animate: false).frame(width: 100, height: 100)
            """)
            var cells = 0
            stage.driver.glyphProvider = { text, w, h, style in
                guard case .ascii = style else { XCTFail("Unexpected water pass"); return nil }
                cells += 1
                return self.glyphMask(text, w, h, style)
            }
            XCTAssertTrue(stage.draw())
            XCTAssertEqual(cells > 0, style == "linear: false")
            XCTAssertFalse(stage.driver.wantsClock)
        }
    }

    func testUnusedAndOverflowGlyphMaterialsStayPlain() throws {
        let plain = try Stage(scene("Mesh(.box).material(.unlit(\"#ff0000\"))"))
        plain.driver.glyphProvider = { _, _, _, _ in XCTFail("A plain mesh needs no atlas"); return nil }
        XCTAssertTrue(plain.draw())
        XCTAssertEqual(plain.pixel(50, 50), red)
        let decoys = (0..<GlyphMaterial3D.maxPerScene).map { i in
            "Mesh(.box).position([40, 0, 0]).material(.glyphs(\"#ffffff\", alphabet: \"A\(i)\"))"
        }
        let box = "Mesh(.box).material(.glyphs(\"#ff0000\", alphabet: \"A\", grain: 0, fill: 0))"
        for count in [decoys.count - 1, decoys.count] {
            let stage = try Stage(scene("Light(.ambient, intensity: 1.25); " + (decoys.prefix(count) + [box]).joined(separator: "\n")))
            stage.driver.glyphProvider = glyphMask
            XCTAssertTrue(stage.draw())
            XCTAssertEqual(stage.driver.scene.glyphTable.count, GlyphMaterial3D.maxPerScene)
            XCTAssertEqual(stage.pixel(50, 50), count == decoys.count ? red : SIMD4(0, 0, 0, 255))
        }
    }

    func testGlyphMasksFailClosedAndFilterFineDetailAtADistance() throws {
        XCTAssertNil(RasterGlyph3D([255]))
        let w = RasterGlyph3D.width, h = RasterGlyph3D.height
        let mask = try XCTUnwrap(RasterGlyph3D((0..<(w * h)).map { $0.isMultiple(of: 2) ? 0 : 255 }))
        XCTAssertEqual(mask.ink(.zero, .zero, .zero), 0)
        XCTAssertEqual(mask.ink(SIMD2(1, 1), .zero, .zero), 1)
        XCTAssertEqual(mask.ink(.zero, SIMD2(1, 0), SIMD2(0, 1)), 0.625, accuracy: 0.01)
        XCTAssertEqual(mask.ink(.zero, .zero, SIMD2(0, 4 / Float(h))), 0)
        XCTAssertEqual(mask.ink(SIMD2(.nan, 0), .zero, .zero), 0)
        XCTAssertEqual(mask.ink(.zero, .zero, SIMD2(0, .infinity)), 0)
    }

    func testLosingTheLastGlyphReleasesItsMasksAndStopsTheClock() throws {
        let stage = try Stage("state marked = true\n" + scene("""
        if marked { Mesh(.box).material(.glyphs("#ff0000", alphabet: "A", live: true)) }
        else { Mesh(.box).material(.unlit("#ff0000")) }
        """))
        stage.driver.glyphProvider = glyphMask
        XCTAssertTrue(stage.draw())
        let marked = stage.driver.bufferBytes
        XCTAssertTrue(stage.driver.wantsClock)
        stage.runtime.set("marked", .bool(false))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertFalse(stage.driver.wantsClock)
        XCTAssertLessThan(stage.driver.bufferBytes, marked)
        XCTAssertEqual(stage.pixel(50, 50), red)
    }

    func testUnsupportedNodesAndGlyphsWithoutAHostAreSkipped() throws {
        let stage = try Stage(scene("Mesh(.box).size(4).material(.glyphs(\"#ffffff\")); GlyphGrass(area: [4, 4], density: 4); Panel3D(width: 3) { Text(\"a\") }; Mesh(.box).material(.unlit(\"#ff0000\"))"))
        _ = stage.draw()
        XCTAssertEqual(stage.pixel(50, 50), red)
        XCTAssertEqual(stage.pixel(20, 20), blue)
    }

    func testTerrainOfBothStylesIsDrawnFromItsPackedTiles() throws {
        for style in ["smooth", "blocks"] {
            let stage = try Stage(scene("Terrain(size: [64, 64], cell: 0.25, style: .\(style))", "camera: .ortho(size: 8, position: [0, 20, 0.01], target: [0, 0, 0])"))
            XCTAssertTrue(stage.driver.wantsClock)
            stage.driver.finishTerrain(within: 20)
            XCTAssertFalse(stage.driver.wantsClock)
            XCTAssertTrue(stage.draw())
            for (x, y) in [(5, 5), (50, 50), (95, 95), (20, 80)] { XCTAssertEqual(stage.pixel(x, y).w, 255, style) }
            let tile = try XCTUnwrap(stage.driver.scene.nodes.first { $0.mesh != nil }?.mesh), data = try XCTUnwrap(tile.rasterData)
            XCTAssertEqual(data.triangles, tile.triangles)
            XCTAssertEqual(data.lo.y, tile.lo.y, accuracy: 0.001)
            XCTAssertEqual(data.hi.y, tile.hi.y, accuracy: 0.001)
        }
    }

    func testPackedTerrainTilesMatchTheirPlainMeshes() throws {
        for style in ["smooth", "blocks"] {
            let stage = try Stage(scene("Terrain(size: [32, 32], style: .\(style))"))
            stage.driver.finishTerrain(within: 20)
            let node = try XCTUnwrap(stage.driver.scene.terrains.first?.terrain), tile = try XCTUnwrap(node.chunks.first?.mesh?.rasterData)
            let plain = TerrainTile(node.grid, chunk: 0).mesh()
            XCTAssertEqual(tile.indices, plain.indices, style)
            XCTAssertEqual(tile.vertices.map(\.position), plain.vertices.map(\.position), style)
            XCTAssertEqual(tile.vertices.map(\.color), plain.vertices.map(\.color), style)
            XCTAssertEqual(tile.vertices.map(\.normal), plain.vertices.map(\.normal), style)
        }
    }

    func testASkinnedModelFollowsItsPose() throws {
        let asset = try Model3DAsset(id: "rig", payload: DemoRig3D.payload())
        let clip = try XCTUnwrap(asset.clips.first)
        let source = scene("Model(\"rig\").play(\"\(clip.name)\")", "camera: .ortho(size: 4, position: [0, 1, 10], target: [0, 1, 0])")
        let stage = try Stage(source, resolver: { $0 == "rig" ? asset : nil })
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
        let first = stage.driver.pixels
        XCTAssertTrue(first.contains { $0 != 0 })
        for _ in 0..<4 { stage.driver.advance(0.05) }
        XCTAssertTrue(stage.draw())
        XCTAssertNotEqual(stage.driver.pixels, first)
    }

    func testAModelShowsItsTextureTheRightWayUp() throws {
        let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                            texcoords: [0, 0, 1, 0, 1, 1, 0, 1], indices: [0, 1, 2, 0, 2, 3], material: 0)
        let material = ModelPreviewPayload.Material(color: SIMD4(1, 1, 1, 1), metalness: 0, roughness: 1, texture: 0, lighting: .physicallyBased, isDoubleSided: false)
        let pixels = Data([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255])
        let payload = ModelPreviewPayload(meshes: [mesh], materials: [material], textures: [ModelPreviewPayload.Texture(width: 2, height: 2, pixels: pixels)])
        let asset = try Model3DAsset(id: "sign", payload: payload)
        let stage = try Stage(scene("Model(\"sign\").material(.unlit(\"#ffffff\"))"), resolver: { _ in asset })
        XCTAssertTrue(stage.draw())
        XCTAssertGreaterThan(stage.pixel(37, 37).x, 240)
        XCTAssertEqual(stage.pixel(62, 37).y, 255)
        XCTAssertLessThan(max(stage.pixel(37, 62).x, stage.pixel(37, 62).y, stage.pixel(37, 62).z), 12)
        XCTAssertGreaterThan(stage.pixel(62, 62).z, 240)
        XCTAssertEqual(stage.pixel(20, 50), blue)
    }

    func testAModelIsLitByItsMaps() throws {
        func pixel(_ look: String, _ change: (inout ModelPreviewPayload.Material) -> Void) throws -> SIMD4<UInt8> {
            let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                                texcoords: [0, 0, 1, 0, 1, 1, 0, 1], indices: [0, 1, 2, 0, 2, 3], material: 0)
            var material = ModelPreviewPayload.Material(color: SIMD4(0.5, 0.5, 0.5, 1), metalness: 1, roughness: 1, texture: -1, lighting: .physicallyBased, isDoubleSided: false)
            change(&material)
            let textures = [[218, 128, 218, 255], [38, 128, 218, 255], [0, 255, 0, 255]].map { ModelPreviewPayload.Texture(width: 1, height: 1, pixels: Data($0)) }
            let payload = ModelPreviewPayload(meshes: [mesh], materials: [material], textures: textures)
            let asset = try Model3DAsset(id: "sign", payload: ModelPreviewPayload.decode(payload.encoded(), limits: .standard))
            let stage = try Stage(scene("Light(.ambient, intensity: 0.4) Light(.directional, intensity: 1, direction: [-1, 0, -1]) Model(\"sign\")\(look)"), resolver: { _ in asset })
            XCTAssertTrue(stage.draw())
            return stage.pixel(50, 50)
        }
        let plain = try pixel("") { $0.metalness = 0 }
        let towards = try pixel("") { $0.metalness = 0; $0.normalTexture = 0 }
        let away = try pixel("") { $0.metalness = 0; $0.normalTexture = 1 }
        XCTAssertGreaterThan(towards.x, plain.x)
        XCTAssertLessThan(away.x, plain.x)
        XCTAssertLessThan(try pixel("") { $0.finishTexture = 2 }.x, plain.x)
        let own = ".material(.lambert(\"#808080\"))"
        XCTAssertEqual(try pixel(own) { $0.finishTexture = 2 }, try pixel(own) { _ in })
    }

    func testAModelWithoutASkeletonFollowsItsMorphs() throws {
        let mesh = ModelPreviewPayload.Mesh(positions: [-1, -1, 0, 0, -1, 0, 0, 1, 0, -1, 1, 0], normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1], texcoords: [], indices: [0, 1, 2, 0, 2, 3], material: -1,
                                            morphTargets: [.init(positions: [2, 0, 0, 2, 0, 0, 2, 0, 0, 2, 0, 0])], morphWeights: [0])
        let track = ModelPreviewPayload.MorphTrack(meshIndex: 0, times: [0, 1], weights: [0, 1])
        let payload = ModelPreviewPayload(meshes: [mesh], materials: [], textures: [], morphClips: [.init(name: "slide", duration: 1, tracks: [track])])
        let asset = try Model3DAsset(id: "sign", payload: ModelPreviewPayload.decode(payload.encoded(), limits: .standard))
        let look = ".material(.unlit(\"#ff0000\"))"
        let stage = try Stage(scene("Model(\"sign\").play(\"slide\", loop: false)\(look); Model(\"sign\").position([0, 3, 0])\(look)",
                                    "camera: .ortho(size: 8, position: [0, 0, 10], target: [0, 0, 0]), background: \"#0000ff\""), resolver: { _ in asset })
        XCTAssertTrue(stage.draw())
        XCTAssertTrue(stage.driver.wantsClock)
        XCTAssertEqual(stage.pixel(44, 50), red)
        XCTAssertEqual(stage.pixel(68, 50), blue)
        for _ in 0..<30 { stage.driver.advance(0.05) }
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.pixel(44, 50), blue)
        XCTAssertEqual(stage.pixel(68, 50), red)
        XCTAssertEqual(stage.pixel(44, 12), red)
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testATextureRepeatsAndIsFiltered() throws {
        let pixels = Data([255, 0, 0, 255, 0, 255, 0, 255])
        let texture = try XCTUnwrap(RasterTexture3D(ModelTexture3D(ModelPreviewPayload.Texture(width: 2, height: 1, pixels: pixels))))
        XCTAssertEqual(texture.sample(SIMD2(0.25, 0.5)), F4(1, 0, 0, 1))
        XCTAssertEqual(texture.sample(SIMD2(1.75, -3)), F4(0, 1, 0, 1))
        XCTAssertEqual(texture.sample(SIMD2(0.5, 0.5)), F4(0.5, 0.5, 0, 1))
        XCTAssertEqual(texture.sample(SIMD2(.nan, 0)), F4(1, 1, 1, 1))
    }
}
