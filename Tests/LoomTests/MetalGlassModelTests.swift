import CLoomBridge
import Foundation
@testable import LoomCore
import XCTest

final class MetalGlassModelTests: XCTestCase {
    func testElevationSetsTheDropShadowInsteadOfTheSize() {
        var recipe = MetalGlassRecipe(dark: false)
        recipe.elevation = 1
        XCTAssertEqual(recipe.inputs(m: 40).num("ShadowRadius"), 24)
        XCTAssertEqual(recipe.inputs(m: 40).num("ShadowOpacity"), 0.4, accuracy: 1e-9)
        recipe.elevation = 0
        XCTAssertEqual(recipe.inputs(m: 400).num("ShadowRadius"), 4)
        XCTAssertEqual(recipe.inputs(m: 400).num("ShadowOpacity"), 0.04, accuracy: 1e-9)
        XCTAssertEqual(recipe.inputs(m: 400).num("BlurOpacity0"), MetalGlassRecipe().inputs(m: 400).num("BlurOpacity0"))
    }

    func testTheMarginGrowsOnlyForAShadowThatOutreachesIt() {
        for dark in [false, true] {
            for m in stride(from: 20.0, through: 300, by: 4) {
                var recipe = MetalGlassRecipe(dark: dark)
                let own = recipe.scene(elements: [([0, 0, m, m], 12)])
                XCTAssertEqual(own.marginWidth, own.inputs.num("BleedOpacity") > 0 ? own.inputs.num("BleedAmount") : max(16, m / 4), accuracy: 1e-9)
                recipe.elevation = 1
                let lifted = recipe.scene(elements: [([0, 0, m, m], 12)])
                XCTAssertGreaterThanOrEqual(lifted.marginWidth, 56)
                XCTAssertGreaterThanOrEqual(lifted.marginWidth, own.marginWidth)
            }
        }
    }

    func testHalfRoundingMatchesBinary16() {
        XCTAssertEqual(loom_glass_half(1), 1)
        XCTAssertEqual(loom_glass_half(0.1), 0.0999755859375)
        XCTAssertEqual(loom_glass_half(-0.3), -0.300048828125)
        XCTAssertEqual(loom_glass_half(2049), 2048)
        XCTAssertEqual(loom_glass_half(2051), 2052)
        XCTAssertEqual(loom_glass_half(65504), 65504)
        XCTAssertEqual(loom_glass_half(65519), 65504)
        XCTAssertEqual(loom_glass_half(65520), .infinity)
        XCTAssertEqual(loom_glass_half(1e-8), 0)
        XCTAssertEqual(loom_glass_half(3e-8), 5.960464477539063e-08)
        XCTAssertEqual(loom_glass_half(1.0e-5), 1.0013580322265625e-05)
        XCTAssertEqual(loom_glass_half(0), 0)
    }

    func testRecipeSaturatesSizeRampsAndKeepsSubduedRules() {
        let light = MetalGlassRecipe().inputs(m: 150)
        XCTAssertEqual(light.num("BleedOpacity"), 0.5 * 86 / 96, accuracy: 1e-12)
        XCTAssertEqual(light.num("BleedAmount"), 52.5, accuracy: 1e-12)
        XCTAssertEqual(light.num("InnerRefractionAmount"), -60)
        XCTAssertEqual(MetalGlassRecipe().inputs(m: 400).num("ShadowRadius"), 24)
        XCTAssertEqual(MetalGlassRecipe().inputs(m: 40).num("BlurOpacity0"), 0)
        let scene = MetalGlassRecipe().scene(elements: [([100, 75, 200, 150], 12)])
        XCTAssertEqual(scene.marginWidth, 52.5, accuracy: 1e-12)
        XCTAssertEqual(scene.backdropScale, 0.5)
        let subdued = MetalGlassRecipe(subdued: true).scene(elements: [([100, 75, 200, 150], 12)])
        XCTAssertEqual(subdued.marginWidth, 16)
        XCTAssertEqual(subdued.rim?.opacity, 0)
        XCTAssertEqual(subdued.backdropScale, 0.25)
        XCTAssertEqual(MetalGlassRecipe(keyWindow: false).scene(elements: [([0, 0, 60, 60], 30)]).marginWidth, 0.5)
    }

