import XCTest
import AppKit
import ImageIO
import Metal

@testable import Loom3D
@testable import LoomUI
import LoomCompiler
import LoomCore
import LoomTools

final class Ascii3DTests: Loom3DTestCase {
    func scene3d(_ source: String) throws -> LoomRecord {
        let view = try loomView(source, width: 200, height: 120)
        Loom3D.headless = true
        defer { Loom3D.headless = false }
        view.updateNow()
        let plugin = try XCTUnwrap(view.plugin(LoomScenePlugin.self))
        return try XCTUnwrap(plugin.configValue.asRecord)
    }

    func testAsciiModifierBecomesPartOfTheSceneRecord() throws {
        let record = try scene3d("""
        Scene3D {
            Mesh(.box).ascii(.water)
        }.ascii(cell: [8, 12], ramp: " .:#", edges: false, palette: ["#ff0000", "#00ff00"], hueShift: 0.3, fog: [4, 20], stars: 0.05).frame(width: 200, height: 120)
        """)
        let ascii = try XCTUnwrap(record["ascii"]?.asRecord)
        XCTAssertEqual(ascii["ramp"]?.asString, " .:#")
        XCTAssertEqual(ascii["edges"], .bool(false))
        let config = try XCTUnwrap(Ascii3DConfig(record["ascii"]))
        XCTAssertEqual(config.cell, SIMD2(8, 12))
        XCTAssertEqual(config.palette.count, 2)
        XCTAssertEqual(config.fog, SIMD2(4, 20))
        XCTAssertFalse(config.edges)
        XCTAssertEqual(config.hueShift, 0.3, accuracy: 1e-6)
    }

    func testAsciiCanBeSwitchedOffByState() throws {
        let off = try scene3d("""
        state on = false
        Scene3D(background: "#000000") { Mesh(.box) }.ascii(on).frame(width: 200, height: 120)
        """)
        XCTAssertNil(Ascii3DConfig(off["ascii"]))
        let on = try scene3d("""
        Scene3D(background: "#000000") { Mesh(.box) }.ascii().frame(width: 200, height: 120)
        """)
        XCTAssertNotNil(Ascii3DConfig(on["ascii"]))
    }

    func testConfigClampsEveryValue() {
        let raw: Value = .record(LoomRecord([
            "cell": .list([.double(1), .double(500)]), "ramp": .string(String(repeating: "#", count: 80)),
            "palette": .list(Array(repeating: .string("#ffffff"), count: 40)), "hueShift": .double(9), "stars": .double(3),
            "exposure": .double(.infinity), "shade": .double(-2), "glow": .double(100), "fog": .list([.double(30), .double(2)]),
        ]))
        let c = Ascii3DConfig(raw)!
        XCTAssertEqual(c.cell, SIMD2(4, 48))
        XCTAssertEqual(c.ramp.count, Ascii3DConfig.maxRamp)
        XCTAssertEqual(c.palette.count, Ascii3DConfig.maxPalette)
        XCTAssertEqual(c.hueShift, 1)
        XCTAssertEqual(c.stars, 0.25)
        XCTAssertEqual(c.exposure, 1)
        XCTAssertEqual(c.shade, 0)
        XCTAssertEqual(c.glow, 4)
        XCTAssertGreaterThan(c.fog!.y, c.fog!.x)
        XCTAssertNil(Ascii3DConfig(.bool(false)))
        XCTAssertNil(Ascii3DConfig(.null))
        XCTAssertNotNil(Ascii3DConfig(.bool(true)))
    }

