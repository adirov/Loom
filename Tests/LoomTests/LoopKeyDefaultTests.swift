import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LoopKeyDefaultTests: XCTestCase {
    private func loop(_ runtime: LoomRustSession) -> Element? {
        var found: Element?
        runtime.root.forEachDescendant { if found == nil, $0.kind == .forEach { found = $0 } }
        return found
    }

    func testRecordsWithAnIdKeepTheirRowsWhenOtherFieldsChange() throws {
        let rt = try runtime("""
        state marks = []
        ZStack { for m in marks { Rect().frame(width: 4, height: 4).offset(x: m.x, y: 0).animation(0.2) } }
        """)
        rt.set("marks", .list([recordValue(["id": .int(7), "x": .double(1)]), recordValue(["id": .int(9), "x": .double(2)])]))
        _ = rt.flush()
        let before = loop(rt)?.children ?? []
        XCTAssertEqual(before.map(\.key), [.int(7), .int(9)])
        rt.set("marks", .list([recordValue(["id": .int(9), "x": .double(5)]), recordValue(["id": .int(7), "x": .double(3)])]))
        _ = rt.flush()
        let after = loop(rt)?.children ?? []
        XCTAssertEqual(after.count, 2)
        XCTAssertTrue(after[0] === before[1])
        XCTAssertTrue(after[1] === before[0])
    }

    func testEagerReorderConsumesRepeatedKeysInOriginalOrder() throws {
        let rt = try runtime("""
        state items = []
        VStack { for item in items key item { Text(item) } }
        """)
        func update(_ keys: [Int]) throws -> [Element] {
            rt.set("items", .list(keys.map(Value.int)))
            _ = rt.flush()
            let rows = try XCTUnwrap(loop(rt)).children
            XCTAssertEqual(rows.map(\.key), keys.map(Value.int))
            return rows
        }

        let original = try update([9, 1, 2, 1, 3, 1, 2])
        let moved = try update([9, 2, 1, 1, 2, 2])
        for (i, old) in [0, 2, 1, 3, 6].enumerated() {
            XCTAssertTrue(moved[i] === original[old])
        }
        XCTAssertFalse(original.contains { $0 === moved[5] })
        XCTAssertNil(original[4].parent)
        XCTAssertNil(original[5].parent)

        let appended = try update([9, 2, 1, 1, 2, 2, 7])
        XCTAssertTrue(zip(moved, appended).allSatisfy { $0 === $1 })
        let trimmed = try update([9])
        XCTAssertTrue(trimmed.first === original.first)
        XCTAssertTrue(appended.dropFirst().allSatisfy { $0.parent == nil })
    }

    func testRecordsWithAKeyFieldAreKeyedByIt() throws {
        let rt = try runtime("""
        state items = []
        VStack { for item in items { Text(item.value) } }
        """)
        rt.set("items", .list([recordValue(["key": .string("a"), "value": .string("1")]), recordValue(["key": .string("b"), "value": .string("2")])]))
        _ = rt.flush()
        XCTAssertEqual(loop(rt)?.children.map(\.key), [.string("a"), .string("b")])
    }

    func testRecordsWithoutAnIdAreKeyedByPositionAndUpdateInPlace() throws {
        let rt = try runtime("""
        state marks = []
        ZStack { for m in marks { Image(m.n).frame(width: 4, height: 4).offset(x: m.x, y: m.y) } }
        """)
        rt.set("marks", .list([recordValue(["n": .string("a"), "x": .double(1), "y": .double(0)])]))
        _ = rt.flush()
        let before = loop(rt)?.children ?? []
        XCTAssertEqual(before.map(\.key), [.int(0)])
        rt.set("marks", .list([recordValue(["n": .string("a"), "x": .double(10), "y": .double(4)])]))
        _ = rt.flush()
        let after = loop(rt)?.children ?? []
        XCTAssertEqual(after.count, 1)
        XCTAssertTrue(after[0] === before[0])
    }

    func testScalarsAreKeyedByPosition() throws {
        let rt = try runtime("""
        state names = []
        VStack { for name in names { Text(name) } }
        """)
        rt.set("names", .list([.string("a"), .string("b")]))
        _ = rt.flush()
        let before = loop(rt)?.children ?? []
        rt.set("names", .list([.string("c"), .string("b")]))
        _ = rt.flush()
        let after = loop(rt)?.children ?? []
        XCTAssertEqual(after.map(\.key), [.int(0), .int(1)])
        XCTAssertTrue(after[0] === before[0])
        XCTAssertTrue(after[1] === before[1])
    }

    func testAnExplicitKeyStillWins() throws {
        let rt = try runtime("""
        state items = []
        VStack { for item in items key item.name { Text(item.name) } }
        """)
        rt.set("items", .list([recordValue(["id": .int(1), "name": .string("x")])]))
        _ = rt.flush()
        XCTAssertEqual(loop(rt)?.children.map(\.key), [.string("x")])
    }

    func testStaticListsAndRangesCompileToTheirIdentity() throws {
        let doc = try LoomCompiler.compile("""
        VStack {
            for c in [["id": 1, "t": "a"], ["id": 2, "t": "b"]] { Text(c.t) }
            for c in [["t": "a"], ["t": "b"]] { Text(c.t) }
            for i in range(3) { Text("\\(i)") }
        }
        """)
        let loops = doc.nodes.filter { $0.kind == .forEach }
        XCTAssertEqual(loops.count, 3)
        for node in loops {
            guard case let .expr(x)? = node.prop(.key) else { return XCTFail("every loop has a key") }
            let code = doc.exprs[Int(x)].code
            XCTAssertFalse(code.contains { if case .binary(.coalesce) = $0 { return true } else if case .shortCircuit(.coalesce, _) = $0 { return true } else { return false } })
        }
    }

    func testTypedRecordsUseTheirIdWithoutAFallback() throws {
        let rt = try runtime("""
        type Peer { id: int, name: string }
        state peers: [Peer] = []
        VStack { for p in peers { Text(p.name) } }
        """)
        rt.set("peers", .list([recordValue(["id": .int(3), "name": .string("a")])]))
        _ = rt.flush()
        XCTAssertEqual(loop(rt)?.children.map(\.key), [.int(3)])
        guard let node = rt.document.nodes.first(where: { $0.kind == .forEach }), case let .expr(x)? = node.prop(.key) else { return XCTFail("keyed") }
        XCTAssertEqual(rt.document.exprs[Int(x)].deps.isEmpty, true)
        XCTAssertFalse(rt.document.exprs[Int(x)].code.contains { if case .binary(.coalesce) = $0 { return true } else if case .shortCircuit(.coalesce, _) = $0 { return true } else { return false } })
    }

    func testListLiteralsOfTypedValuesUseTheIdentityOfTheirType() throws {
        let types = """
        type Point { x: int, y: int }
        type Tag { id: string, title: string }
        state start: Point = ["x": 1, "y": 2]
        state end: Point = ["x": 3, "y": 4]
        state draft: Tag = ["id": "a", "title": "A"]
        state sent: Tag = ["id": "b", "title": "B"]

        """
        let points = try runtime(types + "VStack { for point in [start, end] { Text(str(point.x + point.y)) } }")
        XCTAssertEqual(loop(points)?.children.map(\.key), [.int(0), .int(1)])
        XCTAssertEqual(loop(points)?.children.flatMap(\.children).map(\.style.text), ["3", "7"])
        let tags = try runtime(types + "VStack { for tag in [draft, sent] { Text(tag.title) } }")
        XCTAssertEqual(loop(tags)?.children.map(\.key), [.string("a"), .string("b")])
        XCTAssertEqual(loop(tags)?.children.flatMap(\.children).map(\.style.text), ["A", "B"])
    }

    func testReorderableLoopsFallBackToTheValueNotThePosition() throws {
        let rt = try runtime("""
        state tabs = []
        HStack { for t in tabs { Text(t.title) }.onMove { tabs = tabs } }
        """)
        rt.set("tabs", .list([recordValue(["title": .string("A")]), recordValue(["title": .string("B")])]))
        _ = rt.flush()
        let before = loop(rt)?.children ?? []
        rt.set("tabs", .list([recordValue(["title": .string("B")]), recordValue(["title": .string("A")])]))
        _ = rt.flush()
        let after = loop(rt)?.children ?? []
        XCTAssertTrue(after[0] === before[1])
        XCTAssertTrue(after[1] === before[0])
    }
}

