@testable import LoomCore
import XCTest

final class SwipeMotionTests: XCTestCase {
    private func layout(_ count: Int, direction: CGFloat = -1, icons: Bool = true, height: CGFloat = 70) -> LoomSwipeLayout {
        let buttons = (0..<count).map { _ in LoomSwipeLayout.Button(titleSize: CGSize(width: 30, height: 13), icon: icons ? .init(size: CGSize(width: 64, height: 32)) : nil) }
        let metrics = LoomSwipeMetrics.fitting(height: height, buttons: buttons, pills: false, titleLineHeight: 14)
        return LoomSwipeLayout(metrics: metrics, buttons: buttons, direction: direction, size: CGSize(width: 400, height: height), scale: 2)
    }

    private func dragged(_ translation: Double, velocity: Double = 0, destructive: Bool = false) -> LoomSwipeMotion {
        var motion = LoomSwipeMotion()
        motion.configure(layout(2).parameters(isDestructive: destructive))
        motion.begin()
        motion.change(translation: translation, velocity: velocity, distanceFromCommitEdge: .greatestFiniteMagnitude)
        return motion
    }

    private func settled(_ motion: LoomSwipeMotion) -> LoomSwipeMotion {
        var motion = motion
        for _ in 0..<1200 where !motion.isAtRest { motion.advance(by: 1.0 / 120) }
        return motion
    }

    func testTheReleasePointAndSpeedDecideWhetherTheRowStaysOpen() {
        let open = dragged(0).parameters.openDistance
        XCTAssertEqual(open, 104)
        for (translation, velocity, stays) in [(open / 2 + 1, 0.0, true), (open / 2 - 1, 0, false), (10, 60, true), (open, -60, false)] {
            var motion = dragged(translation)
            XCTAssertFalse(motion.end(translation: translation, velocity: velocity, cancelled: false))
            motion = settled(motion)
            XCTAssertEqual(motion.state, stays ? .open : .closed)
            XCTAssertEqual(motion.body.value, stays ? open : 0)
        }
    }

    func testOnlyASwipePastTheConfirmationDistanceCommits() {
        for destructive in [false, true] {
            let limit = dragged(0, destructive: destructive).parameters.confirmationDistance
            XCTAssertEqual(limit, destructive ? 371 : 210)
            var before = dragged(limit - 1, destructive: destructive), after = dragged(limit + 100, destructive: destructive), cancelled = after
            XCTAssertFalse(before.end(translation: limit - 1, velocity: 0, cancelled: false))
            XCTAssertEqual(after.body.target, after.parameters.armedDistance + pow(100, 0.7), accuracy: 0.001)
            XCTAssertTrue(after.end(translation: limit + 100, velocity: 0, cancelled: false))
            XCTAssertFalse(cancelled.end(translation: limit + 100, velocity: 0, cancelled: true))
        }
        XCTAssertEqual(dragged(-100).body.value, -pow(100, 0.7), accuracy: 0.001)
    }

    func testRefusedLayoutDoesNotPlaceButtonsOrPlayIcons() {
        let base = layout(2)
        let motion = dragged(104)
        for scale: CGFloat in [0, -1, .nan, .infinity] {
            let invalid = LoomSwipeLayout(metrics: base.metrics, buttons: base.buttons, direction: base.direction, size: base.size, scale: scale)
            let frame = invalid.frame(motion)
            XCTAssertEqual(frame.strip, .zero)
            XCTAssertEqual(frame.offset, 0)
            XCTAssertTrue(frame.buttons.allSatisfy { $0.slot == .zero && $0.opacity == 0 })
            XCTAssertFalse(motion.playsIcon(0, in: invalid, playing: true))
        }
    }

    func testButtonsMirrorBesideTheRow() {
        for direction in [-1.0, 1.0] {
            let layout = layout(2, direction: direction)
            var motion = dragged(104)
            _ = motion.end(translation: 104, velocity: 0, cancelled: false)
            let frame = layout.frame(settled(motion))
            XCTAssertEqual(frame.offset, 104 * direction)
            XCTAssertEqual(frame.strip, CGRect(x: direction > 0 ? 0 : 296, y: 0, width: 104, height: 70))
            XCTAssertEqual(frame.buttons.map(\.slot.midX), [28, 76])
            XCTAssertEqual(frame.buttons.map(\.opacity), [1, 1])
            XCTAssertEqual(frame.buttons[0].icon.size, CGSize(width: 32, height: 16))
            XCTAssertGreaterThan(frame.buttons[0].title.minY, frame.buttons[0].background.maxY)
        }
        let plain = layout(1, icons: false)
        var motion = LoomSwipeMotion()
        motion.configure(plain.parameters(isDestructive: false))
        motion.begin()
        motion.change(translation: 60, velocity: 0, distanceFromCommitEdge: .greatestFiniteMagnitude)
        let button = plain.frame(motion).buttons[0]
        XCTAssertEqual(button.icon, .zero)
        XCTAssertTrue(button.background.contains(button.title))
    }
}