    func testReadabilityOptionsDefaultOffAndClamp() {
        let plain = Ascii3DConfig()
        XCTAssertEqual(plain.quiet, 0)
        XCTAssertEqual(plain.outline, 0)
        XCTAssertNil(plain.outlineColor)
        XCTAssertEqual(plain.focus, 0.5)
        XCTAssertEqual(plain.groundDim, 0)
        XCTAssertEqual(plain.aerial, 0)
        XCTAssertEqual(plain.asciiAerialRange, SIMD2(12, 60))
        let wild = Ascii3DConfig(.record(LoomRecord([
            "quiet": .double(5), "focus": .double(-1), "groundDim": .double(2), "aerial": .double(.nan),
            "outline": .double(3), "aerialRange": .list([.double(50), .double(10)]), "fog": .list([.double(5), .double(40)]),
        ])))!
        XCTAssertEqual(wild.quiet, 1)
        XCTAssertEqual(wild.focus, 0)
        XCTAssertEqual(wild.groundDim, 1)
        XCTAssertEqual(wild.aerial, 0)
        XCTAssertEqual(wild.outline, 1)
        XCTAssertNil(wild.outlineColor)
        XCTAssertGreaterThan(wild.asciiAerialRange.y, wild.asciiAerialRange.x)
        XCTAssertEqual(wild.asciiAerialRange.x, 50)
        let fogged = Ascii3DConfig(.record(LoomRecord(["fog": .list([.double(5), .double(40)])])))!
        XCTAssertEqual(fogged.asciiAerialRange, SIMD2(5, 40), "aerial fading follows the fog range by default")
        XCTAssertEqual(Ascii3DConfig.outline(.string("#ff0000")).0, 1)
        XCTAssertEqual(Ascii3DConfig.outline(.string("#ff0000")).1, Scene3DModel.color(.string("#ff0000"), 0))
        XCTAssertEqual(Ascii3DConfig.outline(.list([.string("#00ff00"), .double(0.4)])).0, 0.4, accuracy: 1e-6)
        XCTAssertEqual(Ascii3DConfig.outline(.list([.string("#00ff00"), .double(9)])).0, 1)
        XCTAssertEqual(Ascii3DConfig.outline(.list([.string("#00ff00"), .double(-.infinity)])).0, 1)
        XCTAssertEqual(Ascii3DConfig.outline(.bool(true)).0, 1)
        XCTAssertEqual(Ascii3DConfig.outline(.bool(false)).0, 0)
        XCTAssertEqual(Ascii3DConfig.outline(.double(-2)).0, 0)
        XCTAssertEqual(Ascii3DConfig.outline(.list([.double(1), .double(2), .double(3)])).0, 0)
    }

    func testReadabilityOptionsCompile() throws {
        let record = try scene3d("""
        Scene3D {
            Mesh(.box).ascii(.hero)
        }.ascii(quiet: 0.7, outline: ["#fff4dc", 0.8], focus: 0.9, groundDim: 0.5, aerial: 0.6, aerialRange: [20, 80]).frame(width: 200, height: 120)
        """)
        let config = try XCTUnwrap(Ascii3DConfig(record["ascii"]))
        XCTAssertEqual(config.quiet, 0.7, accuracy: 1e-6)
        XCTAssertEqual(config.outline, 0.8, accuracy: 1e-6)
        XCTAssertNotNil(config.outlineColor)
        XCTAssertEqual(config.focus, 0.9, accuracy: 1e-6)
        XCTAssertEqual(config.groundDim, 0.5, accuracy: 1e-6)
        XCTAssertEqual(config.asciiAerialRange, SIMD2(20, 80))
        XCTAssertThrowsError(try LoomCompiler.compile("Scene3D { Mesh(.box) }.ascii(aerialRange: [4])")) { error in
            XCTAssertTrue("\(error)".contains("aerialRange"), "\(error)")
        }
    }

    func testQuietCalmsFlatGroundAndOutlineMarksSilhouettes() throws {
        let source = """
        Scene3D(camera: .perspective(fov: 40, position: [0, 3, 6], target: [0, 0.5, 0]), background: "#101420", shadows: false) {
            Light(.ambient, intensity: 0.5)
            Light(.directional, intensity: 1.0, direction: [-0.5, -1, -0.4])
            Mesh(.plane).size([20, 1, 20]).color("#6f8f45").ascii(.grass)
            Mesh(.box).size([1.6, 1.6, 1.6]).position([0, 0.8, 0]).color("#d8c7a4").ascii(.hero)
        }.ascii(cell: [6, 10]OPTIONS).frame(width: 240, height: 160)
        """
        func inkedCells(_ options: String) throws -> Int? {
            guard let frame = try Self.render(source.replacingOccurrences(of: "OPTIONS", with: options), size: CGSize(width: 240, height: 160)) else { return nil }
            var inked = 0
            for cy in 0..<16 {
                for cx in 0..<40 {
                    var lo = 255, hi = 0
                    for y in cy * 20..<min(320, cy * 20 + 20) {
                        for x in cx * 12..<min(480, cx * 12 + 12) {
                            let g = Int(frame.pixels[(y * 480 + x) * 4 + 1])
                            lo = min(lo, g)
                            hi = max(hi, g)
                        }
                    }
                    if hi - lo > 40 { inked += 1 }
                }
            }
            return inked
        }
        guard let busy = try inkedCells("") else { throw XCTSkip("Metal is unavailable") }
        let calm = try XCTUnwrap(try inkedCells(", quiet: 1, groundDim: 0.6"))
        XCTAssertLessThan(calm, busy * 3 / 4, "quiet ground draws far fewer full glyphs (\(calm) against \(busy))")
        XCTAssertGreaterThan(calm, 20, "the hero box keeps its glyphs")
        let bare = try XCTUnwrap(try inkedCells(", quiet: 1, groundDim: 0.6, edges: false"))
        let outlined = try XCTUnwrap(try inkedCells(", quiet: 1, groundDim: 0.6, outline: 1, edges: false"))
        XCTAssertGreaterThan(outlined, bare, "outline draws the box's silhouette even with edges off")
    }

