import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ListOpAccumulationTests: XCTestCase {
    func testPatchesToDifferentFieldsFollowTheSameRowAcrossAMove() throws {
        for container in ["VStack", "List"] {
            let document = try LoomCompiler.compile("""
                state rows = [["id": 1, "a": "x", "b": "y"], ["id": 2, "a": "c", "b": "d"]]
                \(container) { for row in rows key row.id { Text(row.a) Text(row.b) } }
                """)
            for move in [false, true] {
                let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
                _ = runtime.flush()
                if let list = runtime.lazyForEaches.first {
                    for i in 0..<2 { runtime.realize(list, row: i) }
                }
                var ops: [LoomListOp] = [.patch(key: .int(1), fields: ["a": "first"])]
                if move { ops.append(.move(key: .int(1), to: 1)) }
                ops.append(.patch(key: .int(1), fields: ["b": "second"]))
                XCTAssertTrue(runtime.applyListOps("rows", ops))
                _ = runtime.flush()
                XCTAssertEqual(texts(runtime), move ? ["c", "d", "first", "second"] : ["first", "second", "c", "d"], container)
            }
        }
    }

    func testHostUpdatesAndStructuralOperationsShareOneFlush() throws {
        let runtime = try loomRuntime("""
            state rows = [["id": 1, "title": "one"], ["id": 2, "title": "two"], ["id": 3, "title": "three"]]
            VStack { for row in rows key row.id { Text(row.title) } }
            """, trust: .app)
        _ = runtime.flush()
        for i in 0..<384 {
            XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .int(1), fields: ["title": .string("one \(i)")], at: 0)]))
        }
        XCTAssertTrue(runtime.applyListOps("rows", [.move(key: .int(1), to: 2, from: 0)]))
        XCTAssertTrue(runtime.applyListOps("rows", [.remove(key: .int(2), at: 0)]))
        XCTAssertTrue(runtime.applyListOps("rows", [.insert(at: 0, record: .record(["id": .int(4), "title": .string("four")]))]))
        XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .int(1), fields: ["title": .string("finished")], at: 2)]))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime), ["four", "three", "finished"])
    }
}
