import XCTest
@testable import LoomUI

final class MetalGlassBackdropAreaTests: XCTestCase {
    func testContainsTakesAnAreaThatCoversTheCanvas() {
        XCTAssertTrue(MetalGlassBackdropArea.contains([10, 10, 100, 100], [10, 10, 100, 100]))
        XCTAssertTrue(MetalGlassBackdropArea.contains([10, 10, 100, 100], [20, 30, 50, 60]))
        XCTAssertFalse(MetalGlassBackdropArea.contains([10, 10, 100, 100], [9, 10, 100, 100]))
        XCTAssertFalse(MetalGlassBackdropArea.contains([10, 10, 100, 100], [10, 10, 101, 100]))
    }

    func testGrownCoversBothWithRoomInsideTheRoot() {
        let grown = MetalGlassBackdropArea.grown([400, 400, 200, 200], to: [380, 400, 260, 240], within: [1290, 2796])
        XCTAssertEqual(grown, [315, 335, 390, 370])
        XCTAssertEqual(MetalGlassBackdropArea.grown([0, 0, 200, 200], to: [0, 0, 300, 300], within: [320, 320]), [0, 0, 320, 320])
    }

    func testReachingGrowsByTheLongerSide() {
        XCTAssertEqual(MetalGlassBackdropArea.grown([400, 400, 200, 200], to: [380, 400, 260, 240], within: [1290, 2796], reaching: true), [120, 140, 780, 760])
    }

    func testGrownForgetsAFarAwayAreaAndKeepsTheCanvasPastTheLimit() {
        XCTAssertEqual(MetalGlassBackdropArea.grown([0, 0, 100, 100], to: [900, 900, 100, 100], within: [2000, 2000]), [836, 836, 228, 228])
        XCTAssertEqual(MetalGlassBackdropArea.grown([0, 0, 8000, 100], to: [200, 0, 8000, 100], within: [9000, 9000]), [200, 0, 8000, 100])
    }
}
