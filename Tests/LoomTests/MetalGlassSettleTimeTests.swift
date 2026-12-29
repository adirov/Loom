import Foundation
@testable import LoomCore
import XCTest

final class MetalGlassSettleTimeTests: XCTestCase {
    func testASelectedSegmentStopsOnItsFrame() {
        let layout = MetalGlassSegmentedLayout(labels: ["a", "b", "c"], advances: [40, 90, 55], size: .large)
        let lens = MetalGlassSegmentedLens(layout: layout, selected: 0)
        lens.setSelected(1, animated: true, time: 1)
        XCTAssertNotEqual(lens.state(at: 1.1).rect, layout.pillFrames[1])
        XCTAssertEqual(lens.state(at: 3).rect, layout.pillFrames[1])
        XCTAssertFalse(lens.state(at: 3).animating)
    }
}
