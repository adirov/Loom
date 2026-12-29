import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class LazyRowWindowTests: XCTestCase {
    private var session: LoomLayoutSession!

    private func list(_ source: String, without removed: [Int] = []) throws -> Element {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
        for index in 0..<list.rowCount { session.runtime.realize(list, row: index) }
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200), realizedRowsOnly: true)
        for index in removed { session.runtime.unrealize(list, row: index) }
        return list
    }

    private func column(_ rows: Int = 100, spacing: Int = 0, without removed: [Int] = []) throws -> Element {
        try list("ScrollView { List(spacing: \(spacing)) { for n in range(\(rows)) key n { Rect().frame(width: 200, height: 20) } } }", without: removed)
    }

    private func stale(_ list: Element, _ lower: CGFloat, _ upper: CGFloat, pinned: Int = -1, retained: Int = -1, selected: Int? = nil, limit: Int = 100) -> [Int]? {
        LoomStaleRows(in: list, offsets: list.rowOffsets, lower: lower, upper: upper)?
            .indices(in: list, limit: limit, inUse: selected.map { [list.lazyRows?[$0]].compactMap { $0 } } ?? []) { $0 == pinned || $0 == retained }
    }

    func testARowKeepsItsScrolledStripOnlyForItselfAndNotWithoutLimit() throws {
        let list = try list("state rows = range(300)\nScrollView { List(spacing: 0) { for n in rows key n { ScrollView(.horizontal) { HStack { Text(str(n)); Rect().frame(width: 900, height: 20) } }.frame(width: 200, height: 20) } } }")
        func strip(_ index: Int) -> Element? { list.lazyRows?[index]?.children.first }
        func strips() -> [Int] { (0..<list.rowCount).filter { (strip($0)?.scrollPosition ?? 0) > 0 } }
        for index in 0..<list.rowCount { strip(index)?.scrollPosition = 40 }
        let far = try XCTUnwrap(stale(list, 4000, 4200, limit: .max))
        XCTAssertEqual(Set(0..<300).subtracting(far), Set(167..<243), "the shown rows and the 64 nearest to them")
        for index in far { session.runtime.unrealize(list, row: index) }
        XCTAssertEqual(strips(), Array(167..<243))
        session.runtime.set("rows", .list((1000..<1200).map { .int($0) } + [.int(170)]))
        _ = session.runtime.flush()
        for index in 0..<list.rowCount { session.runtime.realize(list, row: index) }
        XCTAssertEqual(strips(), [200], "only the row that is still there keeps its place")
    }

    func testTheSearchFindsTheSameRowAsAWalkFromTheTop() {
        let offsets: [CGFloat] = [0, 12, 12, 12, 30.5, 31, 80, 80, 200]
        for y in stride(from: CGFloat(-5), through: 210, by: 0.5) {
            let next = offsets.firstIndex { $0 >= y } ?? offsets.count
            XCTAssertEqual(LoomRowSearch.first(atOrAfter: y, in: offsets), next, "\(y)")
        }
        XCTAssertEqual(LoomRowSearch.first(atOrAfter: 4, in: []), 0)
    }

    func testAWindowIncludesPaddingOnBothSidesOfTheViewport() {
        let window = LoomRowWindow(top: 1000, viewport: 400, padding: 0.25)
        XCTAssertEqual([window.lower, window.upper], [900, 1500])
        let unpadded = LoomRowWindow(top: 1000, viewport: 400, padding: 0)
        XCTAssertEqual([unpadded.lower, unpadded.upper], [1000, 1400])
    }

    func testAWindowStartsOneRowEarlyAndAGridAtTheFirstCellOfItsRow() throws {
        let column = try column()
        XCTAssertEqual(column.row(before: 410), 20)
        XCTAssertEqual(column.row(before: 400), 19)
        XCTAssertEqual(column.row(before: -50), 0)
        let grid = try list("ScrollView { LazyGrid(columns: 4, spacing: 0) { for n in range(80) key n { Rect().frame(height: 20) } } }")
        XCTAssertEqual(LoomRowSearch.first(atOrAfter: 110, in: grid.rowOffsets), 24)
        XCTAssertEqual(grid.row(before: 110), 20)
    }

    func testRowsOutsideTheKeptRangeAreGivenBackFromTheFarEnds() throws {
        let list = try column(without: Array(0..<20) + Array(60..<100))
        XCTAssertNil(stale(list, 400, 1180))
        XCTAssertEqual(stale(list, 500, 1000), [20, 21, 22, 23, 59, 58, 57, 56, 55, 54, 53, 52, 51])
        XCTAssertEqual(stale(list, 500, 1000, limit: 6), [20, 21, 22, 23, 59, 58])
        XCTAssertEqual(stale(list, 500, 1000, limit: 2), [20, 21])
        XCTAssertEqual(stale(list, 500, 1000, pinned: 20, retained: 22, selected: 58), [21, 23, 59, 57, 56, 55, 54, 53, 52, 51])
        XCTAssertEqual(stale(list, 2000, 3000), Array(20..<60))
        XCTAssertEqual(stale(list, 0, 100), Array((20..<60).reversed()))
    }

    func testAFewScatteredRowsAreGivenBackWithoutAWalkOverTheGap() throws {
        let list = try column(200, without: Array(1..<120) + Array(122..<200))
        XCTAssertEqual(list.children.count, 3)
        XCTAssertEqual(stale(list, 2400, 2420), [0])
        XCTAssertEqual(stale(list, 0, 10), [120, 121])
        XCTAssertEqual(stale(list, 0, 10, pinned: 120), [121])
        XCTAssertEqual(stale(list, 0, 10, limit: 1), [120])
        XCTAssertEqual(stale(list, 0, 10, retained: 120, selected: 121), [])
    }

    func testOverlappingRowsAreAlwaysLookedAt() throws {
        let list = try column(30, spacing: -5)
        XCTAssertEqual(stale(list, -100, 5000), [])
        XCTAssertNil(stale(try column(30, spacing: 5), -100, 5000))
    }

    func testTheFirstRowOnScreenIsTheOneThatHoldsTheScrollPosition() throws {
        let list = try list("ScrollView { List(spacing: 0) { for n in range(40) key n { Rect().frame(width: 200, height: n % 5 == 0 ? 0 : 20) } } }", without: [12])
        func shown(_ y: CGFloat, skipping skipped: Int = -1) -> Value? {
            LoomRowSearch.firstShown(in: list, from: y, height: 200) { row in
                let index = row.locals.last?.asInt ?? -1
                return index == skipped ? nil : .int(index)
            }?.key
        }
        XCTAssertEqual(shown(0), .int(1))
        XCTAssertEqual(LoomRowSearch.firstShown(in: list, from: 47, height: 200) { _ in .null }?.offset, 40)
        XCTAssertEqual(shown(59), .int(3))
        XCTAssertEqual(shown(59.5), .int(4))
        XCTAssertEqual(shown(80), .int(6))
        XCTAssertEqual(shown(47, skipping: 3), .int(4))
        XCTAssertEqual(shown(190), .int(13))
        XCTAssertNil(shown(-300))
        XCTAssertNil(shown(9000))
        let spaced = try self.list("ScrollView { List(spacing: 10) { for n in range(9) key n { Rect().frame(width: 200, height: n % 2 == 0 ? 20 : 0) } } }")
        XCTAssertEqual(LoomRowSearch.firstShown(in: spaced, from: 19.8, height: 200) { $0.locals.last }?.offset, 40, "a row without a height is not on screen")
    }
}
