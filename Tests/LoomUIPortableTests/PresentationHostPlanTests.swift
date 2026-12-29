import XCTest
import LoomGeometry
@testable import LoomUI

final class PresentationHostPlanTests: XCTestCase {
    func testFramesAndLifecycles() {
        let elementFrame = CGRect(x: 20, y: 30, width: 100, height: 50)
        XCTAssertEqual(LoomPresentationHostPlan.originalFrame(elementFrame: elementFrame, offset: CGPoint(x: -5, y: 8)), CGRect(x: 15, y: 38, width: 100, height: 50))
        let snapshot = CGRect(x: 1, y: 2, width: 3, height: 4)
        let launch = CGRect(x: 5, y: 6, width: 7, height: 8)
        XCTAssertEqual(LoomPresentationHostPlan.parkedFrame(snapshotFrame: snapshot, launchFrame: launch), snapshot)
        XCTAssertEqual(LoomPresentationHostPlan.parkedFrame(snapshotFrame: nil, launchFrame: launch), launch)
        XCTAssertTrue(LoomPresentationHostPlan.shouldMaskParked(cornerRadius: 4))
        XCTAssertFalse(LoomPresentationHostPlan.shouldMaskParked(cornerRadius: 0))
        XCTAssertTrue(LoomPresentationHostPlan.shouldReleaseOverlay(usesOverlay: false, hasDropAnimation: false))
        XCTAssertFalse(LoomPresentationHostPlan.shouldReleaseOverlay(usesOverlay: true, hasDropAnimation: false))
        XCTAssertFalse(LoomPresentationHostPlan.shouldReleaseOverlay(usesOverlay: false, hasDropAnimation: true))
        XCTAssertFalse(LoomPresentationHostPlan.shouldFadeStandIn(now: 1.0, until: 2.0, hasVisiblePixels: false))
        XCTAssertTrue(LoomPresentationHostPlan.shouldFadeStandIn(now: 2.0, until: 2.0, hasVisiblePixels: false))
        XCTAssertTrue(LoomPresentationHostPlan.shouldFadeStandIn(now: 1.0, until: 2.0, hasVisiblePixels: true))
    }
}
