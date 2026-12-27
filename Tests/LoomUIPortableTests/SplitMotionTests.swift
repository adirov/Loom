import LoomCore
@testable import LoomUI
import XCTest

final class SplitMotionTests: XCTestCase {
    private func curve(_ points: [Double]) -> LoomTimingCurve {
        LoomTimingCurve(LoomRecord(["curve": .list(points.map { .double($0) })]), "curve")
    }

    private func reference(_ p: [Double], _ x: Double) -> Double {
        func axis(_ t: Double, _ a: Double, _ b: Double) -> Double { 3 * (1 - t) * (1 - t) * t * a + 3 * (1 - t) * t * t * b + t * t * t }
        var low = 0.0, high = 1.0
        for _ in 0..<60 {
            let middle = (low + high) / 2
            if axis(middle, p[0], p[2]) < x { low = middle } else { high = middle }
        }
        return axis(low, p[1], p[3])
    }

    func testCurveFollowsItsControlPoints() {
        for points in [[0, 0, 0.58, 1], [0.25, 0.1, 0.25, 1], [0.42, 0, 1, 1], [0, 0, 1, 1], [1, 0, 0, 1]] {
            let curve = self.curve(points)
            XCTAssertEqual(curve.value(at: 0), 0, accuracy: 0.001)
            XCTAssertEqual(curve.value(at: 1), 1, accuracy: 0.001)
            for step in 1..<20 {
                let x = Double(step) / 20
                XCTAssertEqual(curve.value(at: x), reference(points, x), accuracy: 0.02, "\(points) at \(x)")
            }
        }
    }

    func testTweenRunsFromTheStartValueAndCompletesOnce() {
        var values: [CGFloat] = [], completions = 0
        let tween = LoomSplitTween(duration: 0.2, from: 100, to: 300, curve: curve([0, 0, 1, 1]), start: 50,
                                   update: { values.append($0) }, completion: { completions += 1; XCTAssertEqual(values.last, 300) })
        XCTAssertEqual(values, [100], "the start value is applied before the first frame")
        tween.step(49)
        XCTAssertEqual(values.last, 100)
        tween.step(50.1)
        XCTAssertEqual(values.last ?? 0, 200, accuracy: 0.5)
        XCTAssertFalse(tween.completed)
        tween.step(51)
        tween.step(52)
        XCTAssertEqual(values.count, 4, "a completed tween ignores later frames")
        XCTAssertEqual(completions, 1)
        XCTAssertTrue(tween.completed)
    }
}
