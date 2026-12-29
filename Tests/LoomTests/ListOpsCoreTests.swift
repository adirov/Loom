import XCTest
import LoomCompiler
@testable import LoomCore

final class ListOpsCoreTests: XCTestCase {
    func testDocumentRowHeightsFollowKeyedChangesAndOuterState() throws {
        let source = """
        state rows = [["id":"a", "h":21], ["id":"b", "h":34]]
        state extra = 2
        List {
            for row in rows key row.id { Text(row.id).frame(height: row.h + extra) }.rowHeight(row.h + extra)
        }
        """
        let document = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let runtime = LoomRustSession(document: document, trust: .app)
        runtime.rowHeightHint = { _, _ in 99 }
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertEqual(list.rowHeights, [23, 36])
        runtime.set("extra", .int(4))
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [25, 38])
        XCTAssertTrue(runtime.applyListOps("rows", [.remove(key: .string("a")), .insert(at: 1, record: .record(["id": .string("c"), "h": .int(47)]))]))
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [38, 51])
        runtime.set("extra", .int(5))
        runtime.set("rows", .list([.record(["id": .string("c"), "h": .int(51)]), .record(["id": .string("b"), "h": .int(34)])]))
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [56, 39])
    }

    func testAChangedRowKeepsItsMeasuredHeightInsteadOfItsHint() throws {
        let document = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id { Rect().frame(height: 30).id(row.id) }.rowHeight(20)
            }
        }
        """)
        var rows: [Value] = (0..<6).map { ["id": .string("row\($0)"), "read": false] }
        let runtime = LoomRustSession(document: document, initialState: ["rows": .list(rows)])
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        for index in rows.indices { runtime.realize(list, row: index) }
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        engine.placePage(runtime, in: CGSize(width: 320, height: 480))
        rows[1] = ["id": "row1", "read": true]
        runtime.set("rows", .list(rows))
        _ = runtime.flush()
        engine.placePage(runtime, in: CGSize(width: 320, height: 480))
        XCTAssertEqual(list.rowHeights, [30, 30, 30, 30, 30, 30])
        XCTAssertEqual(list.lazyRows?.compactMap { $0?.children.first?.frame.minY }, [0, 30, 60, 90, 120, 150])
    }

    func testListEditsChangeTheRowTablesInPlace() throws {
        let document = try LoomCompiler.compile("state rows = range(200)\nList { for row in rows key row { Text(str(row)).frame(height: 20) } }")
        let runtime = LoomRustSession(document: document, trust: .app)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let engine = LoomHostLayout(measurer: FixedMeasurer()), size = CGSize(width: 300, height: 400), reserved = 4_000
        for index in 0..<20 { runtime.realize(list, row: index) }
        engine.placePage(runtime, in: size)
        list.lazyRows?.reserveCapacity(reserved)
        list.rowHeights.reserveCapacity(reserved)
        list.rowOffsets.reserveCapacity(reserved)
        func assertInPlace(_ name: String) {
            XCTAssertGreaterThanOrEqual(list.lazyRows?.capacity ?? 0, reserved, "\(name): rows")
            XCTAssertGreaterThanOrEqual(list.rowHeights.capacity, reserved, "\(name): heights")
            XCTAssertGreaterThanOrEqual(list.rowOffsets.capacity, reserved, "\(name): offsets")
        }
        assertInPlace("before")
        let edits: [(String, [LoomListOp])] = [
            ("insertion", [.insert(at: 0, record: .int(1_000))]),
            ("removal", [.remove(key: .int(3), at: nil)]),
            ("move", [.move(key: .int(150), to: 0, from: nil)]),
            ("scattered insertions", (0..<20).map { .insert(at: $0 * 7, record: .int(2_000 + $0)) }),
            ("scattered removals", (0..<20).map { .remove(key: .int(20 + $0 * 5), at: nil) }),
        ]
        for (name, edit) in edits {
            XCTAssertTrue(runtime.applyListOps("rows", edit), name)
            _ = runtime.flush()
            assertInPlace(name)
            engine.placePage(runtime, in: size)
            assertInPlace("\(name), after the layout")
            XCTAssertEqual(list.lazyRows?.count, runtime.value(of: "rows")?.asList?.count, name)
        }
    }

    func testRowIDSearchWaitsForBoundRowResourcesBeforeReadingPresentation() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Row presentation", functions: [
            LoomFunction("ready", ["item"], kind: .pure, access: .public, summary: "Ready")
        ])])
        var prepared: [Int] = []
        var reads: [Int] = []
        libraries.implement("probe.ready") { args in
            let item = args[0].asInt ?? -1
            reads.append(item)
            return .bool(prepared.contains(item))
        }
        let document = try LoomCompiler.compile(#"""
        import probe
        state rows = range(100)
        List {
            for item in rows key item {
                let ready = probe.ready(item)
                if ready {
                    Text("Ready").id("row-\(item)")
                } else {
                    Text("Waiting").id("row-\(item)")
                }
            }
        }
        """#, libraries: libraries)
        let runtime = LoomRustSession(document: document, libraries: libraries, trust: .app)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertTrue(runtime.bindLazyRowResources(to: list, prepare: { _, value in
            prepared.append(value.asInt ?? -1)
        }, retire: { _ in }))
        XCTAssertNil(runtime.realizeRow(withId: "missing", in: list))
        XCTAssertTrue(reads.isEmpty)
        XCTAssertTrue(prepared.isEmpty)
        let row = try XCTUnwrap(runtime.realizeRow(withId: "row-97", in: list))
        XCTAssertEqual(runtime.rowKey(of: row), 97)
        XCTAssertEqual(prepared, [97])
        XCTAssertEqual(reads, [97])
    }

    func testRealizeRowResolvesOnlyBindingsNeededForTheActiveID() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Row labels", functions: [
            LoomFunction("title", ["item"], kind: .pure, access: .public, summary: "Title")
        ])])
        var reads = 0
        libraries.implement("probe.title") { args in
            reads += 1
            return .string(args[0].text)
        }
        let document = try LoomCompiler.compile(#"""
        import probe
        state rows = range(1000)
        List {
            for item, index in rows key item {
                let label = probe.title(item)
                let number = item + 1
                let even = number % 2 == 0
                if even {
                    let suffix = "\(number)-\(index)"
                    Text(label).id("even-\(suffix)")
                } else {
                    Text(label).id("odd-\(number)")
                }
            }
        }
        """#, libraries: libraries)
        let runtime = LoomRustSession(document: document, libraries: libraries, trust: .app)
        XCTAssertNil(runtime.realizeRow(withId: "odd-998"))
        XCTAssertEqual(reads, 0)
        let even = try XCTUnwrap(runtime.realizeRow(withId: "even-998-997"))
        XCTAssertEqual(runtime.rowKey(of: even), 997)
        let odd = try XCTUnwrap(runtime.realizeRow(withId: "odd-999"))
        XCTAssertEqual(runtime.rowKey(of: odd), 998)
        XCTAssertEqual(reads, 2)
        XCTAssertNil(runtime.realizeRow(withId: "even-998-997"))
    }

    func testRowIDSearchSkipsUnrelatedBindingsAndInactiveBranches() throws {
        let document = try LoomCompiler.compile(#"""
        state rows = range(1000)
        List {
            for item in rows key item {
                let title = "Title \(item)"
                if item < 500 {
                    Text(title)
                } else {
                    Text(title).id(item)
                }
            }
        }
        """#)
        let runtime = LoomRustSession(document: document, trust: .app)
        XCTAssertNil(runtime.realizeRow(withId: "499"))
        let row = try XCTUnwrap(runtime.realizeRow(withId: "999"))
        XCTAssertEqual(runtime.rowKey(of: row), 999)
        XCTAssertEqual(runtime.lazyForEaches.first?.children.count, 1)
    }

    func testRealizeRowFindsRenderedIDsInTheActiveBranch() throws {
        let document = try LoomCompiler.compile(#"""
        state rows = range(16)
        List {
            for i in rows key i {
                if i % 2 == 0 {
                    Text("Even").id("even-\(i)")
                } else {
                    Text("Odd").id(i)
                }
            }
        }
        """#)
        let runtime = LoomRustSession(document: document, trust: .app)
        let stringRow = try XCTUnwrap(runtime.realizeRow(withId: "even-12"))
        XCTAssertEqual(runtime.rowKey(of: stringRow), 12)

        let numericRow = try XCTUnwrap(runtime.realizeRow(withId: "11"))
        XCTAssertEqual(runtime.rowKey(of: numericRow), 11)
        XCTAssertNil(runtime.realizeRow(withId: "even-11"))
    }

    func testMissingRowEvaluatesEachDynamicIDOnce() throws {
        let library = LoomLibrary(name: "probe", summary: "Test row IDs.", functions: [
            LoomFunction("rowId", ["index"], kind: .pure, access: .public, summary: "Get the row ID.")
        ])
        let libraries = LoomLibraries([library])
        var reads = 0
        libraries.implement("probe.rowId") { args in
            reads += 1
            return .string("item-\(args[0].text)")
        }
        let document = try LoomCompiler.compile("""
        import probe
        state rows = range(40)
        List { for i in rows key i { Text("Item").id(probe.rowId(i)) } }
        """, libraries: libraries)
        let runtime = LoomRustSession(document: document, libraries: libraries, trust: .app)
        reads = 0

        XCTAssertNil(runtime.realizeRow(withId: "missing"))
        XCTAssertEqual(reads, 40)
    }

    func testLongestIncreasingSubsequenceEdgeCases() {
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([]), [])
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([5]), [5])
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([1, 2, 3, 4]), [1, 2, 3, 4])
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([4, 3, 2, 1]).count, 1)
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([2, 2, 2]).count, 1)

        let input = [10, 9, 2, 5, 3, 7, 101, 18]
        let lis = LoomListMerge.longestIncreasingSubsequence(input)
        XCTAssertEqual(lis.count, 4)
        for i in 1..<lis.count {
            XCTAssertLessThan(lis[i - 1], lis[i])
        }
        var cursor = 0
        for value in lis {
            while cursor < input.count && input[cursor] != value { cursor += 1 }
            XCTAssertLessThan(cursor, input.count)
            cursor += 1
        }
    }

    func testSingleDisplacementKeepsTheSameRowsAndBreaksTiesTowardLowerIndices() {
        let indices = Array(0..<32)
        for source in indices {
            for target in indices where source != target {
                var moved = indices
                moved.remove(at: source)
                moved.insert(source, at: target)
                let omitted = abs(target - source) == 1 ? max(target, source) : source
                XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence(moved), indices.filter { $0 != omitted })
                let result = LoomListMerge.mergeKeyed(left: indices, right: moved, id: { $0 }, isEqual: ==)
                XCTAssertEqual(result.removed, [omitted])
                XCTAssertEqual(result.inserted.map(\.oldIndex), [omitted])
                XCTAssertEqual(result.inserted.first?.newIndex, moved.firstIndex(of: omitted))
                XCTAssertTrue(result.updated.isEmpty)
            }
        }
        for index in indices {
            var repeated = indices
            repeated.insert(index, at: index)
            XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence(repeated), indices)
        }
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([0, 3, 1, 4, 2]), [0, 1, 2])
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([0, 4, 5, 1, 2, 6]), [0, 1, 2, 6])
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([0, 4, 5, 6, 1, 2]), [0, 4, 5, 6])
    }

    func testMoveIndicesReplayAgainstSectionWithMixedEdits() throws {
        var seed: UInt64 = 2718
        func draw(_ count: Int) -> Int {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            return Int(seed >> 33) % count
        }
        for _ in 0..<400 {
            let left = Array(0..<draw(96))
            var right = Array(0..<draw(112))
            for i in right.indices { right.swapAt(i, draw(i + 1)) }
            let diff = LoomListMerge.mergeKeyed(left: left, right: right, id: { $0 }, isEqual: ==)
            let ops = LoomListMerge.ops(from: diff, left: left[...], indexOffset: 2, key: Value.int, record: Value.int)
            var rows = [-2, -1] + left
            for op in ops {
                switch op {
                case let .remove(key, at?):
                    XCTAssertEqual(Value.int(rows.remove(at: at)), key)
                case let .move(key, to, from?):
                    let item = rows.remove(at: from)
                    XCTAssertEqual(Value.int(item), key)
                    rows.insert(item, at: to)
                case let .insert(at, record):
                    rows.insert(try XCTUnwrap(record.asInt), at: at)
                default: XCTFail("unexpected list operation")
                }
            }
            XCTAssertEqual(rows, [-2, -1] + right)
        }
    }

    func testSectionMergesAndOpsUseRelativePositionsForTrimmedSlices() throws {
        let left = [88, 17, 24, 31, 45, 99][1..<5]
        let right = [24, 42, 43, 144, 145, 17][1..<5]
        let sorted = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: left, right: right, id: { $0 % 100 }, isEqual: ==, comesBefore: { $0 % 100 < $1 % 100 }
        ))
        XCTAssertEqual(sorted.removed, [0, 1, 2])
        XCTAssertEqual(sorted.updated.map(\.oldIndex), [3])
        XCTAssertEqual(sorted.updated.map(\.newIndex), [3])
        let reordered = [70, 71, 145, 17, 31, 77, 24][2..<6]
        let keyed = LoomListMerge.mergeKeyed(left: left, right: reordered, id: { $0 % 100 }, isEqual: ==)
        XCTAssertEqual(keyed.removed, [1, 3])
        XCTAssertEqual(keyed.inserted.map(\.oldIndex), [3, nil])
        let ops = LoomListMerge.ops(
            from: keyed, left: left, indexOffset: 12, key: { .int($0 % 100) }, record: { .int($0) }
        )
        XCTAssertEqual(ops, [
            .remove(key: .int(24), at: 13), .move(key: .int(45), to: 12, from: 14),
            .insert(at: 15, record: .int(77)), .update(key: .int(45), record: .int(145), at: 12)
        ])
    }

    func testSortedInsertHintsHandleEmptySectionsAndLateDisorder() throws {
        let page = Array(0..<90)
        let initial = try XCTUnwrap(LoomListMerge.mergeSorted(left: [], right: page, id: { $0 }, isEqual: ==, comesBefore: <))
        XCTAssertEqual(initial.inserted.map(\.newIndex), page)
        XCTAssertTrue(initial.inserted.allSatisfy { $0.oldIndex == nil })
        let edited = page + [90, 91, 93, 92]
        XCTAssertNil(LoomListMerge.mergeSorted(left: page, right: edited, id: { $0 }, isEqual: ==, comesBefore: <))
        let tail = try XCTUnwrap(LoomListMerge.mergeSorted(left: page, right: page + [90], id: { $0 }, isEqual: ==, comesBefore: <))
        XCTAssertEqual(tail.inserted.map(\.newIndex), [90])
        XCTAssertNil(tail.inserted.first?.oldIndex)
    }

    func testKeyedMergeRetainsSparseRowsAndLastDuplicateMatches() {
        let left = Array(0..<260) + [128]
        let right = [257, 0, 63, 64, 65, 127, 128, 900]
        let result = LoomListMerge.mergeKeyed(left: left, right: right, id: { $0 }, isEqual: ==, allUpdated: true)
        XCTAssertEqual(result.updated.map(\.oldIndex), [0, 63, 64, 65, 127, 260])
        XCTAssertEqual(result.updated.map(\.newIndex), [1, 2, 3, 4, 5, 6])
        XCTAssertEqual(result.inserted.map(\.oldIndex), [257, nil])
        XCTAssertEqual(result.inserted.map(\.newIndex), [0, 7])
        XCTAssertEqual(result.removed, left.indices.filter { ![0, 63, 64, 65, 127, 260].contains($0) })
    }

    func testKeyedMergeMatchesBothEndsAcrossMovesAndInsertions() {
        let left = [7, 10, 20, 30, 40, 50, 60, 8][1..<7]
        let right = [9, 8, 10, 30, 20, 99, 40, 50, 60][2...]
        let result = LoomListMerge.mergeKeyed(left: left, right: right, id: { $0 }, isEqual: ==, allUpdated: true)
        XCTAssertEqual(result.removed, [2])
        XCTAssertEqual(result.inserted.map(\.oldIndex), [2, nil])
        XCTAssertEqual(result.inserted.map(\.newIndex), [1, 3])
        XCTAssertEqual(result.updated.map(\.oldIndex), [0, 1, 3, 4, 5])
        XCTAssertEqual(result.updated.map(\.newIndex), [0, 2, 4, 5, 6])

        let reverse = LoomListMerge.mergeKeyed(left: right, right: left, id: { $0 }, isEqual: ==)
        XCTAssertEqual(reverse.removed, [2, 3])
        XCTAssertEqual(reverse.inserted.map(\.oldIndex), [2])
        XCTAssertEqual(reverse.inserted.map(\.newIndex), [1])
        XCTAssertTrue(reverse.updated.isEmpty)
    }

    func testKeyedMergePreservesDuplicateMatchesAtTheEdges() {
        let keys = [1, 2, 3, 4]
        let repeated = [1, 2, 1, 3, 4]
        let oldDuplicate = LoomListMerge.mergeKeyed(left: repeated, right: keys, id: { $0 }, isEqual: ==)
        XCTAssertEqual(oldDuplicate.removed, [0, 2])
        XCTAssertEqual(oldDuplicate.inserted.map(\.oldIndex), [2])
        let newDuplicate = LoomListMerge.mergeKeyed(left: keys, right: repeated, id: { $0 }, isEqual: ==, allUpdated: true)
        XCTAssertTrue(newDuplicate.removed.isEmpty)
        XCTAssertTrue(newDuplicate.inserted.isEmpty)
        XCTAssertEqual(newDuplicate.updated.map(\.oldIndex), [0, 1, 0, 2, 3])
        XCTAssertEqual(LoomListMerge.longestIncreasingSubsequence([4, 0, 1, 1, 3, 2, 5, 6]), [0, 1, 2, 5, 6])
    }

    func testSortedBatchHintsKeepLastMatchAcrossRepeatedAndMissingIDs() throws {
        struct Entry: Equatable {
            let id: Int
            let rank: Int
        }
        let base = (0..<512).map { Entry(id: $0 % 311, rank: $0) }
        let left = base[13..<504]
        for count in [0, 1, 2, 3, 4, 8, 16, 30, 31, 32, 64, 125, 200] {
            for missing in [false, true] {
                let keys = [190, 12, 190, 303, 302, 16, 193, missing ? 900 : 192]
                let incoming = (0..<count).map { i in
                    Entry(id: keys[i % keys.count], rank: -count + i)
                }
                let right = ([base[0]] + incoming + left).dropFirst()
                let merged = try XCTUnwrap(LoomListMerge.mergeSorted(
                    left: left, right: right, id: \.id, isEqual: ==, comesBefore: { $0.rank < $1.rank }
                ))
                XCTAssertEqual(merged.inserted.map(\.item), incoming)
                XCTAssertEqual(merged.inserted.map(\.newIndex), Array(incoming.indices))
                XCTAssertEqual(merged.inserted.map(\.oldIndex), incoming.map { row in
                    left.lastIndex { $0.id == row.id }.map { $0 - left.startIndex }
                })
                XCTAssertTrue(merged.removed.isEmpty)
                XCTAssertTrue(merged.updated.isEmpty)
            }
        }
    }

    func testSortedChatBumpsResolvePreviousIndicesWithinTheirSection() throws {
        struct Row: Equatable {
            let id: Int
            let rank: Int
        }
        let rows = (0..<512).map { Row(id: $0, rank: $0) }
        let section = rows[10...]
        let moved = [Row(id: 14, rank: 0)] + section.filter { $0.id != 14 }
        let result = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: section, right: moved[...], id: \.id, isEqual: ==,
            comesBefore: { $0.rank < $1.rank }, assumeLeftSorted: true
        ))
        XCTAssertEqual(result.removed, [4])
        XCTAssertEqual(result.inserted.map(\.newIndex), [0])
        XCTAssertEqual(result.inserted.map(\.oldIndex), [4])
        XCTAssertTrue(result.updated.isEmpty)

        let repeated = rows + [Row(id: 14, rank: 512)]
        let single = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: repeated[10...], right: moved[...], id: \.id, isEqual: ==, comesBefore: { $0.rank < $1.rank }
        ))
        XCTAssertEqual(single.inserted.map(\.oldIndex), [502])
        let incoming = [Row(id: 7, rank: -1)] + moved + [Row(id: 900, rank: 901)]
        let batch = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: repeated[10...], right: incoming[...], id: \.id, isEqual: ==, comesBefore: { $0.rank < $1.rank }
        ))
        XCTAssertEqual(batch.inserted.map(\.oldIndex), [nil, 502, nil])
        XCTAssertEqual(batch.inserted.map(\.newIndex), [0, 1, 503])
        XCTAssertEqual(batch.removed, [4, 502])
    }

    func testMergeSortedMergeKeyedOpsAndDiffUpdateOp() {
        struct Item: Equatable {
            let id: Int
            let order: Int
            let text: String
        }

        let left = [
            Item(id: 1, order: 1, text: "a"),
            Item(id: 2, order: 2, text: "b"),
            Item(id: 3, order: 3, text: "c"),
            Item(id: 4, order: 4, text: "d"),
        ]
        let right = [
            Item(id: 1, order: 1, text: "a"),
            Item(id: 3, order: 3, text: "c2"),
            Item(id: 4, order: 4, text: "d"),
            Item(id: 5, order: 5, text: "e"),
        ]
        let sorted = LoomListMerge.mergeSorted(
            left: left, right: right, id: \.id, isEqual: ==, comesBefore: { $0.order < $1.order }
        )
        XCTAssertNotNil(sorted)
        XCTAssertEqual(sorted?.removed, [1])
        XCTAssertEqual(sorted?.inserted.map(\.newIndex), [3])
        XCTAssertEqual(sorted?.updated.map(\.newIndex), [1])

        let unsortedLeft = [Item(id: 2, order: 2, text: "b"), Item(id: 1, order: 1, text: "a")]
        XCTAssertNil(LoomListMerge.mergeSorted(
            left: unsortedLeft, right: right, id: \.id, isEqual: ==, comesBefore: { $0.order < $1.order }
        ))
        XCTAssertNil(LoomListMerge.mergeSorted(
            left: left, right: unsortedLeft, id: \.id, isEqual: ==, comesBefore: { $0.order < $1.order }
        ))

        let reordered = [
            Item(id: 4, order: 0, text: "d-moved"),
            Item(id: 1, order: 1, text: "a-edited"),
            Item(id: 5, order: 2, text: "e"),
            Item(id: 2, order: 3, text: "b"),
        ]
        let shape = LoomShape.of(sorted: ["a", "b", "id", "text"])
        func rec(_ item: Item) -> Value {
            .record(LoomRecord(shape: shape, values: [.int(1), .int(2), .int(item.id), .string(item.text)]))
        }
        let ops = LoomListMerge.diff(
            left: left,
            right: reordered,
            id: \.id,
            isEqual: ==,
            key: { .int($0.id) },
            record: rec
        )
        XCTAssertTrue(ops.contains(.remove(key: .int(3), at: 2)))
        XCTAssertTrue(ops.contains(.patch(key: .int(4), fields: ["text": .string("d-moved")], at: 0)))
        XCTAssertTrue(ops.contains(.patch(key: .int(1), fields: ["text": .string("a-edited")], at: 1)))
        XCTAssertTrue(ops.contains(.insert(at: 2, record: rec(Item(id: 5, order: 2, text: "e")))))

        let baseRec = rec(left[0])
        XCTAssertNil(LoomListMerge.diffUpdateOp(key: .int(1), old: baseRec, new: baseRec, at: 0))
        let oneFieldChanged: Value = .record(LoomRecord(shape: shape, values: [.int(1), .int(2), .int(1), .string("z")]))
        XCTAssertEqual(
            LoomListMerge.diffUpdateOp(key: .int(1), old: baseRec, new: oneFieldChanged, at: 0),
            .patch(key: .int(1), fields: ["text": .string("z")], at: 0)
        )
        let halfChanged: Value = .record(LoomRecord(shape: shape, values: [.int(9), .int(2), .int(1), .string("z")]))
        XCTAssertEqual(
            LoomListMerge.diffUpdateOp(key: .int(1), old: baseRec, new: halfChanged, at: 0),
            .update(key: .int(1), record: halfChanged, at: 0)
        )
        let wide = LoomShape.of((0..<70).map(String.init))
        let before = LoomRecord(shape: wide, values: Array(repeating: .null, count: wide.count))
        let edits = [wide.keys[63]: Value.int(1), wide.keys[64]: .int(2), wide.keys[69]: .int(3)]
        let after = before.merging(edits)
        XCTAssertEqual(LoomListMerge.diffUpdateOp(key: 1, old: .record(before), new: .record(after), at: 0),
                       .patch(key: 1, fields: edits, at: 0))
        let smallerShape = LoomShape.of(sorted: ["id", "text"])
        let shrunk: Value = .record(LoomRecord(shape: smallerShape, values: [.int(1), .string("a")]))
        XCTAssertEqual(
            LoomListMerge.diffUpdateOp(key: .int(1), old: baseRec, new: shrunk, at: 0),
            .update(key: .int(1), record: shrunk, at: 0)
        )
    }

    func testDocumentKeyedListSlotsDiscoveryAndFiltering() throws {
        let source = """
        state identityRows: [string] = []
        state fieldRows: [any] = []
        state pathRows: [any] = []
        state exprRows: [any] = []
        state box = ["rows": []]
        state wrappedRows: [any] = []
        state nonLazyRows: [any] = []
        state constRows: [any] = []
        state impureSlotRows: [any] = []
        state indexRows: [any] = []
        state conflictRows: [any] = []
        state sharedRows: [any] = []
        state prefix: string = "p"
        state show: bool = true

        VStack {
            List {
                for x in identityRows key x { Text(x) }
            }
            List {
                for x in fieldRows key x.id { Text(x.id) }
            }
            List {
                for x in pathRows key x.meta.inner.id { Text(x.meta.inner.id) }
            }
            List {
                for x in exprRows key x.a + ":" + x.b { Text(x.a) }
            }
            List {
                for x in box.rows key x.id { Text(x.id) }
            }
            List {
                if show {
                    for x in wrappedRows key x.id { Text(x.id) }
                }
            }
            VStack {
                for x in nonLazyRows key x.id { Text(x.id) }
            }
            List {
                for x in constRows key "fixed" { Text(x.id) }
            }
            List {
                for x in impureSlotRows key prefix + x.id { Text(x.id) }
            }
            List {
                for x, i in indexRows key i { Text(x.id) }
            }
            List {
                for x in conflictRows key x.id { Text(x.id) }
            }
            List {
                for x in conflictRows key x.other { Text(x.id) }
            }
            VStack {
                for x in sharedRows key x.id { Text(x.id) }
            }
            List {
                for x in sharedRows key x.id { Text(x.id) }
            }
        }
        """
        let doc = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let discovered = doc.keyedListSlots
        let byKey = Dictionary(uniqueKeysWithValues: discovered.map { ("\($0.slotName).\($0.field ?? "")", $0) })

        XCTAssertEqual(discovered.count, 7)
        XCTAssertEqual(byKey["identityRows."]?.keyPath, [])
        XCTAssertEqual(discovered.map(\.slotName), ["identityRows", "fieldRows", "pathRows", "exprRows", "box", "wrappedRows", "sharedRows"])
        XCTAssertEqual(byKey["fieldRows."]?.keyPath, ["id"])
        XCTAssertEqual(byKey["pathRows."]?.keyPath, ["meta", "inner", "id"])
        XCTAssertNil(byKey["exprRows."]?.keyPath)
        XCTAssertNotNil(byKey["exprRows."])
        XCTAssertEqual(byKey["box.rows"]?.field, "rows")
        XCTAssertEqual(byKey["box.rows"]?.keyPath, ["id"])
        XCTAssertEqual(byKey["wrappedRows."]?.keyPath, ["id"])
        XCTAssertEqual(byKey["sharedRows."]?.keyPath, ["id"])
        XCTAssertNil(byKey["nonLazyRows."])
        XCTAssertNil(byKey["constRows."])
        XCTAssertNil(byKey["impureSlotRows."])
        XCTAssertNil(byKey["indexRows."])
        XCTAssertNil(byKey["conflictRows."])
    }

    private func heightRow(_ id: Int) -> Value {
        .record(["id": .int(id), "h": .int(20 + abs(id) % 7)])
    }

    private func heightList(_ ids: [Int]) throws -> (LoomRustSession, Element) {
        let runtime = try loomRuntime("""
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id { Text(row.id).frame(height: row.h) }.rowHeight(row.h)
            }
        }
        """, state: ["rows": .list(ids.map(heightRow))], trust: .app)
        LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 320, height: 480))
        return (runtime, try XCTUnwrap(runtime.lazyForEaches.first))
    }

    func testBatchesOfScatteredEditsMatchOneEditAtATime() throws {
        for seed in 0..<60 {
            var random = ListDiffFuzzTests.Generator(state: UInt64(seed) &* 0x9e37_79b9_7f4a_7c15 &+ 1)
            var nextID = 140 + random.next(300)
            let (runtime, list) = try heightList(Array(0..<nextID))
            for index in 0..<nextID where random.next(3) == 0 { runtime.realize(list, row: index) }
            var rows = try XCTUnwrap(list.lazyRows).enumerated().map { (id: $0.offset, element: $0.element) }

            var ops: [LoomListOp] = []
            var removed: [(id: Int, element: Element?)] = []
            func remove(at index: Int) {
                removed.append(rows.remove(at: index))
                ops.append(.remove(key: .int(removed[removed.count - 1].id), at: random.next(8) == 0 ? nil : index))
            }
            func insert(at index: Int) {
                let returns = !removed.isEmpty && random.next(3) == 0
                rows.insert(returns ? removed.remove(at: random.next(removed.count)) : (nextID, nil), at: index)
                if !returns { nextID += 1 }
                ops.append(.insert(at: index, record: heightRow(rows[index].id)))
            }
            let limit = rows.count / 2
            while ops.count < limit {
                let start = random.next(rows.count), step = 1 + random.next(12)
                let count = Swift.min(1 + random.next(24), limit - ops.count)
                switch random.next(8) {
                case 0: for i in 0..<count where start - i * step >= 0 { remove(at: start - i * step) }
                case 1: for i in 0..<count where start + i * step < rows.count { remove(at: start + i * step) }
                case 2: for i in 0..<count where start + i * step <= rows.count { insert(at: start + i * step) }
                case 3: for i in 0..<count where start - i * step >= 0 { insert(at: start - i * step) }
                case 4: for _ in 0..<count { remove(at: random.next(rows.count)) }
                case 5: for _ in 0..<count { insert(at: random.next(rows.count + 1)) }
                case 6: for _ in 0..<count { insert(at: start) }
                default:
                    let to = random.next(rows.count)
                    guard to != start else { continue }
                    rows.insert(rows.remove(at: start), at: to)
                    ops.append(.move(key: .int(rows[to].id), to: to, from: start))
                }
            }

            XCTAssertTrue(runtime.applyListOps("rows", ops))
            _ = runtime.flush()
            XCTAssertTrue(list.offsetsValid, "seed \(seed)")
            let elements = try XCTUnwrap(list.lazyRows)
            LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 320, height: 480))
            XCTAssertEqual(runtime.value(of: "rows"), .list(rows.map { heightRow($0.id) }), "seed \(seed)")
            let heights = rows.map { CGFloat(20 + $0.id % 7) }
            XCTAssertEqual(list.rowHeights, heights, "seed \(seed)")
            guard elements.count == rows.count, list.rowOffsets.count == rows.count else { return XCTFail("seed \(seed)") }
            var offset: CGFloat = 0
            for (index, row) in rows.enumerated() {
                XCTAssertTrue(elements[index] === row.element, "seed \(seed) row \(index)")
                if let element = row.element { XCTAssertEqual(element.locals.last, .int(index), "seed \(seed)") }
                XCTAssertEqual(list.rowOffsets[index], offset, "seed \(seed) row \(index)")
                offset += heights[index]
            }
        }
    }

    func testScatteredInsertionsStopAtTheCollectionLimit() throws {
        let ids = Array(1...(VM.collectionLimit - 2))
        let (runtime, list) = try heightList(ids)
        XCTAssertTrue(runtime.applyListOps("rows", (0..<4).map { .insert(at: 10 + $0 * 3, record: heightRow(-$0)) }))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "rows"), .list((ids[..<10] + [0] + ids[10..<12] + [-1] + ids[12...]).map(heightRow)))
        XCTAssertEqual(list.rowCount, VM.collectionLimit)
    }

    func testScatteredEditsOfALongListTakeAboutAsLongAsAPage() throws {
        func seconds(_ edited: [Int]) throws -> Double {
            let (runtime, list) = try heightList(Array(0..<VM.collectionLimit))
            let removals = edited.reversed().map { LoomListOp.remove(key: .int($0), at: $0) }
            let insertions = edited.map { LoomListOp.insert(at: $0, record: heightRow($0)) }
            let started = ProcessInfo.processInfo.systemUptime
            for ops in [removals, insertions] {
                XCTAssertTrue(runtime.applyListOps("rows", ops))
                _ = runtime.flush()
            }
            let elapsed = ProcessInfo.processInfo.systemUptime - started
            XCTAssertTrue(list.offsetsValid)
            return elapsed
        }
        let limit = max(try seconds(Array(0..<(VM.collectionLimit / 4))) * 5, 0.5)
        let scattered = Array(stride(from: 0, to: VM.collectionLimit, by: 4))
        XCTAssertTrue(try (0..<3).contains { _ in try seconds(scattered) < limit }, "slower than \(limit) s")
    }

    func testRuntimeKeyExtractorModesAndFieldSelectiveInvalidation() throws {
        let source = """
        state names: [string] = ["a", "b"]
        state nested: [any] = []
        state composed: [any] = []
        state panel = ["title": "one", "rows": []]

        VStack {
            List {
                for x in names key x { Text(x) }
            }
            List {
                for x in nested key x.meta.id { Text(x.label) }
            }
            List {
                for x in composed key x.a + ":" + x.b { Text(x.label) }
            }
            List {
                for x in panel.rows key x.id { Text(x.label) }
            }
        }
        """
        let doc = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let runtime = LoomRustSession(document: doc, trust: .app)
        _ = runtime.flush()

        XCTAssertTrue(runtime.applyListOps("names", [.remove(key: .string("a")), .insert(at: 1, record: .string("c"))]))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "names"), .list([.string("b"), .string("c")]))

        let nested1: Value = .record(["meta": .record(["id": .string("k1")]), "label": .string("L1")])
        let nested2: Value = .record(["meta": .record(["id": .string("k2")]), "label": .string("L2")])
        let nested2Updated: Value = .record(["meta": .record(["id": .string("k2")]), "label": .string("L2-new")])
        runtime.set("nested", .list([nested1, nested2]))
        _ = runtime.flush()
        XCTAssertTrue(runtime.applyListOps("nested", [.update(key: .string("k2"), record: nested2Updated)]))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "nested"), .list([nested1, nested2Updated]))

        let comp1: Value = .record(["a": .string("x"), "b": .string("1"), "label": .string("C1")])
        let comp2: Value = .record(["a": .string("y"), "b": .string("2"), "label": .string("C2")])
        runtime.set("composed", .list([comp1, comp2]))
        _ = runtime.flush()
        XCTAssertTrue(runtime.applyListOps("composed", [.remove(key: .string("x:1"))]))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "composed"), .list([comp2]))

        let row1: Value = .record(["id": .int(1), "label": .string("R1")])
        let row2: Value = .record(["id": .int(2), "label": .string("R2")])
        let row3: Value = .record(["id": .int(3), "label": .string("R3")])
        let panelShape = LoomShape.of(sorted: ["rows", "title"])
        runtime.set("panel", .record(LoomRecord(shape: panelShape, values: [.list([row1, row2]), .string("one")])))
        _ = runtime.flush()

        XCTAssertTrue(runtime.applyListOps("panel", field: "rows", [.insert(at: 2, record: row3)]))
        runtime.set("panel", .record(LoomRecord(shape: panelShape, values: [.list([row1, row2, row3]), .string("two")])))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "panel"), .record(LoomRecord(shape: panelShape, values: [.list([row1, row2, row3]), .string("two")])))

        XCTAssertTrue(runtime.applyListOps("panel", field: "rows", [.remove(key: .int(2))]))
        runtime.set("panel", .record(LoomRecord(shape: panelShape, values: [.list([row1]), .string("three")])))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "panel"), .record(LoomRecord(shape: panelShape, values: [.list([row1]), .string("three")])))

        let paths = try LoomCompiler.compile("""
        state rows = []
        state keyed = []
        state nested = []
        state combined = []
        state fixed = []
        VStack {
            List { for x in rows key x { Text(x) } }
            List { for x in keyed key x.id { Text(x.id) } }
            List { for x in nested key x.a.b { Text(x.a.b) } }
            List { for x in combined key x.a + x.b { Text(x.a) } }
            List { for x in fixed key 1 { Text(x.id) } }
        }
        """).keyedListSlots
        XCTAssertEqual(paths.map(\.slotName), ["rows", "keyed", "nested", "combined"])
        XCTAssertEqual(paths.map(\.keyPath), [[], ["id"], ["a", "b"], nil])
    }
}
