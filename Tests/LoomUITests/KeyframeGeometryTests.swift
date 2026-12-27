import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private struct ReferenceFlight {
    let transform: CATransform3D
    let center: CGPoint
    let alpha: CGFloat
    let maskEdge: CGFloat?

    static func smooth(_ value: CGFloat) -> CGFloat {
        let value = max(0, min(1, value))
        return value * value * (3 - 2 * value)
    }

    static func frame(progress: CGFloat, dismissing: Bool, source: CGRect, card: CGRect) -> ReferenceFlight {
        let p = max(0, min(1, progress))
        if p == 1 { return ReferenceFlight(transform: CATransform3DIdentity, center: CGPoint(x: card.midX, y: card.midY), alpha: 1, maskEdge: nil) }
        let impact: CGFloat = dismissing ? 1 : 0.5
        let tail = 1 - smooth((p - 0.88) / 0.12)
        func flight(_ time: CGFloat, start: CGFloat, arrival: CGFloat, hold: CGFloat = 0) -> CGFloat {
            let arrival = dismissing ? 0 : arrival
            let hold = hold * impact
            if time < impact {
                let t = max(0, time - hold) / (impact - hold)
                return (t * t * t - 2 * t * t + t) * start + (-2 * t * t * t + 3 * t * t) + (t * t * t - t * t) * arrival
            }
            let elapsed = time - impact
            return 1 + arrival / ((impact - hold) * 14) * exp(-6 * elapsed) * sin(14 * elapsed) * tail
        }
        let halfWidth = card.width * 0.5
        let halfHeight = card.height * 0.5
        let corners = [CGPoint(x: -halfWidth, y: -halfHeight), CGPoint(x: halfWidth, y: -halfHeight), CGPoint(x: halfWidth, y: halfHeight), CGPoint(x: -halfWidth, y: halfHeight)]
        let camera = max(280, card.width * 1.2)
        func pose(pitch: CGFloat, yaw: CGFloat, roll: CGFloat, scale: CGFloat) -> CATransform3D {
            var transform = CATransform3DIdentity
            transform.m34 = -tail / camera
            transform = CATransform3DRotate(transform, pitch, 1, 0, 0)
            transform = CATransform3DRotate(transform, yaw, 0, 1, 0)
            transform = CATransform3DRotate(transform, roll, 0, 0, 1)
            return CATransform3DScale(transform, scale, scale, 1)
        }
        func project(_ transform: CATransform3D) -> [CGPoint] {
            corners.map { point in
                let w = max(0.001, point.x * transform.m14 + point.y * transform.m24 + transform.m44)
                return CGPoint(x: (point.x * transform.m11 + point.y * transform.m21) / w, y: (point.x * transform.m12 + point.y * transform.m22) / w)
            }
        }
        let slotPitch: CGFloat = 50 * .pi / 180
        let slotScale = min(1, source.width / max(1, card.height))
        let slotReach = project(pose(pitch: slotPitch, yaw: 0, roll: -.pi / 2, scale: slotScale)).map { abs($0.x) }.max() ?? halfHeight
        let startScale = slotScale * min(1, source.width * 0.45 / max(1, slotReach))
        let slotLine = source.midY
        let sidewaysHold: CGFloat = card.minY < slotLine && !dismissing ? 0.6 : 0.45
        func cardPose(_ time: CGFloat) -> (transform: CATransform3D, travel: CGFloat, sideTravel: CGFloat, velocity: CGFloat) {
            let travel = flight(time, start: 1.2, arrival: 0.16, hold: 0.1)
            let twist = smooth((time / impact - sidewaysHold + 0.05) / 0.3)
            let velocity = (flight(time + 0.004, start: 1.2, arrival: 0.16, hold: 0.1) - flight(time - 0.004, start: 1.2, arrival: 0.16, hold: 0.1)) / 0.008 * impact / 1.5 * twist
            return (pose(pitch: slotPitch * (1 - flight(time, start: 0, arrival: 0.16, hold: 0.38)), yaw: velocity * 9 * .pi / 180,
                         roll: -(1 - flight(time, start: 0, arrival: 0.18, hold: 0.4)) * .pi / 2,
                         scale: startScale + (1 - startScale) * flight(time, start: 0, arrival: 0.13, hold: 0.4)),
                    travel, flight(time, start: 0, arrival: 0.16, hold: sidewaysHold), velocity)
        }
        func baseCenterY(_ projected: [CGPoint], travel: CGFloat) -> CGFloat {
            let start = slotLine - (projected.map { $0.y }.max() ?? halfHeight)
            return start + (card.midY - start) * travel
        }
        let peak: CGFloat = dismissing ? 0.42 : 0.6 * impact
        let peakPose = cardPose(peak)
        let peakProjected = project(peakPose.transform)
        let clearance = max(0, slotLine + 4 - (baseCenterY(peakProjected, travel: peakPose.travel) + (peakProjected.map { $0.y }.min() ?? -halfHeight)))
        let current = cardPose(p)
        let peakTravel = max(0.001, peakPose.travel)
        let dip: CGFloat
        if p < peak {
            dip = current.travel / peakTravel
        } else {
            let fallSpan = dismissing ? 1 - peak : 0.8 * impact
            let peakSlope = (cardPose(peak + 0.004).travel - cardPose(peak - 0.004).travel) / 0.008 / peakTravel
            let t = min(1, (p - peak) / fallSpan)
            dip = (2 * t * t * t - 3 * t * t + 1) + (t * t * t - 2 * t * t + t) * peakSlope * fallSpan
        }
        let center = CGPoint(x: source.midX + (card.midX - source.midX) * current.sideTravel + card.width * 0.055 * current.velocity,
                             y: baseCenterY(project(current.transform), travel: current.travel) + clearance * dip)
        let clipped = p < (clearance > 0 ? peak : (dismissing ? 0.75 : impact))
        return ReferenceFlight(transform: current.transform, center: center, alpha: smooth(p / 0.045), maskEdge: clipped ? halfHeight + slotLine - center.y : nil)
    }
}

