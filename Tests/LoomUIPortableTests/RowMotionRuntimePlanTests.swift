import XCTest
@testable import LoomCore
import LoomGeometry
@testable import LoomUI

final class RowMotionRuntimePlanTests: XCTestCase {
    func testKeysAndGuards() {
        XCTAssertEqual(LoomRowMotionRuntimePlan.positionKey, "tableRowResize.position")
        XCTAssertEqual(LoomRowMotionRuntimePlan.verticalDirection(isFlipped: true), 1)
        XCTAssertEqual(LoomRowMotionRuntimePlan.verticalDirection(isFlipped: false), -1)
        let frame = CGRect(x: 5, y: 10, width: 20, height: 30)
        XCTAssertEqual(LoomRowMotionRuntimePlan.shiftedFrame(frame, held: 0), frame)
        XCTAssertEqual(LoomRowMotionRuntimePlan.shiftedFrame(frame, held: 12), CGRect(x: 5, y: 22, width: 20, height: 30))
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: true, isFirst: true))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: false, isFirst: true))
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: false, isFirst: false))
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldHoldInner(reshaped: true, entering: false, hasInner: true))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldHoldInner(reshaped: true, entering: true, hasInner: true))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldHoldInner(reshaped: false, entering: false, hasInner: true))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldHoldInner(reshaped: true, entering: false, hasInner: false))
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldRunEnd(hasMotion: true, hasFading: false, rescaling: false))
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldRunEnd(hasMotion: false, hasFading: true, rescaling: false))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldRunEnd(hasMotion: true, hasFading: true, rescaling: true))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldRunEnd(hasMotion: false, hasFading: false, rescaling: false))
        XCTAssertEqual(LoomRowMotionRuntimePlan.liftedAncestorLimit, 6)
        let chain = (0..<8).map { Element(node: Int32($0), kind: .vstack) }
        for index in 1..<chain.count { chain[index].parent = chain[index - 1] }
        let leaf = chain[7]
        XCTAssertTrue(LoomRowMotionRuntimePlan.isRowLifted(leaf) { $0 === chain[7] })
        XCTAssertTrue(LoomRowMotionRuntimePlan.isRowLifted(leaf) { $0 === chain[2] })
        XCTAssertFalse(LoomRowMotionRuntimePlan.isRowLifted(leaf) { $0 === chain[1] })
    }
}
