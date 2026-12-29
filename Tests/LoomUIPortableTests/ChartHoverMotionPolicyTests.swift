@testable import LoomCore
@testable import LoomUI
import XCTest

final class ChartHoverMotionPolicyTests: XCTestCase {
    func testMotionFollowsTheOptions() {
        XCTAssertTrue(ChartPieHoverPolicy.shouldTick(animated: true, reduceMotion: false))
        XCTAssertFalse(ChartPieHoverPolicy.shouldTick(animated: true, reduceMotion: true))
        XCTAssertFalse(ChartPieHoverPolicy.shouldTick(animated: false, reduceMotion: false))
    }

    func testMotionDecisionsAndStep() {
        typealias Tick = ChartMotionTickPolicy
        XCTAssertEqual(Tick.sync(animate: false, hasRenderedOnce: true, isMoving: true), .settle)
        XCTAssertEqual(Tick.sync(animate: true, hasRenderedOnce: false, isMoving: true), .settle)
        XCTAssertEqual(Tick.sync(animate: true, hasRenderedOnce: true, isMoving: true), .startTicking)
        XCTAssertEqual(Tick.sync(animate: true, hasRenderedOnce: true, isMoving: false), .snap)
        var motion = ChartMotion()
        motion.snapPie(to: .init(sliceCount: 1, slice: nil))
        let pie = ChartMotion.PieHover(sliceCount: 1, slice: 0)
        motion.advance(by: 0.02, toward: 0...1, pie: pie)
        XCTAssertTrue(motion.isMoving(toward: 0...1, pie: pie))
        XCTAssertGreaterThan(motion.piePop[0], 0)
        motion.settle(pie: pie)
        motion.advance(by: 0.02, toward: 0...1, pie: pie)
        XCTAssertFalse(motion.isMoving(toward: 0...1, pie: pie))
    }
}
