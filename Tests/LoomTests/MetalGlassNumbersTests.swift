import CLoomBridge
import Foundation
@testable import LoomCore
import XCTest

final class MetalGlassNumbersTests: XCTestCase {
    private func random(_ seed: inout UInt64) -> Double {
        seed = seed &* 6364136223846793005 &+ 1442695040888963407
        return Double(Int64(bitPattern: seed) >> 40) / 65536
    }

    func testEveryNameHasItsOwnNumber() {
        XCTAssertEqual(MetalGlassNumber.names.count, MetalGlassNumber.allCases.count)
        XCTAssertEqual(Set(MetalGlassNumber.names), Set(MetalGlassInputs.serverDefaults.keys).union(["KeyFillHighlightSpreadSDR"]))
        var inputs = MetalGlassInputs()
        for (k, name) in MetalGlassNumber.names.enumerated() { inputs.numbers[name] = Double(k) + 0.5 }
        for (number, name) in zip(MetalGlassNumber.allCases, MetalGlassNumber.names) {
            XCTAssertEqual("\(number)".lowercased(), name.lowercased())
            XCTAssertEqual(MetalGlassNumber(name: name), number)
            XCTAssertEqual(inputs.num(number), Double(number.rawValue) + 0.5, name)
            XCTAssertEqual(inputs.num(name), Double(number.rawValue) + 0.5, name)
        }
    }

    func testANumberThatIsNotSetReadsTheDefaultAndStaysUnset() {
        var inputs = MetalGlassInputs()
        for name in MetalGlassNumber.names {
            XCTAssertFalse(inputs.has(name))
            XCTAssertNil(inputs.numbers[name])
            XCTAssertEqual(inputs.num(name), MetalGlassInputs.serverDefaults[name] ?? 0, name)
        }
        inputs.numbers[.keyFillHighlightSpread] = 2
        XCTAssertEqual(inputs.num(.keyFillHighlightSpreadSDR), 2)
        XCTAssertFalse(inputs.has("KeyFillHighlightSpreadSDR"))
        var twin = inputs
        twin["BlurRadius"] = MetalGlassInputs.serverDefaults["BlurRadius"] ?? 0
        XCTAssertNotEqual(inputs, twin)
        twin.numbers["BlurRadius"] = nil
        XCTAssertEqual(inputs, twin)
        XCTAssertEqual(inputs.hashValue, twin.hashValue)
        XCTAssertEqual(inputs.num("NoSuchNumber"), 0)
    }

    func testTheUniformsHoldTheNumbersOfTheirNames() {
        var scene = MetalGlassRecipe().scene(elements: [([100, 75, 200, 150], 12)])
        for (k, name) in MetalGlassNumber.names.enumerated() { scene.inputs.numbers[name] = 0.25 + Double(k) / 128 }
        let u = MetalGlassPacker.pack(scene: scene, capture: MetalGlassPyramidPlan(scene: scene).geometry)
        typealias U = MetalGlassUniforms
        let places: [(Int, String)] = [
            (U["inner_refraction_amount"], "InnerRefractionAmount"), (U["outer_refraction_amount"], "OuterRefractionAmount"),
            (U["refraction_threshold0"], "RefractionDistance0"), (U["refraction_threshold1"], "RefractionDistance1"), (U["edge_bleed_amount"], "BleedAmount"),
            (U["shadow_amount"], "ShadowAmount"), (U["shadow_contribution"], "ShadowVibrancyContribution"), (U["ring_shadow_stroke_width"], "RingShadowStrokeWidth"),
            (U["ring_shadow_radius"], "RingShadowBlurRadius"), (U["aberration_offset"], "AberrationOffset"), (U["sdr_white_value"], "SDRHoldingToneWhite"),
            (U["blur_dist0"], "BlurDistance0"), (U["blur_dist0"] + 1, "BlurDistance1"), (U["blur_dist0"] + 2, "BlurDistance2"), (U["blur_dist0"] + 3, "BlurDistance3"),
            (U["blur_alpha0"], "BlurOpacity0"), (U["edge_bleed_dist0"], "BleedDistance0"), (U["edge_bleed_dist1"], "BleedDistance1"),
            (U["edge_bleed_opacity"], "BleedOpacity"), (U["face_opacity"], "FaceOpacity"), (U["shadow_dist_offset"], "ShadowDistanceOffset"),
            (U["shadow_opacity"], "ShadowOpacity"), (U["refraction_opacity"], "RefractionOpacity"), (U["sdr_shadow_dist0"], "SDRGradientDistance0"),
            (U["ring_shadow_opacity"], "RingShadowOpacity"), (U["ring_shadow_mask"], "RingShadowMask"), (U["key_fill_highlight_height"], "KeyFillHighlightHeight"),
            (U["key_fill_highlight_effect_offset"], "KeyFillHighlightEffectOffset"), (U["key_fill_highlight_color_bias"], "KeyFillHighlightColorBias"),
            (U["aberration_amount"], "AberrationAmount"),
        ]
        for (place, name) in places {
            let half = (U["face_cm0"]..<U["shadow_cm0"] + 12).contains(place) || (U["blur_alpha0"]..<U["aberration_dir"] + 2).contains(place)
            let value = Float(scene.inputs.num(name))
            XCTAssertEqual(u[place], half ? loom_glass_half(value) : value, name)
        }
        XCTAssertEqual(u[U["blur_alpha0"] + 3], loom_glass_half(Float(scene.inputs.num("BlurOpacity2") - scene.inputs.num("BlurOpacity3"))))
        XCTAssertEqual(Array(u[U["sdf_tr"]..<U["sdf_tr"] + 4]), [1, 0, 0, 1])
    }

