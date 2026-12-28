import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class KeyframeTrackTests: XCTestCase {
    func testSpringFunctionsMatchTheAnalyticCurvesTheyReplace() throws {
        typealias Oracle = CallWindowTransitionOracle
        let springs: [Oracle.Spring] = [.position, .width, .height, .openness, .collapse, .reveal, .bounce]
        for spring in springs {
            let ours = LoomSpringCurve(omega: spring.omega, damping: spring.damping)
            for i in 0...240 {
                let t = Double(i) / 120
                XCTAssertEqual(ours.remaining(at: t), Double(spring.remaining(at: t)), accuracy: 1e-12)
                if spring.damping < 1 { XCTAssertEqual(ours.impulse(at: t), Double(spring.impulse(at: t)), accuracy: 1e-12) }
            }
            for (distance, tolerance) in [(0.0, 0.2), (1.0, 0.002), (520.0, 0.2), (37.5, 0.2)] {
                let channel = Oracle.Channel(from: 0, to: CGFloat(distance), spring: spring, tolerance: CGFloat(tolerance))
                XCTAssertEqual(ours.settlingTime(distance: distance, tolerance: tolerance), channel.settlingTime, accuracy: 1e-12)
            }
        }
        let view = try rendered("""
        import motion
        Rect().frame(width: 10, height: 10).keyframes(x: motion.springSamples(10, 20, 21, 0.84, 5, 0.4),
            y: [motion.springSettle(600, 0.2, 22.5, 0.74), motion.springImpulse(0.05, 20, 0.45), motion.springRemaining(0.1, 23.56, 1)], duration: 1).id("a")
        """, width: 50, height: 20)
        let curve = LoomSpringCurve(omega: 21, damping: 0.84)
        let tracks = try XCTUnwrap(view.element(id: "a")?.style.keyframes?.values)
        let samples = try XCTUnwrap(tracks["x"])
        let y = try XCTUnwrap(tracks["y"])
        XCTAssertEqual(samples.count, 5)
        XCTAssertEqual(samples[4], 20)
        XCTAssertEqual(samples[2], 20 - 10 * curve.remaining(at: 0.2), accuracy: 1e-12)
        XCTAssertEqual(y[0], Oracle.Channel(from: 0, to: 600, spring: .width, tolerance: 0.2).settlingTime, accuracy: 1e-12)
        XCTAssertEqual(y[1], Double(Oracle.Spring.bounce.impulse(at: 0.05)), accuracy: 1e-12)
        XCTAssertEqual(y[2], Double(Oracle.Spring.collapse.remaining(at: 0.1)), accuracy: 1e-12)
    }

    func testCornerRadiusMaskAndLongTracksRunOnTheViewsOwnLayers() throws {
        let view = try rendered("""
        state on = true
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 100, height: 60).cornerRadius(8).shadow(color: "#000000", radius: 10, y: 4, opacity: 0.5).anchor(.center)
                .keyframes(width: map(range(300), i => 40 + i / 5), cornerRadius: map(range(300), i => i / 30), duration: 2.5).id("a")
            Rect().fill("#00ff00").frame(width: 100, height: 60).margin(top: 80)
                .keyframes(maskWidth: on ? [20, 100] : [], maskHeight: on ? [10, 60] : [], maskRadius: on ? [5, 0] : [], maskY: on ? [-10, 0] : [], opacity: [1, 1], duration: 0.3).id("b")
        }
        """, width: 200, height: 200)
        let a = try XCTUnwrap(view.element(id: "a")?.renderObject as? CALayer)
        let radius = try XCTUnwrap(a.animation(forKey: "loom.kf.cornerRadius") as? CAKeyframeAnimation)
        XCTAssertEqual(radius.values?.count, 300)
        XCTAssertEqual((radius.values?.last as? NSNumber)?.doubleValue ?? 0, 299.0 / 30, accuracy: 1e-9)
        let shadow = try XCTUnwrap(a.animation(forKey: "loom.kf.shadowPath") as? CAKeyframeAnimation)
        XCTAssertEqual(shadow.values?.count, 300)
        let firstPath = (shadow.values?.first as! CGPath).boundingBox
        XCTAssertEqual(firstPath.width, 40, accuracy: 1e-9)
        XCTAssertEqual(firstPath.height, 60, accuracy: 1e-9)
        let b = try XCTUnwrap(view.element(id: "b")?.renderObject as? CALayer)
        let mask = try XCTUnwrap(b.mask)
        XCTAssertEqual(mask.name, LoomKeyframeMaskPlan.name)
        XCTAssertEqual(mask.bounds.size, CGSize(width: 100, height: 60))
        XCTAssertEqual(mask.position, CGPoint(x: b.bounds.midX, y: b.bounds.midY))
        let widths = try XCTUnwrap(mask.animation(forKey: "loom.kf.maskWidth") as? CAKeyframeAnimation)
        XCTAssertEqual(widths.keyPath, "bounds.size.width")
        let offsets = try XCTUnwrap(mask.animation(forKey: "loom.kf.maskY") as? CAKeyframeAnimation)
        XCTAssertTrue(offsets.isAdditive)
        XCTAssertEqual((offsets.values?.first as? NSNumber)?.doubleValue, -10)
        XCTAssertNotNil(mask.animation(forKey: "loom.kf.maskRadius"))
        XCTAssertNil(b.animation(forKey: "loom.kf.maskWidth"))
        set(view, "on", .bool(false))
        XCTAssertNil(b.mask)
    }

    func testInvertedMaskKeepsEverythingOutsideTheRoundedRect() throws {
        let view = try rendered("""
        ZStack(alignment: .topLeading) {
            Rect().fill("#00ff00").frame(width: 200, height: 100)
                .keyframes(maskWidth: [24, 300], maskHeight: [24, 300], maskRadius: [12, 150], maskX: [-60, -60], maskY: [20, 20], maskInvert: true, maskCurve: "circular", duration: 0.5, curve: [0.22, 1, 0.36, 1]).id("b")
            Rect().fill("#ff0000").frame(width: 200, height: 100).margin(top: 120)
                .keyframes(maskWidth: [24, 300], maskHeight: [24, 300], maskRadius: [12, 150], duration: 0.5).id("c")
        }
        """, width: 300, height: 300)
        let b = try XCTUnwrap(view.element(id: "b")?.renderObject as? CALayer)
        let mask = try XCTUnwrap(b.mask)
        let ring: CGFloat = 200 + 100 + 2 * 60
        XCTAssertNil(mask.backgroundColor)
        XCTAssertNotNil(mask.borderColor)
        XCTAssertEqual(mask.borderWidth, ring)
        XCTAssertEqual(mask.bounds.size, CGSize(width: 300 + 2 * ring, height: 300 + 2 * ring))
        XCTAssertEqual(mask.cornerRadius, 150 + ring)
        XCTAssertEqual(mask.position.x, b.bounds.midX - 60)
        let hole = mask.bounds.insetBy(dx: mask.borderWidth, dy: mask.borderWidth)
        XCTAssertEqual(hole.size, CGSize(width: 300, height: 300))
        XCTAssertEqual(mask.cornerRadius - mask.borderWidth, 150)
        let far = [CGPoint(x: b.bounds.minX, y: b.bounds.minY), CGPoint(x: b.bounds.maxX, y: b.bounds.maxY), CGPoint(x: b.bounds.maxX, y: b.bounds.minY), CGPoint(x: b.bounds.minX, y: b.bounds.maxY)]
        for corner in far {
            XCTAssertLessThan(hypot(corner.x - mask.position.x, corner.y - mask.position.y), mask.bounds.width / 2)
        }
        let widths = try XCTUnwrap(mask.animation(forKey: "loom.kf.maskWidth") as? CAKeyframeAnimation)
        XCTAssertEqual(widths.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [24 + 2 * Double(ring), 300 + 2 * Double(ring)])
        XCTAssertEqual(widths.timingFunctions?.map(\.description), [CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1).description])
        let radii = try XCTUnwrap(mask.animation(forKey: "loom.kf.maskRadius") as? CAKeyframeAnimation)
        XCTAssertEqual(radii.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [12 + Double(ring), 150 + Double(ring)])
        let c = try XCTUnwrap(view.element(id: "c")?.renderObject as? CALayer)
        let plain = try XCTUnwrap(c.mask)
        XCTAssertNotNil(plain.backgroundColor)
        XCTAssertEqual(plain.borderWidth, 0)
        XCTAssertEqual(plain.bounds.size, CGSize(width: 300, height: 300))

        let target = NSView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
        target.wantsLayer = true
        XCTAssertTrue(view.mirrorKeyframes(of: "b", onto: target, holdsLastFrame: true))
        if #available(macOS 10.15, *) { target.layer?.cornerCurve = .continuous }
        XCTAssertTrue(view.mirrorKeyframes(of: "b", onto: target, holdsLastFrame: true))
        let mirrored = try XCTUnwrap(target.layer?.mask)
        if #available(macOS 10.15, *) { XCTAssertEqual(mirrored.cornerCurve, .circular) }
        XCTAssertEqual(mirrored.borderWidth, ring)
        XCTAssertNil(mirrored.backgroundColor)
        XCTAssertEqual(mirrored.cornerRadius - mirrored.borderWidth, 150)
        let mirroredWidths = try XCTUnwrap(mirrored.animation(forKey: "loom.mirror.maskWidth") as? CAKeyframeAnimation)
        XCTAssertEqual(mirroredWidths.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [24 + 2 * Double(ring), 300 + 2 * Double(ring)])
        view.stopMirroringKeyframes(onto: target)
        XCTAssertNil(target.layer?.mask)
    }
    func testMirroredBlurTrackInstallsAGaussianFilterAndAnimatesItsRadius() throws {
        let view = try rendered("""
        Rect().frame(width: 10, height: 10).keyframes(opacity: [1, 0], y: [0, -5], blur: [0, 5, 900], duration: 0.28, curve: "linear").id("dissolve")
        """, width: 50, height: 20, trust: .app)
        let layer = CALayer()
        layer.frame = CGRect(x: 0, y: 0, width: 40, height: 20)
        XCTAssertTrue(view.mirrorKeyframes(of: "dissolve", onto: layer))
        XCTAssertTrue(LoomKeyframeMirroring.hasBlurFilter(layer))
        let radii = try XCTUnwrap(layer.animation(forKey: "loom.mirror.blur") as? CAKeyframeAnimation)
        XCTAssertEqual(radii.keyPath, "filters.gaussianBlur.inputRadius")
        XCTAssertEqual(radii.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [0, 5, 200])
        XCTAssertEqual(radii.duration, 0.28, accuracy: 1e-9)
        XCTAssertTrue(view.mirrorKeyframes(of: "dissolve", onto: layer))
        XCTAssertEqual(layer.filters?.count, 1)
        view.stopMirroringKeyframes(onto: layer)
        XCTAssertNil(layer.animation(forKey: "loom.mirror.blur"))
    }

    func testAMirrorCanCompleteWhenItsTimelineIsCutShort() throws {
        let view = try rendered("""
        Rect().frame(width: 10, height: 10).keyframes(opacity: [1, 0], duration: 5, curve: "linear").id("fade")
        """, width: 50, height: 20, trust: .app)
        let finishing = CALayer()
        let cut = CALayer()
        var finished = 0
        var stopped = 0
        XCTAssertTrue(view.mirrorKeyframes(of: "fade", onto: finishing, completion: { finished += 1 }))
        XCTAssertTrue(view.mirrorKeyframes(of: "fade", onto: cut, completesWhenCut: true, completion: { stopped += 1 }))
        let finishingEnd = try XCTUnwrap(finishing.animation(forKey: "loom.mirror.opacity")?.delegate)
        let cutEnd = try XCTUnwrap(cut.animation(forKey: "loom.mirror.opacity")?.delegate)
        finishingEnd.animationDidStop?(CAAnimation(), finished: false)
        cutEnd.animationDidStop?(CAAnimation(), finished: false)
        XCTAssertEqual(finished, 0)
        XCTAssertEqual(stopped, 1)
        cutEnd.animationDidStop?(CAAnimation(), finished: true)
        XCTAssertEqual(stopped, 1)
    }

    func testAMirroredIconKeepsItsOrientationWhileItsKeyframesPlay() throws {
        let right = "flipsForRightToLeft()", left = "scale(x: -1, y: 1)", down = "scale(x: 1, y: -1)"
        for (mirror, track, x, y, turn) in [
            (right, "scale: [1, 1.5, 1]", -1.5, 1.5, 0), (right, "scaleX: [1, 1.5, 1]", -1.5, 1, 0), (right, "scaleY: [1, 1.5, 1]", -1, 1.5, 0), (right, "rotation: [0, 30, 0]", -1, 1, 30),
            (left, "scale: [1, 1.5, 1]", -1.5, 1.5, 0), (left, "scaleX: [-1, -1.5, -1]", -1.5, 1, 0), (left, "scaleY: [1, 1.5, 1]", -1, 1.5, 0), (left, "rotation: [0, 30, 0]", -1, 1, 30),
            (down, "scale: [1, 1.5, 1]", 1.5, -1.5, 0), (down, "scaleX: [1, 1.5, 1]", 1.5, -1, 0), (down, "scaleY: [-1, -1.5, -1]", 1, -1.5, 0), (down, "rotation: [0, 30, 0]", 1, -1, 30),
            (left + "." + right, "scale: [1, 1.5, 1]", 1.5, 1.5, 0),
        ] as [(String, String, CGFloat, CGFloat, CGFloat)] {
            let view = try loomView("""
            Rect().\(mirror).frame(width: 40, height: 20).keyframes(\(track), duration: 1).id("icon")
            """, width: 80, height: 40, trust: .app)
            view.userInterfaceLayoutDirection = .rightToLeft
            view.updateNow()
            let icon = try XCTUnwrap(view.element(id: "icon")?.renderObject as? CALayer), name = "\(mirror) \(track)"
            let frames = try XCTUnwrap(icon.animation(forKey: "loom.kf." + track.prefix { $0 != ":" }) as? CAKeyframeAnimation)
            let shown = CALayer(), pose = CATransform3DRotate(CATransform3DMakeScale(x, y, 1), turn * .pi / 180, 0, 0, 1)
            shown.transform = icon.transform
            shown.setValue(frames.values?[1], forKeyPath: try XCTUnwrap(frames.keyPath))
            XCTAssertEqual(shown.transform.m11, pose.m11, accuracy: 1e-6, name)
            XCTAssertEqual(shown.transform.m12, pose.m12, accuracy: 1e-6, name)
            XCTAssertEqual(shown.transform.m21, pose.m21, accuracy: 1e-6, name)
            XCTAssertEqual(shown.transform.m22, pose.m22, accuracy: 1e-6, name)
        }
    }
}
