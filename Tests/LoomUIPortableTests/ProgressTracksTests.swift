import XCTest
import LoomCore
@testable import LoomUI

final class ProgressTracksTests: XCTestCase {
    func testTheEndlessArcGrowsAndThenShrinksFromItsStart() {
        let grow = InfiniteProgressTrack.grow, shrink = InfiniteProgressTrack.shrink
        XCTAssertEqual(grow.property, .strokeEnd)
        XCTAssertEqual(shrink.property, .strokeStart)
        XCTAssertEqual(grow.begin, 0)
        XCTAssertEqual(shrink.begin, 1.25)
        XCTAssertEqual(InfiniteProgressTrack.cycle, 2.5)
        XCTAssertEqual(grow.rest, .after)
        XCTAssertEqual(shrink.rest, .before)
        XCTAssertEqual([grow.from, grow.to, shrink.from, shrink.to], [0, 1, 0, 1])
    }

    func testOneTurnIsAFullCircle() {
        let turn = InfiniteProgressTrack.turn
        XCTAssertEqual(turn.to - turn.from, 2 * .pi, accuracy: 1e-9)
        XCTAssertEqual(turn.property.rawValue, "transform.rotation.z")
        XCTAssertEqual(turn.duration, 1.5)
        XCTAssertEqual(turn.rest, .none)
    }
}