    func testColorMatricesMatchTheProductOfTheirSteps() {
        func product(_ a: [[Double]], _ b: [[Double]]) -> [[Double]] {
            a.map { row in
                (0..<5).map { j in
                    let sum = (0..<4).reduce(0.0) { $0 + row[$1] * b[$1][j] }
                    return j == 4 ? sum + row[4] : sum
                }
            }
        }
        let last: [Double] = [0, 0, 0, 1, 0]
        let toYcc = [[0.2126, 0.7152, 0.0722, 0, 0], [-0.1146, -0.3854, 0.5, 0, 0.5], [0.5, -0.4542, -0.0458, 0, 0.5], last]
        let toRgb = [[1, 0, 1.5748, 0, -0.7874], [1, -0.187324, -0.468124, 0, 0.327724], [1, 1.8556, 0, 0, -0.9278], last]
        var seed: UInt64 = 7
        for round in 0..<200 {
            let white = random(&seed), black = random(&seed), s = random(&seed)
            let fill = round % 3 == 0 ? nil : (0..<4).map { _ in random(&seed) / 128 }
            let levels = [[white - black, 0, 0, 0, black], [0, 1, 0, 0, 0], [0, 0, 1, 0, 0], last]
            let saturated = [[1, 0, 0, 0, 0], [0, s, 0, 0, 0.5 - 0.5 * s], [0, 0, s, 0, 0.5 - 0.5 * s], last]
            var expected = Array(product(toRgb, product(saturated, product(levels, toYcc))).prefix(3))
            if let fill {
                for i in 0..<3 {
                    for j in 0..<5 { expected[i][j] *= 1 - fill[3] }
                    expected[i][4] += fill[i] * fill[3]
                }
            }
            let input = [white, black, s] + (fill ?? [])
            var rows = [Double](repeating: 0, count: 24)
            XCTAssertEqual(loom_glass_composite(input, input.count, &rows, rows.count), LOOM_BRIDGE_DONE)
            XCTAssertEqual([0, 8, 16].map { Array(rows[$0..<($0 + 5)]) }, expected)
        }
    }

    func testHalfRoundingMatchesTheSystem() {
        for k in stride(from: UInt32(0), to: .max - 65521, by: 65521) {
            let x = Float(bitPattern: k)
            guard x.isFinite else { continue }
            let half = loom_glass_half(x), a = abs(x)
            let step = a < 0x1p-14 ? 0x1p-24 : Float(sign: .plus, exponent: a.exponent - 10, significand: 1)
            let expected = (a / step).rounded(.toNearestOrEven) * step
            XCTAssertEqual(half, (x < 0 ? -1 : 1) * (expected > 65504 ? .infinity : expected), "\(x)")
        }
    }

    func testUniformListsAreClampedPaddedAndWrittenInOrder() throws {
        let values: [Float] = [1, -0.0, .infinity, -.infinity, .nan, 2.5]
        let padded = GlassProgramBuilder.padded(values, 8)
        XCTAssertEqual(padded.map(\.bitPattern), [Float(1), -0.0, 1e30, -1e30, .nan, 2.5, 0, 0].map(\.bitPattern))
        XCTAssertEqual(GlassProgramBuilder.padded(values, 2).map(\.bitPattern), [Float(1), -0.0].map(\.bitPattern))
        let step = GlassProgramStep(shader: .body, entry: .glassFrag, target: .frame,
                                    action: .draw(blend: .replace, first: 0, count: 3, area: [0, 0, 1, 1]),
                                    bindings: [.uniform(padded), .storage(values)])
        let program = GlassProgram(bounds: [0, 0, 1, 1], textures: [], images: [], steps: [step])
        let encoded = try XCTUnwrap(program.encoded())
        let words: [UInt32] = [5, 8] + padded.map(\.bitPattern) + [6, 6] + values.map(\.bitPattern)
        let expected = words.flatMap { word in (0..<4).map { UInt8(truncatingIfNeeded: word >> ($0 * 8)) } }
        XCTAssertEqual(Array(encoded.suffix(expected.count)), expected)
    }
}
