#if DEBUG || os(Linux) || os(Windows)
import Foundation
import LoomGeometry
import XCTest
@testable import LoomUI

final class GPUIAnimationTrackTests: XCTestCase {
    private typealias Tracks = GPUILayerTracks

    func testTransformUsesTheModelForAMissingEndpoint() throws {
        var model = LoomTransform3D.identity
        model.m11 = 2
        model.m22 = 4
        model.m41 = -6
        model.m42 = 8
        var sample = GPUIAnimated(position: .zero, bounds: .zero, opacity: 1, cornerRadius: 0, transform: model)
        XCTAssertEqual(sample.matrix, model)
        let timing = try XCTUnwrap(Tracks.Timing(begin: 0, duration: 1))
        let track = Tracks.Track(target: .transform, timing: timing, curve: .ease(.init(), from: SIMD4(1, 2, 0, 4), to: nil), isAdditive: false)
        let tracks = try XCTUnwrap(Tracks([track], transform: model))
        XCTAssertTrue(tracks.apply(at: 0.5, to: &sample))
        XCTAssertTrue(sample.movesTransform)
        XCTAssertEqual(GPUIAnimated.parts(sample.matrix), SIMD4(1.5, 3, -3, 6))

        var perspective = model
        perspective.m34 = 0.01
        XCTAssertNil(Tracks([track], transform: perspective))
        var singleAxis = track
        singleAxis.target = .scaleX
        XCTAssertNil(Tracks([singleAxis], transform: model))
        singleAxis.curve = .ease(.init(), from: .init(repeating: 1), to: .init(repeating: 3))
        XCTAssertTrue(try XCTUnwrap(Tracks([singleAxis], transform: model)).apply(at: 0.5, to: &sample))
        XCTAssertEqual(GPUIAnimated.parts(sample.matrix)?.x, 2)
        singleAxis.isAdditive = true
        XCTAssertNil(Tracks([singleAxis], transform: model))
        singleAxis.isAdditive = false
        XCTAssertNotNil(Tracks([singleAxis]))
        XCTAssertNotNil(Tracks([singleAxis], transform: .identity))
    }

    func testRotationCombinesOnlyWithUniformScale() throws {
        let timing = try XCTUnwrap(Tracks.Timing(begin: 0, duration: 1))
        let rotation = Tracks.Track(target: .rotation, timing: timing, curve: .ease(.init(), from: .zero, to: .init(repeating: .pi)), isAdditive: false)
        var scale = Tracks.Track(target: .scale, timing: timing, curve: .ease(.init(), from: nil, to: .init(repeating: 3)), isAdditive: false)
        let tracks = try XCTUnwrap(Tracks([rotation, scale]))
        var sample = GPUIAnimated(position: .zero, bounds: .zero, opacity: 1, cornerRadius: 0)
        XCTAssertTrue(tracks.apply(at: 0.5, to: &sample))
        XCTAssertEqual(sample.matrix.m11, 0, accuracy: 1e-12)
        XCTAssertEqual(sample.matrix.m12, 2, accuracy: 1e-12)
        XCTAssertEqual(sample.matrix.m21, -2, accuracy: 1e-12)
        XCTAssertEqual(sample.matrix.m22, 0, accuracy: 1e-12)
        scale.target = .scaleX
        XCTAssertNil(Tracks([rotation, scale]))
        XCTAssertNil(Tracks.Target("shadowRadius"))
        XCTAssertEqual(Tracks.Target("backgroundColor"), .background)
        XCTAssertEqual(Tracks.Target("filters.blur.inputRadius"), .unseen)
    }

    func testGroupSuppliesTheDurationAndEasesTheChildClock() throws {
        let group = try XCTUnwrap(Tracks.Timing(begin: 5, duration: 2, fillsBefore: true))
        let child = try XCTUnwrap(Tracks.Timing(begin: 0, duration: 0, inherited: group.duration))
        let ease = Tracks.Ease(x1: 1.0 / 3, y1: 0, x2: 2.0 / 3, y2: 0)
        let track = Tracks.Track(target: .positionX, timing: child, group: group, groupEase: ease,
                                 curve: .ease(.init(), from: .zero, to: .init(repeating: 16)), isAdditive: true)
        var sample = GPUIAnimated(position: CGPoint(x: 8, y: 1), bounds: .zero, opacity: 1, cornerRadius: 0)
        XCTAssertTrue(track.apply(4, to: &sample))
        XCTAssertEqual(sample.position.x, 8)
        XCTAssertTrue(track.apply(6, to: &sample))
        XCTAssertEqual(sample.position, CGPoint(x: 10, y: 1))
        XCTAssertFalse(track.apply(7, to: &sample))
        XCTAssertEqual(Tracks.Timing(begin: 0, duration: 0)?.duration, 0.25)
        XCTAssertNil(Tracks.Timing(begin: 0, duration: 0, inherited: 0))
        XCTAssertNil(Tracks.Timing(begin: 0, speed: 0, duration: 1))
        XCTAssertNil(Tracks.Timing(begin: 0, duration: 1, repeatDuration: 2))
    }