final class KeyframeGeometryTests: LoomUITestCase {
    static let flight = try! fixture("keyframe-card-flight")

    private func makeView(_ source: String, native: Bool = false) throws -> LoomView {
        let view = try loomView(source, width: 400, height: 400, trust: .app)
        if native { view.media = { _, _ in EmptyControl(followsMotion: true) } }
        return shown(view)
    }

    private func numbers(_ v: Value?) -> [CGFloat] { (v?.asList ?? []).map { CGFloat($0.asDouble ?? .nan) } }

    func testMatrixAndMaskRectFramesParseAndBadFramesAreDropped() {
        let k = LoomKeyframes.parse(.record([
            "matrix": .list([.list((0..<16).map { .double($0 % 5 == 0 ? 1 : 0) }), .list([1, 0, 0, 1, 5, 0].map { .double($0) }), .list([.double(1)])]),
            "maskRect": .list([.list([0, 0, 10, 10].map { .double($0) }), .list([0, 5, 10, 10].map { .double($0) })]),
            "duration": .double(1),
        ]))
        XCTAssertEqual(k?.lists["matrix"]?.count, 2)
        XCTAssertEqual(k?.lists["maskRect"]?.count, 2)
    }

    func testMatrixKeyframesRunOnTheLayerWithTheirOffsetFoldedAfterTheProjection() throws {
        let view = try makeView("""
        state go = false
        Rect().fill(.accent).frame(width: 100, height: 60)
            .keyframes(matrix: go ? [[1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -0.002, 0, 0, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [], x: go ? [20, 0] : [], y: go ? [10, 0] : [], duration: 0.5).id("card")
        """)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let layer = try XCTUnwrap(view.element(id: "card")?.renderObject as? CALayer)
        let a = try XCTUnwrap(layer.animation(forKey: LoomKeyframeGeometry.matrixKey) as? CAKeyframeAnimation)
        XCTAssertEqual(a.keyPath, "transform")
        let first = try XCTUnwrap((a.values?.first as? NSValue)?.caTransform3DValue)
        XCTAssertEqual(first.m34, -0.002, accuracy: 1e-9)
        XCTAssertEqual(first.m41, 20, accuracy: 1e-9)
        XCTAssertEqual(first.m42, 10, accuracy: 1e-9)
        XCTAssertNil(layer.animation(forKey: "loom.kf.x"))
        XCTAssertNil(layer.animation(forKey: "loom.kf.y"))
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(layer.animation(forKey: LoomKeyframeGeometry.matrixKey))
    }

