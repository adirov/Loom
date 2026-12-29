import Foundation
@testable import LoomCore
import XCTest

final class MotionModelTests: XCTestCase {
    private let far = Double.greatestFiniteMagnitude

    private func swipe(_ translation: Double) -> LoomSwipeMotion {
        var motion = LoomSwipeMotion()
        motion.configure(LoomSwipeParameters(width: 400, buttonWidth: 40, spacing: 8, edgeInset: 8, count: 2))
        motion.begin()
        motion.change(translation: translation, velocity: 0, distanceFromCommitEdge: far)
        return motion
    }

    private func settle(_ motion: inout LoomSwipeMotion) {
        for _ in 0 ..< 1200 where !motion.isAtRest { motion.advance(by: 1.0 / 120) }
    }

    func testOnlyAMoveWithoutAnyHeightIsSideways() {
        XCTAssertTrue(LoomSwipeStart.isSideways(dx: 3, dy: 0))
        XCTAssertTrue(LoomSwipeStart.isSideways(dx: -0.5, dy: 0))
        XCTAssertFalse(LoomSwipeStart.isSideways(dx: 3, dy: 0.1))
        XCTAssertFalse(LoomSwipeStart.isSideways(dx: 0, dy: 0))
    }

    func testASpringComesToRestAtItsTargetAndIgnoresTimeThatDoesNotPass() {
        var motion = swipe(0)
        motion.settle(to: 80, velocity: 0, animated: true)
        for seconds in [0, -1, Double.nan, .infinity] {
            motion.advance(by: seconds)
            XCTAssertEqual([motion.body.value, motion.body.velocity], [0, 0])
        }
        for _ in 0 ..< 240 { motion.advance(by: 1.0 / 120) }
        XCTAssertTrue(motion.isAtRest)
        XCTAssertEqual([motion.body.value, motion.body.velocity], [80, 0])
    }

    func testACaughtRowGoesOnFromThePlaceWhereItIs() {
        var motion = swipe(104)
        motion.end(translation: 104, velocity: 0, cancelled: false)
        settle(&motion)
        motion.settle(to: 0, velocity: 0, animated: true)
        for _ in 0 ..< 6 { motion.advance(by: 1.0 / 120) }
        let caught = motion.body.value
        XCTAssertTrue(caught > 1 && caught < 104)
        motion.begin()
        motion.change(translation: 0, velocity: 0, distanceFromCommitEdge: far)
        XCTAssertEqual(motion.body.value, caught)
        motion.change(translation: 10, velocity: 0, distanceFromCommitEdge: far)
        XCTAssertEqual(motion.body.value, caught + 10, accuracy: 1e-9)
        XCTAssertEqual(motion.body.target, 10, accuracy: 1e-9)
    }

    func testASwipeThatReachesTheEdgeOfTheWindowCommitsEarlier() {
        var motion = swipe(0)
        let limit = motion.parameters.confirmationDistance
        for (share, edge, armed) in [(0.7, 51.0, false), (0.6, 10, false), (0.7, 49, true)] {
            motion.change(translation: limit * share, velocity: 0, distanceFromCommitEdge: edge)
            XCTAssertEqual(motion.isArmed, armed, "\(share) \(edge)")
        }
        XCTAssertTrue(motion.end(translation: limit * 0.7, velocity: 0, cancelled: false))
    }

    func testReducedMotionPutsEveryPartAtItsTarget() {
        var motion = swipe(0)
        motion.change(translation: motion.parameters.confirmationDistance + 50, velocity: 0, distanceFromCommitEdge: far, reduceMotion: true)
        XCTAssertTrue(motion.isArmed && motion.isAtRest)
        XCTAssertEqual(motion.expansion.value, 1)
        XCTAssertEqual(motion.opacities[1].value, 0)
    }

    func testOnlySpeedTowardTheTargetGoesOverToTheSpring() {
        for (speed, position, expected) in [(500.0, 0.0, 500.0), (-500, 0, 0), (500, 99, 100), (500, 100, 0)] {
            var motion = swipe(position)
            XCTAssertEqual(motion.body.value, position)
            motion.settle(to: 100, velocity: speed, animated: true)
            XCTAssertEqual(motion.body.velocity, expected)
        }
    }

