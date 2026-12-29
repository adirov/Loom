import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ProjectionShiftTests: XCTestCase {
    func testSortedUpdatesPreserveTiesAndLastWritesAcrossFlushes() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView { List { for row in sortBy(rows, r => r.rank) key row.id { Text(row.id) } } }
        """)
        let large = 1 << 53
        let cases: [(ranks: [Value], order: [Int])] = [
            ([.int(large + 1), .double(Double(large)), .int(large), .int(.max), .double(-0.5)], [2, 1, 1, 3, 0]),
            (["é", "b", "e\u{301}", "a", "z"], [3, 1, 3, 0, 2])
        ]
        for (ranks, positions) in cases {
            var keys = (0..<180).map { $0 % ranks.count }
            var records = keys.indices.map { Value.record(["id": .int($0), "rank": ranks[keys[$0]]]) }
            let runtime = LoomRustSession(document: doc, initialState: ["rows": .list(records)], trust: .app)
            _ = runtime.flush()
            let list = try XCTUnwrap(runtime.lazyForEaches.first)
            for count in [1, 96, 96, 1] {
                for pass in 1...2 {
                    let edits: [LoomListOp] = (0..<count).map { i in
                        let index = i * 7 % records.count
                        keys[index] = (index + pass + count) % ranks.count
                        records[index] = .record(["id": .int(index), "rank": ranks[keys[index]], "revision": .int(pass)])
                        return .update(key: .int(index), record: records[index], at: index)
                    }
                    XCTAssertTrue(runtime.applyListOps("rows", edits))
                }
                _ = runtime.flush()
                let expected = keys.indices.sorted { positions[keys[$0]] < positions[keys[$1]] }.map { records[$0] }
                let actual = runtime.projectedLocals(list)?.compactMap { $0.dropLast().last }
                XCTAssertEqual(actual, expected)
            }
        }
    }

    func testMixedHostEditsKeepProjectedKeysInTheirExpectedOrder() throws {
        let source = ["filter(rows, r => r.visible)", "sortBy(rows, r => r.rank)"]
        for (index, expression) in source.enumerated() {
            let document = try LoomCompiler.compile("""
                state rows = []
                ScrollView { List { for row in \(expression) key row.id { Text(row.id) } } }
                """)
            func row(_ id: Int) -> Value {
                .record(["id": .int(id), "visible": .bool(id % 3 != 0), "rank": .int(id % 11)])
            }
            var records = (0..<800).map(row)
            let runtime = LoomRustSession(document: document, initialState: ["rows": .list(records)], trust: .app)
            _ = runtime.flush()
            var loop: Element?
            runtime.root.forEachDescendant { if $0.kind == .forEach { loop = $0 } }
            let list = try XCTUnwrap(loop)
            func verify() {
                let expected = index == 0 ? records.filter { item in
                    guard case let .record(record) = item else { return false }
                    return record["visible"]?.isTruthy == true
                } : records.sorted { lhs, rhs in
                    guard case let .record(left) = lhs, case let .record(right) = rhs else { return false }
                    return (left["rank"]?.asInt ?? 0) < (right["rank"]?.asInt ?? 0)
                }
                let projected = runtime.projectedLocals(list)?.compactMap { $0.dropLast().last }
                XCTAssertEqual(projected, expected)
            }
            XCTAssertTrue(runtime.applyListOps("rows", [.insert(at: 800, record: row(801))]))
            records.append(row(801))
            _ = runtime.flush()
            verify()
            for reversed in [false, true] {
                let page = (900..<921).map(row)
                let inserts = page.indices.map { i in
                    LoomListOp.insert(at: reversed ? 20 : 20 + i, record: page[reversed ? page.count - 1 - i : i])
                }
                XCTAssertTrue(runtime.applyListOps("rows", inserts))
                records.insert(contentsOf: page, at: 20)
                _ = runtime.flush()
                verify()
                let removals = page.indices.map { i -> LoomListOp in
                    let offset = reversed ? page.count - 1 - i : i
                    return .remove(key: .int(900 + offset), at: reversed ? 20 + offset : 20)
                }
                XCTAssertTrue(runtime.applyListOps("rows", removals))
                records.removeSubrange(20..<(20 + page.count))
                _ = runtime.flush()
                verify()
            }
            let mixed: [LoomListOp] = [
                .remove(key: .int(801), at: 800), .insert(at: 786, record: row(802)),
                .move(key: .int(0), to: 600, from: 0), .move(key: .int(799), to: 2),
            ]
            XCTAssertTrue(runtime.applyListOps("rows", mixed))
            records.removeLast()
            records.insert(row(802), at: 786)
            records.insert(records.removeFirst(), at: 600)
            records.insert(records.removeLast(), at: 2)
            _ = runtime.flush()
            verify()
        }
    }
}
