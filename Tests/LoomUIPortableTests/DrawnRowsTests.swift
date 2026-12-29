import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class DrawnRowsTests: XCTestCase {
    private var session: LoomLayoutSession!
    private let window = LoomDrawnRows(createMargin: 100, keepMargin: 300, prefetchSlack: 50, deferredDetach: 2)

    private func rows(_ source: String, rightToLeft: Bool = false) throws -> Element {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
        for index in 0..<rows.rowCount { session.runtime.realize(rows, row: index) }
        _ = session.runtime.flush()
        session.engine.rightToLeft = rightToLeft
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200), realizedRowsOnly: true)
        return rows
    }

    private func column(_ rows: Int = 100, _ modifier: String = "") throws -> Element {
        try self.rows("ScrollView { List(spacing: 0) { for n in range(\(rows)) key n { Rect().frame(width: 200, height: 20)\(modifier) } }.padding(top: 10) }")
    }

    private func screen(_ y: CGFloat) -> CGRect { CGRect(x: 0, y: y, width: 200, height: 200) }

    private func settle(_ rows: Element, at y: CGFloat, by window: LoomDrawnRows? = nil) {
        let window = window ?? self.window, viewport = screen(y)
        rows.renderedRange = LoomDrawnRows.range(of: rows, in: viewport, margin: window.keepMargin)
        rows.createdRange = LoomDrawnRows.surelyCreated(LoomDrawnRows.range(of: rows, in: viewport, margin: window.createMargin))
        rows.createdSpan = window.createdSpan(of: rows, in: viewport, revisit: false).span
        rows.touched = false
        rows.dirty = []
        for case let row? in rows.lazyRows ?? [] { for view in row.layoutChildren { view.rendered = true } }
    }

    private func remove(_ range: Range<Int>, from rows: Element) {
        for index in range { rows.lazyRows?[index] = nil }
        rows.children = rows.lazyRows?.compactMap { $0 } ?? []
    }

    func testTheRangeHoldsEveryRowInTheMarginAndOneMoreOnEachSide() throws {
        let rows = try column()
        XCTAssertEqual(LoomDrawnRows.range(of: rows, in: screen(410), margin: 0), 19..<31)
        XCTAssertEqual(LoomDrawnRows.range(of: rows, in: screen(415), margin: 0), 20..<32)
        XCTAssertEqual(LoomDrawnRows.range(of: rows, in: screen(410), margin: 100), 14..<36)
        XCTAssertEqual(LoomDrawnRows.range(of: rows, in: screen(0), margin: 100), 0..<16)
        XCTAssertEqual(LoomDrawnRows.range(of: rows, in: screen(5000), margin: 0), 99..<100)
        XCTAssertEqual(LoomDrawnRows.range(of: rows, in: screen(-900), margin: 0), 0..<1)
    }

    func testAHorizontalListCountsFromItsReadingEdgeAndAGridFromItsRow() throws {
        let line = "ScrollView(.horizontal) { HList(spacing: 0) { for n in range(20) key n { Rect().frame(width: 50, height: 40) } }.padding(leading: 10) }"
        let left = try rows(line)
        XCTAssertEqual(LoomDrawnRows.range(of: left, in: CGRect(x: 210, y: 0, width: 200, height: 40), margin: 0), 3..<9)
        let right = try rows(line, rightToLeft: true)
        let width = try XCTUnwrap(right.layoutParent).frame.width
        XCTAssertEqual(LoomDrawnRows.range(of: right, in: CGRect(x: width - 410, y: 0, width: 200, height: 40), margin: 0), 3..<9)
        let grid = try rows("ScrollView { LazyGrid(columns: 4, spacing: 0) { for n in range(80) key n { Rect().frame(height: 20) } } }")
        XCTAssertEqual(LoomDrawnRows.range(of: grid, in: screen(110), margin: 0).lowerBound % 4, 0)
    }

    func testRangesAreMergedCutAndSubtracted() {
        XCTAssertEqual(LoomDrawnRows.surelyCreated(2..<9), 3..<8)
        XCTAssertEqual(LoomDrawnRows.surelyCreated(2..<9, edge: 3), 5..<6)
        XCTAssertEqual(LoomDrawnRows.surelyCreated(2..<4), 2..<2)
        XCTAssertEqual(LoomDrawnRows.merge(2..<5, 5..<9), 2..<9)
        XCTAssertEqual(LoomDrawnRows.merge(2..<5, 6..<9), 6..<9)
        XCTAssertEqual(LoomDrawnRows.merge(7..<7, 1..<3), 1..<3)
        XCTAssertEqual(LoomDrawnRows.excluding([4, 40], from: 0..<20), 5..<20)
        XCTAssertEqual(LoomDrawnRows.excluding([15, 3], from: 0..<20), 4..<15)
        XCTAssertEqual(LoomDrawnRows.subtract(0..<10, 3..<6), [0..<3, 6..<10])
        XCTAssertEqual(LoomDrawnRows.subtract(3..<6, 0..<10), [])
        XCTAssertEqual(LoomDrawnRows.subtract(3..<6, 6..<10), [3..<6])
        XCTAssertEqual(LoomDrawnRows.subtract(5..<5, 0..<3), [])
    }

    func testTheCreatedSpanGrowsOnlyWithWhatIsStillNear() throws {
        let rows = try column()
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: true).span, 300...700)
        rows.createdSpan = 350...650
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: true).span, 300...700)
        rows.createdSpan = 0...650
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: true).span, 100...700)
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: false).span, 300...700)
        rows.createdSpan = 350...5000
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: true).span, 300...900)
        rows.createdSpan = 0...250
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: true).span, 300...700)
        rows.createdSpan = 140...860
        XCTAssertFalse(window.createdSpan(of: rows, in: screen(400), revisit: true).projects)
        rows.createdSpan = 5000...6000
        XCTAssertEqual(window.createdSpan(of: rows, in: screen(400), revisit: true).span, 300...700)
        XCTAssertTrue(window.createdSpan(of: rows, in: screen(400), revisit: true).projects)
        rows.createdSpan = 0...2000
        XCTAssertFalse(window.createdSpan(of: rows, in: screen(400), revisit: true).projects)
        let same = LoomDrawnRows(createMargin: 300, keepMargin: 300, prefetchSlack: 0, deferredDetach: 2)
        XCTAssertFalse(same.createdSpan(of: rows, in: screen(400), revisit: false).projects)
    }

    func testAListMovesWithoutAWalkWhileItsRowsCoverTheScreen() throws {
        let rows = try column()
        func covers(_ y: CGFloat, reach: CGRect? = nil, padding: CGFloat = 0, margin: CGFloat = 0, keep: CGFloat = 20) -> LoomDrawnRows.Coverage? {
            window.coverage(of: rows, in: screen(y), reach: reach, padding: padding, margin: margin, lazyKeep: keep)
        }
        settle(rows, at: 400)
        XCTAssertEqual(covers(400), LoomDrawnRows.Coverage(prefetches: false, projects: true))
        XCTAssertEqual(covers(400, margin: 1)?.prefetches, true)
        XCTAssertEqual(covers(400, keep: 0)?.prefetches, true, "rows far away are still built")
        rows.createdSpan = 390...610
        XCTAssertNil(covers(420), "past the created span")
        rows.createdSpan = 0...2000
        XCTAssertEqual(covers(400), LoomDrawnRows.Coverage())
        XCTAssertEqual(covers(400, reach: screen(1900))?.projects, true)
        XCTAssertEqual(covers(440)?.projects, true)
        XCTAssertNil(covers(500), "too many rows have left")
        let missing = try XCTUnwrap(rows.lazyRows?[27])
        missing.layoutChildren.first?.rendered = false
        XCTAssertNotNil(covers(400), "a created row is trusted")
        rows.createdRange = 0..<0
        XCTAssertNil(covers(400))
        missing.layoutChildren.first?.rendered = true
        XCTAssertNotNil(covers(400))
        remove(36..<37, from: rows)
        XCTAssertEqual(covers(400), LoomDrawnRows.Coverage())
        XCTAssertEqual(covers(400, padding: 1)?.prefetches, true, "a row of the padding is missing")
        remove(0..<14, from: rows)
        XCTAssertEqual(covers(400, keep: 0)?.prefetches, true, "rows below are still built")
        remove(45..<100, from: rows)
        XCTAssertEqual(covers(400, keep: 1), LoomDrawnRows.Coverage())
        remove(25..<26, from: rows)
        rows.createdRange = 15..<35
        XCTAssertNil(covers(400), "a visible row is missing")
        rows.createdSpan = nil
        XCTAssertNil(covers(400))
    }

    func testAListOfSeveralPartsMovesOnlyWhenEveryPartIsReady() throws {
        let rows = try column(), list = try XCTUnwrap(rows.layoutParent)
        func covers(_ y: CGFloat, by window: LoomDrawnRows? = nil, padding: CGFloat = 0, margin: CGFloat = 0, keep: CGFloat = 20) -> LoomDrawnRows.Coverage? {
            (window ?? self.window).coverage(ofList: list, in: screen(y), reach: nil, padding: padding, margin: margin, lazyKeep: keep, skipsGrids: true)
        }
        settle(rows, at: 400)
        rows.createdSpan = 0...2000
        XCTAssertEqual(covers(400), LoomDrawnRows.Coverage())
        XCTAssertEqual(covers(440)?.projects, true)
        XCTAssertEqual(covers(400, keep: 0)?.prefetches, true)
        remove(0..<14, from: rows)
        XCTAssertEqual(covers(400, keep: 0)?.prefetches, true)
        remove(38..<39, from: rows)
        XCTAssertNotNil(covers(400))
        XCTAssertNil(covers(400, padding: 1))
        XCTAssertNil(covers(400, margin: 1))
        for index in 0..<100 { session.runtime.realize(rows, row: index) }
        let whole = LoomDrawnRows(createMargin: 300, keepMargin: 300, prefetchSlack: 50, deferredDetach: 2)
        settle(rows, at: 400, by: whole)
        XCTAssertNotNil(covers(400, by: whole))
        XCTAssertNil(covers(440, by: whole), "without a creation margin no row may leave")
        settle(rows, at: 400)
        rows.touched = true
        XCTAssertNil(covers(400))
        rows.touched = false
        rows.dirty = .children
        XCTAssertNil(covers(400))
    }

    func testAStickyHeaderHasToBeDrawn() throws {
        let rows = try column(100, ".sticky(n % 10 == 0)")
        session.runtime.root.scrollOffset.y = 410
        settle(rows, at: 410)
        XCTAssertTrue(LoomDrawnRows.stickyHeaderIsDrawn(rows, in: screen(410)))
        XCTAssertTrue(LoomDrawnRows.canMove(rows, in: screen(410), skipsGrids: true))
        XCTAssertFalse(LoomDrawnRows.canMove(rows, in: screen(410), skipsGrids: false))
        let pinned = try XCTUnwrap(rows.lazyRows?[20])
        pinned.layoutChildren.first?.rendered = false
        XCTAssertFalse(LoomDrawnRows.stickyHeaderIsDrawn(rows, in: screen(410)))
        XCTAssertFalse(LoomDrawnRows.canMove(rows, in: screen(410), skipsGrids: true))
        session.runtime.root.scrollOffset.y = 710
        XCTAssertTrue(LoomDrawnRows.stickyHeaderIsDrawn(rows, in: screen(710)))
        rows.pinnedRow = (row: pinned, dy: 4)
        XCTAssertFalse(LoomDrawnRows.stickyHeaderIsDrawn(rows, in: screen(710)), "the pinned header is missing")
        XCTAssertTrue(LoomDrawnRows.canMove(try column(), in: screen(410), skipsGrids: false))
    }

    func testANestedListIsWalkedWhenItsWindowLeavesWhatWasCreated() throws {
        let rows = try rows("ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 150); List(spacing: 0) { for n in range(100) key n { Rect().frame(width: 200, height: 20) } } } }")
        let list = try XCTUnwrap(rows.layoutParent)
        XCTAssertEqual(list.frame.minY, 150)
        settle(rows, at: 400)
        rows.createdRange = 0..<100
        XCTAssertFalse(window.moves(list, in: screen(550)))
        XCTAssertTrue(window.moves(list, in: screen(400)), "rows below have left")
        XCTAssertTrue(window.moves(list, in: screen(670)), "rows above have left")
        rows.createdRange = 15..<34
        XCTAssertTrue(window.moves(list, in: screen(550)))
        rows.createdRange = 0..<100
        rows.touched = true
        XCTAssertTrue(window.moves(list, in: screen(550)))
    }
}