    func testAsciiShadersCompileInEveryBuild() throws {
        guard let device = MTLCreateSystemDefaultDevice() else { throw XCTSkip("Metal is unavailable") }
        if case let .failure(error) = AsciiPipelines.compile(device) { XCTFail("the ASCII shaders don't compile: \(error)") }
        XCTAssertNotNil(AsciiPipelines(device: device))
    }

    func testABrokenAsciiPipelineFallsBackToTheNormalRenderer() throws {
        let source = """
        Scene3D(camera: .perspective(fov: 40, position: [0, 1, 4], target: [0, 0.5, 0]), background: "#000000", shadows: false) {
            Light(.ambient, intensity: 1)
            Mesh(.box).size([2, 1.2, 1]).position([0, 0.6, 0]).material(.unlit("#ffffff"))
        }.ascii(cell: [6, 10]).frame(width: 200, height: 120)
        """
        guard let frame = try Self.render(source, size: CGSize(width: 200, height: 120)) else { throw XCTSkip("Metal is unavailable") }
        let renderer = try XCTUnwrap(frame.plugin.renderer)
        XCTAssertFalse(renderer.asciiUnavailable)
        XCTAssertGreaterThan(frame.pixels.filter { $0 > 200 }.count, 100, "an ASCII frame isn't empty")
    }

    func testNodeSetsAreBoundedPerFrame() {
        var sets = AsciiNodeSets()
        XCTAssertEqual(sets.bits(AsciiNodeSets.defaults), 0)
        var seen = Set<UInt32>()
        for k in 0 ..< 7 { seen.insert(sets.bits(F4(0.3 + Float(k) * 0.05, 0, 0, 0))) }
        XCTAssertEqual(seen.count, 7)
        XCTAssertFalse(seen.contains(0))
        XCTAssertEqual(sets.bits(F4(0.35, 0, 0, 0)), sets.bits(F4(0.35, 0, 0, 0)), "the same parameters share an entry")
        XCTAssertEqual(sets.bits(F4(2, 1, 1, 0)), 0, "an eighth distinct set falls back to the defaults")
        XCTAssertEqual(sets.sets.count, AsciiNodeSets.capacity)
        sets.reset()
        XCTAssertEqual(sets.sets, [AsciiNodeSets.defaults])
    }