    func testBackdropScaleSwitchesWhereTheInteriorBlurAllowsIt() {
        func scale(_ m: Double, wide: Double? = nil, dark: Bool = false, key: Bool = true, clear: Bool = false, at display: Double = 2) -> Double {
            MetalGlassRecipe(dark: dark, style: clear ? .clear : .regular, keyWindow: key)
                .scene(canvas: [2000, 2000], scale: display, elements: [([0, 0, wide ?? m, m], 12)]).backdropScale
        }
        for (dark, key, last, first) in [(false, true, 152.125, 152.141), (true, true, 156.734, 156.75),
                                         (false, false, 144.265, 144.282), (true, false, 153.484, 153.5)] {
            XCTAssertEqual(scale(last, dark: dark, key: key), 0.5)
            XCTAssertEqual(scale(first, dark: dark, key: key), 0.25)
            XCTAssertEqual(scale(last, dark: dark, key: key, at: 1), 0.5)
            XCTAssertEqual(scale(last, dark: dark, key: key, at: 3), 1.0 / 3)
            XCTAssertEqual(scale(first, dark: dark, key: key, at: 3), 0.25)
        }
        XCTAssertEqual(scale(140, wide: 1200), 0.5)
        XCTAssertEqual(scale(300, wide: 1200), 0.25)
        XCTAssertEqual(scale(800, clear: true), 0.5)
        XCTAssertEqual(scale(130, at: 3), 0.5)
        XCTAssertEqual(scale(131, at: 3), 1.0 / 3)
    }

    func testRecipeInputsFollowTheSizeInEveryStyle() {
        let big = MetalGlassRecipe().inputs(m: 800)
        XCTAssertEqual(big.num("BleedAmount"), 280, accuracy: 1e-9)
        XCTAssertEqual(big.num("BleedBlurRadius"), 160)
        XCTAssertEqual(big.num("OuterRefractionAmount"), 200)
        let clear = MetalGlassRecipe(style: .clear).inputs(m: 40)
        XCTAssertEqual(clear.num("InnerRefractionAmount"), -26, accuracy: 1e-9)
        XCTAssertEqual(clear.num("OuterRefractionAmount"), 8)
        XCTAssertEqual(clear.num("ShadowHeight"), 16, accuracy: 1e-9)
        let resting = MetalGlassRecipe(keyWindow: false).inputs(m: 44)
        XCTAssertEqual(resting.num("BlurOpacity0"), 0.4)
        XCTAssertEqual(MetalGlassRecipe(keyWindow: false).inputs(m: 300).num("BlurOpacity1"), 0.8, accuracy: 1e-9)
        let quietClear = MetalGlassRecipe(dark: true, style: .clear, keyWindow: false).inputs(m: 120)
        XCTAssertEqual(quietClear.num("BlurRadius"), 10)
        XCTAssertEqual(quietClear.num("BlurOpacity2"), 1)
        XCTAssertEqual(quietClear.num("FaceColorMatrixWhite"), 0.8)
        XCTAssertEqual(quietClear.color("FaceColorMatrixFillColor"), [1, 1, 1, 0.05])
        let spread = MetalGlassRecipe().scene(elements: [([0, 0, 220, 220], 12)]).rim?.keySpread ?? 0
        XCTAssertEqual(spread, Double.pi / 2, accuracy: 1e-12)
        XCTAssertEqual(MetalGlassRecipe().scene(elements: [([0, 0, 70, 70], 12)]).elements[0].gradientOvalization, 0.5)
    }

    func testEdgeHighlightIsOnePixelAndBrighterAboveTwoX() {
        XCTAssertEqual(MetalGlassRecipe().inputs(m: 100, scale: 1).num("KeyFillHighlightHeight"), 1)
        XCTAssertEqual(MetalGlassRecipe().inputs(m: 100).num("KeyFillHighlightEffectOffset"), -0.5)
        let dense = MetalGlassRecipe().inputs(m: 100, scale: 3)
        XCTAssertEqual(dense.num("KeyFillHighlightHeight"), 1.6 / 3, accuracy: 1e-12)
        XCTAssertEqual(dense.num("KeyFillHighlightColorBias"), -0.3, accuracy: 1e-12)
        XCTAssertEqual(MetalGlassRecipe(style: .clear).scene(scale: 1, elements: [([0, 0, 60, 60], 12)]).marginWidth, 1)
    }

