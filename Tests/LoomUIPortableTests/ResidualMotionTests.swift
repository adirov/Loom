import LoomCore
import XCTest
@testable import LoomUI

final class ResidualMotionTests: XCTestCase {
    private let size = CGSize(width: 100, height: 40)

    private func motion(from: CGPoint = .zero, to: CGPoint = .zero, oldSize: CGSize? = nil) -> LoomResidualMotion? {
        LoomResidualMotion(from: from, to: to, oldSize: oldSize ?? size, newSize: size)
    }

    func testOnlyAChangeStartsAMove() throws {
        XCTAssertNil(motion())
        XCTAssertNil(motion(from: CGPoint(x: 0.001, y: -0.001)))
        let slide = try XCTUnwrap(motion(from: CGPoint(x: 3, y: 10), to: CGPoint(x: 3, y: 30)))
        XCTAssertEqual(slide.offset, CGPoint(x: 0, y: -20))
        XCTAssertEqual([slide.moves, slide.changesHeight, slide.changesWidth], [true, false, false])
        let grown = try XCTUnwrap(motion(oldSize: CGSize(width: 90, height: 40.0005)))
        XCTAssertEqual([grown.moves, grown.changesHeight, grown.changesWidth], [false, false, true])
        XCTAssertEqual(grown.growth.width, -10)
    }

    func testANewMoveTakesOverTheRestOfTheEarlierOnesWithoutAJump() throws {
        let first = CGPoint(x: 0, y: 100), second = CGPoint(x: 8, y: 160), third = CGPoint(x: 8, y: 90)
        let running = [(offset: CGPoint(x: -4, y: 60), left: CGFloat(0.25)), (offset: CGPoint(x: first.x - second.x, y: first.y - second.y), left: 0.75)]
        let shown = running.reduce(second) { CGPoint(x: $0.x + $1.offset.x * $1.left, y: $0.y + $1.offset.y * $1.left) }
        var move = try XCTUnwrap(motion(from: second, to: third))
        for part in running { move.fold(offset: part.offset, left: part.left) }
        XCTAssertEqual(third.x + move.offset.x, shown.x, accuracy: 1e-12)
        XCTAssertEqual(third.y + move.offset.y, shown.y, accuracy: 1e-12)
    }

    func testARunningResizeAddsToItsOwnSide() throws {
        var move = try XCTUnwrap(motion(oldSize: CGSize(width: 100, height: 60)))
        move.fold(height: -30, left: 0.5)
        move.fold(width: 8, left: 0.25)
        XCTAssertEqual(move.growth, CGSize(width: 2, height: 5))
        move.fold(height: -5, left: 1)
        XCTAssertEqual([move.moves, move.changesHeight, move.changesWidth], [false, false, true])
    }

    func testAMoveThatHasNotStartedHasNoElapsedTime() {
        XCTAssertEqual(LoomResidualMotion.elapsed(since: 0, now: 12), 0)
        XCTAssertEqual(LoomResidualMotion.elapsed(since: 10, now: 12), 2)
    }

    func testOnlyMovesOfPlaceOrSizeDisturbTheFold() {
        XCTAssertEqual(["position", "position.y", "bounds.size.height", "opacity", "transform", nil].map(LoomResidualMotion.disturbs), [true, true, true, false, false, false])
    }
}
