import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class OrderedListSnapshotTests: XCTestCase {
    func testSnapshotWithScatteredInsertionsAndRemovalsKeepsSurvivorOrder() throws {
        let document = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List {
                for row in rows key row.id { Text(row.subject) }
            }
        }
        """)
        func rows(_ identifiers: [Int]) -> Value {
            .list(identifiers.map { id in .record(["id": .int(id), "subject": .string("Ticket \(id)")]) })
        }
        let initial = Array(0..<2048)
        var edited = initial.filter { $0 != 27 && $0 != 1500 }
        edited.insert(3000, at: 2)
        edited.insert(3001, at: edited.count - 2)
        var moved = edited
        moved.insert(moved.remove(at: moved.count - 5), at: 5)

        let runtime = LoomRuntime(document: document, initialState: ["rows": rows(initial)], trust: .app)
        for snapshot in [edited, moved, initial] {
            let expected = rows(snapshot)
            runtime.set("rows", expected)
            _ = runtime.flush()
            XCTAssertEqual(runtime.value(of: "rows"), expected)
        }
    }
}