    func testPyramidCompressionFollowsTheStoredBounds() {
        func plan(_ m: Double, _ canvas: Double) -> MetalGlassPyramidPlan {
            let o = (canvas - m) / 2
            return MetalGlassPyramidPlan(scene: MetalGlassRecipe(dark: true, keyWindow: false).scene(canvas: [canvas, canvas], elements: [([o, o, m, m], 24)]))
        }
        XCTAssertTrue(plan(153, 340).noBaseMip)
        XCTAssertEqual(plan(153, 340).pyramidBounds, [208, 208])
        XCTAssertFalse(plan(153, 340).pyramidLossyByRule)
        let large = MetalGlassPyramidPlan(scene: MetalGlassRecipe().scene(canvas: [1080, 1080], elements: [([240, 240, 600, 600], 24)]))
        XCTAssertEqual(large.c, 0.5)
        XCTAssertEqual(large.storedSize, [768, 768])
        XCTAssertEqual(large.mips, 7)
        XCTAssertFalse(large.captureHalf)
    }

    func testLightTintGrowsByTheEdgePixelOfTheDisplay() {
        func offset(_ scale: Double, dark: Bool = false) -> Double? {
            let tint = MetalGlassTintRule.tint(color: [0, 0.5, 1, 1], dark: dark, clear: false, keyWindow: true)
            return MetalGlassRecipe(dark: dark, tint: tint).scene(scale: scale, elements: [([0, 0, 200, 150], 12)]).tint?.fillOffset
        }
        XCTAssertEqual(offset(1), -1)
        XCTAssertEqual(offset(2), -0.5)
        XCTAssertEqual(offset(3) ?? 0, -1.6 / 3, accuracy: 1e-12)
        XCTAssertEqual(offset(1, dark: true), 0)
    }

    func testThreePixelCaptureTexelsSnapToThePowerOfTwoGrid() {
        let scene = MetalGlassRecipe().scene(scale: 3, elements: [([100, 75, 200, 150], 12)])
        let plan = MetalGlassPyramidPlan(scene: scene)
        XCTAssertEqual(plan.c, 1, accuracy: 1e-12)
        XCTAssertEqual(plan.grid, 32)
        XCTAssertEqual(plan.texCoordBase, [-78, -85])
    }

    func testPackerFlagsAndHalfFields() {
        let scene = MetalGlassRecipe().scene(elements: [([100, 75, 200, 150], 12)])
        var words = GlassProgramWords(uniformCapacity: 96)
        words.inputs(scene.inputs)
        let flags = words.uniforms(LOOM_GLASS_FLAGS, count: 3)
        var name = [UInt8](repeating: 0, count: 16)
        let length = loom_glass_variant(flags[0] != 0, flags[1] != 0, flags[2] != 0, &name, name.count)
        XCTAssertEqual(String(decoding: name.prefix(length), as: UTF8.self), "all")
        let u = MetalGlassPacker.pack(scene: scene, capture: MetalGlassPyramidPlan(scene: scene).geometry)
        XCTAssertEqual(u.count, MetalGlassUniforms.count)
        for k in MetalGlassUniforms["face_cm0"]..<(MetalGlassUniforms["shadow_cm0"] + 12) { XCTAssertEqual(u[k], loom_glass_half(u[k])) }
        XCTAssertEqual(u[MetalGlassUniforms.element_count], 1)
        XCTAssertEqual(u[MetalGlassUniforms.elements], 200)
        XCTAssertEqual(u[MetalGlassUniforms.elements + 1], 150)
        XCTAssertEqual(Double(u[MetalGlassUniforms["clamp_limit"]]), pow(1.06961, 1 / 2.2), accuracy: 1e-6)
    }

    func testPackingStopsAtSixteenWithoutReadingUnrelatedSceneOptions() {
        typealias U = MetalGlassUniforms
        var scene = MetalGlassRecipe().scene(elements: [([10, 20, 72, 32], 8)])
        scene.elements = (0..<U.maxElements).map { i in
            MetalGlassElement(frame: [Double(i), 20, 72, 32], cornerRadius: 8)
        }
        scene.elements[0].stretch = CGSize(width: 2, height: 0.75)
        scene.shapeTransform = [5, 6, 1, 1.125]
        scene.inputs.colors["FaceColorMatrixFillColor"] = nil
        let capture = MetalGlassCapture(scene: scene)
        let values = MetalGlassPacker.pack(scene: scene, capture: capture)
        XCTAssertEqual(values[U.element_count], 16)
        XCTAssertEqual(values[U.elements + 15 * U.elementStride], 51)
        XCTAssertEqual(Array(values[U.elements + 2...U.elements + 3]), [2, 0.75])
        XCTAssertEqual(Array(values[U["shape_xform"]..<U["backdrop_clarity"]]), [5, 6, 1, 1.125])
        scene.elements.append(MetalGlassElement(frame: [], cornerRadius: 1))
        scene.rim?.matrix = []
        scene.inputs.colors["FaceColorMatrixFillColor"] = [0.5]
        XCTAssertEqual(MetalGlassPacker.pack(scene: scene, capture: capture).map(\.bitPattern), values.map(\.bitPattern))
    }

