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
        XCTAssertEqual(MetalGlassHalf.round(1), 1)
        XCTAssertEqual(MetalGlassHalf.round(0.1), 0.0999755859375)
        XCTAssertEqual(MetalGlassHalf.round(-0.3), -0.300048828125)
        XCTAssertEqual(MetalGlassHalf.round(2049), 2048)
        XCTAssertEqual(MetalGlassHalf.round(2051), 2052)
        XCTAssertEqual(MetalGlassHalf.round(65504), 65504)
        XCTAssertEqual(MetalGlassHalf.round(65519), 65504)
        XCTAssertEqual(MetalGlassHalf.round(65520), .infinity)
        XCTAssertEqual(MetalGlassHalf.round(1e-8), 0)
        XCTAssertEqual(MetalGlassHalf.round(3e-8), 5.960464477539063e-08)
        XCTAssertEqual(MetalGlassHalf.round(1.0e-5), 1.0013580322265625e-05)
        XCTAssertEqual(MetalGlassHalf.round(0), 0)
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
        let flags = MetalGlassPacker.flags(scene.inputs)
        XCTAssertEqual(flags.name, "all")
        let u = MetalGlassPacker.pack(scene: scene, capture: MetalGlassPyramidPlan(scene: scene).geometry)
        XCTAssertEqual(u.count, MetalGlassUniforms.count)
        for k in MetalGlassUniforms.face_cm0..<(MetalGlassUniforms.shadow_cm0 + 12) { XCTAssertEqual(u[k], MetalGlassHalf.round(u[k])) }
        XCTAssertEqual(u[MetalGlassUniforms.element_count], 1)
        XCTAssertEqual(u[MetalGlassUniforms.elements], 200)
        XCTAssertEqual(u[MetalGlassUniforms.elements + 1], 150)
        XCTAssertEqual(Double(u[MetalGlassUniforms.clamp_limit]), pow(1.06961, 1 / 2.2), accuracy: 1e-6)
    }

    func testBackdropClarityOccupiesItsOwnUniform() {
        var scene = MetalGlassRecipe().scene(elements: [([100, 75, 200, 150], 12)])
        let geometry = MetalGlassPyramidPlan(scene: scene).geometry
        let plain = MetalGlassPacker.pack(scene: scene, capture: geometry)
        scene.inputs["BackdropClarity"] = 0.5
        let clear = MetalGlassPacker.pack(scene: scene, capture: geometry)
        XCTAssertEqual(plain.indices.filter { plain[$0] != clear[$0] }, [MetalGlassUniforms.backdrop_clarity])
        XCTAssertEqual(clear[MetalGlassUniforms.backdrop_clarity], 0.5)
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
