import XCTest
@testable import LoomCore
@testable @_spi(LoomTools) import LoomUI

final class ScrollGlidePlanTests: XCTestCase {
    private func plan(velocity: CGFloat, maxY: CGFloat = 100_000, bounces: Bool = false) -> LoomGlidePlan {
        LoomGlidePlan(at: 10, from: 500, velocity: velocity, maxY: maxY, clipHeight: 600, bounceTop: bounces, bounceBottom: bounces, scale: 2)
    }

    func testAGlideMovesOneWayAndRests() {
        let plan = plan(velocity: 3000)
        XCTAssertEqual(plan.offset(at: 10), 500, accuracy: 0.001)
        let offsets = stride(from: 10, through: plan.finish, by: 1.0 / 60).map { plan.offset(at: $0) }
        XCTAssertGreaterThan(offsets.count, 10)
        XCTAssertTrue(zip(offsets, offsets.dropFirst()).allSatisfy { $0 <= $1 })
        XCTAssertEqual(plan.offset(at: plan.finish), plan.rest)
        XCTAssertEqual(plan.speed(at: plan.finish), 0)
    }

    func testAStiffEdgeStopsTheGlide() {
        let plan = plan(velocity: 6000, maxY: 700)
        XCTAssertEqual(plan.rest, 700)
        XCTAssertLessThanOrEqual(plan.offset(at: plan.finish - 0.001), 700)
        XCTAssertLessThan(plan.finish, self.plan(velocity: 6000).finish)
    }

    func testABouncingEdgeOvershootsAndReturns() {
        let plan = plan(velocity: 6000, maxY: 700, bounces: true)
        let peak = stride(from: 10, through: plan.finish, by: 1.0 / 120).map { plan.offset(at: $0) }.max() ?? 0
        XCTAssertGreaterThan(peak, 700)
        XCTAssertEqual(plan.rest, 700)
        XCTAssertTrue(plan.isBouncing(at: plan.finish))
    }

    func testSampledKeysReplayThePlan() {
        let plan = plan(velocity: 3000)
        let keys = plan.samples(from: 10)
        XCTAssertEqual(keys.times.first, 10)
        XCTAssertEqual(keys.times.last, plan.finish)
        XCTAssertEqual(keys.offsets.last, plan.rest)
        XCTAssertTrue(zip(keys.times, keys.times.dropFirst()).allSatisfy { $0 < $1 })
        let track = LoomGlideTrack(times: keys.times, offsets: keys.offsets, position: 0)
        for index in 1...20 {
            let time = plan.frames.frame(Double(index))
            XCTAssertEqual(track.offset(at: time), plan.offset(at: time), accuracy: 0.001)
        }
    }

    func testTheTimeOfAPlaceIsTheTimeWhenTheGlideIsThere() {
        let plan = plan(velocity: 3000), half = (plan.anchor + plan.rest) / 2, time = plan.time(reaching: half)
        XCTAssertTrue(time > 10 && time < plan.finish)
        XCTAssertEqual(plan.offset(at: time), half, accuracy: 1)
        XCTAssertEqual(plan.time(reaching: 400), 10)
        XCTAssertEqual(plan.time(reaching: plan.rest + 1), .infinity)
    }

    func testAMovedGlideKeepsItsCourse() {
        let first = plan(velocity: 3000), moved = first.translated(by: 300, maxY: 100_300)
        XCTAssertEqual(moved.finish, first.finish)
        XCTAssertEqual(moved.rest, first.rest + 300)
        for time in stride(from: 10, through: first.finish, by: 1.0 / 120) {
            XCTAssertEqual(moved.offset(at: time), first.offset(at: time) + 300)
        }
    }

    func testBrokenFramePeriodsBecomeASixtieth() {
        for period in [0, -1, Double.nan, .infinity] { XCTAssertEqual(LoomGlideFrames(phase: 3, period: period).period, 1.0 / 60) }
        XCTAssertEqual(LoomGlideFrames(phase: 3, period: 0.5).frame(4), 5)
        XCTAssertEqual(LoomGlideFrames(phase: 3, period: 0.5).nearestIndex(to: 5.2), 4)
    }

    func testAGlideWithBrokenNumbersEnds() {
        for broken in [CGFloat.nan, .infinity, -.infinity] {
            let still = plan(velocity: broken)
            XCTAssertEqual([still.finish, still.offset(at: 10), still.offset(at: 20)], [10, 500, 500])
            XCTAssertTrue(plan(velocity: 3000, maxY: broken, bounces: true).finish.isFinite)
        }
        let endless = LoomGlidePlan(at: .infinity, from: 500, velocity: 3000, maxY: 100_000, clipHeight: 600, bounceTop: false, bounceBottom: false, scale: 2,
                                    frames: LoomGlideFrames(phase: 10, period: 1.0 / 120))
        XCTAssertEqual(endless.samples(from: 10).times, [10, .infinity])
    }

    func testWheelDistanceUsesLinesForACoarseWheel() {
        XCTAssertEqual(LoomLayerScrolling.wheelDistance(InputEventStub(dy: -2)), 2)
        XCTAssertEqual(LoomLayerScrolling.wheelDistance(InputEventStub(dy: -2, precise: false)), 48)
        XCTAssertEqual(LoomLayerScrolling.wheelDistance(InputEventStub(dx: -7), strip: nil), 0)
    }

    func testATrackingBlendFadesLinearly() {
        let blend = LoomTrackingBlend(from: 10, begin: 1, duration: 0.5)
        XCTAssertEqual(blend.remaining(at: 0), 10)
        XCTAssertEqual(blend.remaining(at: 1.25), 5, accuracy: 0.0001)
        XCTAssertEqual(blend.remaining(at: 2), 0)
    }

    func testAPageStepLeavesASliverOfTheOldPageAndFollowsTheAxis() {
        func element(_ kind: NodeKind) -> Element {
            let e = Element(node: 0, kind: kind, scope: .empty)
            e.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
            e.scrollOffset = CGPoint(x: 500, y: 400)
            return e
        }
        let page = element(.scroll)
        XCTAssertEqual(page.scrollOffset(turning: .down), 576)
        XCTAssertEqual(page.scrollOffset(turning: .up), 224)
        XCTAssertNil(page.scrollOffset(turning: .left))
        XCTAssertNil(page.scrollOffset(turning: .right))
        let strip = element(.hscroll)
        XCTAssertEqual(strip.scrollOffset(turning: .right), 776)
        XCTAssertEqual(strip.scrollOffset(turning: .left), 224)
        XCTAssertNil(strip.scrollOffset(turning: .up))
        XCTAssertNil(strip.scrollOffset(turning: .down))
        strip.frame.size.width = 10
        XCTAssertEqual(strip.scrollOffset(turning: .right), 501)
    }
}