    func testFractionalRepeatsHoldTheLastReversedSample() throws {
        let timing = try XCTUnwrap(Tracks.Timing(begin: 3, speed: 2, offset: 0.25, duration: 1, repeatCount: 1.75,
                                                 reverses: true, fillsAfter: true, ends: false))
        let track = Tracks.Track(target: .opacity, timing: timing, curve: .ease(.init(), from: .zero, to: .init(repeating: 1)), isAdditive: false)
        for (time, expected) in [(2.0, 0.6), (3.5, 0.75), (4.0, 0.25), (4.625, 0.5), (10.0, 0.5)] {
            var sample = GPUIAnimated(position: .zero, bounds: .zero, opacity: 0.6, cornerRadius: 0)
            XCTAssertTrue(track.apply(time, to: &sample))
            XCTAssertEqual(sample.opacity, expected)
        }
    }

    func testKeyframesRespectDiscreteSlotsAndRepeatedTimes() throws {
        let timing = try XCTUnwrap(Tracks.Timing(begin: 0, duration: 1, fillsAfter: true, ends: false))
        let values = [0.0, 4, 8, 24].map { SIMD4<Double>(repeating: $0) }
        func radius(_ time: Double, discrete: Bool, times: [Double]? = nil) throws -> Double {
            let keys = try XCTUnwrap(Tracks.keyTimes(times, count: values.count, discrete: discrete))
            let curve = Tracks.Curve.keys(.init(), times: keys, values: values, eases: [], isDiscrete: discrete)
            let track = Tracks.Track(target: .cornerRadius, timing: timing, curve: curve, isAdditive: false)
            var sample = GPUIAnimated(position: .zero, bounds: .zero, opacity: 1, cornerRadius: 0)
            XCTAssertTrue(track.apply(time, to: &sample))
            return sample.cornerRadius
        }
        XCTAssertEqual(try radius(0.25, discrete: true), 4)
        XCTAssertEqual(try radius(1, discrete: true), 24)
        XCTAssertEqual(try radius(0.5, discrete: true, times: [0, 0.5, 0.8, 1]), 4)
        XCTAssertEqual(try radius(0.75, discrete: false, times: [0, 0.5, 0.5, 1]), 16)
        XCTAssertNil(Tracks.keyTimes(nil, count: 1, discrete: false))
        XCTAssertNil(Tracks.keyTimes([0, 1], count: 3, discrete: true))
        XCTAssertNil(Tracks.keyTimes([0.1, 1], count: 2, discrete: false))
        XCTAssertNil(Tracks.keyTimes([0, 0.6, 0.4], count: 3, discrete: false))
    }

    func testSpringSupportsUnderdampedAndCriticalMotion() throws {
        let bounce = try XCTUnwrap(Tracks.Spring(mass: 1, stiffness: 4, damping: 0, velocity: 0))
        XCTAssertEqual(bounce(.pi / 4), 1, accuracy: 1e-12)
        let critical = try XCTUnwrap(Tracks.Spring(mass: 1, stiffness: 4, damping: 4, velocity: 1))
        XCTAssertEqual(critical(0.5), 1 - 1.5 * exp(-1.0), accuracy: 1e-12)
        let heavy = try XCTUnwrap(Tracks.Spring(mass: 1, stiffness: 4, damping: 50, velocity: 1))
        XCTAssertEqual(heavy(0.5), critical(0.5))
        XCTAssertNil(Tracks.Spring(mass: 0, stiffness: 4, damping: 1, velocity: 0))
    }

