import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class RecordForLoopTests: XCTestCase {
    private func first(_ element: Element, _ matches: (Element) -> Bool) -> Element? {
        matches(element) ? element : element.children.compactMap { first($0, matches) }.first
    }

    func testAViewLoopShowsTheEntriesOfARecordInKeyOrder() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        state groups = groupBy([["s": "b"], ["s": "a"]], item => item.s)
        VStack { for group in groups { Text(group.key) } }
        """#))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["a", "b"])
    }

    func testAnActionLoopGetsTheEntriesOfARecordInKeyOrder() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        state counts = ["b": 1, "a": 2]
        state out = ""
        on run { for entry in counts { out += "\(entry.key)=\(entry.value);" } }
        Text(out)
        """#))
        _ = runtime.handle("run")
        XCTAssertEqual(runtime.value(of: "out"), .string("a=2;b=1;"))
    }

    func testAViewLoopFollowsATypedDictionaryThatChanges() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        state counts: [string: int] = ["b": 1]
        on add { counts["a"] = 2 }
        VStack { for entry in counts key entry.key { Text(entry.key) } }
        """#))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["b"])
        _ = runtime.handle("add")
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["a", "b"])
    }

    func testALazyListBuildsARowForEachEntry() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        state counts = ["b": 1, "a": 2]
        on add { counts.c = 3 }
        ScrollView { List { for entry, i in counts { Text("\(i) \(entry.key) \(entry.value)") } } }
        """#), lazy: true)
        _ = runtime.flush()
        let list = try XCTUnwrap(first(runtime.root) { $0.isLazy })
        XCTAssertEqual(list.rowCount, 2)
        XCTAssertEqual((0..<2).flatMap { runtime.realize(list, row: $0).map(texts) ?? [] }, ["0 a 2", "1 b 1"])
        _ = runtime.handle("add")
        _ = runtime.flush()
        XCTAssertEqual(list.rowCount, 3)
        XCTAssertEqual(runtime.realize(list, row: 2).map(texts), ["2 c 3"])
    }

    func testRowsOfATypedDictionaryKeepTheirElements() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        type Message { title: string }
        state messages: [string: Message] = ["b": ["title": "Bee"]]
        on add { messages["a"] = ["title": "Ant"] }
        VStack { for entry in messages { Text(entry.value.title) } }
        """#))
        _ = runtime.flush()
        let bee = try XCTUnwrap(first(runtime.root) { $0.kind == .text })
        _ = runtime.handle("add")
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["Ant", "Bee"])
        XCTAssertEqual(bee.style.text, "Bee")
    }

    func testRowHeightsFollowTheEntries() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        type Message { height: int }
        state messages: [string: Message] = ["b": ["height": 30]]
        on add { messages["a"] = ["height": 50] }
        ScrollView { List { for entry in messages { Text(entry.key) }.rowHeight(entry.value.height) } }
        """#), lazy: true)
        _ = runtime.flush()
        let list = try XCTUnwrap(first(runtime.root) { $0.isLazy })
        XCTAssertEqual(list.rowHeights, [30])
        _ = runtime.handle("add")
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [50, 30])
    }

    func testMovingRowsOfARecordNeedNoKey() throws {
        for type in ["Counts", "record", "[string: int]"] {
            var warnings: [String] = []
            _ = try LoomCompiler.compile("""
            type Counts { a: int, b: int }
            state counts: \(type) = ["a": 1, "b": 2]
            VStack { for entry in counts { Text("\\(entry.value)").transition(.opacity) } }
            """, warnings: { warnings.append($0.message) })
            XCTAssertFalse(warnings.contains { $0.contains("without an id field") }, type)
        }
    }

    func testAnActionCanBeNamedEntries() throws {
        XCTAssertNoThrow(try LoomCompiler.compile("""
        state out = 0
        func entries(value) { out = value }
        on run { entries(3) }
        Text("\\(out)")
        """))
    }

    func testAnActionLoopOverALongListStarts() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        state out = 0
        on run {
            let filter = x => x
            let keys = x => x
            for i in range(100000) {
                out = i + 1
                return
            }
        }
        Text("\(out)")
        """#))
        _ = runtime.handle("run")
        XCTAssertEqual(runtime.value(of: "out"), .int(1))
    }

    func testAnActionLoopCompilesAtTheLimitOfLocals() throws {
        let locals = (0..<252).map { "let a\($0) = \($0)" }.joined(separator: "\n")
        XCTAssertNoThrow(try LoomCompiler.compile("state out = 0\non run {\n\(locals)\nfor i in [1, 2] { out += i }\n}\nText(\"\\(out)\")"))
    }
}
