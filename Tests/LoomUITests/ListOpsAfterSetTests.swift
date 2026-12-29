import XCTest
import LoomCompiler
import LoomCore
import LoomUI

final class ListOpsAfterSetTests: XCTestCase {
    func testUnhintedOpsFollowFullSetAndKeepOtherRecordFields() throws {
        let view = LoomView(document: try LoomCompiler.compile("""
        state data = ["rows": [], "other": []]
        ScrollView {
            List {
                for row in data.rows key row.id { Text(row.title).id(row.id) }
                for item in data.other key item.id { Text(item.title).id(item.id) }
            }
        }
        """), frame: CGRect(x: 0, y: 0, width: 360, height: 240), trust: .app)
        func row(_ id: Int, _ title: String) -> Value {
            .record(["id": .int(id), "title": .string(title)])
        }
        let runtime = view.runtime
        let rows = (0..<10_000).map { row($0, "before") }
        let other = row(-1, "other")
        runtime.set("data", .record(["rows": .list(rows), "other": .list([other])]))
        var ops: [LoomListOp] = (9_500..<10_000).map {
            .patch(key: .int($0), fields: ["title": .string("after")])
        }
        ops.append(.patch(key: .int(9_998), fields: ["id": .int(10_001)]))
        ops.append(.update(key: .int(10_001), record: row(10_001, "renamed")))
        XCTAssertTrue(runtime.applyListOps("data", field: "rows", ops))
        XCTAssertTrue(runtime.applyListOps("data", field: "rows", [
            .patch(key: .int(9_500), fields: ["id": .int(10_000)]),
            .move(key: .int(10_000), to: 1, from: 0),
            .remove(key: .int(9_999)),
        ]))
        XCTAssertFalse(runtime.applyListOps("data", field: "rows", [
            .patch(key: .int(10_000), fields: ["title": .string("temporary")]),
            .patch(key: .int(10_000), fields: ["title": .string("after")]),
        ]))
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        var expected = rows
        for index in 9_500..<10_000 { expected[index] = row(index, "after") }
        expected[9_998] = row(10_001, "renamed")
        expected.remove(at: 9_500)
        expected.insert(row(10_000, "after"), at: 1)
        expected.removeLast()
        XCTAssertEqual(runtime.value(of: "data"), .record(["rows": .list(expected), "other": .list([other])]))
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertEqual(list.rowCount, expected.count)
        XCTAssertNotNil(runtime.realize(list, row: 1))
    }

    func testDuplicateKeysKeepHintAndFirstMatchSemantics() throws {
        let doc = try LoomCompiler.compile("state rows = []; List { for row in rows key row.id { Text(row.title) } }")
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .app))
        func row(_ title: String) -> Value { .record(["id": .int(1), "title": .string(title)]) }
        runtime.set("rows", .list([row("first"), row("second")]))
        XCTAssertTrue(runtime.applyListOps("rows", [
            .patch(key: .int(1), fields: ["title": .string("hinted")], at: 1),
            .patch(key: .int(1), fields: ["title": .string("first match")]),
        ]))
        XCTAssertFalse(runtime.applyListOps("rows", [.move(key: .int(1), to: 1), .move(key: .int(1), to: 1)]))
        XCTAssertEqual(runtime.value(of: "rows"), .list([row("first match"), row("hinted")]))
    }
}
