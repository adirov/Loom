import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LazyFirstRowProbeTests: LoomUITestCase {
    private func make(rowHeight: Int, count: Int, meta: String = "") throws -> LoomView {
        let view = try loomView("""
        \(meta)
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row { Rect().fill("#3366cc").frame(height: \(rowHeight)).fillWidth() }
            }
        }
        """, width: 300, height: 800, encoded: true)
        keepWindow(view, deferred: true)
        view.runtime.set("rows", .list((0..<count).map { .int($0) }))
        view.updateNow(); view.rustPage?.flushPendingSync(); CATransaction.flush()
        XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true))
        return view
    }

    private func realized(_ view: LoomView) throws -> [Int] {
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        return fe.children.compactMap { $0.locals.last?.asInt }
    }

    func testTallRowsRealiseOnlyWhatTheirMeasuredHeightNeeds() throws {
        let view = try make(rowHeight: 200, count: 200)
        let rows = try realized(view)
        XCTAssertEqual(rows.first, 0)
        XCTAssertGreaterThanOrEqual(rows.count, 4)
        XCTAssertLessThanOrEqual(rows.count, 7)
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertEqual(fe.rowHeightEstimate, 200)
        XCTAssertEqual(fe.rowOffsets[5], 1000)
    }

    func testShortRowsStillFillTheViewport() throws {
        let view = try make(rowHeight: 30, count: 400)
        let rows = try realized(view)
        XCTAssertEqual(rows.first, 0)
        XCTAssertGreaterThanOrEqual(rows.count * 30, 800)
        XCTAssertEqual(rows, Array(0..<rows.count))
    }

    func testLazyMarginMetaSetsTheViewsMargin() throws {
        XCTAssertEqual(try make(rowHeight: 200, count: 20, meta: "meta lazyMargin = 0.5").lazyMargin, 0.5)
        XCTAssertEqual(try make(rowHeight: 200, count: 20).lazyMargin, 1.5)
    }
}
