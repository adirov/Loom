import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LazyTotalReproTests: XCTestCase {
    private func lazyList(_ runtime: LoomRustSession) -> Element? {
        var found: Element?
        func walk(_ e: Element) {
            if found == nil, e.isLazy { found = e }
            for c in e.children where found == nil { walk(c) }
        }
        walk(runtime.root)
        return found
    }

    private func realize(_ runtime: LoomRustSession) {
        guard let list = lazyList(runtime) else { return }
        for row in 0..<list.rowCount { runtime.realize(list, row: row) }
        _ = runtime.flush()
    }

    private func layout(_ runtime: LoomRustSession, _ engine: LoomHostLayout, _ size: CGSize) {
        realize(runtime)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        settle(runtime.root)
    }

    private func make(_ document: Document) -> (LoomRustSession, LoomHostLayout) {
        (LoomRustSession(document: document), LoomHostLayout(measurer: RelayoutFuzzTests.Measurer()))
    }

    func testLazyRowsBesideRewrapTextKeepTheirTotalHeight() throws {
        for row in ["Rect()", "Rect().frame(height: 8)"] {
            let document = try LoomCompiler.compile("""
            state s1 = "two words"
            state c0 = 1
            VStack {
                HStack {
                    LazyVStack(spacing: 4) {
                        Text(s1)
                        for i in range(c0) {
                            \(row)
                        }
                    }
                }
            }
            """)
            let (runtime, engine) = make(document)
            layout(runtime, engine, CGSize(width: 320, height: 800))
            runtime.set("s1", .string("mixed length words that wrap at narrow widths"))
            _ = runtime.flush()
            layout(runtime, engine, CGSize(width: 320, height: 800))
            layout(runtime, engine, CGSize(width: 90, height: 800))
            let resized = try XCTUnwrap(lazyList(runtime))
            let header = try XCTUnwrap(resized.layoutParent?.children.first)
            let firstRowY = header.frame.maxY + 4
            let firstRow = try XCTUnwrap(resized.children.first?.layoutChildren.first)
            XCTAssertEqual(firstRow.frame.minY, firstRowY)
            XCTAssertEqual(resized.totalHeight, firstRowY + firstRow.frame.height)
            runtime.set("c0", .int(2))
            _ = runtime.flush()
            layout(runtime, engine, CGSize(width: 90, height: 800))

            let (freshRuntime, freshEngine) = make(document)
            freshRuntime.set("s1", .string("mixed length words that wrap at narrow widths"))
            freshRuntime.set("c0", .int(2))
            _ = freshRuntime.flush()
            layout(freshRuntime, freshEngine, CGSize(width: 90, height: 800))

            let actual = try XCTUnwrap(lazyList(runtime))
            let fresh = try XCTUnwrap(lazyList(freshRuntime))
            XCTAssertEqual(actual.rowOffsets, [firstRowY, firstRowY + firstRow.frame.height + 4])
            XCTAssertEqual(actual.rowOffsets, fresh.rowOffsets)
            XCTAssertEqual(actual.rowHeights, fresh.rowHeights)
            XCTAssertEqual(actual.totalHeight, fresh.totalHeight)

            runtime.root.invalidateSubtreeLayout()
            layout(runtime, engine, CGSize(width: 90, height: 800))
            XCTAssertEqual(actual.rowOffsets, fresh.rowOffsets)
            XCTAssertEqual(actual.totalHeight, fresh.totalHeight)
        }
    }
}
