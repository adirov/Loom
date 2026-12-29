import Foundation
import LoomCompiler
import LoomCore
import XCTest

final class MultiLoopListIdentityTests: XCTestCase {
    func testEagerLoopsUseTheirOwnKeysToReuseReinsertedRows() throws {
        try assertRowsAreReused(lazy: false, ranks: [101, 102])
        try assertRowsAreReused(lazy: false, ranks: [2, 1])
    }

    func testLazyListsUseTheirOwnKeysToReuseReinsertedRows() throws {
        try assertRowsAreReused(lazy: true, ranks: [101, 102])
        try assertRowsAreReused(lazy: true, ranks: [2, 1])
    }

    func testBothLoopsReuseRowsWhenTheirKeysMatch() throws {
        try assertRowsAreReused(lazy: false, ranks: [1, 2])
        try assertRowsAreReused(lazy: true, ranks: [1, 2])
    }

    private func assertRowsAreReused(lazy: Bool, ranks: [Int]) throws {
        let content = "ScrollView(.horizontal) { Rect().frame(width: 900, height: 20) }.frame(height: 20)"
        let body = lazy ? """
        VStack {
            ScrollView {
                List(spacing: 0) {
                    for row in rows key row.id { \(content) }.rowHeight(20)
                }
            }.frame(height: 100)
            ScrollView {
                List(spacing: 0) {
                    for row in rows key row.rank { \(content) }.rowHeight(20)
                }
            }.frame(height: 100)
        }
        """ : """
        VStack {
            VStack { for row in rows key row.id { \(content) } }
            VStack { for row in rows key row.rank { \(content) } }
        }
        """
        let document = try LoomCompiler.compile("state rows = []\n" + body, trust: .app)
        let first: Value = ["id": 1, "rank": .int(ranks[0])]
        let second: Value = ["id": 2, "rank": .int(ranks[1])]
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: ["rows": .list([first, second])], trust: .app))
        let engine = LoomHostLayout(measurer: ZeroMeasurer())
        let size = CGSize(width: 320, height: 240)

        func rowsInLoops() throws -> [[Element]] {
            if lazy {
                return try runtime.lazyForEaches.sorted { $0.node < $1.node }.map { loop in
                    try (0..<2).map { try XCTUnwrap(runtime.realize(loop, row: $0)) }
                }
            }
            return loops(in: runtime.root).map(\.children)
        }

        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let before = try rowsInLoops()
        let keys: [[Value]] = [[1, 2], ranks.map(Value.int)]
        XCTAssertEqual(before.map { $0.map(\.key) }, keys)
        if lazy {
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertTrue(runtime.lazyForEaches.allSatisfy(\.offsetsValid))
        }
        let scrollOffsets = before.enumerated().map { loopIndex, loop in
            loop.indices.map { CGFloat(10 * (loopIndex + 1) + $0) }
        }
        for (loop, offsets) in zip(before, scrollOffsets) {
            for (row, offset) in zip(loop, offsets) {
                try scroll(in: row).scrollOffset.x = offset
            }
        }

        XCTAssertTrue(runtime.applyListOps("rows", [
            .remove(key: 1), .remove(key: 2),
            .insert(at: 0, record: second), .insert(at: 1, record: first),
        ]))
        _ = runtime.flush()

        XCTAssertEqual(runtime.value(of: "rows"), .list([second, first]))
        let after = try rowsInLoops()
        XCTAssertEqual(after.map { $0.map(\.key) }, keys.map { Array($0.reversed()) })
        XCTAssertEqual(
            try after.map { loop in try loop.map { try scroll(in: $0).scrollOffset.x } },
            scrollOffsets.map { Array($0.reversed()) }
        )
        for (loopIndex, rows) in zip(before, after).enumerated() {
            let expected = rows.0.reversed().map(ObjectIdentifier.init)
            XCTAssertEqual(rows.1.map(ObjectIdentifier.init), expected, "Loop \(loopIndex), ranks \(ranks)")
        }
    }

    private func scroll(in row: Element) throws -> Element {
        var scroll: Element?
        row.forEachDescendant { if $0.kind == .hscroll { scroll = $0 } }
        return try XCTUnwrap(scroll)
    }

    private func loops(in root: Element) -> [Element] {
        if root.kind == .forEach { return [root] }
        return root.children.flatMap(loops)
    }
}
