@testable import LoomCore
import XCTest

final class TabGroupPillTests: XCTestCase {
    func testTheMarkerSpringsToTheChoiceAndDroppedTabsEaseIntoPlace() {
        XCTAssertEqual([true, false].map(LoomSegmentsTransition.selectingTab), [.spring(0.4), .immediate])
        XCTAssertEqual([false, true].map(LoomSegmentsTransition.settlingTabs), [.easeOut(0.22), .immediate])
    }
}
