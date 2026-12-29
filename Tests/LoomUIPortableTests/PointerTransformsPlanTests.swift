import XCTest
import LoomCore
@testable import LoomUI

final class PointerTransformsPlanTests: XCTestCase {
    func testColorListCountLimits() {
        XCTAssertFalse(LoomPointerTransformsPlan.validColorListCount(0))
        XCTAssertTrue(LoomPointerTransformsPlan.validColorListCount(1))
        XCTAssertTrue(LoomPointerTransformsPlan.validColorListCount(4096))
        XCTAssertFalse(LoomPointerTransformsPlan.validColorListCount(4097))
    }

    func testBindingRules() {
        XCTAssertTrue(LoomPointerTransformsPlan.shouldReuseBinding(sameSpecification: true, sameReference: true))
        XCTAssertFalse(LoomPointerTransformsPlan.shouldReuseBinding(sameSpecification: true, sameReference: false))
        XCTAssertTrue(LoomPointerTransformsPlan.shouldRestoreBackground(hadColors: true))
        XCTAssertFalse(LoomPointerTransformsPlan.shouldRestoreBackground(hadColors: false))
    }
}