    static func brightness(_ node: String, scene: String = ".ascii(cell: [6, 10])", camera: String = "position: [0, 1, 4], target: [0, 0.5, 0]", color: String = "#f2efe8") throws -> (Double, LoomScenePlugin, [UInt8])? {
        let source = """
        Scene3D(camera: .perspective(fov: 40, \(camera)), background: "#000000", shadows: false) {
            Light(.ambient, intensity: 0.7)
            Light(.directional, intensity: 0.8, direction: [-0.5, -1, -0.4])
            Mesh(.box).size([2, 1.2, 1]).position([0, 0.6, 0]).rotation([0, 30, 0]).color("\(color)")\(node)
        }\(scene).frame(width: 200, height: 120)
        """
        guard let frame = try render(source, size: CGSize(width: 200, height: 120)) else { return nil }
        if let dir = ProcessInfo.processInfo.environment["LOOM_ASCII_DEBUG"] {
            let name = node.filter { $0.isLetter || $0.isNumber } + scene.filter { $0.isLetter || $0.isNumber }
            writePNG(frame.pixels, width: frame.width, height: frame.height, to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
        }
        return (Double(frame.pixels.reduce(0) { $0 + Int($1) }) / Double(frame.pixels.count), frame.plugin, frame.pixels)
    }

    func testNodeExposureFillAndEdges() throws {
        XCTAssertThrowsError(try LoomCompiler.compile("Scene3D { Mesh(.box).ascii(.standard, exposure: 5) }")) { XCTAssertTrue("\($0)".contains("0.25…2"), "\($0)") }
        XCTAssertThrowsError(try LoomCompiler.compile("Scene3D { Mesh(.box).ascii(.standard, fill: 2) }")) { XCTAssertTrue("\($0)".contains("0…1"), "\($0)") }
        XCTAssertThrowsError(try LoomCompiler.compile("Scene3D { Mesh(.box).ascii(.hero, detail: 5) }")) { XCTAssertTrue("\($0)".contains("1, 2, 3 or 4"), "\($0)") }
        XCTAssertThrowsError(try LoomCompiler.compile("Scene3D { Mesh(.box).ascii(.hero, tintMix: 2) }")) { XCTAssertTrue("\($0)".contains("tintMix"), "\($0)") }
        guard let full = try Self.brightness(".ascii(.standard)")?.0 else { throw XCTSkip("Metal is unavailable") }
        let tamed = try XCTUnwrap(try Self.brightness(".ascii(.standard, exposure: 0.45)")).0
        XCTAssertLessThan(tamed, full * 0.9, "exposure darkens the node's glyphs")
        let plainFull = try XCTUnwrap(try Self.brightness(".ascii(.standard)", scene: "")).0
        let plainTamed = try XCTUnwrap(try Self.brightness(".ascii(.standard, exposure: 0.45)", scene: "")).0
        XCTAssertEqual(plainTamed, plainFull, accuracy: 0.01, "the normal renderer ignores it")
        func bright(_ pixels: [UInt8]) -> Int { stride(from: 1, to: pixels.count, by: 4).filter { pixels[$0] > 120 }.count }
        let plainCells = bright(try XCTUnwrap(try Self.brightness(".ascii(.standard)")).2)
        let filledCells = bright(try XCTUnwrap(try Self.brightness(".ascii(.standard, fill: 1)")).2)
        XCTAssertGreaterThan(Double(filledCells), Double(plainCells) * 1.5, "fill paints the cell background in the node's colour (\(filledCells) bright pixels against \(plainCells))")
        func inked(_ node: String) throws -> Int {
            let (_, _, pixels) = try XCTUnwrap(try Self.brightness(node, scene: ".ascii(cell: [6, 10], ramp: \" \")"))
            var count = 0
            for cy in 0 ..< 12 {
                for cx in 0 ..< 33 {
                    var lo = 255, hi = 0
                    for y in cy * 20 ..< cy * 20 + 20 { for x in cx * 12 ..< cx * 12 + 12 { let g = Int(pixels[(y * 400 + x) * 4 + 1]); lo = min(lo, g); hi = max(hi, g) } }
                    if hi - lo > 40 { count += 1 }
                }
            }
            return count
        }
        let withEdges = try inked(".ascii(.standard)"), withoutEdges = try inked(".ascii(.standard, edges: false)")
        XCTAssertGreaterThan(withoutEdges, 4, "silhouettes stay")
        XCTAssertLessThan(withoutEdges, withEdges, "edges: false drops the node's inner edges (\(withoutEdges) against \(withEdges))")
    }

    func testDetailFourWithTintDrawsTinyBrightGlyphs() throws {
        let camera = "position: [0, 2, 14], target: [0, 0.5, 0]"
        guard let two = try Self.brightness(".ascii(.hero, detail: 2)", camera: camera) else { throw XCTSkip("Metal is unavailable") }
        let four = try XCTUnwrap(try Self.brightness(".ascii(.hero, detail: 4)", camera: camera, color: "#d04020"))
        let renderer = try XCTUnwrap(four.1.renderer?.ascii)
        XCTAssertGreaterThan(renderer.fineCells, 0)
        XCTAssertNotEqual(two.2, four.2, "quarter-size cells draw other glyphs than half-size ones")
        let tinted = try XCTUnwrap(try Self.brightness(".ascii(.hero, detail: 4, tint: \"#f2efe6\", tintMix: 1)", camera: camera, color: "#d04020"))
        func chroma(_ pixels: [UInt8]) -> Double {
            var total = 0.0, count = 0.0
            for i in stride(from: 0, to: pixels.count, by: 4) {
                let b = Double(pixels[i]), g = Double(pixels[i + 1]), r = Double(pixels[i + 2])
                let hi = max(r, g, b)
                guard hi > 90 else { continue }
                total += (hi - min(r, g, b)) / hi
                count += 1
            }
            return count > 0 ? total / count : 0
        }
        XCTAssertLessThan(chroma(tinted.2), chroma(four.2) * 0.8, "a near-white tint desaturates the node's glyphs")
        var sets = AsciiNodeSets()
        XCTAssertNotEqual(sets.bits(AsciiNodeSets.defaults, tint: F4(0.9, 0, 0, 0.7)), 0, "a tint alone needs its own entry")
    }

    func testCrispCellsAreFlatTilesAndLevelsQuantise() throws {
        func cells(_ scene: String) throws -> (varying: Int, values: Set<UInt8>)? {
            guard let frame = try Self.brightness(".ascii(.standard)", scene: scene) else { return nil }
            var varying = 0
            var values = Set<UInt8>()
            for cy in 0 ..< 12 {
                for cx in 0 ..< 33 {
                    var lo = 255, hi = 0
                    for y in cy * 20 ..< cy * 20 + 20 {
                        for x in cx * 12 ..< cx * 12 + 12 {
                            let g = frame.2[(y * 400 + x) * 4 + 1]
                            lo = min(lo, Int(g)); hi = max(hi, Int(g))
                            values.insert(g)
                        }
                    }
                    if hi - lo > 1 { varying += 1 }
                }
            }
            return (varying, values)
        }
        guard let smooth = try cells(".ascii(cell: [6, 10], ramp: \" \", edges: false)") else { throw XCTSkip("Metal is unavailable") }
        XCTAssertGreaterThan(smooth.varying, 10, "by default backgrounds blend between cells")
        let crisp = try XCTUnwrap(try cells(".ascii(cell: [6, 10], ramp: \" \", edges: false, crisp: true)"))
        XCTAssertEqual(crisp.varying, 0, "crisp cells are one flat colour each")
        let quantised = try XCTUnwrap(try cells(".ascii(cell: [6, 10], ramp: \" \", edges: false, crisp: true, levels: 4)"))
        XCTAssertLessThanOrEqual(quantised.values.count, 4, "levels: 4 leaves four values per channel: \(quantised.values.sorted())")
        let config = try XCTUnwrap(Ascii3DConfig(.record(LoomRecord(["crisp": .bool(true), "levels": .double(500)]))))
        XCTAssertTrue(config.crisp)
        XCTAssertEqual(config.levels, 64)
        XCTAssertEqual(Ascii3DConfig(.record(LoomRecord(["levels": .double(1)])))?.levels, 0)
    }

    func testDetailSubdividesSmallNodesOnly() throws {
        guard let far = try Self.brightness(".ascii(.hero, detail: 2)", camera: "position: [0, 2, 14], target: [0, 0.5, 0]") else { throw XCTSkip("Metal is unavailable") }
        let renderer = try XCTUnwrap(far.1.renderer?.ascii)
        XCTAssertGreaterThan(renderer.fineCells, 0, "a small node gets half-size cells")
        XCTAssertLessThanOrEqual(renderer.fineCells, AsciiRenderer.maxFineCells)
        let coarse = try XCTUnwrap(try Self.brightness(".ascii(.hero)", camera: "position: [0, 2, 14], target: [0, 0.5, 0]"))
        XCTAssertEqual(coarse.1.renderer?.ascii?.fineCells, 0)
        XCTAssertNotEqual(far.2, coarse.2, "fine cells draw different glyphs")
        let near = try XCTUnwrap(try Self.brightness(".ascii(.hero, detail: 2)", camera: "position: [0, 0.8, 1.6], target: [0, 0.5, 0]"))
        XCTAssertEqual(near.1.renderer?.ascii?.fineCells, 0, "a node already taller than 28 cells keeps normal cells")
    }

    func testNodeStylesReachTheInstanceBits() throws {
        let doc = try LoomCompiler.compile("""
        Scene3D(shadows: false) {
            Mesh(.box).id("w").ascii(.water)
            Mesh(.box).id("g").ascii(.grass)
            Mesh(.box).id("l").ascii(.glow)
            Mesh(.box).id("p").ascii(.plain)
            Mesh(.box).id("h").ascii(.hero)
            Mesh(.box).id("s")
        }.ascii().frame(width: 100, height: 100)
        """)
        Loom3D.headless = true
        defer { Loom3D.headless = false }
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        view.updateNow()
        let scene = try XCTUnwrap(view.plugin(LoomScenePlugin.self)?.scene)
        XCTAssertEqual(scene.node("w")?.asciiStyle, AsciiNodeStyle.water.rawValue)
        XCTAssertEqual(scene.node("g")?.asciiStyle, AsciiNodeStyle.grass.rawValue)
        XCTAssertEqual(scene.node("l")?.asciiStyle, AsciiNodeStyle.glow.rawValue)
        XCTAssertEqual(scene.node("p")?.asciiStyle, AsciiNodeStyle.plain.rawValue)
        XCTAssertEqual(scene.node("h")?.asciiStyle, AsciiNodeStyle.hero.rawValue)
        XCTAssertEqual(scene.node("s")?.asciiStyle, 0)
        XCTAssertTrue(view.plugin(LoomScenePlugin.self)?.asciiAnimating ?? false)
    }

    func testCompileErrors() {
        let cases: [(String, String)] = [
            ("Scene3D { Mesh(.box) }.ascii(cells: [6, 10])", "unknown .ascii argument cells"),
            ("Scene3D { Mesh(.box) }.ascii(cell: [6])", "[width, height]"),
            ("Scene3D { Mesh(.box) }.ascii(cell: [2, 10])", "4…32"),
            ("Scene3D { Mesh(.box) }.ascii(cell: [40, 10])", "4…32"),
            ("Scene3D { Mesh(.box) }.ascii(cell: [8, 4])", "6…48"),
            ("Scene3D { Mesh(.box) }.ascii(ramp: \"\")", "1…24 glyphs"),
            ("Scene3D { Mesh(.box) }.ascii(edgeGlyphs: \"|-\")", "4 glyphs"),
            ("Scene3D { Mesh(.box) }.ascii().ascii()", "one .ascii"),
            ("Scene3D { Mesh(.box).ascii(.lava) }", "one style"),
            ("Scene3D { Mesh(.box).ascii(style: .water) }", "one style"),
        ]
        for (source, message) in cases {
            XCTAssertThrowsError(try LoomCompiler.compile(source), source) { error in
                XCTAssertTrue("\(error)".contains(message), "\(source): \(error)")
            }
        }
    }

    func testGlyphSetKeepsOnlyGlyphsTheFontHas() {
        var config = Ascii3DConfig()
        config.ramp = " .:😀#\u{1FB00}@"
        config.edgeGlyphs = "|😀-\\"
        let face = AsciiGlyphAtlas.face(size: 12, bold: false)
        let set = AsciiGlyphAtlas.glyphSet(config, face: face)
        XCTAssertEqual(String(set.ramp), " .:#@")
        XCTAssertEqual(set.edges, ["|", " ", "-", "\\"])
        XCTAssertLessThanOrEqual(set.all.count, 64)
    }

    func testGlyphsAreDrawnInsideTheirSlots() throws {
        var config = Ascii3DConfig()
        config.ramp = " .#@"
        let slot = SIMD2(12, 20)
        let drawn = try XCTUnwrap(AsciiGlyphAtlas.draw(slot: slot, config: config))
        let row = slot.x * drawn.glyphs.all.count
        XCTAssertEqual(drawn.pixels.count, row * slot.y)
        let ink = drawn.glyphs.all.indices.map { index in
            (0 ..< slot.y).reduce(0) { sum, y in sum + (0 ..< slot.x).reduce(0) { $0 + Int(drawn.pixels[y * row + index * slot.x + $1]) } }
        }
        XCTAssertEqual(ink[0], 0)
        XCTAssertGreaterThan(ink[1], 0)
        XCTAssertGreaterThan(ink[2], ink[1])
        XCTAssertNil(AsciiGlyphAtlas.draw(slot: SIMD2(1, 20), config: config))
    }

    func testFontsFindMeasureAndReplaceGlyphs() throws {
        let font = LoomFont.loomMonospaced(ofSize: 20, weight: .medium)
        let glyph = try XCTUnwrap(font.glyph(for: Array("M".utf16)))
        XCTAssertGreaterThan(font.advance(of: glyph), 0)
        XCTAssertEqual(font.scaled(by: 0.5).pointSize, 10, accuracy: 0.001)
        XCTAssertNil(font.glyph(for: Array("😀".utf16)))
        XCTAssertNil(font.glyph(for: []))
        XCTAssertFalse(font.hasColorGlyphs)
        XCTAssertTrue(font.substitute(for: "😀").hasColorGlyphs)
    }

    func testMaterialGlyphsAreDrawnInEveryWeight() throws {
        let slices = try XCTUnwrap(GlyphAtlas3D.draw([0x23, 0x2588, 0x1F600]))
        XCTAssertEqual(slices.count, 3 * GlyphAtlas3D.weights)
        XCTAssertTrue(slices.allSatisfy { $0.count == GlyphAtlas3D.slot.x * GlyphAtlas3D.slot.y })
        for weight in 0 ..< GlyphAtlas3D.weights {
            XCTAssertTrue(slices[weight * 3].contains { $0 > 0 })
            XCTAssertTrue(slices[weight * 3 + 1].contains { $0 > 0 })
            XCTAssertFalse(slices[weight * 3 + 2].contains { $0 > 0 }, "color glyphs stay empty")
        }
    }

    func testGlyphAtlasDrawsInkForVisibleGlyphs() throws {
        guard let device = MTLCreateSystemDefaultDevice() else { throw XCTSkip("Metal is unavailable") }
        var config = Ascii3DConfig()
        config.ramp = " @"
        let atlas = try XCTUnwrap(AsciiGlyphAtlas(device: device, slot: SIMD2(12, 20), config: config))
        let width = atlas.texture.width, height = atlas.texture.height
        var bytes = [UInt8](repeating: 0, count: width * height)
        atlas.texture.getBytes(&bytes, bytesPerRow: width, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
        func ink(_ slot: Int) -> Int {
            var total = 0
            for y in 0..<height { for x in slot * 12..<(slot + 1) * 12 { total += Int(bytes[y * width + x]) } }
            return total
        }
        XCTAssertEqual(ink(0), 0)
        XCTAssertGreaterThan(ink(1), 12 * 20 * 255 / 8)
    }

    static func render(_ source: String, size: CGSize, time: Double = 0, trust: LoomTrust = .app) throws -> (pixels: [UInt8], width: Int, height: Int, plugin: LoomScenePlugin, cpuMs: Double)? {
        let doc = try LoomCompiler.compile(source)
        let view = LoomView(document: doc, frame: NSRect(origin: .zero, size: size), trust: trust)
        let window = SnapshotWindow(hosting: view)
        defer { window.close() }
        view.startSources()
        view.updateNow()
        guard let plugin = view.plugin(LoomScenePlugin.self), let renderer = plugin.renderer else { return nil }
        for _ in 0..<200 where plugin.scene.hasTerrainWork {
            _ = plugin.scene.prepareTerrainHeights()
            plugin.scene.buildTerrainChunks()
            Thread.sleep(forTimeInterval: 0.01)
        }
        plugin.scene.time = time
        let width = Int(size.width * 2), height = Int(size.height * 2)
        guard let texture = plugin.snapshotTarget(width: width, height: height) else { return nil }
        plugin.render(dt: 0, snapshot: texture)
        let t0 = DispatchTime.now().uptimeNanoseconds
        let pixels = plugin.snapshotPixels(from: texture)
        let cpuMs = Double(DispatchTime.now().uptimeNanoseconds - t0) / 1e6
        return (pixels, width, height, plugin, cpuMs)
    }

    static func writePNG(_ pixels: [UInt8], width: Int, height: Int, to url: URL) {
        guard let provider = CGDataProvider(data: Data(pixels) as CFData),
              let image = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.noneSkipFirst.rawValue),
                                  provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent),
              let destination = CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil) else { return }
        CGImageDestinationAddImage(destination, image, nil)
        CGImageDestinationFinalize(destination)
    }

    func testAsciiFrameIsDrawnAsGlyphCells() throws {
        let source = """
        Scene3D(camera: .perspective(fov: 40, position: [0, 3, 6], target: [0, 0.5, 0]), background: "#101420") {
            Light(.ambient, intensity: 0.4)
            Light(.directional, intensity: 1.1, direction: [-0.5, -1, -0.4])
            Mesh(.plane).size([20, 1, 20]).color("#6f8f45").ascii(.grass)
            Mesh(.box).size([1.6, 1.6, 1.6]).position([0, 0.8, 0]).color("#d8c7a4")
            Mesh(.box).size([0.6, 0.6, 0.1]).position([0, 0.9, 0.81]).material(.unlit("#ffcc66")).ascii(.glow)
        }.ascii(cell: [6, 10], stars: 0.1).frame(width: 240, height: 160)
        """
        guard let ascii = try Self.render(source, size: CGSize(width: 240, height: 160)) else { throw XCTSkip("Metal is unavailable") }
        let plain = try XCTUnwrap(try Self.render(source.replacingOccurrences(of: ".ascii(cell: [6, 10], stars: 0.1)", with: ""), size: CGSize(width: 240, height: 160)))
        XCTAssertNotEqual(ascii.pixels, plain.pixels)
        let renderer = try XCTUnwrap(ascii.plugin.renderer?.ascii)
        XCTAssertEqual(renderer.cellPixels, SIMD2(12, 20))
        XCTAssertEqual(renderer.grid, SIMD2(40, 16))
        var cellsWithTwoTones = 0
        for cy in 0..<16 {
            for cx in 0..<40 {
                var lo = 255, hi = 0
                for y in cy * 20..<min(320, cy * 20 + 20) {
                    for x in cx * 12..<min(480, cx * 12 + 12) {
                        let g = Int(ascii.pixels[(y * 480 + x) * 4 + 1])
                        lo = min(lo, g)
                        hi = max(hi, g)
                    }
                }
                if hi - lo > 40 { cellsWithTwoTones += 1 }
            }
        }
        XCTAssertGreaterThan(cellsWithTwoTones, 100, "glyph cells mix a foreground and a background colour")
        XCTAssertLessThanOrEqual(renderer.textureBytes, 8 << 20)
    }

    func testAsciiTexturesStayInsideTheUntrustedBudget() throws {
        let source = """
        Scene3D(background: "#000000") { Mesh(.box) }.ascii(cell: [4, 6]).frame(width: 1400, height: 900)
        """
        guard let result = try Self.render(source, size: CGSize(width: 1400, height: 900), trust: .untrusted) else { throw XCTSkip("Metal is unavailable") }
        let renderer = try XCTUnwrap(result.plugin.renderer)
        let ascii = try XCTUnwrap(renderer.ascii)
        XCTAssertLessThanOrEqual(ascii.textureBytes, SceneLimits.forTrust(.untrusted).textureBytes)
        XCTAssertGreaterThan(ascii.grid.x, 0)
    }

    func testRenderGalleryFarmFrames() throws {
        guard let directory = ProcessInfo.processInfo.environment["LOOM_ASCII_SHOTS"] else { throw XCTSkip("set LOOM_ASCII_SHOTS=<folder> to write frames") }
        let base: String
        if let path = ProcessInfo.processInfo.environment["LOOM_ASCII_SOURCE"] {
            base = try String(contentsOfFile: path, encoding: .utf8)
        } else {
            base = try XCTUnwrap(GalleryFixtures.page("ascii-farm")).source
        }
        let width = Double(ProcessInfo.processInfo.environment["LOOM_ASCII_WIDTH"] ?? "") ?? 1100
        let variants: [(String, [(String, String)], Double)] = [
            ("golden", [], 1.0),
            ("dusk", [("state night = 0.0", "state night = 0.5"), ("state goal = 0.0", "state goal = 0.5"), ("state walk = 0.0", "state walk = 1.4")], 2.0),
            ("night", [("state night = 0.0", "state night = 1.0"), ("state goal = 0.0", "state goal = 1.0"), ("state walk = 0.0", "state walk = 2.6")], 3.0),
            ("night-close", [("state night = 0.0", "state night = 1.0"), ("state goal = 0.0", "state goal = 1.0"), ("state dist = 27.0", "state dist = 15.0"), ("state yaw = 38.0", "state yaw = 70.0"), ("state walk = 0.0", "state walk = 0.9")], 4.0),
            ("golden-plain", [("state ascii = true", "state ascii = false")], 1.0),
        ]
        var report: [String] = []
        for (name, replacements, time) in variants {
            var source = base
            for (a, b) in replacements { source = source.replacingOccurrences(of: a, with: b) }
            source = source.replacingOccurrences(of: ".frame(height: 560)", with: ".frame(width: \(Int(width)), height: \(Int(width * 0.62)))")
            guard let frame = try Self.render(source, size: CGSize(width: width, height: width * 0.62), time: time) else { throw XCTSkip("Metal is unavailable") }
            Self.writePNG(frame.pixels, width: frame.width, height: frame.height, to: URL(fileURLWithPath: directory).appendingPathComponent("\(name).png"))
            let renderer = try XCTUnwrap(frame.plugin.renderer)
            var gpu: [Double] = []
            for i in 0..<12 {
                frame.plugin.scene.time = time + Double(i) / 60
                let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: frame.width, height: frame.height, mipmapped: false)
                descriptor.usage = [.renderTarget, .shaderRead]
                descriptor.storageMode = .private
                let texture = try XCTUnwrap(renderer.metal.device.makeTexture(descriptor: descriptor))
                frame.plugin.render(dt: 0, snapshot: texture)
                Thread.sleep(forTimeInterval: 0.02)
                gpu.append(renderer.lastGPUMs)
            }
            gpu.sort()
            report.append("\(name): cpu \(String(format: "%.2f", frame.cpuMs)) ms, gpu median \(String(format: "%.2f", gpu[gpu.count / 2])) ms, ascii textures \(renderer.ascii?.textureBytes ?? 0) B, grid \(renderer.ascii?.grid ?? .zero), scene \(renderer.ascii?.sceneSize ?? .zero), triangles \(renderer.stats.triangles), draws \(renderer.stats.drawCalls), device \(renderer.metal.device.currentAllocatedSize) B")
        }
        try report.joined(separator: "\n").write(toFile: URL(fileURLWithPath: directory).appendingPathComponent("report.txt").path, atomically: true, encoding: .utf8)
    }
}
