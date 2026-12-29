@testable import Loom3D
import XCTest

final class SceneSprite3DTests: XCTestCase {
    func testSizeLimitsBeforeAllocationAndExactByteCount() {
        XCTAssertTrue(SceneSprite3D.accepts(width: 2048, height: 64))
        XCTAssertTrue(SceneSprite3D.accepts(width: 1024, height: 1024))
        XCTAssertFalse(SceneSprite3D.accepts(width: 2048, height: 513))
        XCTAssertFalse(SceneSprite3D.accepts(width: 1, height: 2049))
        for n in [Int.min, -1, 0, Int.max] {
            XCTAssertFalse(SceneSprite3D.accepts(width: n, height: n))
            XCTAssertNil(SceneSprite3D(width: 1, height: n, bgra: []))
        }
        XCTAssertNil(SceneSprite3D(width: 1, height: 1, bgra: [0, 0, 0]))
        XCTAssertNil(SceneSprite3D(width: 1, height: 1, bgra: [0, 0, 0, 0, 0]))
    }
}