final class LoopKeyLintTests: XCTestCase {
    private func warnings(_ source: String) throws -> [CompileError] {
        var out: [CompileError] = []
        _ = try LoomCompiler.compile(source, warnings: { out.append($0) })
        return out.filter(\.strict)
    }

    func testPositionedRecordsWithoutAnIdWarnInStrictMode() throws {
        let found = try warnings("""
        state marks = []
        ZStack {
            for m in marks { Image(m.n).offset(x: m.x, y: m.y) }
        }
        """)
        XCTAssertEqual(found.count, 1)
        XCTAssertEqual(found.first?.line, 3)
        XCTAssertTrue(found.first?.strict == true)
    }

    func testComponentsPassingTheItemAreFollowed() throws {
        let found = try warnings("""
        state boxes = []
        component Box(x, m = null) { Rect().frame(width: x.w, height: x.h).offset(x: x.x, y: x.y).animation(m) }
        ZStack {
            for x in boxes { Box(x: x, m: 0.2) }
        }
        """)
        XCTAssertEqual(found.map(\.line), [4])
    }

    func testIdentityAndStaticLoopsDoNotWarn() throws {
        XCTAssertTrue(try warnings("""
        state marks = []
        state names = []
        ZStack {
            for m in marks { Image(m.n).offset(x: m.x, y: m.y).id(m.id) }
            for m in marks key m.n { Image(m.n).offset(x: m.x, y: m.y) }
            for m, i in marks key i { Image(m.n).offset(x: m.x, y: m.y) }
            for m in marks { Text(m.title) }
            for name in names { Text(name).animation(0.2) }
        }
        """).isEmpty)
    }

    func testLiteralRecordsWithoutAnIdWarn() throws {
        let found = try warnings("""
        ZStack {
            for p in [["x": 1], ["x": 2]] { Rect().offset(x: p.x, y: 0).transition(.fade) }
        }
        """)
        XCTAssertEqual(found.count, 1)
    }

    func testWarningsAreReportedOncePerLoop() throws {
        let found = try warnings("""
        state a = []
        state b = []
        component Marks(list) { ZStack { for m in list { Image(m.n).offset(x: m.x, y: 0) } } }
        VStack { Marks(list: a); Marks(list: b) }
        """)
        XCTAssertEqual(found.count, 1)
    }

    func testWithoutAWarningsHandlerNothingIsLinted() throws {
        XCTAssertNoThrow(try LoomCompiler.compile("""
        state marks = []
        ZStack { for m in marks { Image(m.n).offset(x: m.x, y: m.y) } }
        """))
    }
}
