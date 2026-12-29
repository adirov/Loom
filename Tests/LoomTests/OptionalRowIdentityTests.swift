import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class OptionalRowIdentityTests: XCTestCase {
    private func rows(_ runtime: LoomRustSession, _ items: [[String: Value]]) -> [Element] {
        runtime.set("items", .list(items.map { .record(LoomRecord($0)) }))
        _ = runtime.flush()
        var found: Element?
        runtime.root.forEachDescendant { if found == nil, $0.kind == .forEach { found = $0 } }
        return found?.children ?? []
    }

    func testMissingOptionalIdFallsBackToTheKeyField() throws {
        let rt = try runtime("""
        type Item { id: int?, key: string, title: string }
        state items: [Item] = []
        VStack { for item in items { Text(item.title) } }
        """)
        let a: [String: Value] = ["id": .null, "key": .string("a"), "title": .string("A")]
        let b: [String: Value] = ["id": .null, "key": .string("b"), "title": .string("B")]
        let before = rows(rt, [a, b])
        XCTAssertEqual(before.map(\.key), [.string("a"), .string("b")])
        let after = rows(rt, [b, a])
        XCTAssertEqual(after.count, 2)
        XCTAssertTrue(after.first === before.last)
        XCTAssertTrue(after.last === before.first)
    }

    func testPresentOptionalIdWinsOverTheKeyField() throws {
        let rt = try runtime("""
        type Item { id: int?, key: string, title: string }
        state items: [Item] = []
        VStack { for item in items { Text(item.title) } }
        """)
        let found = rows(rt, [["id": .int(7), "key": .string("a"), "title": .string("A")], ["key": .string("b"), "title": .string("B")]])
        XCTAssertEqual(found.map(\.key), [.int(7), .string("b")])
    }

    func testReorderableRowsFallBackToTheKeyField() throws {
        let rt = try runtime("""
        type Item { id: int?, key: string, title: string }
        state items: [Item] = []
        VStack { for item in items { Text(item.title) }.onMove { items = items } }
        """)
        let found = rows(rt, [["id": .null, "key": .string("a"), "title": .string("A")], ["id": .int(3), "key": .string("b"), "title": .string("B")]])
        XCTAssertEqual(found.map(\.key), [.string("a"), .int(3)])
    }
}