    func testMaskRectClipsWhatTheViewShowsAfterItsMatrix() throws {
        let view = try makeView("""
        state go = false
        ZStack {
        Rect().fill(.accent).frame(width: 100, height: 60)
            .keyframes(matrix: go ? [[1, 0, 0, 0, 0, 0.7071, 0.7071, -0.0014, 0, -0.7071, 0.7071, 0, 0, 0, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [],
                       maskRect: go ? [[-1000, 30, 2000, 1000], [-1000, -1000, 2000, 2000]] : [], duration: 0.5).id("card")
        }.frame(width: 400, height: 400)
        """)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let layer = try XCTUnwrap(view.element(id: "card")?.renderObject as? CALayer)
        XCTAssertEqual(layer.bounds.size, CGSize(width: 100, height: 60))
        let mask = try XCTUnwrap(LoomKeyframeGeometry.mask(of: layer))
        let a = try XCTUnwrap(mask.animation(forKey: LoomKeyframeGeometry.maskKey) as? CAKeyframeAnimation)
        let firstPath = try XCTUnwrap(a.values?.first.map { $0 as! CGPath })
        let lastPath = try XCTUnwrap(a.values?.last.map { $0 as! CGPath })
        XCTAssertEqual(lastPath.boundingBoxOfPath.minY, -100, accuracy: 0.01)
        let t = CATransform3D(m11: 1, m12: 0, m13: 0, m14: 0, m21: 0, m22: 0.7071, m23: 0.7071, m24: -0.0014, m31: 0, m32: -0.7071, m33: 0.7071, m34: 0, m41: 0, m42: 0, m43: 0, m44: 1)
        var points: [CGPoint] = []
        firstPath.applyWithBlock { element in points.append(element.pointee.points[0]) }
        let shown = points.map { q -> CGPoint in
            let x = q.x - 50, y = q.y - 30
            let w = x * t.m14 + y * t.m24 + t.m44
            return CGPoint(x: 50 + (x * t.m11 + y * t.m21) / w, y: 30 + (x * t.m12 + y * t.m22) / w)
        }
        XCTAssertTrue(shown.allSatisfy { $0.y >= 30 - 1e-6 }, "\(shown)")
        XCTAssertTrue(shown.contains { abs($0.y - 30) < 1e-6 })
        XCTAssertTrue(shown.contains { $0.y > 40 })
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(LoomKeyframeGeometry.mask(of: layer))
    }

