import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ChangedRowKeysTests: XCTestCase {
    private func loop(_ e: Element) -> Element? {
        if e.kind == .forEach { return e }
        for c in e.children { if let found = loop(c) { return found } }
        return nil
    }

    func testAStateInTheKeyReplacesTheRowsOfAnUnchangedList() throws {
        let runtime = try runtime("""
        state wave = 0
        VStack { for i in range(3) key "\\(wave)_\\(i)" { Text("\\(wave):\\(i)") } }
        """)
        let list = try XCTUnwrap(loop(runtime.root))
        let before = list.children
        runtime.set("wave", .int(1))
        _ = runtime.flush()
        XCTAssertEqual(list.children.map(\.key), ["1_0", "1_1", "1_2"])
        XCTAssertEqual(texts(list), ["1:0", "1:1", "1:2"])
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 !== $1 })
    }

    func testAStateOnlyTheKeyReadsReplacesTheRows() throws {
        let runtime = try runtime("""
        state wave = 0
        VStack { for i in range(3) key "\\(wave)_\\(i)" { Text("\\(i)") } }
        """)
        let list = try XCTUnwrap(loop(runtime.root))
        let before = list.children
        runtime.set("wave", .int(1))
        _ = runtime.flush()
        XCTAssertEqual(list.children.map(\.key), ["1_0", "1_1", "1_2"])
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 !== $1 })
    }

    func testAnOuterLetInTheKeyReplacesTheRows() throws {
        let runtime = try runtime("""
        state wave = 0
        VStack {
            let prefix = "w" + str(wave)
            for i in range(2) key "\\(prefix)_\\(i)" { Text("\\(i)") }
        }
        """)
        let list = try XCTUnwrap(loop(runtime.root))
        let before = list.children
        runtime.set("wave", .int(1))
        _ = runtime.flush()
        XCTAssertEqual(list.children.map(\.key), ["w1_0", "w1_1"])
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 !== $1 })
    }

    func testRowsOverPositionsFollowTheRecordTheirKeyNames() throws {
        let runtime = try runtime("""
        state tabs = [["id": "a"], ["id": "b"], ["id": "c"]]
        HStack { for i in range(count(tabs)) key tabs[i].id { Text(tabs[i].id) } }
        """)
        let list = try XCTUnwrap(loop(runtime.root))
        let before = list.children
        runtime.set("tabs", [["id": "c"], ["id": "a"], ["id": "b"]])
        _ = runtime.flush()
        XCTAssertEqual(texts(list), ["c", "a", "b"])
        XCTAssertTrue(list.children[0] === before[2])
        XCTAssertTrue(list.children[1] === before[0])
        XCTAssertTrue(list.children[2] === before[1])
    }

    func testLazyRowsAreReplacedWithTheirKeys() throws {
        let runtime = try runtime("""
        state wave = 0
        ScrollView { List { for i in range(40) key "\\(wave)_\\(i)" { Text("\\(wave):\\(i)") } } }
        """)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let before = try (0..<3).map { try XCTUnwrap(runtime.realize(list, row: $0)) }
        _ = runtime.flush()
        runtime.set("wave", .int(1))
        _ = runtime.flush()
        let after = try (0..<3).map { try XCTUnwrap(runtime.realize(list, row: $0)) }
        XCTAssertEqual(after.map(\.key), ["1_0", "1_1", "1_2"])
        XCTAssertTrue(zip(before, after).allSatisfy { $0 !== $1 })
    }

    func testAMovedRowStaysWhereItWasDroppedWhenTheLoopRunsOverPositions() throws {
        for lazy in [false, true] {
            let rows = """
            for i in range(count(folders)) key folders[i].id { Text(folders[i].id) }
                .onMove { folders = [folders[1], folders[2], folders[0], folders[3]] }
            """
            let runtime = try runtime("""
            state folders = [["id": "a"], ["id": "b"], ["id": "c"], ["id": "d"]]
            \(lazy ? "ScrollView { List { \(rows) } }" : "VStack { \(rows) }")
            """)
            let list = try XCTUnwrap(loop(runtime.root))
            func shown() throws -> [String] {
                if lazy { return try (0..<4).flatMap { texts(try XCTUnwrap(runtime.realize(list, row: $0))) } }
                return texts(list)
            }
            _ = try shown()
            _ = runtime.flush()
            XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
            runtime.performMove(list, from: 0, to: 2)
            _ = runtime.flush()
            XCTAssertEqual(try shown(), ["b", "c", "a", "d"], "lazy \(lazy)")
            XCTAssertNil(list.displayOrder)
        }
    }

    func testAKeyThatKeepsItsValueKeepsTheRows() throws {
        let runtime = try runtime("""
        state wave = 0
        VStack { for i in range(3) key "\\(wave > 5)_\\(i)" { Text("\\(i)") } }
        """)
        let list = try XCTUnwrap(loop(runtime.root))
        let before = list.children
        runtime.set("wave", .int(1))
        _ = runtime.flush()
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 === $1 })
    }

    private func wave(_ rows: String, _ state: String = "") throws -> LoomRustSession {
        try runtime("state wave = 0\n\(state)\nVStack { \(rows) }")
    }

    private func change(_ runtime: LoomRustSession, _ values: (String, Value)...) {
        for (name, value) in values { runtime.set(name, value) }
        _ = runtime.flush()
    }

    func testRepeatedKeysAreAllReplaced() throws {
        let runtime = try wave("for i in range(4) key \"\\(wave)_\\(i % 2)\" { Text(\"\\(wave):\\(i)\") }")
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        change(runtime, ("wave", 1))
        XCTAssertEqual(list.children.map(\.key), ["1_0", "1_1", "1_0", "1_1"])
        XCTAssertEqual(texts(list), ["1:0", "1:1", "1:2", "1:3"])
        XCTAssertFalse(list.children.contains { row in before.contains { $0 === row } })
    }

    func testAnEmptyListTakesTheNewKeyForItsFirstRows() throws {
        let runtime = try wave("for i in range(n) key \"\\(wave)_\\(i)\" { Text(\"\\(i)\") }", "state n = 0")
        let list = try XCTUnwrap(loop(runtime.root))
        change(runtime, ("wave", 1))
        XCTAssertTrue(list.children.isEmpty)
        change(runtime, ("n", 2))
        XCTAssertEqual(list.children.map(\.key), ["1_0", "1_1"])
        change(runtime, ("wave", 2), ("n", 0))
        XCTAssertTrue(list.children.isEmpty)
    }

    func testALoopInsideARowIsReplacedAndTheRowStays() throws {
        let runtime = try wave("for g in range(2) key g { VStack { for i in range(2) key \"\\(wave)_\\(i)\" { Text(\"\\(g)\\(i)\") } } }")
        let list = try XCTUnwrap(loop(runtime.root)), rows = list.children
        let inner = try rows.map { try XCTUnwrap(loop($0)) }, before = inner.map(\.children)
        change(runtime, ("wave", 1))
        XCTAssertTrue(zip(rows, list.children).allSatisfy { $0 === $1 })
        for (loop, old) in zip(inner, before) {
            XCTAssertEqual(loop.children.map(\.key), ["1_0", "1_1"])
            XCTAssertTrue(zip(old, loop.children).allSatisfy { $0 !== $1 })
        }
    }

    func testAKeyThatReadsTheOuterRowFollowsOnlyThatRow() throws {
        let runtime = try runtime("""
        state groups = [["id": 1, "tag": "a", "name": "x"], ["id": 2, "tag": "b", "name": "y"]]
        VStack { for g in groups key g.id { VStack { for i in range(2) key "\\(g.tag)_\\(i)" { Text(g.name) } } } }
        """)
        let list = try XCTUnwrap(loop(runtime.root))
        let inner = try list.children.map { try XCTUnwrap(loop($0)) }, before = inner.map(\.children)
        XCTAssertTrue(runtime.applyListOps("groups", [.patch(key: 1, fields: ["name": "z"])]))
        _ = runtime.flush()
        XCTAssertEqual(texts(list), ["z", "z", "y", "y"])
        XCTAssertTrue(zip(before[0], inner[0].children).allSatisfy { $0 === $1 })
        XCTAssertTrue(runtime.applyListOps("groups", [.patch(key: 1, fields: ["tag": "c"])]))
        _ = runtime.flush()
        XCTAssertEqual(inner[0].children.map(\.key), ["c_0", "c_1"])
        XCTAssertTrue(zip(before[0], inner[0].children).allSatisfy { $0 !== $1 })
        XCTAssertTrue(zip(before[1], inner[1].children).allSatisfy { $0 === $1 })
    }

    func testAConditionInsideAReplacedRowStartsAgain() throws {
        let runtime = try wave("for i in range(2) key \"\\(wave)_\\(i)\" { if i == wave { Text(\"on\") } else { Text(\"off\") } }")
        let list = try XCTUnwrap(loop(runtime.root))
        XCTAssertEqual(texts(list), ["on", "off"])
        change(runtime, ("wave", 1))
        XCTAssertEqual(texts(list), ["off", "on"])
        XCTAssertEqual(list.children.map(\.key), ["1_0", "1_1"])
    }

    func testAComparisonAsTheKeyMovesTheRows() throws {
        let runtime = try wave("for i in range(2) key wave == i { Text(\"\\(i)\") }")
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        change(runtime, ("wave", 1))
        XCTAssertEqual(list.children.map(\.key), [false, true])
        XCTAssertTrue(list.children[0] === before[1])
        XCTAssertTrue(list.children[1] === before[0])
        XCTAssertEqual(texts(list), ["0", "1"])
    }

    func testOnlyTheLastValueOfOneUpdateCounts() throws {
        let runtime = try wave("for i in range(2) key \"\\(wave)_\\(i)\" { Text(\"\\(i)\") }")
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        change(runtime, ("wave", 1), ("wave", 0))
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 === $1 })
        change(runtime, ("wave", 1), ("wave", 2))
        XCTAssertEqual(list.children.map(\.key), ["2_0", "2_1"])
    }

    func testAKeyAndItsListChangeInOneUpdate() throws {
        let runtime = try runtime("""
        state wave = 0
        state rows = [["id": 1], ["id": 2]]
        VStack { for r in rows key "\\(wave)_\\(r.id)" { Text("\\(r.id)") } }
        """)
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        runtime.set("wave", 1)
        XCTAssertTrue(runtime.applyListOps("rows", [.insert(at: 0, record: ["id": 3])]))
        _ = runtime.flush()
        XCTAssertEqual(list.children.map(\.key), ["1_3", "1_1", "1_2"])
        XCTAssertFalse(list.children.contains { row in before.contains { $0 === row } })
    }

    func testRowsOverPositionsFollowHostEdits() throws {
        let runtime = try runtime("""
        state tabs = [["id": "a", "n": 0], ["id": "b", "n": 0], ["id": "c", "n": 0]]
        VStack {
            for i in range(count(tabs)) key tabs[i].id { Text("\\(tabs[i].id)\\(tabs[i].n)") }
            Group { for t in tabs key t.id { Rect() } }
        }
        """)
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        XCTAssertTrue(runtime.applyListOps("tabs", [.patch(key: "b", fields: ["n": 5])]))
        _ = runtime.flush()
        XCTAssertEqual(texts(list), ["a0", "b5", "c0"])
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 === $1 })
        XCTAssertTrue(runtime.applyListOps("tabs", [.move(key: "c", to: 0)]))
        _ = runtime.flush()
        XCTAssertEqual(texts(list), ["c0", "a0", "b5"])
        XCTAssertTrue(list.children[0] === before[2])
        XCTAssertTrue(list.children[1] === before[0])
    }

    func testAHeldRowOrderEndsWithTheKeysItWasMadeFor() throws {
        for lazy in [false, true] {
            let rows = "for i in range(3) key \"\\(wave / 2)_\\(i)\" { Text(\"\\(wave):\\(i)\") }.onMove { wave = wave }"
            let runtime = try runtime("state wave = 0\n" + (lazy ? "ScrollView { List { \(rows) } }" : "VStack { \(rows) }"))
            let list = try XCTUnwrap(loop(runtime.root))
            func shown() throws -> [String] {
                lazy ? try (0..<3).flatMap { texts(try XCTUnwrap(runtime.realize(list, row: $0))) } : texts(list)
            }
            _ = try shown()
            _ = runtime.flush()
            XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
            let drag = try XCTUnwrap(RowDrag(list, list.children[0], in: runtime, down: .zero, slot: .zero))
            XCTAssertTrue(drag.lift(at: .zero))
            let held = try shown()
            XCTAssertEqual(held, ["0:1", "0:2", "0:0"], "lazy \(lazy)")
            change(runtime, ("wave", 2))
            XCTAssertNil(list.displayOrder, "lazy \(lazy)")
            XCTAssertEqual(try shown(), ["2:0", "2:1", "2:2"], "lazy \(lazy)")
            drag.finish(emit: false)
        }
    }

    func testAFullRefreshComparesKeysThatReadState() throws {
        let runtime = try wave("for i in range(2) key \"\\(wave)_\\(i)\" { Text(\"\\(i)\") }")
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        runtime.refreshEnvironment()
        _ = runtime.flush()
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 === $1 })
    }

    func testUnbuiltLazyRowsAnswerWithTheNewKeys() throws {
        let runtime = try runtime("""
        state tabs = []
        ScrollView { List { for i in range(count(tabs)) key tabs[i].id { Text(tabs[i].id) } } }
        """)
        let ids = (0..<60).map { "t\($0)" }
        change(runtime, ("tabs", .list(ids.map { ["id": .string($0)] })))
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let before = try (0..<4).map { try XCTUnwrap(runtime.realize(list, row: $0)) }
        _ = runtime.flush()
        let next = ["t59"] + ids.dropLast()
        change(runtime, ("tabs", .list(next.map { ["id": .string($0)] })))
        XCTAssertEqual(runtime.rowKeys(list), next.map { .string($0) })
        for i in 0..<4 { XCTAssertTrue(runtime.realize(list, row: i + 1) === before[i]) }
        XCTAssertEqual(texts(try XCTUnwrap(runtime.realize(list, row: 0))), ["t59"])
    }

    func testAKeyOfItsOwnRowIsNotComparedWhenOtherStateChanges() throws {
        func update(_ key: String) throws -> (keys: [Value], evaluations: Int) {
            let runtime = try runtime("""
            state picked = 0
            state rows = [["id": 1], ["id": 2], ["id": 3]]
            VStack { let shown = picked + 1; for r in rows\(key) { Text("\\(shown)") } }
            """)
            let list = try XCTUnwrap(loop(runtime.root)), before = list.children
            let evaluations = runtime.stats.evaluations
            change(runtime, ("picked", 1))
            XCTAssertEqual(texts(list), ["2", "2", "2"])
            XCTAssertEqual(before.count, 3)
            XCTAssertTrue(zip(before, list.children).allSatisfy { $0 === $1 })
            return (list.children.map(\.key), runtime.stats.evaluations - evaluations)
        }
        let keyed = try update(" key \"row_\\(r.id)_\\(r.id)\"")
        XCTAssertEqual(keyed.keys, ["row_1_1", "row_2_2", "row_3_3"])
        XCTAssertGreaterThan(keyed.evaluations, 0)
        XCTAssertEqual(keyed.evaluations, try update("").evaluations)
    }

    func testAFullRefreshDoesNotCompareKeysOfTheirOwnRow() throws {
        func evaluations(_ key: String) throws -> Int {
            let runtime = try runtime("""
            state rows = [["id": 1], ["id": 2], ["id": 3]]
            VStack { for r in rows\(key) { Text("\\(r.id)") } }
            """)
            let list = try XCTUnwrap(loop(runtime.root)), before = list.children, count = runtime.stats.evaluations
            runtime.refreshEnvironment()
            _ = runtime.flush()
            XCTAssertTrue(zip(before, list.children).allSatisfy { $0 === $1 })
            return runtime.stats.evaluations - count
        }
        XCTAssertEqual(try evaluations(" key \"row_\\(r.id)_\\(r.id)\""), try evaluations(" key r.id"))
    }

    func testAReplacedRowLeavesWithItsTransitionAndAnEqualKeyDoesNot() throws {
        let runtime = try wave("for i in range(2) key i == 0 ? \"first\" : \"\\(wave)\" { Text(\"\\(i)\").transition(.pop) }")
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        runtime.set("wave", 1)
        let result = runtime.flush()
        XCTAssertEqual(result.removed.count, 1)
        XCTAssertTrue(result.removed.first === before[1])
        XCTAssertTrue(list.children[0] === before[0])
        XCTAssertTrue(list.children[1] !== before[1])
    }

    func testAScrollPositionInsideARowGoesWithItsKey() throws {
        let runtime = try wave("for i in range(2) key \"\\(wave / 2)_\\(i)\" { ScrollView { Text(\"\\(wave)\") }.frame(height: 20) }")
        let list = try XCTUnwrap(loop(runtime.root))
        list.children[0].children[0].scrollOffset.y = 12
        change(runtime, ("wave", 0))
        XCTAssertEqual(list.children[0].children[0].scrollOffset.y, 12)
        change(runtime, ("wave", 2))
        XCTAssertEqual(list.children[0].children[0].scrollOffset.y, 0)
    }

    func testTheRowOnScreenStaysWhenRowsOverPositionsMove() throws {
        let ids = (0..<80).map { "t\($0)" }
        func records(_ ids: [String]) -> Value { .list(ids.map { ["id": .string($0)] }) }
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state tabs = []
        ScrollView { List(spacing: 0) { for i in range(count(tabs)) key tabs[i].id { Text(tabs[i].id).frame(height: 30) } } }.fillWidth().fillHeight()
        """), state: ["tabs": records(ids)], measurer: FixedMeasurer(), visibleRowsOnly: true)
        let viewport = CGSize(width: 200, height: 300)
        let root = session.layout(in: viewport)
        let list = try XCTUnwrap(loop(root)), scroll = try XCTUnwrap(list.parent?.parent)
        scroll.scrollOffset.y = 600
        _ = session.layout(in: viewport)
        let row = try XCTUnwrap(list.children.first { texts($0) == ["t22"] })
        let place = row.children[0].frame.minY + row.frame.minY - scroll.scrollOffset.y
        session.runtime.set("tabs", records(["t70"] + ids.filter { $0 != "t70" }))
        _ = session.layout(in: viewport)
        XCTAssertTrue(list.children.contains { $0 === row })
        XCTAssertEqual(texts(row), ["t22"])
        XCTAssertEqual(row.children[0].frame.minY + row.frame.minY - scroll.scrollOffset.y, place)
        XCTAssertEqual(scroll.scrollOffset.y, 630)
    }

    private final class Language: LoomEnvironment {
        let prefix: String
        init(_ prefix: String) { self.prefix = prefix }
        func localized(_ key: String) -> String { prefix + key }
    }

    func testANewLanguageReplacesRowsKeyedByATranslation() throws {
        let runtime = try wave("for i in range(2) key l10n(\"row\") + str(i) { Text(\"\\(i)\") }")
        runtime.environment = Language("en-")
        runtime.refreshEnvironment()
        _ = runtime.flush()
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        XCTAssertEqual(before.map(\.key), ["en-row0", "en-row1"])
        runtime.environment = Language("ru-")
        runtime.refreshEnvironment()
        _ = runtime.flush()
        XCTAssertEqual(list.children.map(\.key), ["ru-row0", "ru-row1"])
        XCTAssertTrue(zip(before, list.children).allSatisfy { $0 !== $1 })
    }

    func testRowHeightsAndLaterChangesReachTheNewRows() throws {
        let runtime = try runtime("""
        state wave = 0
        state note = "a"
        ScrollView { List { for i in range(4) key "\\(wave)_\\(i)" { Text("\\(note)\\(i)") }.rowHeight(20 + wave * 10) } }
        """)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        for i in 0..<2 { _ = runtime.realize(list, row: i) }
        _ = runtime.flush()
        change(runtime, ("wave", 1))
        XCTAssertEqual(list.rowHeights, [30, 30, 30, 30])
        for i in 0..<2 { _ = runtime.realize(list, row: i) }
        change(runtime, ("note", "b"))
        XCTAssertEqual(texts(list), ["b0", "b1"])
    }

    func testAMoveBeforeTheUpdateIsKeptWhenTheKeysChange() throws {
        for lazy in [false, true] {
            let rows = "for t in tabs key \"\\(wave)_\\(t.id)\" { Text(\"\\(t.id)\\(t.n)\") }.onMove { wave = wave }"
            let runtime = try runtime("""
            state wave = 0
            state tabs = [["id": "a", "n": 0], ["id": "b", "n": 0], ["id": "c", "n": 0]]
            \(lazy ? "ScrollView { List { \(rows) } }" : "VStack { \(rows) }")
            """)
            let list = try XCTUnwrap(loop(runtime.root))
            func shown() throws -> [String] {
                lazy ? try (0..<3).flatMap { texts(try XCTUnwrap(runtime.realize(list, row: $0))) } : texts(list)
            }
            _ = try shown()
            _ = runtime.flush()
            XCTAssertTrue(runtime.applyListOps("tabs", [.patch(key: "0_b", fields: ["n": 7])]))
            XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
            change(runtime, ("wave", 1))
            XCTAssertEqual(try shown(), ["a0", "b7", "c0"], "lazy \(lazy)")
            XCTAssertEqual((lazy ? runtime.rowKeys(list) : list.children.map(\.key)), ["1_a", "1_b", "1_c"], "lazy \(lazy)")
        }
    }

    func testARowThatKeepsItsKeyTakesTheNewHeight() throws {
        let runtime = try runtime("""
        state wave = 0
        ScrollView { List { for i in range(3) key i == 0 ? "first\\(wave)" : str(i) { Text("\\(i)") }.rowHeight(20 + wave * 10) } }
        """)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let before = (0..<3).map { runtime.realize(list, row: $0) }
        _ = runtime.flush()
        change(runtime, ("wave", 1))
        XCTAssertEqual(list.rowHeights, [30, 30, 30])
        XCTAssertTrue(runtime.realize(list, row: 0) !== before[0])
        XCTAssertTrue(runtime.realize(list, row: 1) === before[1])
        XCTAssertTrue(runtime.realize(list, row: 2) === before[2])
    }

    func testReplacedRowsFollowAStateTheOldRowsDidNotRead() throws {
        for lazy in [false, true] {
            let rows = "for i in range(2) key \"\\(wave)_\\(i)\" { if wave == 1 { Text(note + str(i)) } else { Rect() } }"
            let runtime = try runtime("state wave = 0\nstate note = \"a\"\n" + (lazy ? "ScrollView { List { \(rows) } }" : "VStack { \(rows) }"))
            let list = try XCTUnwrap(loop(runtime.root))
            if lazy { for i in 0..<2 { _ = runtime.realize(list, row: i) } }
            _ = runtime.flush()
            change(runtime, ("wave", 1))
            if lazy { for i in 0..<2 { _ = runtime.realize(list, row: i) } }
            XCTAssertEqual(texts(list), ["a0", "a1"], "lazy \(lazy)")
            change(runtime, ("note", "b"))
            XCTAssertEqual(texts(list), ["b0", "b1"], "lazy \(lazy)")
        }
    }

    private func folders(_ order: String) -> Value {
        .list(order.map { .record(["id": .string(String($0)), "n": 0]) })
    }

    private func folderList(lazy: Bool) throws -> (LoomRustSession, Element) {
        let rows = "for i in range(count(folders)) key folders[i].id { Text(folders[i].id + str(folders[i].n)) }.onMove { log = from }"
        let runtime = LoomRustSession(document: try LoomCompiler.compile("""
        state folders = []
        state log = 0
        \(lazy ? "ScrollView { List { \(rows) } }" : "VStack { \(rows) }")
        """), initialState: ["folders": folders("abcdefgh")], trust: .app)
        return (runtime, try XCTUnwrap(loop(runtime.root)))
    }

    private func shown(_ runtime: LoomRustSession, _ list: Element) throws -> String {
        let rows = list.isLazy ? try (0..<list.rowCount).map { try XCTUnwrap(runtime.realize(list, row: $0)) } : list.children
        return rows.flatMap(texts).compactMap(\.first).map(String.init).joined()
    }

    func testAMoveOfRowsThatLeftTheScreenIsNotAppliedTwice() throws {
        let (runtime, list) = try folderList(lazy: true)
        for i in 0..<8 { _ = runtime.realize(list, row: i) }
        _ = runtime.flush()
        XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
        for i in 0..<4 { runtime.unrealize(list, row: i) }
        change(runtime, ("folders", folders("bcadefgh")))
        XCTAssertNil(list.displayOrder)
        XCTAssertEqual(try shown(runtime, list), "bcadefgh")
        XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
        for i in 0..<8 { runtime.unrealize(list, row: i) }
        change(runtime, ("folders", folders("cabdefgh")))
        XCTAssertEqual(try shown(runtime, list), "cabdefgh")
    }

    func testAMoveIsNotAppliedTwiceWhenTheRecordsAreAlreadyOnTheirWay() throws {
        for lazy in [false, true] {
            let (runtime, list) = try folderList(lazy: lazy)
            _ = try shown(runtime, list)
            _ = runtime.flush()
            runtime.set("folders", folders("bcadefgh"))
            XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
            _ = runtime.flush()
            XCTAssertEqual(try shown(runtime, list), "bcadefgh", "lazy \(lazy)")
        }
    }

    func testAMovedOrderStaysWhileTheRecordsKeepTheirKeys() throws {
        for lazy in [false, true] {
            let (runtime, list) = try folderList(lazy: lazy)
            _ = try shown(runtime, list)
            _ = runtime.flush()
            XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
            _ = try shown(runtime, list)
            let rows = list.children
            guard case var .list(items) = folders("abcdefgh") else { return XCTFail() }
            items[1] = .record(["id": "b", "n": 5])
            change(runtime, ("folders", .list(items)))
            XCTAssertEqual(try shown(runtime, list), "bcadefgh", "lazy \(lazy)")
            XCTAssertEqual(texts(list).first, "b5", "lazy \(lazy)")
            XCTAssertTrue(zip(rows, list.children).allSatisfy { $0 === $1 }, "lazy \(lazy)")
        }
    }

    func testARefreshDuringADragKeepsTheOrderOfRowsKeyedByTheirNumber() throws {
        for held in [false, true] {
            let runtime = try runtime("""
            state tabs = ["a", "b", "c"]
            VStack { for t, i in tabs key i { Text(t + str(i)) }.onMove { tabs = [tabs[1], tabs[2], tabs[0]] } }
            """)
            let list = try XCTUnwrap(loop(runtime.root))
            let drag = try XCTUnwrap(RowDrag(list, list.children[0], in: runtime, down: .zero, slot: .zero))
            if held { XCTAssertTrue(drag.lift(at: .zero)) }
            XCTAssertTrue(runtime.moveRow(list, from: 0, to: 2))
            _ = runtime.flush()
            let rows = list.children
            XCTAssertEqual(texts(list), ["b0", "c1", "a2"], "held \(held)")
            runtime.refreshEnvironment()
            _ = runtime.flush()
            XCTAssertEqual(texts(list), ["b0", "c1", "a2"], "held \(held)")
            XCTAssertTrue(zip(rows, list.children).allSatisfy { $0 === $1 }, "held \(held)")
            drag.finish(emit: false)
            runtime.performMove(list, from: 0, to: 2)
            _ = runtime.flush()
            XCTAssertEqual(texts(list), ["b0", "c1", "a2"], "held \(held)")
            XCTAssertNil(list.displayOrder, "held \(held)")
        }
    }

    func testNewKeysOfAnUntrustedListFitTheElementLimit() throws {
        for key in ["\\(wave)_\\(i)", "\\(i < 30 ? 0 : wave)_\\(i)", "\\(wave)_\\(59 - i)"] {
            let document = try LoomCompiler.compile("""
            state wave = 0
            VStack { for i in range(60) key "\(key)" { HStack { Text("\\(wave):\\(i)") } } }
            """)
            let runtime = LoomRustSession(document: document, trust: .untrusted, maximumElements: 200)
            let list = try XCTUnwrap(loop(runtime.root))
            for wave in 1...5 {
                change(runtime, ("wave", .int(wave)))
                XCTAssertEqual(texts(list), (0..<60).map { "\(wave):\($0)" }, key)
            }
            XCTAssertEqual(runtime.liveElements, 182, key)
        }
    }

    func testRowsMatchedByKeyStayWhenTheElementLimitIsNear() throws {
        let document = try LoomCompiler.compile("""
        state shift = 0
        VStack { for i in range(60) key i + shift { HStack { Text("\\(i)") } } }
        """)
        let runtime = LoomRustSession(document: document, trust: .untrusted, maximumElements: 200)
        let list = try XCTUnwrap(loop(runtime.root)), before = list.children
        change(runtime, ("shift", 20))
        XCTAssertEqual(texts(list), (0..<60).map(String.init))
        XCTAssertTrue(zip(before[20...], list.children).allSatisfy { $0 === $1 })
        change(runtime, ("shift", 0))
        XCTAssertEqual(texts(list), (0..<60).map(String.init))
        XCTAssertTrue(zip(before[20...], list.children[20...]).allSatisfy { $0 === $1 })
    }

    func testGridRowsAndPinnedHeadersFollowTheirKeys() throws {
        let runtime = try runtime("""
        state wave = 0
        ScrollView { LazyGrid(columns: 3) { for i in range(9) key "\\(wave)_\\(i)" { Text("\\(wave):\\(i)") } } }
        ScrollView { List { for i in range(6) key "\\(wave)_\\(i)" { if i % 3 == 0 { Text("h\\(wave)").sticky() } else { Text("\\(wave):\\(i)") } } } }
        """)
        for list in runtime.lazyForEaches { for i in 0..<list.rowCount { _ = runtime.realize(list, row: i) } }
        _ = runtime.flush()
        let before = runtime.lazyForEaches.map(\.children)
        change(runtime, ("wave", 1))
        for (list, old) in zip(runtime.lazyForEaches, before) {
            for i in 0..<list.rowCount { _ = runtime.realize(list, row: i) }
            XCTAssertEqual(list.children.map(\.key), (0..<list.rowCount).map { .string("1_\($0)") })
            XCTAssertTrue(texts(list).allSatisfy { $0.contains("1") })
            XCTAssertTrue(zip(old, list.children).allSatisfy { $0 !== $1 })
        }
        XCTAssertEqual(runtime.lazyForEaches.count, 2)
    }
}
