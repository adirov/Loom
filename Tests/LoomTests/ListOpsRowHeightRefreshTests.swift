import XCTest
import LoomCompiler
@testable import LoomCore

final class ListOpsRowHeightRefreshTests: XCTestCase {
    func testVisibleLayoutUsesTheSameSessionForAnActionAndAHostEdit() throws {
        let document = try LoomCompiler.compile("state rows = [1, 2]\nList { for row in rows key row { Rect().height(row) } }\non add() { rows.append(3) }")
        let layout = LoomLayoutSession(document: document, measurer: FixedMeasurer(), trust: .app, visibleRowsOnly: true)
        let page = try XCTUnwrap(layout.runtime.pageSession)
        XCTAssertTrue(layout.runtime.handle("add"))
        XCTAssertEqual(page.read(0), .list([.int(1), .int(2), .int(3)]))
        XCTAssertTrue(layout.runtime.applyListOps("rows", [.remove(key: .int(2))]))
        XCTAssertEqual(page.read(0), .list([.int(1), .int(3)]))
        XCTAssertTrue(page === layout.runtime.pageSession)
    }

    func testCompactStateAndStructuralListOpsRefreshUnrealizedHeights() throws {
        try checkCompactState(with: [.remove(key: 1), .insert(at: 1, record: ["id": 4, "extra": 7])],
                              expectedKeys: [2, 4, 3], expectedHeights: [22, 27, 23])
    }

    func testCompactStateAndListPatchRefreshUntouchedUnrealizedHeights() throws {
        try checkCompactState(with: [.patch(key: 2, fields: ["extra": 8])],
                              expectedKeys: [1, 2, 3], expectedHeights: [21, 28, 23])
    }

    private func checkCompactState(with ops: [LoomListOp], expectedKeys: [Int], expectedHeights: [CGFloat]) throws {
        let runtime = try loomRuntime("""
            state compact = false
            state rows = [["id": 1, "extra": 1], ["id": 2, "extra": 2], ["id": 3, "extra": 3]]
            ScrollView {
                List(spacing: 0) {
                    for row in rows key row.id {
                        Rect().frame(height: (compact ? 20 : 40) + row.extra)
                    }.rowHeight((compact ? 20 : 40) + row.extra)
                }
            }
            """, trust: .app)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let engine = LoomHostLayout(measurer: ZeroMeasurer())
        let size = CGSize(width: 320, height: 72)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertTrue(list.offsetsValid)
        XCTAssertEqual(list.rowHeights, [41, 42, 43])
        XCTAssertTrue(try XCTUnwrap(list.lazyRows).allSatisfy { $0 == nil })

        runtime.set("compact", .bool(true))
        XCTAssertTrue(runtime.applyListOps("rows", ops))
        _ = runtime.flush()
        engine.placePage(runtime, in: size, realizedRowsOnly: true)

        XCTAssertEqual(runtime.rowKeys(list), expectedKeys.map(Value.int))
        XCTAssertEqual(list.rowHeights, expectedHeights)
        XCTAssertEqual(list.rowOffsets, [0, expectedHeights[0], expectedHeights[0] + expectedHeights[1]])
        XCTAssertTrue(try XCTUnwrap(list.lazyRows).allSatisfy { $0 == nil })
    }
}