    func testMatrixAndMaskKeyframesOnAMediaReachItsHostedView() throws {
        let view = try makeView("""
        state go = false
        VStack {
            Media("card").frame(width: 100, height: 60)
                .keyframes(matrix: go ? [[0.8, 0, 0, 0, 0, 0.6, 0.8, -0.002, 0, -0.8, 0.6, 0, 15, 25, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [],
                           maskRect: go ? [[-1000, 30, 2000, 1000], [-1000, -1000, 2000, 2000]] : [], duration: 0.5).id("card")
        }.frame(width: 400, height: 400)
        """, native: true)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "card"))
        let source = try XCTUnwrap(element.renderObject as? CALayer)
        let native = try XCTUnwrap(view.nativeView(for: element))
        let layer = try XCTUnwrap(native.layer)
        let mirror = try XCTUnwrap((layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CAKeyframeAnimation }.first { $0.keyPath == "transform" })
        XCTAssertTrue(mirror.isAdditive)
        let sourceAnimation = try XCTUnwrap(source.animation(forKey: LoomKeyframeGeometry.matrixKey) as? CAKeyframeAnimation)
        let root = try XCTUnwrap(view.layer)
        for (index, value) in (mirror.values ?? []).enumerated() {
            let mirrored = try XCTUnwrap((value as? NSValue)?.caTransform3DValue)
            let drawn = try XCTUnwrap((sourceAnimation.values?[index] as? NSValue)?.caTransform3DValue)
            LoomLayerTransaction.begin(animated: false)
            let savedNative = layer.transform, savedSource = source.transform
            layer.transform = mirrored
            source.transform = drawn
            for corner in [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0), CGPoint(x: 0, y: 60), CGPoint(x: 100, y: 60)] {
                let fromNative = root.convert(native.isFlipped == view.isFlipped ? corner : CGPoint(x: corner.x, y: 60 - corner.y), from: layer)
                let fromSource = root.convert(CGPoint(x: source.bounds.minX + corner.x, y: source.bounds.minY + corner.y), from: source)
                XCTAssertEqual(fromNative.x, fromSource.x, accuracy: 0.01)
                XCTAssertEqual(fromNative.y, fromSource.y, accuracy: 0.01)
            }
            layer.transform = savedNative
            source.transform = savedSource
            LoomLayerTransaction.commit()
        }
        let mask = try XCTUnwrap(LoomKeyframeGeometry.mask(of: layer))
        let sourceMask = try XCTUnwrap(LoomKeyframeGeometry.mask(of: source))
        XCTAssertNotNil(mask.animation(forKey: LoomKeyframeGeometry.maskKey))
        let flip = native.isFlipped != view.isFlipped
        let expected = try XCTUnwrap(sourceMask.path).boundingBoxOfPath
        let got = try XCTUnwrap(mask.path).boundingBoxOfPath
        XCTAssertEqual(got.minY, flip ? 60 - expected.maxY : expected.minY, accuracy: 0.01)
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(LoomKeyframeGeometry.mask(of: layer))
    }

    func testTheDocumentFlightMatchesTheWalletPeerCardFlight() throws {
        let source = CGRect(x: 40, y: 330, width: 120, height: 36)
        let card = CGRect(x: 0, y: 0, width: 340, height: 200)
        for dismissing in [false, true] {
            let view = try makeView(Self.flight + """

            state frames = []
            on fly() { frames = wFlightFrames(\(dismissing ? 1 : 0), \(dismissing ? 0 : 1), \(dismissing), [\(source.minX), \(source.minY), \(source.width), \(source.height)], [0, 0, \(card.width), \(card.height)]) }
            Rect().frame(width: 10, height: 10)
            """)
            XCTAssertTrue(view.runtime.handle("fly", []))
            let frames = try XCTUnwrap(view.runtime.value(of: "frames")?.asList)
            XCTAssertEqual(frames.count, 121)
            for (index, frame) in frames.enumerated() {
                let p = CGFloat(dismissing ? 120 - index : index) / 120
                let reference = ReferenceFlight.frame(progress: p, dismissing: dismissing, source: source, card: card)
                guard case let .record(fields) = frame else { return XCTFail("frame \(index) is \(frame)") }
                let m = numbers(fields["matrix"])
                XCTAssertEqual(m.count, 16)
                let expected = CATransform3DConcat(reference.transform, CATransform3DMakeTranslation(reference.center.x - card.midX, reference.center.y - card.midY, 0))
                let got = try XCTUnwrap(LoomSurfaceValues.matrix(fields["matrix"]!))
                for corner in [CGPoint(x: -170, y: -100), CGPoint(x: 170, y: -100), CGPoint(x: 170, y: 100), CGPoint(x: -170, y: 100)] {
                    func project(_ t: CATransform3D) -> CGPoint {
                        let w = corner.x * t.m14 + corner.y * t.m24 + t.m44
                        return CGPoint(x: (corner.x * t.m11 + corner.y * t.m21 + t.m41) / w, y: (corner.x * t.m12 + corner.y * t.m22 + t.m42) / w)
                    }
                    let a = project(got), b = project(expected)
                    XCTAssertEqual(a.x, b.x, accuracy: 0.2, "p \(p) dismissing \(dismissing)")
                    XCTAssertEqual(a.y, b.y, accuracy: 0.2, "p \(p) dismissing \(dismissing)")
                }
                XCTAssertEqual(CGFloat(fields["alpha"]?.asDouble ?? -1), reference.alpha, accuracy: 0.002)
                let mask = numbers(fields["mask"])
                if let edge = reference.maskEdge {
                    XCTAssertEqual(mask[1], edge + reference.center.y - card.midY, accuracy: 0.2, "p \(p)")
                } else {
                    XCTAssertEqual(mask[1], -10000)
                }
            }
        }
    }
}