    func testTargetsReadNumbersOrOneBoxedShape() {
        let boxes: [Tracks.Target: Tracks.Target.Box] = [.position: .point, .boundsOrigin: .point, .boundsSize: .size, .translation: .size,
                                                         .bounds: .rect, .transform: .transform]
        let targets: [Tracks.Target] = [.position, .positionX, .positionY, .bounds, .boundsOrigin, .boundsX, .boundsY, .boundsSize, .width,
                                        .height, .opacity, .cornerRadius, .transform, .scale, .scaleX, .scaleY, .rotation, .translation,
                                        .translationX, .translationY, .unseen]
        for target in targets {
            XCTAssertEqual(target.box, boxes[target])
            XCTAssertEqual(target.readsNumber, boxes[target] == nil)
        }
    }

    func testTurnedMatricesKeepTheirPartsAndTakeTheShorterWay() throws {
        var model = GPUIAnimated(position: .zero, bounds: .zero, opacity: 1, cornerRadius: 0)
        model.scale = SIMD2(0.5, 2)
        model.translation = SIMD2(10, -4)
        model.rotation = 3
        let turned = try XCTUnwrap(GPUIAnimated.turnedParts(model.matrix))
        XCTAssertEqual(turned.angle, 3, accuracy: 1e-12)
        for (part, expected) in zip([turned.parts.x, turned.parts.y, turned.parts.z, turned.parts.w], [0.5, 2, 10, -4]) { XCTAssertEqual(part, expected, accuracy: 1e-12) }
        let again = GPUIAnimated(position: .zero, bounds: .zero, opacity: 1, cornerRadius: 0, transform: model.matrix)
        XCTAssertEqual(again.rotation, 3, accuracy: 1e-12)
        XCTAssertEqual(again.scale.y, 2, accuracy: 1e-12)
        var flipped = LoomTransform3D.identity
        flipped.m11 = -1
        XCTAssertNil(GPUIAnimated.turnedParts(flipped))
        var skewed = LoomTransform3D.identity
        skewed.m21 = 0.4
        XCTAssertNil(GPUIAnimated.turnedParts(skewed))
        var flat = LoomTransform3D.identity
        flat.m11 = 0
        XCTAssertNil(GPUIAnimated.turnedParts(flat))
        let turns = try XCTUnwrap(GPUIAnimated.shortestTurns([3, -3, -2]))
        for (turn, expected) in zip(turns, [3, 2 * Double.pi - 3, 2 * Double.pi - 2]) { XCTAssertEqual(turn, expected, accuracy: 1e-12) }
        XCTAssertEqual(GPUIAnimated.shortestTurns([0, .pi, 0]), [0, -.pi, 0])
        XCTAssertEqual(GPUIAnimated.shortestTurns([.pi / 2, -.pi / 2]), [.pi / 2, -.pi / 2])
        XCTAssertNil(GPUIAnimated.shortestTurns([-1, .pi - 1 - 1e-9]))
    }

    private func look(_ target: Tracks.Target, _ from: SIMD4<Double>, _ to: SIMD4<Double>) throws -> Tracks.Track {
        Tracks.Track(target: target, timing: try XCTUnwrap(Tracks.Timing(begin: 1, duration: 1)), curve: .ease(.init(), from: from, to: to), isAdditive: false)
    }

    func testLooksAreSampledApartFromTheGeometry() throws {
        let first = NSObject(), second = NSObject()
        let tracks = try XCTUnwrap(Tracks([
            look(.background, SIMD4(0, 0, 0, 1), SIMD4(1, 0.5, 0, 1)), look(.shadowOpacity, .zero, .init(repeating: 0.8)),
            look(.shadowBox, SIMD4(0, 0, 10, 10), SIMD4(-4, 0, 30, 20)), look(.shadowCorner, .init(repeating: 2), SIMD4(6, 6, 8, 2)),
            look(.picture, .init(repeating: 0), .init(repeating: 1)), look(.opacity, .zero, .init(repeating: 1)),
        ], pictures: [first, second]))
        XCTAssertTrue(tracks.changesLook)
        var shown = GPUIAnimatedLook()
        XCTAssertTrue(tracks.apply(at: 0.5, to: &shown))
        XCTAssertEqual(shown, GPUIAnimatedLook())
        XCTAssertNil(tracks.picture(shown))
        XCTAssertTrue(tracks.apply(at: 1.25, to: &shown))
        XCTAssertEqual(shown, GPUIAnimatedLook(background: SIMD4(0.25, 0.125, 0, 1), shadowOpacity: 0.2, shadowBox: SIMD4(-1, 0, 15, 12.5), shadowCorner: SIMD4(3, 3, 3.5, 2), picture: 0))
        XCTAssertTrue(tracks.picture(shown) === first)
        XCTAssertTrue(tracks.apply(at: 1.5, to: &shown))
        XCTAssertTrue(tracks.picture(shown) === second)
        XCTAssertFalse(tracks.apply(at: 2, to: &shown))
        var sample = GPUIAnimated(position: CGPoint(x: 3, y: 4), bounds: CGRect(x: 0, y: 0, width: 5, height: 6), opacity: 1, cornerRadius: 7)
        XCTAssertTrue(tracks.apply(at: 1.25, to: &sample))
        XCTAssertEqual(sample.opacity, 0.25)
        XCTAssertEqual(sample.cornerRadius, 7)
        XCTAssertFalse(try XCTUnwrap(Tracks([look(.opacity, .zero, .zero)])).changesLook)
    }