    func testAResetRowKeepsItsMeasures() {
        var motion = swipe(104)
        motion.reset()
        XCTAssertEqual(motion.state, .closed)
        XCTAssertEqual(motion.body.value, 0)
        XCTAssertEqual(motion.parameters.openDistance, 104)
        XCTAssertEqual(motion.scales.count, 2)
    }

    func testASwipeThatEndedDoesNotMoveAgain() {
        for rate in [60.0, 120] {
            var motion = swipe(90)
            motion.end(translation: 90, velocity: 400, cancelled: false)
            var frames = 0
            while !motion.isAtRest, frames < 1000 { motion.advance(by: 1 / rate); frames += 1 }
            XCTAssertLessThan(Double(frames), 3 * rate)
            for seconds in [0, 1 / rate, 1, 1e6] {
                motion.advance(by: seconds)
                XCTAssertTrue(motion.isAtRest)
                XCTAssertEqual(motion.state, .open)
                XCTAssertEqual([motion.body.value, motion.body.velocity], [104, 0])
            }
        }
    }

    func testLongTracksFindTheLastKeyBeforeTheMoment() throws {
        let keys = (0 ..< 200).map { Double($0 / 2 * 2) / 200 }
        let segments = LoomKeyframeSegments(count: 200, in: LoomKeyframes(values: [:], times: keys, duration: 1))
        for step in -5 ... 205 {
            let progress = Double(step) / 200
            XCTAssertEqual(try XCTUnwrap(segments.sample(at: progress)).from, keys.lastIndex { $0 <= progress } ?? 0, "\(progress)")
        }
    }

    func testASpinTurnsOnceInTwoSecondsAndStandsStillOutsideItsTime() throws {
        var model = RadialProgressModel()
        model.set(RadialState(glyph: .fetching, progress: 0.4, force: false), animated: false, at: 10, reduceMotion: false)
        let spin = try XCTUnwrap(RadialSpin(model.frames(from: 10)))
        XCTAssertEqual([9.9, .nan].map(spin.angle), [0, 0])
        XCTAssertEqual(spin.angle(at: 10), 0, accuracy: 1e-12)
        XCTAssertEqual(spin.angle(at: 10.5), .pi / 2, accuracy: 1e-12)
        XCTAssertEqual(spin.angle(at: 12.5), .pi / 2, accuracy: 1e-12)
    }

    func testARepositionedPlaybackStops() {
        var run = LoomLinearPlayback()
        _ = run.apply(.init(duration: 10, begin: 0, offset: 0, speed: 0, seek: nil), at: 0, width: 200, scrubber: .zero, attached: true)
        XCTAssertTrue(run.isRunning(at: 1000))
        run.reposition()
        XCTAssertFalse(run.isPlaying || run.isRunning(at: 1000))
    }

    func testASparkIsALittleWiderThanHalfOfTheLine() {
        XCTAssertEqual(FireTimerEmitter.diameter(lineWidth: 2), 1.15, accuracy: 1e-12)
    }

    func testARowWithBrokenNumbersComesToRest() {
        for broken in [Double.nan, .infinity, -.infinity] {
            for (armed, speed, width) in [(false, 0, 400), (true, broken, 400), (true, 0, broken)] {
                var motion = swipe(armed ? 300 : 0)
                motion.change(translation: broken, velocity: speed, distanceFromCommitEdge: far)
                motion.parameters.width = width
                motion.end(translation: broken, velocity: speed, cancelled: false)
                settle(&motion)
                XCTAssertTrue(motion.isAtRest && motion.body.value.isFinite, "\(broken) \(armed) \(width)")
            }
        }
    }

    func testABarOrATrackWithABrokenLengthEnds() throws {
        let geometry = LoomLinearGeometry(), bounds = CGRect(x: 0, y: 0, width: 200, height: 20)
        let from = geometry.parts(at: 0.2, in: bounds, scale: 2, scrubber: nil), to = geometry.parts(at: 0.8, in: bounds, scale: 2, scrubber: nil)
        for broken in [Double.nan, .infinity] {
            XCTAssertNil(LoomLinearGlide(from: from, to: to, curve: LoomCurve(kind: .timing("linear"), duration: broken, delay: 0), at: 0))
            XCTAssertNil(LoomLinearGlide(from: from, to: to, curve: LoomCurve(kind: .timing("linear"), duration: 1, delay: broken), at: 0))
        }
        XCTAssertNil(LoomKeyframeClock(LoomKeyframes(values: [:], duration: 1), start: .nan).progress(at: 5))
    }
}
