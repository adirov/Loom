@testable import LoomCore
import XCTest

final class ScrollStretchTests: XCTestCase {
    private typealias Track = LoomScrollStretch.Track

    private let track = Track(furthest: 1000, length: 400, start: true, end: true)

    private func pulled(from offset: CGFloat, by delta: CGFloat, times: Int, along track: Track) -> (stretch: LoomScrollStretch, offset: CGFloat) {
        var stretch = LoomScrollStretch(), offset = offset
        for _ in 0 ..< times { offset = stretch.pull(from: offset, by: delta, along: track, scale: 1) }
        return (stretch, offset)
    }

    func testAnEdgeGivesLikeTheRubberBandOfTheMac() {
        XCTAssertEqual(pulled(from: 0, by: 20, times: 30, along: track).offset, -40)
        XCTAssertEqual(pulled(from: 1000, by: -20, times: 6, along: track).offset, 1026)
    }

    func testSmallPullsAddUp() {
        XCTAssertEqual(pulled(from: 0, by: 2, times: 1, along: track).offset, 0)
        XCTAssertLessThan(pulled(from: 0, by: 2, times: 20, along: track).offset, -1)
    }

    func testAPullBackLeavesTheEdge() {
        var (stretch, offset) = pulled(from: 0, by: 20, times: 6, along: track)
        XCTAssertEqual(offset, -8)
        for _ in 0 ..< 9 { offset = stretch.pull(from: offset, by: -20, along: track, scale: 1) }
        XCTAssertGreaterThan(offset, 30)
        XCTAssertFalse(track.stretches(offset))
    }

    func testAStiffEdgeHoldsAndTheOtherGives() {
        let stiff = Track(furthest: 1000, length: 400, start: false, end: true)
        XCTAssertEqual(pulled(from: 0, by: 20, times: 6, along: stiff).offset, 0)
        XCTAssertGreaterThan(pulled(from: 1000, by: -20, times: 6, along: stiff).offset, 1020)
        XCTAssertEqual([-5, 500, 1005].map(stiff.held), [0, 500, 1005])
        XCTAssertEqual([-5, 0, 1000, 1005].map(stiff.stretches), [true, false, false, true])
    }

    func testAStretchedEdgeComesBackAndPullsStopIt() throws {
        var (stretch, offset) = pulled(from: 0, by: 50, times: 20, along: track)
        XCTAssertFalse(stretch.isSettling)
        stretch.settle(from: offset, velocity: 0, along: track, scale: 1, at: 5)
        XCTAssertTrue(stretch.isSettling)
        let later = try XCTUnwrap(stretch.settledOffset(at: 5.1))
        XCTAssertTrue(later > offset && later < 0)
        offset = stretch.pull(from: later, by: 20, along: track, scale: 1)
        XCTAssertFalse(stretch.isSettling)
        XCTAssertLessThan(offset, later)
        stretch.settle(from: offset, velocity: 0, along: track, scale: 1, at: 6)
        XCTAssertEqual(stretch.settledOffset(at: 8), 0)
        XCTAssertFalse(stretch.isSettling)
        XCTAssertNil(stretch.settledOffset(at: 8))
    }

    func testMomentumOvershootsTheEdgeAndReturns() throws {
        var stretch = LoomScrollStretch(), offsets: [CGFloat] = []
        stretch.settle(from: 1000, velocity: 3000, along: track, scale: 1, at: 0)
        for frame in 1 ... 120 { if let offset = stretch.settledOffset(at: Double(frame) / 60) { offsets.append(offset) } }
        XCTAssertEqual(try XCTUnwrap(offsets.max()), 1000 + 0.31 * 3000 / 12.5 * exp(-1), accuracy: 1.5)
        XCTAssertEqual(offsets.last, 1000)
        XCTAssertFalse(stretch.isSettling)
    }

    func testAStretchedEdgeFollowsContentThatGrows() throws {
        let longer = Track(furthest: 1300, length: 400, start: true, end: true)
        for (offset, velocity, moved) in [(1040.0, 0.0, 300.0), (1010, 2000, 300), (-40, 0, 0), (-10, -2000, 0)] {
            var stretch = LoomScrollStretch()
            stretch.settle(from: offset, velocity: velocity, along: track, scale: 1, at: 0)
            stretch.follow(track, stretched: 0)
            XCTAssertTrue(stretch.isSettling)
            var same = stretch
            stretch.follow(longer, stretched: offset > 0 ? offset - 1000 : offset)
            XCTAssertEqual(try XCTUnwrap(stretch.settledOffset(at: 0.05)), try XCTUnwrap(same.settledOffset(at: 0.05)) + moved, accuracy: 1)
            XCTAssertEqual(stretch.settledOffset(at: 3), offset > 500 ? 1300 : 0)
        }
        var stretch = LoomScrollStretch()
        stretch.settle(from: 1000, velocity: 2000, along: track, scale: 1, at: 0)
        stretch.follow(longer, stretched: 0)
        XCTAssertFalse(stretch.isSettling)
    }

    func testAViewTellsWhereItStretches() {
        let scroll = Element(node: 0, kind: .scroll, scope: .empty)
        scroll.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        scroll.contentSize = CGSize(width: 200, height: 350)
        XCTAssertEqual(Track(scroll), Track(furthest: 250, length: 100, start: true, end: true))
        XCTAssertEqual(Track(scroll, bounces: false), Track(furthest: 250, length: 100, start: false, end: false))
        let strip = Element(node: 0, kind: .hscroll, scope: .empty)
        strip.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        strip.contentSize = CGSize(width: 500, height: 100)
        XCTAssertEqual(Track(strip), Track(furthest: 300, length: 200, start: false, end: false))
        for (offset, over) in [(-7.0, -7.0), (0, 0), (250, 0), (262, 12)] {
            scroll.scrollOffset.y = offset
            XCTAssertEqual(scroll.overscrollY, over)
        }
    }

    func testSettledOffsetOfElementRebasesWhenStripContentGrows() throws {
        let strip = Element(node: 0, kind: .hscroll, scope: .empty)
        (strip.frame, strip.contentSize, strip.storedStyle.elastic, strip.scrollOffset.x) = (CGRect(x: 0, y: 0, width: 200, height: 40), CGSize(width: 500, height: 40), .both, 300)
        XCTAssertTrue(Track(strip).stretches(strip, by: -10))
        strip.scrollOffset.x = 100
        XCTAssertFalse(Track(strip).stretches(strip, by: -10))
        var stretch = LoomScrollStretch()
        strip.scrollOffset.x = 320
        stretch.settle(from: 320, velocity: 0, along: Track(strip), scale: 1, at: 0)
        (strip.contentSize.width, strip.scrollOffset.x) = (700, 520)
        XCTAssertGreaterThan(try XCTUnwrap(stretch.settledOffset(of: strip, at: 0.05)), 500)
        XCTAssertEqual(stretch.settledOffset(of: strip, at: 3), 500)
    }
}
