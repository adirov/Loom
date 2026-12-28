import XCTest
@testable import LoomUI

final class LazyTextFindPlanTests: XCTestCase {
    func testDeadlineAndSearchMatch() {
        XCTAssertEqual(LoomLazyTextFindPlan.defaultBatchRows, 8)
        XCTAssertEqual(LoomLazyTextFindPlan.rowBudgetSeconds, 0.008, accuracy: 1e-9)
        XCTAssertEqual(LoomLazyTextFindPlan.maxProjectedElements, 2048)
        let a = UUID()
        let b = UUID()
        XCTAssertTrue(LoomLazyTextFindPlan.matchesSearch(searchID: a, requestedID: a))
        XCTAssertFalse(LoomLazyTextFindPlan.matchesSearch(searchID: a, requestedID: b))
    }
}
