@testable import LoomCore
import XCTest
@testable import LoomUI

final class SwipeSceneTests: XCTestCase {
    private func scene(_ count: Int = 2, direction: CGFloat = -1, surface: Bool = false, follows: Bool = true) -> LoomSwipeScene {
        let buttons = (0..<count).map { _ in LoomSwipeLayout.Button(titleSize: CGSize(width: 30, height: 13), icon: .init(size: CGSize(width: 24, height: 24))) }
        let metrics = LoomSwipeMetrics.fitting(height: 70, buttons: buttons, pills: false, titleLineHeight: 14)
        let layout = LoomSwipeLayout(metrics: metrics, buttons: buttons, direction: direction, size: CGSize(width: 400, height: 70), scale: 2)
        return LoomSwipeScene(layout: layout, hasRow: true, hasSurface: surface, stripFollowsRow: follows, surfaceFollowsRow: follows, rowOrigin: CGPoint(x: 5, y: 7))
    }

    private func opening(_ scene: LoomSwipeScene) -> LoomSwipeMotion {
        var motion = LoomSwipeMotion()
        motion.configure(scene.layout.parameters(isDestructive: false))
        motion.settle(to: motion.parameters.openDistance, velocity: 0, animated: true)
        return motion
    }

    private func track(_ values: [CGFloat]) -> LoomSwipeTrack {
        var track = LoomSwipeTrack(LoomSwipeValue(kind: .number, a: values[0]))
        for value in values.dropFirst() { track.feed(LoomSwipeValue(kind: .number, a: value)) }
        return track
    }

    func testAStraightTrackKeepsOnlyItsEnds() {
        let line = track((0...50).map { CGFloat($0) * 0.02 })
        XCTAssertTrue(line.animates)
        XCTAssertEqual(line.steps, [0, 50])
        XCTAssertEqual(line.values.count, 2)
        XCTAssertEqual(LoomSwipeTrack.keyTimes(line.steps, duration: 50), [0, 1])
    }

    func testACornerIsKeptAndAConstantTrackDoesNotAnimate() {
        let corner = track([0, 1, 2, 3, 2, 1, 0])
        XCTAssertEqual(corner.steps, [0, 3, 6])
        XCTAssertEqual(corner.values.map(\.a), [0, 3, 0])
        XCTAssertFalse(track([4, 4, 4]).animates)
    }

    func testReducedTracksStayWithinTheToleranceOfEveryFrame() {
        let source = (0...240).map { CGFloat(sin(Double($0) / 120)) }
        let reduced = track(source)
        XCTAssertLessThan(reduced.steps.count, source.count / 2)
        let steps = reduced.steps, values = reduced.values.map(\.a)
        for i in 1..<steps.count {
            for step in steps[i - 1]...steps[i] {
                let part = CGFloat(step - steps[i - 1]) / CGFloat(steps[i] - steps[i - 1])
                XCTAssertEqual(values[i - 1] + (values[i] - values[i - 1]) * part, source[step], accuracy: 0.0011)
            }
        }
    }

    func testATrackThatMovesOnOneAxisUsesTheScalarKeyPath() {
        var track = LoomSwipeTrack(LoomSwipeValue(kind: .point, a: 0, b: 4))
        track.feed(LoomSwipeValue(kind: .point, a: 3, b: 4))
        XCTAssertEqual(track.keyPath(.position), "position.x")
        track.feed(LoomSwipeValue(kind: .point, a: 3, b: 9))
        XCTAssertEqual(track.keyPath(.position), "position")
        XCTAssertEqual(LoomSwipeTrack(LoomSwipeValue(kind: .size, a: 1, b: 1)).keyPath(.bounds), "bounds.size.width")
        XCTAssertEqual(LoomSwipeTrack(LoomSwipeValue(kind: .translation, a: 1)).keyPath(.transform), "transform.translation.x")
        XCTAssertEqual(LoomSwipeTrack(LoomSwipeValue(kind: .scale, a: 1)).keyPath(.contentScale), "sublayerTransform.scale")
    }

    func testTheStripIsPlacedInTheRowOrBesideIt() {
        for (follows, x, y) in [(true, CGFloat(400), CGFloat(0)), (false, CGFloat(0), CGFloat(7))] {
            let scene = scene(surface: true, follows: follows)
            var motion = opening(scene)
            motion.snapToTargets()
            let open = CGFloat(motion.parameters.openDistance)
            var values: [LoomSwipePart: [String: LoomSwipeValue]] = [:]
            scene.emit(motion) { values[$0, default: [:]][$1.rawValue] = $2 }
            XCTAssertEqual(values[.row]?["transform"]?.a, -open)
            XCTAssertEqual(values[.strip]?["position"]?.a ?? 0, follows ? x : 405 - open, accuracy: 0.001)
            XCTAssertEqual(values[.strip]?["position"]?.b, y)
            XCTAssertEqual(values[.strip]?["bounds"]?.a, open)
            XCTAssertEqual(values[.surface]?["transform"] == nil, follows)
        }
    }

    func testASimulationRunsToRestAndHasATrackForEveryValue() {
        let scene = scene(surface: true, follows: false), motion = opening(scene)
        var emitted = 0
        scene.emit(motion) { _, _, _ in emitted += 1 }
        let result = scene.simulate(motion, horizon: 600, animatedIcons: [], playing: [false, false])
        XCTAssertEqual(result.tracks.count, emitted)
        XCTAssertEqual(result.motion.state, .open)
        XCTAssertTrue(result.motion.isAtRest)
        XCTAssertTrue(result.tracks.allSatisfy { $0.count == result.steps + 1 })
        XCTAssertEqual(result.tracks[0].last.a, -CGFloat(motion.parameters.openDistance), accuracy: 0.01)
        XCTAssertEqual(scene.simulate(motion, horizon: 10, animatedIcons: [], playing: [false, false]).steps, 10)
    }

    func testIconsStartWhenShownAndStopWhenHidden() {
        for direction in [CGFloat(1), -1] {
            let scene = scene(direction: direction)
            var motion = opening(scene)
            let shown = scene.simulate(motion, horizon: 600, animatedIcons: [0, 1], playing: [false, false])
            XCTAssertEqual(shown.iconChanges.map(\.playing), [true, true])
            XCTAssertEqual(Set(shown.iconChanges.map(\.index)), [0, 1])
            motion = shown.motion
            motion.settle(to: 0, velocity: 0, animated: true)
            let hidden = scene.simulate(motion, horizon: 600, animatedIcons: [0], playing: [true, true])
            XCTAssertEqual(hidden.iconChanges.last?.playing, false)
            XCTAssertTrue(hidden.iconChanges.allSatisfy { $0.index == 0 })

            let primary = direction > 0 ? 0 : 1
            var fading = shown.motion
            fading.settle(to: 0, velocity: 0, animated: true)
            for _ in 0..<600 {
                if fading.scales[0].value <= 0.05 { break }
                fading.advance(by: 1.0 / 120)
            }
            XCTAssertGreaterThan(fading.scales[0].value, 0.01)
            XCTAssertLessThanOrEqual(fading.scales[0].value, 0.05)
            XCTAssertTrue(fading.playsIcon(primary, in: scene.layout, playing: true))
            XCTAssertFalse(fading.playsIcon(primary, in: scene.layout, playing: false))
        }
    }
}
