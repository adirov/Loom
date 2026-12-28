import XCTest
@testable import LoomUI

final class SplitInteractionPolicyTests: XCTestCase {
    private typealias Policy = SplitInteractionPolicy

    func testSidebarAndResizeCursor() {
        let p = CGPoint(x: 5, y: 3)
        XCTAssertEqual(Policy.sidebar(p, right: true, maxX: 90, fixed: 20, accessory: 4), CGPoint(x: 101, y: 3))
        XCTAssertEqual(Policy.sidebar(p, right: false, maxX: 90, fixed: 20, accessory: 4), p)
        var cursors = 0
        func custom() -> String? { cursors += 1; return "custom" }
        XCTAssertEqual(Policy.resize(custom: custom(), minimized: true, right: true, leftCursor: "L", rightCursor: "R"), "custom")
        XCTAssertEqual(cursors, 1)
        XCTAssertEqual(Policy.resize(custom: nil, minimized: true, right: true, leftCursor: "L", rightCursor: "R"), "L")
        XCTAssertEqual(Policy.resize(custom: nil, minimized: false, right: true, leftCursor: "L", rightCursor: "R"), "R")
    }

    func testTrailing() {
        var events = [String]()
        func visible() -> Bool { events.append("visible"); return true }
        func change(_ target: CGFloat, resizing: Bool) -> Bool? {
            Policy.trailing(target: target, requested: true, resizing: resizing, clear: { events.append("clear") },
                            current: 0, setTarget: { _ in events.append("set") }, visible: visible())
        }
        XCTAssertNil(change(0, resizing: false))
        XCTAssertEqual(events, ["clear"])
        XCTAssertEqual(change(2, resizing: true), false)
        XCTAssertEqual(change(2, resizing: false), true)
        XCTAssertEqual(events, ["clear", "clear", "set", "clear", "set", "visible"])
        var scheduled = 0
        XCTAssertNil(Policy.apply(inLayout: true, needsLayout: true, pane: 1) { scheduled += 1 })
        XCTAssertNil(Policy.apply(inLayout: false, needsLayout: true, pane: 1) { scheduled += 1 })
        XCTAssertEqual(Policy.apply(inLayout: false, needsLayout: false, pane: 1) { scheduled += 1 }, 1)
        XCTAssertEqual(scheduled, 1)
    }

    func testVisibility() {
        var calls = 0
        func window(_ present: Bool) -> Int? { calls += 1; return present ? 1 : nil }
        func visible(_ clock: Bool, _ present: Bool, _ assumed: Bool) -> Bool {
            Policy.visible(clock: clock, window: window(present), assumed: assumed, showing: { _ in false },
                           minimized: { _ in false }, hidden: false, empty: false)
        }
        XCTAssertTrue(visible(true, false, false))
        XCTAssertEqual(calls, 0)
        XCTAssertFalse(visible(false, false, true))
        XCTAssertTrue(visible(false, true, true))
        XCTAssertFalse(visible(false, true, false))
        XCTAssertEqual(calls, 3)
    }
}
