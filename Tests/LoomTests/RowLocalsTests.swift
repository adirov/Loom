import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class RowLocalsTests: XCTestCase {
    func testEagerInsertionWithSharedStateOnlyRefreshesExistingRows() throws {
        let runtime = try loomRuntime("""
        state items = []
        state suffix = ""
        VStack {
            for item in items key item.id { Text(item.name + suffix) }
        }
        """, trust: .app)
        runtime.set("items", .list([record(1, "First")]))
        _ = runtime.flush()
        let before = runtime.stats.rowUpdates
        runtime.set("suffix", .string("!"))
        XCTAssertTrue(runtime.applyListOps("items", [.insert(at: 1, record: record(2, "Second"))]))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["First!", "Second!"])
        XCTAssertEqual(runtime.stats.rowUpdates - before, 1)
    }

    func testEagerRowInsertedAndPatchedInOneBatch() throws {
        let runtime = try loomRuntime("""
        state items = []
        VStack {
            for item in items key item.id { Text(item.name) }
        }
        """, trust: .app)
        runtime.set("items", .list([record(1, "First")]))
        _ = runtime.flush()
        XCTAssertTrue(runtime.applyListOps("items", [
            .insert(at: 1, record: record(2, "Draft")),
            .patch(key: .int(2), fields: ["name": .string("Final")], at: 1)
        ]))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["First", "Final"])
    }

    func shape(_ e: Element, _ out: inout [String]) {
        out.append("\(e.kind) \(e.style.text) \(e.style.hidden) [\(Array(e.locals).map { "\($0)" }.joined(separator: ","))]")
        for c in e.children { shape(c, &out) }
    }

    func shape(_ e: Element) -> [String] {
        var out: [String] = []
        shape(e, &out)
        return out
    }

    func record(_ id: Int, _ name: String, _ on: Bool = true, _ tags: [String] = []) -> Value {
        .record(["id": .int(id), "name": .string(name), "on": .bool(on), "tags": .list(tags.map { .string($0) })])
    }

    func descendants(_ e: Element, _ body: (Element) -> Void) {
        for c in e.children {
            body(c)
            descendants(c, body)
        }
    }

    private func heightHintList() throws -> LoomRustSession {
        try loomRuntime("""
        state items = []
        ScrollView {
            List(spacing: 3) {
                for item in items key item.id { Rect().frame(height: item.h) }
            }
        }
        """, trust: .app)
    }

    func testFractionalOffscreenHeightChangesRepositionRealizedRows() throws {
        let rt = try heightHintList()
        func item(_ id: Int, _ height: Double) -> Value {
            .record(["id": .int(id), "h": .double(height)])
        }
        rt.rowHeightHint = { _, value in
            guard case let .record(record) = value, let height = record["h"]?.asDouble else { return nil }
            return CGFloat(height)
        }
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        func layout() {
            if rt.flush().needsLayout { engine.placePage(rt, in: CGSize(width: 320, height: 480), realizedRowsOnly: true) }
        }
        rt.set("items", .list((0..<100).map { item($0, 24) }))
        layout()
        let list = try XCTUnwrap(rt.lazyForEaches.first)
        let last = try XCTUnwrap(rt.realize(list, row: 99))
        _ = rt.flush()
        engine.placePage(rt, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)
        func verify(_ shift: CGFloat, file: StaticString = #filePath, line: UInt = #line) {
            layout()
            let expected = CGFloat(99 * 27) + shift
            XCTAssertEqual(list.rowOffsets[99], expected, file: file, line: line)
            XCTAssertEqual(last.children.first?.frame.minY, expected, file: file, line: line)
            XCTAssertEqual(rt.root.contentSize.height, expected + (list.rowCount == 100 ? 24 : 51), file: file, line: line)
        }
        verify(0)
        XCTAssertTrue(rt.applyListOps("items", [.patch(key: 1, fields: ["h": 24.25], at: 1)]))
        verify(0.25)
        let batch = (2...80).map { LoomListOp.update(key: .int($0), record: item($0, 24.25), at: $0) }
        XCTAssertTrue(rt.applyListOps("items", batch))
        verify(20)
        XCTAssertTrue(rt.applyListOps("items", (1...80).map { .update(key: .int($0), record: item($0, 24.5), at: $0) }))
        verify(40)
        XCTAssertTrue(rt.applyListOps("items", [
            .patch(key: 3, fields: ["h": 24.25], at: 3),
            .insert(at: 100, record: item(100, 24))
        ]))
        verify(39.75)
        rt.rowHeightHint = nil
        XCTAssertTrue(rt.applyListOps("items", [.patch(key: 81, fields: ["h": 25], at: 81)]))
        verify(39.75 - 24 + list.rowHeightEstimate)
        XCTAssertFalse(LoomRowGeometry.measured(list.rowHeights[81]))
        rt.rowHeightHint = { _, _ in 0 }
        XCTAssertTrue(rt.applyListOps("items", [.patch(key: 81, fields: ["h": 0], at: 81)]))
        verify(39.75 - 24)
        XCTAssertTrue(LoomRowGeometry.measured(list.rowHeights[81]))
    }

    func testSeparatedHeightHintsReflowAllChangedRowsInOneSnapshot() throws {
        let rt = try heightHintList()
        func item(_ id: Int, _ height: Int) -> Value {
            .record(["id": .int(id), "h": .int(height)])
        }
        rt.rowHeightHint = { _, value in
            guard case let .record(record) = value, let height = record["h"]?.asInt else { return nil }
            return CGFloat(height)
        }
        var items = (0..<100).map { item($0, 24) }
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        func layout() {
            rt.set("items", .list(items))
            _ = rt.flush()
            engine.placePage(rt, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)
        }
        layout()
        let list = try XCTUnwrap(rt.lazyForEaches.first)
        let first = try XCTUnwrap(rt.realize(list, row: 0))
        let last = try XCTUnwrap(rt.realize(list, row: 99))
        layout()
        var expected = CGFloat(99 * 27)
        for indices in [[2, 7], [85, 92], [5, 95]] {
            for index in indices { items[index] = item(index, 48) }
            layout()
            for index in indices { XCTAssertEqual(list.rowHeightList[index], 48) }
            XCTAssertTrue(list.lazyRows?[0] === first)
            XCTAssertTrue(list.lazyRows?[99] === last)
            XCTAssertEqual(list.children.count, 2)
            expected += CGFloat(indices.count * 24)
            XCTAssertEqual(list.rowOffsets.last, expected)
            XCTAssertEqual(last.children.first?.frame.minY, expected)
        }
        items[30] = item(30, 72)
        items.insert(item(100, 24), at: 1)
        layout()
        expected += 48 + 27
        XCTAssertEqual(list.rowHeightList[31], 72)
        XCTAssertTrue(list.lazyRows?[100] === last)
        XCTAssertEqual(last.children.first?.frame.minY, expected)
        items[73] = item(72, 36)
        items.remove(at: 98)
        layout()
        expected += 12 - 27
        XCTAssertEqual(list.rowHeightList[73], 36)
        XCTAssertTrue(list.lazyRows?[99] === last)
        XCTAssertEqual(last.children.first?.frame.minY, expected)
    }

    private func unmountedLocals(_ runtime: LoomRustSession, _ list: Element, _ rows: Range<Int>) throws -> [[Value]] {
        try rows.clamped(to: 0..<list.rowCount).filter { !list.isLazyRowRealized($0) }.map { index in
            let row = try XCTUnwrap(runtime.realize(list, row: index))
            defer { runtime.unrealize(list, row: index) }
            return Array(row.locals)
        }
    }

    func testRowTextSourcesUseDisplayPositionsAndSkipRealizedRows() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        ScrollView { List { for item, i in items key item { Text(str(item)) } } }
        """)
        for items in [Value.int(5), .list((0..<5).map(Value.int))] {
            let rt = LoomRustSession(document: doc, initialState: ["items": items])
            let list = try XCTUnwrap(rt.lazyForEaches.first)
            XCTAssertTrue(rt.moveRow(list, from: 1, to: 3))
            _ = try XCTUnwrap(rt.realize(list, row: 2))
            let slots = rt.slots
            let source = try unmountedLocals(rt, list, 1..<4)
            XCTAssertEqual(source, [[.int(2), .int(1)], [.int(1), .int(3)]])
            XCTAssertEqual(slots, rt.slots)
            XCTAssertEqual(try unmountedLocals(rt, list, 4..<9), [[.int(4), .int(4)]])
            list.displayOrder = [1, 0]
            XCTAssertEqual(try unmountedLocals(rt, list, 1..<4), source)
            XCTAssertTrue(rt.moveRow(list, from: 3, to: 1))
            XCTAssertEqual(try unmountedLocals(rt, list, -2..<2), [[.int(0), .int(0)], [.int(1), .int(1)]])
            XCTAssertNil(list.displayOrder)
        }
    }

    func testRowTextSourcesStayWithinBothListSizesDuringAnInsert() throws {
        let rt = try loomRuntime("""
        state items = [10, 20, 30]
        ScrollView { List { for item in items key item { Text(str(item)) } } }
        """)
        let list = try XCTUnwrap(rt.lazyForEaches.first)
        XCTAssertTrue(rt.applyListOps("items", [.insert(at: 1, record: .int(15))]))
        XCTAssertEqual(rt.listCount(of: "items"), 4)
        XCTAssertEqual(list.rowCount, 3)
        XCTAssertEqual(try unmountedLocals(rt, list, 2..<4), [[.int(20), .int(2)]])
        _ = rt.flush()
        XCTAssertEqual(try unmountedLocals(rt, list, 2..<4), [[.int(20), .int(2)], [.int(30), .int(3)]])
    }

    func testLazyMoveStopsAfterTheLastReusableRowIncludingDuplicateKeys() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        ScrollView { List { for item in items key item.id { Text(item.name) } } }
        """)
        func move(tailCount: Int) throws -> Int {
            let items = [record(7, "A"), record(5, "B"), record(5, "C"), record(9, "D")]
                + Array(repeating: record(5, "E"), count: tailCount)
            let rt = LoomRustSession(document: doc, initialState: ["items": .list(items)])
            let list = try XCTUnwrap(rt.lazyForEaches.first)
            let rows = try (0..<4).map { try XCTUnwrap(rt.realize(list, row: $0)) }
            _ = rt.flush()
            rt.rowHeightHint = { _, _ in 44 }
            let before = rt.stats.evaluations
            XCTAssertTrue(rt.moveRow(list, from: 0, to: 2))
            let evaluations = rt.stats.evaluations - before

            XCTAssertEqual(list.children.compactMap { $0.locals.last?.asInt }, Array(0...3))
            XCTAssertEqual(list.children.count, 4)
            let updated = try XCTUnwrap(list.lazyRows)
            for (index, previous) in [1, 2, 0, 3].enumerated() {
                XCTAssertTrue(updated[index] === rows[previous])
                XCTAssertEqual(updated[index]?.locals.last, .int(index))
            }
            XCTAssertNil(updated[4])
            XCTAssertEqual(list.rowHeightList.last, 44)
            XCTAssertEqual(rt.realize(list, row: 4)?.locals.dropLast().last, items[4])
            return evaluations
        }
        let short = try move(tailCount: 1)
        XCTAssertEqual(try move(tailCount: 1000), short)
    }

    func testLazyMoveStillEvaluatesKeysThatReadTheEnvironment() throws {
        final class Environment: LoomEnvironment {
            var calls: [String] = []
            func localized(_ key: String) -> String {
                calls.append(key)
                return key
            }
        }
        let doc = try LoomCompiler.compile("""
        state items = ["a", "b", "c", "d"]
        ScrollView { List { for item in items key l10n(item) { Text(item) } } }
        """)
        let environment = Environment()
        let rt = LoomRustSession(document: doc, environment: environment)
        let list = try XCTUnwrap(rt.lazyForEaches.first)
        _ = try XCTUnwrap(rt.realize(list, row: 0))
        environment.calls.removeAll()
        XCTAssertTrue(rt.moveRow(list, from: 0, to: 1))
        XCTAssertEqual(environment.calls, ["b", "a", "c", "d"])
    }

    func testLazyRowsKeepDuplicateOrderAcrossFullAndPartialChanges() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        ScrollView { List { for item in items key item { Text(str(item)) } } }
        """)
        let old = [0, 1, 2, 5, 7, 5, 7, 5, 5, 9, 10, 11]
        let new = [0, 1, 2, 7, 5, 7, 5, 7, 7, 9, 10, 11]
        let expected: [Int?] = [0, 1, 2, 4, 3, 6, 5, nil, nil, 9, 10, 11]
        for laidOut in [false, true] {
            let rt = LoomRustSession(document: doc, initialState: ["items": .list(old.map(Value.int))])
            let list = try XCTUnwrap(rt.lazyForEaches.first)
            let rows = try old.indices.map { try XCTUnwrap(rt.realize(list, row: $0)) }
            _ = rt.flush()
            if laidOut {
                LoomHostLayout(measurer: FixedMeasurer()).placePage(rt, in: CGSize(width: 320, height: 480))
            }
            XCTAssertEqual(list.offsetsValid, laidOut)
            let heights = old.indices.map { CGFloat(20 + $0) }
            list.rowHeights = heights
            rt.set("items", .list(new.map(Value.int)))
            _ = rt.flush()
            XCTAssertEqual(list.offsetsValid, laidOut)
            let updated = try XCTUnwrap(list.lazyRows)
            XCTAssertEqual(updated.count, expected.count)
            for (index, previous) in expected.enumerated() {
                if let previous {
                    XCTAssertTrue(updated[index] === rows[previous])
                    XCTAssertEqual(list.rowHeightList[index], heights[previous])
                    XCTAssertEqual(updated[index]?.locals.last, .int(index))
                } else {
                    XCTAssertNil(updated[index])
                    XCTAssertEqual(rt.realize(list, row: index)?.key, .int(new[index]))
                }
            }
            XCTAssertNil(rows[7].parent)
            XCTAssertNil(rows[8].parent)
        }
    }

    func testOrderedRowsKeepTheirPrefixAndObserveSimultaneousStateChanges() throws {
        let rt = try loomRuntime("""
        state items = []
        state suffix = "!"
        VStack {
            for it in items key it.id { Text(it.name + suffix) }
        }
        """, state: ["items": .list([record(1, "a"), record(2, "b"), record(3, "c")])])
        let rows = try XCTUnwrap(rt.root.children.first)
        let old = rows.children
        rt.set("items", .list([record(1, "a"), record(2, "b"), record(4, "d"), record(3, "c")]))
        _ = rt.flush()
        XCTAssertEqual(texts(rows), ["a!", "b!", "d!", "c!"])
        XCTAssertTrue(rows.children[0] === old[0] && rows.children[1] === old[1] && rows.children[3] === old[2])
        rt.set("items", .list([record(1, "a"), record(2, "B")]))
        rt.set("suffix", .string("?"))
        _ = rt.flush()
        XCTAssertEqual(texts(rows), ["a?", "B?"])
        XCTAssertTrue(rows.children[0] === old[0] && rows.children[1] === old[1])
    }

    func testAChangedRowItemReachesEveryDescendant() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        state suffix = "!"
        VStack {
            for it in items key it.id {
                VStack {
                    HStack {
                        Text(it.name)
                        if it.on { Text("on \\(it.name)") } else { Text("off \\(it.name)") }
                    }
                    let label = it.name + suffix
                    Text(label)
                    Group { Text("\\(it.id): \\(label)") }
                }
            }
        }
        """)
        let rt = LoomRustSession(document: doc, initialState: ["items": .list([record(1, "a"), record(2, "b")])])
        let fe = try XCTUnwrap(rt.root.children.first)
        XCTAssertEqual(fe.kind, .forEach)
        let rows = fe.children
        let changes: [[Value]] = [
            [record(1, "a2", false), record(2, "b")],
            [record(1, "a2", false), record(2, "b3", true)],
            [record(1, "a4", true), record(2, "b5", false)],
        ]
        for (step, items) in changes.enumerated() {
            rt.set("items", .list(items))
            _ = rt.flush()
            XCTAssertTrue(fe.children.elementsEqual(rows, by: ===), "step \(step): keyed rows kept")
            for (i, row) in fe.children.enumerated() {
                let itemSlot = row.locals.count - 2
                XCTAssertEqual(row.locals[itemSlot], items[i], "step \(step)")
                descendants(row) { d in
                    XCTAssertEqual(d.locals[itemSlot], items[i], "step \(step): \(d.kind)")
                    XCTAssertEqual(d.locals[itemSlot + 1], .int(i), "step \(step): \(d.kind)")
                }
            }
            let fresh = LoomRustSession(document: doc, initialState: ["items": .list(items)])
            XCTAssertEqual(texts(rt.root), texts(fresh.root), "step \(step)")
            XCTAssertEqual(shape(rt.root), shape(fresh.root), "step \(step)")
        }
    }

    func testButtonAndLambdaKeepTheirOwnRowAfterAReorder() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        state picked = -1
        state seen = ""
        VStack {
            for it in items key it.id {
                HStack {
                    Text(join(map(it.tags, t => "\\(it.name):\\(t)"), ","))
                    Button(it.name) { picked = it.id; seen = join(map(it.tags, t => it.name + t), ",") }
                }
            }
        }
        """)
        var items = [record(1, "a", true, ["x", "y"]), record(2, "b", true, ["z"]), record(3, "c", true, [])]
        let rt = LoomRustSession(document: doc, initialState: ["items": .list(items)])
        let fe = try XCTUnwrap(rt.root.children.first)
        XCTAssertEqual(fe.kind, .forEach)
        func button(_ id: Int) throws -> Element {
            let row = try XCTUnwrap(fe.children.first { r in
                if case let .record(rec) = r.locals[r.locals.count - 2] { return rec["id"] == .int(id) }
                return false
            })
            var found: Element?
            descendants(row) { d in if d.style.onTap != nil { found = d } }
            return try XCTUnwrap(found)
        }
        let before = try (1...3).map { try button($0) }
        let orders: [[Int]] = [[2, 0, 1], [1, 2, 0], [0, 1, 2], [2, 1, 0]]
        for (step, order) in orders.enumerated() {
            items = order.map { items[$0] }
            rt.set("items", .list(items))
            _ = rt.flush()
            for id in 1...3 {
                let b = try button(id)
                XCTAssertTrue(b === before[id - 1], "step \(step): the button element is kept")
                rt.perform(action: try XCTUnwrap(b.style.onTap), on: b)
                _ = rt.flush()
                XCTAssertEqual(rt.value(of: "picked"), .int(id), "step \(step)")
                let rec = items.first { if case let .record(r) = $0 { return r["id"] == .int(id) }; return false }
                guard case let .record(r)? = rec, case let .list(tags)? = r["tags"], case let .string(name)? = r["name"] else { return XCTFail() }
                XCTAssertEqual(rt.value(of: "seen"), .string(tags.map { name + ($0.asString ?? "") }.joined(separator: ",")), "step \(step)")
            }
            let fresh = LoomRustSession(document: doc, initialState: ["items": .list(items)])
            XCTAssertEqual(texts(rt.root), texts(fresh.root), "step \(step)")
        }
    }

    func testViewsAfterALoopFollowTheirLetWhenRowsHaveOneToo() throws {
        let document = try LoomCompiler.compile("""
        state tasks = [["id": 1, "title": "Milk", "done": false], ["id": 2, "title": "Bread", "done": false]]
        VStack {
            let open = filter(tasks, t => !t.done)
            for task in open key task.id {
                let total = count(tasks)
                Text("\\(task.title) of \\(total)")
            }
            Text("\\(count(open)) open")
        }
        """)
        func task(_ id: Int, _ title: String, done: Bool = false) -> Value {
            .record(["id": .int(id), "title": .string(title), "done": .bool(done)])
        }
        let runtime = LoomRustSession(document: document, trust: .app)
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["Milk of 2", "Bread of 2", "2 open"])
        runtime.set("tasks", .list([task(1, "Milk"), task(2, "Bread"), task(3, "Eggs")]))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["Milk of 3", "Bread of 3", "Eggs of 3", "3 open"])
        runtime.set("tasks", .list([task(1, "Milk"), task(2, "Bread", done: true), task(3, "Eggs")]))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["Milk of 3", "Eggs of 3", "2 open"])
    }

    func testNestedForInsideForSeesItsOuterRow() throws {
        let doc = try LoomCompiler.compile("""
        state groups = []
        state mark = "*"
        VStack {
            for g in groups key g.id {
                VStack {
                    Text("group \\(g.name)")
                    for t, j in g.tags {
                        let full = g.name + "/" + t + mark
                        HStack {
                            Text(full)
                            Text("\\(g.id).\\(j)")
                        }
                    }
                }
            }
        }
        """)
        let states: [([Value], String)] = [
            ([record(1, "a", true, ["x", "y"]), record(2, "b", true, ["z"])], "*"),
            ([record(1, "A", true, ["x", "y"]), record(2, "b", true, ["z"])], "*"),
            ([record(1, "A", true, ["x", "y"]), record(2, "b", true, ["z"])], "#"),
            ([record(2, "b", true, ["z", "w"]), record(1, "A", true, ["y"])], "#"),
            ([record(2, "bb", true, ["q", "w"]), record(1, "A", true, ["y"]), record(3, "c", true, ["k"])], "!"),
            ([record(3, "c", true, [])], "!"),
        ]
        let rt = LoomRustSession(document: doc, initialState: ["groups": .list(states[0].0), "mark": .string(states[0].1)])
        for (step, (groups, mark)) in states.enumerated() {
            rt.set("groups", .list(groups))
            rt.set("mark", .string(mark))
            _ = rt.flush()
            let fresh = LoomRustSession(document: doc, initialState: ["groups": .list(groups), "mark": .string(mark)])
            XCTAssertEqual(texts(rt.root), texts(fresh.root), "step \(step)")
            XCTAssertEqual(shape(rt.root), shape(fresh.root), "step \(step)")
            let outer = try XCTUnwrap(rt.root.children.first)
            for row in outer.children {
                let n = row.locals.count
                descendants(row) { d in
                    XCTAssertTrue(d.locals.count >= n)
                    XCTAssertTrue(d.locals.prefix(n).elementsEqual(row.locals), "step \(step): \(d.kind)")
                }
            }
        }
    }

    func testLazyRowsUnrealizedAndRealizedAgainSeeTheirItems() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        state tick = 0
        ScrollView {
            List {
                for it in items key it.id {
                    VStack {
                        Text(it.name)
                        let x = "\\(it.id)-\\(tick)"
                        Text(x)
                    }
                }
            }
        }
        """)
        var items = (0..<30).map { record($0, "n\($0)") }
        let rt = LoomRustSession(document: doc, initialState: ["items": .list(items)])
        let fe = try XCTUnwrap(rt.lazyForEaches.first)
        for i in 0..<8 { rt.realize(fe, row: i) }
        _ = rt.flush()
        func check(_ step: Int) throws {
            for (i, r) in (fe.lazyRows ?? []).enumerated() {
                guard let row = r else { continue }
                guard case let .record(rec) = items[i], case let .string(name)? = rec["name"] else { return XCTFail() }
                let tick = rt.value(of: "tick")?.asInt ?? 0
                XCTAssertEqual(texts(row), [name, "\(rec["id"]?.asInt ?? -1)-\(tick)"], "step \(step) row \(i)")
                XCTAssertEqual(row.locals.last, .int(i), "step \(step) row \(i)")
                descendants(row) { d in XCTAssertTrue(d.locals.prefix(row.locals.count).elementsEqual(row.locals), "step \(step) row \(i)") }
            }
        }
        for step in 1...8 {
            rt.unrealize(fe, row: step % 8)
            switch step % 4 {
            case 0: items.swapAt(step % 8, (step + 3) % 8)
            case 1: items[step % 8] = record(100 + step, "new\(step)")
            case 2: items.insert(record(200 + step, "ins\(step)"), at: 2)
            default: items[(step + 1) % 8] = record({ if case let .record(r) = items[(step + 1) % 8] { return r["id"]?.asInt ?? 0 }; return 0 }(), "renamed\(step)")
            }
            rt.set("items", .list(items))
            rt.set("tick", .int(step))
            rt.realize(fe, row: step % 8)
            _ = rt.flush()
            try check(step)
            for i in 0..<8 where fe.lazyRows?[i] == nil { rt.realize(fe, row: i) }
            _ = rt.flush()
            try check(step)
        }
    }

    static let randomSource = """
    state groups = []
    state mark = "*"
    state show = true
    VStack {
        for g in groups key g.id {
            VStack {
                let head = g.name + mark
                Text(head)
                if g.on && show { Text("on \\(g.id)") }
                for t, j in g.tags {
                    HStack {
                        Text("\\(head) \\(t) \\(j)")
                        let deep = t + g.name
                        Text(join(map(g.tags, u => deep + u), ","))
                    }
                }
                Button(g.name) { mark = g.name }
            }
        }
        for g in groups {
            Text("\\(g.name)\\(mark)")
        }
    }
    """

    func testRandomRowLocalUpdatesMatchAFreshRuntime() throws {
        let doc = try LoomCompiler.compile(RowLocalsTests.randomSource)
        var rng = SplitMix(seed: 0x5eed)
        let names = ["a", "b", "c", "d", "e"]
        let tagPool = ["x", "y", "z"]
        func randomGroup(_ id: Int) -> Value {
            record(id, names[Int(rng.next() % 5)], rng.next() % 2 == 0, (0..<Int(rng.next() % 3)).map { _ in tagPool[Int(rng.next() % 3)] })
        }
        var groups: [Value] = (0..<4).map { randomGroup($0) }
        var mark = "*", show = true
        let rt = LoomRustSession(document: doc, initialState: ["groups": .list(groups)])
        for step in 0..<300 {
            switch rng.next() % 7 {
            case 0: groups.shuffle(using: &rng)
            case 1: if !groups.isEmpty { groups.remove(at: Int(rng.next() % UInt64(groups.count))) }
            case 2: groups.insert(randomGroup(Int(rng.next() % 9)), at: groups.isEmpty ? 0 : Int(rng.next() % UInt64(groups.count + 1)))
            case 3:
                if !groups.isEmpty {
                    let i = Int(rng.next() % UInt64(groups.count))
                    if case let .record(r) = groups[i] { groups[i] = randomGroup(r["id"]?.asInt ?? 0) }
                }
            case 4: mark = ["*", "#", "!"][Int(rng.next() % 3)]
            case 5: show.toggle()
            default:
                let buttons = collect(rt.root) { $0.style.onTap != nil }
                if !buttons.isEmpty {
                    let b = buttons[Int(rng.next() % UInt64(buttons.count))]
                    rt.perform(action: try XCTUnwrap(b.style.onTap), on: b)
                    mark = rt.value(of: "mark")?.asString ?? mark
                }
            }
            rt.set("groups", .list(groups))
            rt.set("mark", .string(mark))
            rt.set("show", .bool(show))
            _ = rt.flush()
            let fresh = LoomRustSession(document: doc, initialState: ["groups": .list(groups), "mark": .string(mark), "show": .bool(show)])
            XCTAssertEqual(shape(rt.root), shape(fresh.root), "step \(step)")
            if shape(rt.root) != shape(fresh.root) { break }
        }
    }

    func collect(_ e: Element, _ pick: (Element) -> Bool) -> [Element] {
        var out: [Element] = []
        if pick(e) { out.append(e) }
        for c in e.children { out += collect(c, pick) }
        return out
    }

    func testRowLocalsReachDescendantsAndBindings() throws {
        let rt = try loomRuntime("""
        state items = [1, 2]
        VStack {
            for x in items {
                HStack {
                    Text("\\(x)")
                    let y = x * 2
                    Text("\\(y)")
                }
            }
        }
        """)
        let fe = try XCTUnwrap(rt.root.children.first)
        XCTAssertEqual(fe.children.count, 2)
        for (index, row) in fe.children.enumerated() {
            let h = try XCTUnwrap(row.children.first)
            XCTAssertEqual(h.locals, row.locals)
            XCTAssertEqual(h.children[0].locals, row.locals)
            let bind = h.children[1]
            XCTAssertEqual(bind.kind, .bind)
            let text = try XCTUnwrap(bind.children.first)
            XCTAssertEqual(text.locals, row.locals + [.int((index + 1) * 2)])
            XCTAssertEqual(text.style.text, String((index + 1) * 2))
        }
        #if canImport(ObjectiveC)
        XCTAssertLessThanOrEqual(class_getInstanceSize(Element.self), 600)
        #endif
    }
}
