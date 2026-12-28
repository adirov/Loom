import AppKit
import QuartzCore
import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class LayerHelpersTests: XCTestCase {
    func testPluginPosesScaleBeforeMovingAndTransactionsRestoreTheirActions() {
        let pose = LoomPluginLayerPose.scale(x: 2, y: 3, movedBy: CGPoint(x: -40, y: 15))
        XCTAssertEqual([pose.m11, pose.m22, pose.m33, pose.m41, pose.m42, pose.m43], [2, 3, 1, -40, 15, 0])
        XCTAssertTrue(CATransform3DEqualToTransform(LoomPluginLayerPose.scale(x: -1, y: 1), CATransform3DMakeScale(-1, 1, 1)))
        for disabled in [false, true] {
            LoomLayerTransaction.begin(animated: !disabled)
            let before = LoomLayerTransaction.actionsDisabled
            LoomLayerTransaction.disableActions()
            XCTAssertTrue(CATransaction.disableActions())
            LoomLayerTransaction.actionsDisabled = before
            XCTAssertEqual(CATransaction.disableActions(), disabled)
            LoomLayerTransaction.commit()
        }
    }

    private func assertSuppressesActions(_ delegate: CALayerDelegate?, file: StaticString = #filePath, line: UInt = #line) throws {
        let resolved = try XCTUnwrap(delegate, file: file, line: line)
        let probe = CALayer()
        for key in ["position", "bounds", "contents", "opacity", "sublayers"] {
            let action = resolved.action?(for: probe, forKey: key)
            XCTAssertTrue(action is NSNull, "expected NSNull for \(key)", file: file, line: line)
        }
    }

    func testQuietAndActionlessLayerDelegatesSuppressImplicitActions() throws {
        var layers: [CALayer] = [LoomLensLayers.plain(), LoomLinearBar.plain()]
        #if !LOOM_NO_SWIFT_ENGINE
        layers += [ChartLayer(), ChartLegendLayer(), ChartPreviewLayer(), PieChartLayer.Section()]
        #endif
        if let blur = LoomVariableBlur(radius: 12) {
            try assertSuppressesActions(blur.layer.delegate)
        }

        let view = try rendered("""
        state code = ""
        CodeField(count: 4, code: $code).frame(width: 204, height: 40).id("c")
        """, width: 240, height: 60)
        let field = try XCTUnwrap(view.element(id: "c")?.renderObject as? CodeFieldLayer)
        layers.append(try XCTUnwrap(field.cellLayers.first))
        for layer in layers {
            try assertSuppressesActions(layer.delegate)
            XCTAssertTrue(layer.delegate === LoomActionlessDelegate.shared)
        }
    }

    func testTheRestingBackdropLooksLikeANewOneAfterEveryUpdate() throws {
        let runtime = try lens(LoomLensRuntime.shared)
        struct Look {
            var frame = CGRect(x: 3, y: 3, width: 70, height: 30)
            var opacity: CGFloat = 1
            var blur: CGFloat = 16
            var tint: CGColor? = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 0.075)
            var scale: CGFloat = 2
        }
        func describe(_ backdrop: LoomLensRestingBackdrop) throws -> [String] {
            let layer = backdrop.layer, blurred = try XCTUnwrap(layer.sublayers?.first), tint = try XCTUnwrap(layer.sublayers?.last)
            return [layer, blurred, tint].map { "\($0.frame) \($0.bounds) \($0.cornerRadius) \($0.opacity) \($0.contentsScale) \(String(describing: $0.backgroundColor))" }
                + ["\(String(describing: blurred.value(forKey: "scale")))", "\(String(describing: blurred.value(forKeyPath: "filters.lensRestingBlur.inputRadius")))"]
        }
        let kept = try XCTUnwrap(LoomLensRestingBackdrop(runtime: runtime))
        var look = Look()
        let steps: [(inout Look) -> Void] = [
            { _ in }, { _ in }, { $0.frame.origin.x = 80 }, { $0.frame.size.width = 91 }, { $0.opacity = 0.4 }, { _ in },
            { $0.blur = 3 }, { $0.tint = nil }, { $0.scale = 1 }, { $0.tint = CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.15) }, { $0 = Look() },
        ]
        for (index, step) in steps.enumerated() {
            step(&look)
            for animation in [LoomLensAnimation.immediate, .animated(duration: 0.2, timingFunction: .easeOut), .immediate] {
                kept.update(frame: look.frame, opacity: look.opacity, blurRadius: look.blur, tintColor: look.tint, scale: look.scale, animation: animation)
                let fresh = try XCTUnwrap(LoomLensRestingBackdrop(runtime: runtime))
                fresh.update(frame: look.frame, opacity: look.opacity, blurRadius: look.blur, tintColor: look.tint, scale: look.scale, animation: .immediate)
                XCTAssertEqual(try describe(kept), try describe(fresh), "step \(index)")
            }
            XCTAssertNil(kept.layer.animationKeys())
        }
        look.frame.origin.x = 120
        kept.update(frame: look.frame, opacity: look.opacity, blurRadius: look.blur, tintColor: look.tint, scale: look.scale, animation: .animated(duration: 0.2, timingFunction: .easeOut))
        XCTAssertEqual(kept.layer.animationKeys(), ["position"])
        kept.update(frame: look.frame, opacity: look.opacity, blurRadius: look.blur, tintColor: look.tint, scale: look.scale, animation: .animated(duration: 0.2, timingFunction: .easeOut))
        XCTAssertEqual(kept.layer.animationKeys(), ["position"])
        kept.update(frame: look.frame, opacity: look.opacity, blurRadius: look.blur, tintColor: look.tint, scale: look.scale, animation: .immediate)
        XCTAssertNil(kept.layer.animationKeys())
    }

    func testALensFrameSetAtOnceEqualsItsTwoSeparateUpdates() {
        let direct = LoomLensLayers.plain(), separate = LoomLensLayers.plain()
        let frames = [CGRect(x: 3, y: 4, width: 50, height: 20), CGRect(x: 3, y: 4, width: 50, height: 20), CGRect(x: 9, y: 4, width: 50, height: 20), CGRect(x: 9, y: 4, width: 61.5, height: 22), .zero]
        for running in [false, true] {
            for (index, frame) in frames.enumerated() {
                let origin = CGPoint(x: index, y: 0)
                for layer in [direct, separate] where running {
                    for key in ["position", "bounds", "opacity"] {
                        let animation = CABasicAnimation(keyPath: key)
                        animation.duration = 5
                        layer.add(animation, forKey: key)
                    }
                }
                LoomLensAnimation.immediate.frame(direct, frame, boundsOrigin: origin)
                LoomLensAnimation.immediate.update(separate, key: "position", value: NSValue(point: frame.origin))
                LoomLensAnimation.immediate.update(separate, key: "bounds", value: NSValue(rect: CGRect(origin: origin, size: frame.size)))
                XCTAssertEqual(direct.position, frame.origin)
                XCTAssertEqual(direct.position, separate.position)
                XCTAssertEqual(direct.bounds, separate.bounds)
                XCTAssertEqual(direct.animationKeys(), separate.animationKeys())
                XCTAssertEqual(direct.animationKeys(), running ? ["opacity"] : nil)
            }
        }
    }

    private func lens<T>(_ value: T?) throws -> T {
        guard let value else { throw XCTSkip("no liquid glass lens on this system") }
        return value
    }

    func testLoomFloorPixelsHelperEdgeCases() {
        XCTAssertEqual(loomFloorPixels(10.9, scale: 1), 10)
        XCTAssertEqual(loomFloorPixels(10.9, scale: 2), 10.5)
        XCTAssertEqual(loomFloorPixels(10.9, scale: 3), 32.0 / 3.0, accuracy: 1e-12)
        XCTAssertEqual(loomFloorPixels(-0.1, scale: 2), -0.5)
        XCTAssertEqual(loomFloorPixels(0, scale: 2), 0)
        XCTAssertEqual(loomFloorPixels(10.9, scale: 0), 10)
        XCTAssertEqual(loomFloorPixels(10.9, scale: -2), 10)
    }

    func testTabGroupLayoutFloorsPixelCoordinatesAcrossScales() {
        let layout1x = LoomTabGroupLayout(size: CGSize(width: 109, height: 40), count: 3, scale: 1)
        XCTAssertEqual(layout1x.itemFrames, [
            CGRect(x: 4, y: 4, width: 33, height: 32),
            CGRect(x: 37, y: 4, width: 34, height: 32),
            CGRect(x: 71, y: 4, width: 34, height: 32)
        ])

        let layout2x = LoomTabGroupLayout(size: CGSize(width: 109, height: 40), count: 3, scale: 2)
        XCTAssertEqual(layout2x.itemFrames, [
            CGRect(x: 4, y: 4, width: 33.5, height: 32),
            CGRect(x: 37.5, y: 4, width: 33.5, height: 32),
            CGRect(x: 71, y: 4, width: 34, height: 32)
        ])

        let layoutZeroScale = LoomTabGroupLayout(size: CGSize(width: 109, height: 40), count: 3, scale: 0)
        XCTAssertEqual(layoutZeroScale.itemFrames, layout1x.itemFrames)

        let layoutNegativeScale = LoomTabGroupLayout(size: CGSize(width: 109, height: 40), count: 3, scale: -3)
        XCTAssertEqual(layoutNegativeScale.itemFrames, layout1x.itemFrames)
    }

    func testMagnifyViewFloorsMagnifiedSizeToBackingPixels() {
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        let magnify = LoomMagnifyView(content, contentSize: NSSize(width: 101.3, height: 79.7))
        magnify.frame = NSRect(x: 0, y: 0, width: 200, height: 200)
        magnify.add(magnify: 0.33, for: NSPoint(x: 100, y: 100), animated: false)
        let scale = NSScreen.main?.backingScaleFactor ?? 2
        let expectedWidth = floor(101.3 * 1.33 * scale) / scale
        let expectedHeight = floor(79.7 * 1.33 * scale) / scale
        XCTAssertEqual(content.frame.width, expectedWidth, accuracy: 1e-6)
        XCTAssertEqual(content.frame.height, expectedHeight, accuracy: 1e-6)
    }

    func testCellMovesReuseTheTemplateWithoutChangingAnInstalledAnimation() throws {
        let layer = LoomLayer()
        let curve = LoomCurve(kind: .timing("easeOut"), duration: 0.25, delay: 0)
        let first = NSValue(point: CGPoint(x: 1, y: 2))
        let next = NSValue(point: CGPoint(x: 3, y: 4))
        let move = try XCTUnwrap(
            LoomSharedMove.position.animation(from: first, curve: curve) as? CABasicAnimation)
        layer.add(move, forKey: "position")
        XCTAssertTrue(LoomSharedMove.position.animation(from: next, curve: curve) === move)
        XCTAssertEqual(move.fromValue as? NSValue, next)
        XCTAssertEqual(
            (layer.animation(forKey: "position") as? CABasicAnimation)?.fromValue as? NSValue, first
        )
        let spring = LoomCurve.spring(response: 0.4, bounce: 0.2)
        XCTAssertTrue(
            LoomSharedMove.position.animation(from: next, curve: spring) is CASpringAnimation)
        var delayed = curve
        delayed.delay = 0.1
        let group = LoomSharedMove.position.animation(from: first, curve: delayed)
        XCTAssertTrue(group is CAAnimationGroup)
        XCTAssertFalse(group === LoomSharedMove.position.animation(from: next, curve: delayed))
    }

    func testANewPictureFadesInForAFifthOfASecond() throws {
        let layer = CALayer()
        layer.animateContents()
        XCTAssertEqual(layer.animationKeys(), ["contents"])
        let fade = try XCTUnwrap(layer.animation(forKey: "contents") as? CABasicAnimation)
        XCTAssertEqual(fade.keyPath, "contents")
        XCTAssertEqual(fade.duration, 0.2)
        layer.animateContents()
        XCTAssertEqual(layer.animationKeys(), ["contents"])
    }

    func testAnAppliedAnimationStartsWhereItIsToldOrWhereTheLayerIsShown() throws {
        let layer = CALayer(), curve = LoomCurve.timed(.named("easeOut"), duration: 0.2, delay: 0)
        layer.position = CGPoint(x: 7, y: 9)
        layer.apply(curve, keyPath: "position", from: CGPoint(x: 1, y: 2), to: CGPoint.zero, additive: true)
        layer.apply(curve, keyPath: "position", to: CGPoint(x: 30, y: 9), key: "on", removeOnCompletion: false)
        let told = try XCTUnwrap(layer.animation(forKey: "position") as? CABasicAnimation), on = try XCTUnwrap(layer.animation(forKey: "on") as? CABasicAnimation)
        XCTAssertEqual([told.fromValue as? CGPoint, on.fromValue as? CGPoint, on.toValue as? CGPoint], [CGPoint(x: 1, y: 2), CGPoint(x: 7, y: 9), CGPoint(x: 30, y: 9)])
        XCTAssertEqual([told.isAdditive, told.isRemovedOnCompletion, on.isAdditive, on.isRemovedOnCompletion], [true, true, false, false])
        XCTAssertEqual([told.duration, on.duration], [0.2, 0.2])
    }

    func testSpringsSettleWhenCoreAnimationSaysSo() {
        for (mass, stiffness) in [(1.0, 1.0), (1, 100), (3, 1000), (2, 50), (10, 631.65)] {
            for ratio in [0.01, 0.3, 0.7, 0.95, 0.9999, 1, 1.5, 4] {
                let spring = CASpringAnimation(keyPath: "opacity"), damping = ratio * 2 * sqrt(stiffness * mass)
                (spring.mass, spring.stiffness, spring.damping) = (CGFloat(mass), CGFloat(stiffness), CGFloat(damping))
                XCTAssertEqual(LoomCurve.settlingDuration(mass: mass, stiffness: stiffness, damping: damping) / spring.settlingDuration, 1, accuracy: 1e-6, "\(mass) \(stiffness) \(ratio)")
            }
        }
    }

    func testPaintedCellRestoresTheSnapshotWithoutImplicitActions() {
        let source = LoomLayer()
        source.position = CGPoint(x: 13, y: -5)
        source.bounds = CGRect(x: 3, y: 4, width: 32, height: 11)
        let cell = LoomPaintedCell(source)
        source.bounds = .zero
        source.position = .zero
        let target = LoomLayer()
        target.animating = true
        target.curve = .spring(response: 0.4, bounce: 0)
        LoomLayerTransaction.begin()
        defer { LoomLayerTransaction.commit() }
        LoomLayerTransaction.actionsDisabled = false
        cell.place(target, radius: 8)
        XCTAssertEqual(target.bounds, CGRect(x: 3, y: 4, width: 32, height: 11))
        XCTAssertEqual(target.position, CGPoint(x: 13, y: -5))
        XCTAssertEqual(target.cornerRadius, 5.5)
        XCTAssertTrue(target.animationKeys()?.isEmpty ?? true)
        XCTAssertFalse(LoomLayerTransaction.actionsDisabled)
    }
}
