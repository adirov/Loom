import AppKit
import XCTest
@testable import LoomCore
@testable import LoomUI

final class RowHeightHintTests: LoomUITestCase {
    private func place(_ view: LoomView, _ keys: ClosedRange<Int>) throws {
        view.runtime.set("rows", .list(keys.map { .record(["k": .int($0), "h": .double(Self.height($0))]) }))
        view.updateNow(); view.rustPage?.flushPendingSync(); CATransaction.flush()
        XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true))
    }
    private static func height(_ k: Int) -> Double { Double(30 + (k * 37) % 90) }

    private func make(hint: Bool, keys: ClosedRange<Int>) throws -> LoomView {
        let view = try loomView("""
        state rows = []
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for row in rows key row.k { Rect().fill("#3366cc").frame(height: row.h).fillWidth() }
            }
        }
        """, width: 300, height: 400, encoded: true)
        if hint { view.runtime.rowHeightHint = { _, item in
            guard case let .record(row) = item else { return nil }
            return row["h"]?.asDouble.map { CGFloat($0) }
        } }
        keepWindow(view, deferred: true)
        try place(view, keys)
        return view
    }

    private func exactOffsets(_ keys: ClosedRange<Int>) -> [CGFloat] {
        var y: CGFloat = 0
        return keys.map { k in defer { y += CGFloat(Self.height(k)) }; return y }
    }

    private func total(_ keys: ClosedRange<Int>) -> CGFloat { keys.reduce(0) { $0 + CGFloat(Self.height($1)) } }

    func testHintedListKnowsEveryOffsetBeforeRealisingRows() throws {
        let view = try make(hint: true, keys: 1...400)
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertLessThan(fe.children.count, 100)
        XCTAssertEqual(fe.rowOffsets, exactOffsets(1...400))
        XCTAssertEqual(scroll.contentSize.height, total(1...400))
        XCTAssertEqual(scroll.scrollOffset.y, total(1...400) - 400)
    }

    func testWithoutAHintUnrealisedRowsAreEstimated() throws {
        let view = try make(hint: false, keys: 1...400)
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertNotEqual(scroll.contentSize.height, total(1...400))
    }

    func testScrollingUpThroughHintedRowsMovesByExactlyTheDelta() throws {
        let view = try make(hint: true, keys: 1...400)
        let scroll = try XCTUnwrap(view.firstScroll())
        let height = scroll.contentSize.height
        var expected = scroll.scrollOffset.y
        for _ in 0...Int(height / 45) + 1 {
            view.scroll(scroll, by: -45)
            CATransaction.flush()
            expected = max(0, expected - 45)
            XCTAssertEqual(scroll.scrollOffset.y, expected, accuracy: 0.001)
            XCTAssertEqual(scroll.contentSize.height, height)
        }
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testEditsHintTheRowsTheyAdd() throws {
        let view = try make(hint: true, keys: 101...400)
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let scroll = try XCTUnwrap(view.firstScroll())
        try place(view, 1...400)
        XCTAssertEqual(fe.rowOffsets, exactOffsets(1...400))
        XCTAssertEqual(scroll.contentSize.height, total(1...400))
        try place(view, 1...401)
        XCTAssertEqual(fe.rowOffsets, exactOffsets(1...401))
        XCTAssertEqual(scroll.contentSize.height, total(1...401))
        XCTAssertEqual(scroll.scrollOffset.y, total(1...401) - 400)
    }
}