    func testAnOutlineIsMixedPointByPoint() throws {
        func line(_ x: CGFloat, _ y: CGFloat) -> GPUIOutline {
            GPUIOutline([.init(verb: .move, first: CGPoint(x: x, y: 0)), .init(verb: .cubic, first: CGPoint(x: x, y: y), second: CGPoint(x: 8, y: y), third: CGPoint(x: 8, y: 2)), .init(verb: .close)])
        }
        let first = line(0, 4), second = line(2, 12), third = line(4, 0)
        XCTAssertEqual(first.box, CGRect(x: 0, y: 0, width: 8, height: 4))
        XCTAssertTrue(first.matches(second))
        XCTAssertFalse(first.matches(GPUIOutline([.init(verb: .move)])))
        XCTAssertTrue(GPUIOutline([]).box.isNull)
        let times = try XCTUnwrap(Tracks.keyTimes(nil, count: 3, discrete: false)), timing = try XCTUnwrap(Tracks.Timing(begin: 0, duration: 1))
        let curve = Tracks.Curve.keys(.init(), times: times, values: (0 ..< 3).map { SIMD4(repeating: Double($0)) }, eases: [], isDiscrete: false)
        let tracks = try XCTUnwrap(Tracks([.init(target: .outline, timing: timing, curve: curve, isAdditive: false)], outlines: [first, second, third]))
        for (time, x, y) in [(0, 0.0, 4.0), (0.25, 1, 8), (0.5, 2, 12), (0.75, 3, 6)] {
            var look = GPUIAnimatedLook()
            XCTAssertTrue(tracks.apply(at: time, to: &look))
            XCTAssertEqual(tracks.outline(look)?.commands, line(CGFloat(x), CGFloat(y)).commands)
        }
        XCTAssertNil(tracks.outline(GPUIAnimatedLook()))
    }

    func testReachCoversEveryPlaceAnAnimationPasses() throws {
        let place = try look(.position, SIMD4(4, 8, 0, 0), SIMD4(-2, 10, 0, 0)), size = try look(.scale, .init(repeating: 0.5), .init(repeating: -1.5))
        let color = try look(.background, .zero, .zero), turn = try look(.rotation, .zero, .init(repeating: 1))
        XCTAssertEqual(Tracks([place, size, color])?.reach, .bounded(scale: 1.5, positions: CGRect(x: -2, y: 8, width: 6, height: 2)))
        XCTAssertEqual(Tracks([turn])?.reach, .bounded(scale: 1, positions: nil))
        XCTAssertEqual(Tracks([color, try look(.unseen, .zero, .zero)])?.reach, .bounded(scale: nil, positions: nil))
        for target in [Tracks.Target.bounds, .shadowBox, .shadowOpacity, .outline, .picture, .transform] { XCTAssertEqual(Tracks([try look(target, .zero, .zero)])?.reach, .anywhere) }
        var bouncing = place
        bouncing.curve = .spring(try XCTUnwrap(Tracks.Spring(mass: 1, stiffness: 9, damping: 1, velocity: 0)), from: .zero, to: .zero)
        XCTAssertEqual(Tracks([bouncing])?.reach, .anywhere)
        var overshooting = size
        overshooting.curve = .ease(.init(x1: 0.3, y1: -0.5, x2: 0.6, y2: 1), from: .zero, to: .zero)
        XCTAssertEqual(Tracks([overshooting])?.reach, .anywhere)
        var open = place
        open.curve = .ease(.init(), from: .zero, to: nil)
        XCTAssertEqual(Tracks([open])?.reach, .anywhere)
        var added = place
        added.isAdditive = true
        XCTAssertEqual(Tracks([added])?.reach, .anywhere)
    }
}
#endif
