import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ListKeyIndexRecoveryTests: XCTestCase {
    func testFirstHostEditIndexesNestedKeysAcrossBlocksAndSubsequentRekeys() throws {
        let document = try LoomCompiler.compile("""
            state rows = []
            ScrollView { List { for row in rows key row.meta.id { Text(row.title) } } }
            """)
        func key(_ id: Int) -> Value { .string("item-\(id)-long-key") }
        func row(_ id: Int, _ title: Value = "initial") -> Value {
            .record(["meta": .record(["id": key(id)]), "title": title])
        }
        for count in [1, 127, 128, 129, 383, 384, 385] {
            var expected = (0..<count).map { row($0) }
            let runtime = LoomRuntime(document: document, initialState: ["rows": .list(expected)], trust: .app)
            _ = runtime.flush()
            let last = count - 1
            XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: key(last), fields: ["title": "edited"])]))
            expected[last] = row(last, "edited")
            _ = runtime.flush()
            XCTAssertEqual(runtime.value(of: "rows"), .list(expected))
            XCTAssertTrue(runtime.applyListOps("rows", [
                .insert(at: 0, record: row(count)),
                .update(key: key(last), record: row(count + 1), at: last),
                .patch(key: key(count + 1), fields: ["title": "renamed"]),
                .move(key: key(count + 1), to: 0),
                .remove(key: key(count))
            ]))
            expected.removeLast()
            expected.insert(row(count + 1, "renamed"), at: 0)
            _ = runtime.flush()
            XCTAssertEqual(runtime.value(of: "rows"), .list(expected))
            XCTAssertFalse(runtime.applyListOps("rows", [.remove(key: key(last))]))
        }
    }

    func testHostEditsKeepWorkingAfterRemovingATemporaryDuplicate() throws {
        let document = try LoomCompiler.compile("""
            state rows = []
            ScrollView { List { for row in rows key row.id { Text(row.revision) } } }
            """)
        func row(_ id: Int, _ revision: Int = 0) -> Value {
            .record(["id": .int(id), "revision": .int(revision)])
        }
        var rows = (0..<800).map { row($0) }
        rows.insert(row(40), at: 40)
        let runtime = LoomRuntime(document: document, initialState: ["rows": .list(rows)], trust: .app)
        XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .int(799), fields: ["revision": .int(1)])]))
        _ = runtime.flush()
        XCTAssertTrue(runtime.applyListOps("rows", [.remove(key: .int(40), at: 40)]))
        XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .int(40), fields: ["revision": .int(2)])]))
        XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .int(799), fields: ["revision": .int(3)])]))
        _ = runtime.flush()
        let expected = (0..<800).map { row($0, $0 == 40 ? 2 : ($0 == 799 ? 3 : 0)) }
        XCTAssertEqual(runtime.value(of: "rows"), .list(expected))
    }
}