    func testUniformMatricesArePaddedAndTintStopsRepeatTheirLastValue() {
        var tint = MetalGlassRecipe.systemBlueTint(dark: false)
        tint.matrix = [-0.125, 1.125]
        tint.distances = [4, 7]
        tint.alphas = [0.25]
        let values = MetalGlassTintPacker.pack(tint, offscreen8: true)
        XCTAssertEqual(values.count, 36)
        XCTAssertEqual(Array(values[..<2]), [-0.125, 1.125])
        XCTAssertTrue(values[2..<20].allSatisfy { $0 == 0 })
        XCTAssertEqual(values[20], loom_glass_half(Float(tint.clamp)))
        XCTAssertEqual(Array(values[22..<28]), [4, 7, 7, 0.25, 0.25, 0.25])
        XCTAssertEqual(values[33], 1)
        var rim = MetalGlassRim()
        rim.matrix = Array(repeating: 3, count: 24)
        rim.clamp = 0.25
        let r = MetalGlassRimPacker.pack(rim, gamma: 2)
        XCTAssertEqual(Array(r[..<20]), Array(repeating: 3, count: 20))
        XCTAssertEqual(r[20], 0.5)
    }

    func testVibrantUniformsKeepTheClipAndDirectGlowDistinct() {
        let clip = CGRect(x: 8, y: 10, width: 30, height: 24)
        var v = MetalGlassVibrant(matrix: MetalGlassVibrant.offset(0.25), opacity: 0.7, clip: (clip, 3),
                                  boxShadow: (CGPoint(x: 20, y: 19), 20), offscreen8: true, glow: true, floors: true)
        v.stretch = CGSize(width: 0.75, height: 1.5)
        let canvas = CGSize(width: 100, height: 80)
        let p = v.parameters(canvas: canvas, scale: 1.5, gamma: 2)
        XCTAssertEqual(p.count, 76)
        XCTAssertEqual(p[21], Float(MetalGlassVibrant.layerOpacity(0.7)))
        XCTAssertEqual(Array(p[37...38]), [0.75, 1.5])
        XCTAssertEqual(Array(p[40...47]), [8, 10, 30, 24, 3, 1, 1, 2])
        XCTAssertEqual(Array(p[62...69]), [1, 1, 11, 68, 58, 106, 120, 1])
        XCTAssertEqual(p[74], 1)
        v.direct = true
        let direct = v.parameters(canvas: canvas, scale: 1.5, gamma: 2)
        XCTAssertEqual(direct[47], 1)
        XCTAssertEqual(Array(direct[62...69]), [1, 1, 0, 0, 150, 120, 120, 2])
    }

    func testBackdropClarityOccupiesItsOwnUniform() {
        var scene = MetalGlassRecipe().scene(elements: [([100, 75, 200, 150], 12)])
        let geometry = MetalGlassPyramidPlan(scene: scene).geometry
        let plain = MetalGlassPacker.pack(scene: scene, capture: geometry)
        scene.inputs["BackdropClarity"] = 0.5
        let clear = MetalGlassPacker.pack(scene: scene, capture: geometry)
        XCTAssertEqual(plain.indices.filter { plain[$0] != clear[$0] }, [MetalGlassUniforms["backdrop_clarity"]])
        XCTAssertEqual(clear[MetalGlassUniforms["backdrop_clarity"]], 0.5)
        XCTAssertFalse(MetalGlassPyramidPlan(scene: scene).noBaseMip)
    }

    func testPyramidPlanForTheReferenceGeometry() {
        let scene = MetalGlassRecipe().scene(elements: [([100, 75, 200, 150], 12)])
        let plan = MetalGlassPyramidPlan(scene: scene)
        XCTAssertEqual(plan.c, 1)
        XCTAssertEqual(plan.capOrigin, [46, 21])
        XCTAssertEqual(plan.capSize, [308, 258])
        XCTAssertTrue(plan.noBaseMip)
        XCTAssertEqual(plan.storedSize.map { $0 % 64 }, [0, 0])
        XCTAssertGreaterThan(plan.mips, 1)
        let g = plan.geometry
        XCTAssertEqual(g.texelsPerPoint, 0.5)
        XCTAssertLessThanOrEqual(g.originPoints[0], 46)
    }
}
