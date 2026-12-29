import XCTest
@testable import LoomUI

final class ButtonStatePlanTests: XCTestCase {
    func testFeedbackRules() {
        XCTAssertTrue(LoomButtonStatePlan.defaultFeedback(enabled: true, disabled: false, isButton: true, hasOnTap: false, role: ""))
        XCTAssertTrue(LoomButtonStatePlan.defaultFeedback(enabled: true, disabled: false, isButton: false, hasOnTap: true, role: "button"))
        XCTAssertFalse(LoomButtonStatePlan.defaultFeedback(enabled: true, disabled: true, isButton: true, hasOnTap: true, role: "button"))
        XCTAssertFalse(LoomButtonStatePlan.defaultFeedback(enabled: false, disabled: false, isButton: true, hasOnTap: true, role: "button"))
        XCTAssertTrue(LoomButtonStatePlan.defaultHoverFeedback(hoverFallback: true, defaultFeedback: true))
        var evaluated = false
        func evalFeedback() -> Bool {
            evaluated = true
            return true
        }
        XCTAssertFalse(LoomButtonStatePlan.defaultHoverFeedback(hoverFallback: false, defaultFeedback: evalFeedback()))
        XCTAssertFalse(evaluated)
        XCTAssertTrue(LoomButtonStatePlan.skipsBackgroundForControl(isSlider: false, isProgress: true, isStepSlider: false))
        XCTAssertFalse(LoomButtonStatePlan.skipsBackgroundForControl(isSlider: false, isProgress: false, isStepSlider: false))
    }
}
