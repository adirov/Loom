import XCTest
@testable import LoomCore
@testable import LoomUI

final class BusyStateTests: XCTestCase {
    func testHiddenBranchesDoNotCountAsBusy() {
        func node() -> Element { Element(node: 0, kind: .button) }
        let root = node(), hidden = node(), busy = node(), sibling = node()
        root.children = [hidden, sibling]
        hidden.children = [busy]
        busy.updateStyle { $0.busy = true }
        XCTAssertTrue(LoomBusyAnnouncement.containsBusy(root))
        hidden.updateStyle { $0.hidden = true }
        XCTAssertFalse(LoomBusyAnnouncement.containsBusy(root))
        sibling.updateStyle { $0.busy = true }
        XCTAssertTrue(LoomBusyAnnouncement.containsBusy(root))
    }

    func testOnlyFirstHoldAndLastReleaseChangeActivity() {
        var states: [Bool] = []
        let spinner = LoomSpinnerBinding { states.append($0) }
        let first = spinner.holdToken()
        let second = spinner.holdToken()
        first()
        first()
        XCTAssertTrue(spinner.isActive)
        XCTAssertEqual(states, [true])
        second()
        XCTAssertFalse(spinner.isActive)
        XCTAssertEqual(states, [true, false])
    }

    func testCancellationRegisteredDuringCancelWaitsForNextCall() {
        let spinner = LoomSpinnerBinding { _ in }
        var events: [Int] = []
        spinner.bindCancel {
            events.append(1)
            spinner.bindCancel { events.append(3) }
        }
        spinner.bindCancel { events.append(2) }
        spinner.cancel()
        XCTAssertEqual(events, [1, 2])
        spinner.cancel()
        spinner.cancel()
        XCTAssertEqual(events, [1, 2, 3])
    }

    func testThrowingNestedOperationRestoresPreviousBinding() {
        enum Failure: Error { case expected }
        let outer = LoomSpinnerBinding { _ in }
        let previous = LoomSpinnerBinding.current
        LoomSpinnerBinding.during(outer) {
            do {
                try LoomSpinnerBinding.during(nil) {
                    XCTAssertNil(LoomSpinnerBinding.current)
                    throw Failure.expected
                }
            } catch {
                XCTAssertTrue(LoomSpinnerBinding.current === outer)
            }
        }
        XCTAssertTrue(LoomSpinnerBinding.current === previous)
    }
}
