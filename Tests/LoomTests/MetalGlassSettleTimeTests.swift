import Foundation
@testable import LoomCore
import XCTest

final class MetalGlassSettleTimeTests: XCTestCase {
    private func scanned(_ spring: MetalGlassSpring, d0: Double, v0: Double, eps: Double) -> Double {
        var last = -1
        for i in 0...10000 where abs(spring.evaluate(d0: d0, v0: v0, tau: Double(i) * 0.0005).d) >= eps { last = i }
        return Double(last + 1) * 0.0005
    }

    func testTheSettleTimeIsTheLastStepOutsideTheTolerance() {
        let named: [MetalGlassSpring] = [.lift, .drop, .move, .flexPress, .glowRelease, MetalGlassPress.glowFollow]
        let extreme = [(0.3, 0.02), (0.3, 1.0 + 1e-8), (0.3, 1.0 - 1e-8), (0.3, 6), (8, 0.5), (0.3, 0)].map { MetalGlassSpring(response: $0, dampingFraction: $1) }
        for spring in named + extreme {
            for (d0, v0) in [(40.0, 0.0), (-3, 900), (0, -250), (0.1, 0.1)] {
                for eps in [6.1e-4, 0.265, 50] {
                    XCTAssertEqual(spring.settleTime(d0: d0, v0: v0, eps: eps), scanned(spring, d0: d0, v0: v0, eps: eps), "\(spring) \(d0) \(v0) \(eps)")
                }
            }
        }
    }

    func testAToleranceOfZeroNeverSettles() {
        XCTAssertEqual(MetalGlassSpring.move.settleTime(d0: 1, v0: 0, eps: 0), 10001 * 0.0005)
        XCTAssertEqual(MetalGlassSpring.move.settleTime(d0: 0, v0: 0, eps: 0.1), 0)
    }

    func testTheGivenDistanceIsAskedAtEveryStepThatCanCount() {
        XCTAssertEqual(MetalGlassSpring.move.settleTime(eps: 0.5) { $0 < 1 ? 1 : 0 }, 1)
        XCTAssertEqual(MetalGlassSpring.move.settleTime(eps: 0.5) { _ in 0 }, 0)
    }

    func testASelectedSegmentStopsOnItsFrame() {
        let layout = MetalGlassSegmentedLayout(labels: ["a", "b", "c"], advances: [40, 90, 55], size: .large)
        let lens = MetalGlassSegmentedLens(layout: layout, selected: 0)
        lens.setSelected(1, animated: true, time: 1)
        XCTAssertNotEqual(lens.state(at: 1.1).rect, layout.pillFrames[1])
        XCTAssertEqual(lens.state(at: 3).rect, layout.pillFrames[1])
        XCTAssertFalse(lens.state(at: 3).animating)
    }
}
