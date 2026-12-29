import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ContextualListKeysTests: XCTestCase {
    func testHostPatchFindsAKeyAfterItsStateDependencyChanges() throws {
        let runtime = try testPage("""
        state scope = "draft/"
        state rows = [["id": "one", "label": "First"], ["id": "two", "label": "Second"]]
        ScrollView {
            List {
                for row in rows key scope + row.id {
                    Text(row.label).id(row.id)
                }
            }
        }
        """, trust: .app)
        XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .string("draft/one"), fields: ["label": .string("Reviewed")])]))
        runtime.flush()
        runtime.set("scope", .string("published/"))
        runtime.flush()
        XCTAssertFalse(runtime.applyListOps("rows", [.patch(key: .string("draft/two"), fields: ["label": .string("Wrong")])]))
        XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .string("published/two"), fields: ["label": .string("Published")])]))
        XCTAssertEqual(runtime.value(of: "rows")?.asList, [
            .record(["id": .string("one"), "label": .string("Reviewed")]),
            .record(["id": .string("two"), "label": .string("Published")]),
        ])
    }

    func testHostEditsUseTheKeyOfTheFirstLoopOverTheList() throws {
        let document = try LoomCompiler.compile("""
        state rows = [["id": 1, "name": "Ada"], ["id": 2, "name": "Bo"]]
        VStack {
            VStack { for row in rows key row.id { Text(row.name) } }
            VStack { for row in rows key row.name { Text(row.name) } }
        }
        """)
        for _ in 0..<32 {
            let runtime = LoomTestPage(document: document, trust: .app)
            XCTAssertTrue(runtime.applyListOps("rows", [.remove(key: 1)]))
            XCTAssertEqual(runtime.value(of: "rows"), .list([["id": 2, "name": "Bo"]]))
        }
    }

    func testBatchUsesTheCurrentScopeAndBoundsKeyLookups() throws {
        let runtime = try testPage("""
        state scope = "draft/"
        state rows = []
        ScrollView {
            List {
                for row in rows key scope + row.id {
                    Text(row.label)
                }
            }
        }
        """, trust: .app)
        let rows: [Value] = (0..<128).map { ["id": .string(String($0)), "label": "Pending"] }
        runtime.set("rows", .list(rows))
        runtime.flush()
        for scope in ["draft/", "review/"] {
            runtime.set("scope", .string(scope))
            let ops: [LoomListOp] = (96..<128).map {
                .patch(key: .string(scope + String($0)), fields: ["label": .string(scope)])
            }
            let start = Int(runtime.evaluations)
            XCTAssertTrue(runtime.applyListOps("rows", ops))
            runtime.flush()
            XCTAssertLessThan(Int(runtime.evaluations) - start, 4 * rows.count)
            var expected = rows
            for i in 96..<128 { expected[i] = ["id": .string(String(i)), "label": .string(scope)] }
            XCTAssertEqual(runtime.value(of: "rows"), .list(expected))
        }
    }

    func testBatchFollowsRenamedKeysAndHonorsHintsAmongDuplicates() throws {
        let runtime = try testPage("""
        state scope = "draft/"
        state rows = [["id": "a"], ["id": "b"], ["id": "b"]]
        ScrollView {
            List {
                for row in rows key scope + row.id {
                    Text(row.id)
                }
            }
        }
        """, trust: .app)
        XCTAssertTrue(runtime.applyListOps("rows", [
            .patch(key: "draft/missing", fields: ["bad": true]),
            .patch(key: "draft/absent", fields: ["bad": true]),
            .patch(key: "draft/a", fields: ["id": "c"]),
            .patch(key: "draft/a", fields: ["bad": true]),
            .update(key: "draft/c", record: ["id": "d"]),
            .patch(key: "draft/d", fields: ["found": true]),
            .patch(key: "draft/b", fields: ["hint": true], at: 2),
            .patch(key: "draft/b", fields: ["first": true], at: 0),
        ]))
        XCTAssertEqual(runtime.value(of: "rows"), .list([
            ["id": "d", "found": true], ["id": "b", "first": true], ["id": "b", "hint": true],
        ]))
    }

    func testHostPatchFindsTheCurrentPositionAfterEarlierMove() throws {
        let runtime = try testPage("""
        state rows = [["id": "one", "label": "First"], ["id": "two", "label": "Second"]]
        ScrollView {
            List {
                for row, position in rows key position {
                    Text(row.label).id(row.id)
                }
            }
        }
        """, trust: .app)
        XCTAssertTrue(runtime.applyListOps("rows", [
            .move(key: .int(0), to: 1),
            .patch(key: .int(0), fields: ["label": .string("Now first")]),
        ]))
        XCTAssertEqual(runtime.value(of: "rows")?.asList, [
            .record(["id": .string("two"), "label": .string("Now first")]),
            .record(["id": .string("one"), "label": .string("First")]),
        ])
    }
}
