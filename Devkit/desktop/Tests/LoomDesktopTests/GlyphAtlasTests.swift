@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class GlyphAtlasTests: XCTestCase {
    private let digits = """
    shader digits \"\"\"
    LOOM_INSTANCE(digits) {
        float4 box = instance.cellBox;
        float2 local = (position - instance.args.xy - box.xy) / box.zw;
        if (box.z <= 0.0 || local.x < 0.0 || local.y < 0.0 || local.x > 1.0 || local.y > 1.0) { return half4(0); }
        float alpha = float(inputs.sample0(instance.cellRect.xy + local * instance.cellRect.zw).a) * instance.opacity;
        return half4(0, 0, 0, half(alpha));
    }
    \"\"\"

    """

    private func shot(_ source: String, scale: Int = 2, trust: LoomTrust = .app, size: CGSize = CGSize(width: 96, height: 64)) throws -> (picture: TestPNG.Picture, screen: Screen) {
        let screen = try Screen(document: LoomCompiler.compile(source, trust: .app), title: "", size: size, state: [:])
        screen.runtime.trust = trust
        return (try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--scale", "\(scale)"]))), screen)
    }

    private func ink(_ picture: TestPNG.Picture) -> (box: [Int], center: SIMD2<Double>, weight: Double) {
        var box = [Int.max, Int.max, Int.min, Int.min], sum = SIMD2(0.0, 0.0), weight = 0.0
        for y in 0 ..< picture.height {
            for x in 0 ..< picture.width {
                let dark = Double(255 - picture.rgba[(y * picture.width + x) * 4])
                if dark > 64 { box = [min(box[0], x), min(box[1], y), max(box[2], x), max(box[3], y)] }
                sum += SIMD2(Double(x), Double(y)) * dark
                weight += dark
            }
        }
        return (box, sum / max(1, weight), weight)
    }

    private func amount(_ glyph: String, atlas: String = "0123456789.", outline: Bool = true, x: Double = 48, name: String = "digits") -> String {
        digits + """
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 96, height: 64).fill("#FFFFFF")
            MetalView("\(name)", instances: [["glyph": "\(glyph)", "x": 48, "y": 32, "width": 96, "height": 64, "args": [\(x), 44]]],
                textures: [["glyphs": "\(atlas)", "size": 34, "weight": "bold", "design": "rounded", "outline": \(outline)]]).frame(width: 96, height: 64)
        }
        """
    }

    func testADigitStandsWhereTextPutsIt() throws {
        for scale in [1, 2] {
            for glyph in ["1", "4", "8", "."] {
                let text = try shot("""
                ZStack(alignment: .topLeading) {
                    Rect().frame(width: 96, height: 64).fill("#FFFFFF")
                    HStack(spacing: 0, alignment: .firstBaseline) {
                        Rect().frame(width: 40, height: 44).fill("#FFFFFF")
                        Text("\(glyph)").font(size: 34, weight: .bold, design: .rounded).color("#000000")
                    }
                }
                """, scale: scale)
                let type = text.screen.type, face = type.palette.face(try spec(glyph).font)
                let advance = type.shaper.width(of: glyph, style: type.shaper.style(face))
                let expected = ink(text.picture)
                for outline in [true, false] {
                    let drawn = ink(try shot(amount(glyph, outline: outline, x: outline ? 40 + advance / 2 : 40), scale: scale).picture)
                    for (a, b) in zip(drawn.box, expected.box) { XCTAssertLessThanOrEqual(abs(a - b), 1, "\(glyph) \(scale) \(outline) \(drawn.box) \(expected.box)") }
                    XCTAssertLessThan(abs(drawn.center.x - expected.center.x), 0.5, "\(glyph) \(scale) \(outline)")
                    XCTAssertLessThan(abs(drawn.center.y - expected.center.y), 0.5, "\(glyph) \(scale) \(outline)")
                    XCTAssertEqual(drawn.weight / expected.weight, 1, accuracy: 0.12, "\(glyph) \(scale) \(outline)")
                }
            }
        }
    }

    func testAGlyphOutsideTheAtlasAndAnUntrustedDocumentDrawNothing() throws {
        XCTAssertGreaterThan(ink(try shot(amount("7")).picture).weight, 0)
        XCTAssertEqual(ink(try shot(amount("x")).picture).weight, 0)
        XCTAssertEqual(ink(try shot(amount(" ", atlas: "1 2")).picture).weight, 0)
        XCTAssertEqual(ink(try shot(amount("7"), trust: .user).picture).weight, 0)
    }

    func testTheBuiltInAtlasDrawsOutlinesInItsTint() throws {
        let picture = try shot("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 96, height: 64).fill("#FFFFFF")
            MetalView("atlas", "#000000", instances: [["glyph": "8", "x": 48, "y": 44]],
                textures: [["glyphs": "8", "size": 34, "weight": "bold", "design": "rounded", "outline": true]]).frame(width: 96, height: 64)
        }
        """).picture
        let drawn = ink(picture), expected = ink(try shot(amount("8")).picture)
        XCTAssertEqual(drawn.box, expected.box)
    }

    func testPassesReadWhatTheInstancesLeftWithoutAnAlpha() throws {
        let passes = digits.replacingOccurrences(of: "half4(0, 0, 0, half(alpha))", with: "half4(half(alpha), 0, 0, 0)") + """
        shader kept \"\"\"
        LOOM_LAYER_EFFECT(kept) { return half4(0, layer.sample(position).r, 0, 0); }
        \"\"\"

        shader shown \"\"\"
        LOOM_LAYER_EFFECT(shown) { return half4(0, 0, 0, layer.sample(position).g); }
        \"\"\"

        ZStack(alignment: .topLeading) {
            Rect().frame(width: 96, height: 64).fill("#FFFFFF")
            MetalView("digits", instances: [["glyph": "8", "x": 48, "y": 32, "width": 96, "height": 64, "args": [48, 44]]],
                textures: [["glyphs": "8", "size": 34, "weight": "bold", "design": "rounded", "outline": true]],
                passes: [["shader": "kept"], ["shader": "shown"]]).frame(width: 96, height: 64)
        }
        """
        let drawn = ink(try shot(passes).picture), expected = ink(try shot(amount("8")).picture)
        XCTAssertGreaterThan(expected.weight, 0)
        XCTAssertEqual(drawn.box, expected.box)
        XCTAssertEqual(drawn.weight / expected.weight, 1, accuracy: 0.02)
        XCTAssertEqual(ink(try shot(passes.replacingOccurrences(of: "[\"shader\": \"shown\"]", with: "[\"shader\": \"lost\"]")).picture).weight, 0)
    }

    func testAPassWithALoopKeepsTheResolutionThatItsRoundsAllow() throws {
        let soft = digits + """
        shader soft \"\"\"
        LOOM_LAYER_EFFECT(soft) {
            int radius = int(u.args[0].x);
            float alpha = 0;
            for (int x = -radius; x <= radius; x++) { alpha += float(layer.sample(position + float2(x, 0) / u.scale).a); }
            return half4(0, 0, 0, half(alpha / float(2 * radius + 1)));
        }
        \"\"\"

        ZStack(alignment: .topLeading) {
            Rect().frame(width: 96, height: 64).fill("#FFFFFF")
            MetalView("digits", instances: [["glyph": "8", "x": 48, "y": 32, "width": 96, "height": 64, "args": [48, 44]]],
                textures: [["glyphs": "8", "size": 34, "weight": "bold", "design": "rounded", "outline": true]],
                passes: [["shader": "soft", "args": [[1, 0, 0, 0]]]]).frame(width: 96, height: 64)
        }
        """
        let drawn = ink(try shot(soft).picture), expected = ink(try shot(amount("8")).picture)
        XCTAssertEqual(drawn.weight / expected.weight, 1, accuracy: 0.05)
        guard drawn.weight > 0 else { return }
        for (a, b) in zip(drawn.box, expected.box) { XCTAssertLessThanOrEqual(abs(a - b), 2, "\(drawn.box) \(expected.box)") }
    }

    private func spec(_ glyphs: String, size: Double = 34, outline: Bool = true) throws -> LoomGlyphAtlasSpec {
        try XCTUnwrap(LoomGlyphAtlasSpec(["glyphs": .string(glyphs), "size": .double(size), "weight": "bold", "design": "rounded", "outline": .bool(outline)]))
    }

    func testAnAtlasIsMadeOnceAndTheMemoryIsBounded() throws {
        let screen = try shot(amount("7")).screen
        let shaper = screen.type.shaper, palette = screen.type.palette
        let small = try spec("0123456789"), large = try spec("ABCDEFGHIJ")
        func pixels(_ spec: LoomGlyphAtlasSpec) throws -> Int {
            let atlas = try XCTUnwrap(GlyphAtlases().atlas(spec, face: palette.face(spec.font), scale: 2, shaper: shaper, turn: 1))
            return atlas.texture.width * atlas.texture.height
        }
        let room = try max(pixels(small), pixels(large))
        let atlases = GlyphAtlases(mostPixels: room)
        func atlas(_ spec: LoomGlyphAtlasSpec, _ turn: Int) -> GlyphAtlas? { atlases.atlas(spec, face: palette.face(spec.font), scale: 2, shaper: shaper, turn: turn) }
        let first = try XCTUnwrap(atlas(small, 1))
        for turn in 2...5 {
            XCTAssertEqual(atlas(small, turn), first)
            XCTAssertNil(atlas(large, turn))
        }
        XCTAssertEqual(atlases.made, 1)
        XCTAssertNil(atlas(large, 6))
        XCTAssertNotNil(atlas(large, 7))
        XCTAssertEqual(atlases.made, 2)
        XCTAssertLessThanOrEqual(atlases.pixels, room)
        for turn in 8..<200 { _ = atlas(try spec("5", size: Double(turn)), turn) }
        XCTAssertLessThanOrEqual(atlases.pixels, room)
    }
}
