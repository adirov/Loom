import AppKit
import XCTest
import LoomCompiler
import LoomCore
import LoomUI

final class StickyListOpsTests: XCTestCase {
    func testTransparentGroupUsesTheChildHeaderCondition() throws {
        var doc = try LoomCompiler.compile("""
        state rows = [["id": 0, "header": false, "h": 40], ["id": 1, "header": true, "h": 40]]
        List {
            for r in rows key r.id {
                Text(str(r.id)).sticky(r.header)
            }.rowHeight(r.h)
        }
        """, trust: .app)
        let loop = try XCTUnwrap(doc.nodes.firstIndex { $0.kind == .forEach })
        let height = try XCTUnwrap(doc.nodes[loop].prop(.rowHeight))
        let group = Node(kind: .group, props: [Prop(.sticky, height)], children: doc.nodes[loop].children)
        doc.nodes[loop].children = [Int32(doc.nodes.count)]
        doc.nodes.append(group)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .app))
        runtime.restoreDeferredFlush()
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertEqual(list.stickyRows, [1])
    }

    func testReorderingWithHeightAndStickyFieldsKeepsTheRowAndOffscreenHeaders() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for r, i in rows key r.id {
                    Text(str(i)).fillWidth().frame(height: r.h).id(r.id).sticky(r.header)
                }.rowHeight(r.h).onMove { emit("reorder", from, to) }
            }
        }.fillHeight()
        """, trust: .app)
        let rows: [Value] = (0..<4096).map { i in
            .record(["id": .string("item\(i)"), "h": .int(40 + i % 3),
                     "header": i == 3000 ? .string("fixed") : .bool(i == 0 || i == 4000)])
        }
        let view = LoomView(document: doc, initialState: ["rows": .list(rows)], frame: NSRect(x: 0, y: 0, width: 360, height: 360), trust: .app)
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        let runtime = view.runtime
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let row = try XCTUnwrap(list.lazyRows?[2])
        let start = runtime.stats.evaluations
        XCTAssertTrue(runtime.moveRow(list, from: 2, to: 5))
        XCTAssertLessThan(runtime.stats.evaluations - start, rows.count)
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertTrue(list.lazyRows?[5] === row)
        XCTAssertEqual(view.element(id: "item2")?.style.text, "5")
        XCTAssertEqual(list.stickyRows, [0, 3000, 4000])
        XCTAssertTrue(list.stickyFixed)
        XCTAssertEqual(list.rowHeightList[3001], 41)
        XCTAssertTrue(runtime.moveRow(list, from: 3000, to: 4001))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, [0, 3999, 4001])
        XCTAssertEqual(list.sectionRows, list.stickyRows)
        XCTAssertEqual(list.rowHeightList[3000], 41)
        XCTAssertEqual(list.rowHeightList[4001], 40)
        XCTAssertTrue(list.stickyFixed)
        XCTAssertTrue(runtime.moveRow(list, from: 4001, to: 3000))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, [0, 3000, 4000])
        XCTAssertEqual(list.rowHeightList[3000], 40)
        XCTAssertEqual(list.rowHeightList[4001], 42)
    }

    func testHeaderAndHeightReadsStayMeteredForRestrictedAndProfiledDocuments() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            LazyGrid(columns: 3) {
                for r in rows key r.id {
                    Text(str(r.id)).section(r.header)
                }.rowHeight(r.h)
            }
        }
        """)
        let rows: [Value] = (0..<80).map { i in
            .record(["id": .int(i), "h": .int(32), "header": .bool(i % 20 == 0)])
        }
        for trust in LoomTrust.allCases {
            for profile in [false, true] {
                let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: ["rows": .list(rows)], trust: trust))
                runtime.profiler = profile ? LoomProfiler() : nil
                runtime.restoreDeferredFlush()
                let list = try XCTUnwrap(runtime.lazyForEaches.first)
                let before = runtime.stats.evaluations
                XCTAssertTrue(runtime.moveRow(list, from: 20, to: 23))
                let count = runtime.stats.evaluations - before
                if trust == .app && !profile {
                    XCTAssertLessThan(count, rows.count)
                } else {
                    XCTAssertGreaterThanOrEqual(count, rows.count * 2)
                }
                XCTAssertEqual(list.sectionRows, [0, 23, 40, 60])
                XCTAssertNil(list.stickyRows)
                XCTAssertEqual(list.rowHeightList, Array(repeating: 32, count: rows.count))
            }
        }
    }

    func testStickyBatchTracksIndicesFixedHeadersAndDependencies() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        state settings = ["enabled": true, "label": ""]
        state showAlternate = false
        ScrollView {
            List {
                for row in rows key row.id {
                    if settings.enabled && row.header {
                        Text(row.title + settings.label).frame(height: 40).sticky(row.fixed ? "fixed" : true)
                    } else if showAlternate && row.alternate {
                        Text(row.title).frame(height: 40).section()
                    } else {
                        Text(row.title + settings.label).frame(height: 40).fillWidth()
                    }
                }
            }
        }.fillHeight()
        """)
        func row(_ id: Int, header: Bool = false, fixed: Bool = false, alternate: Bool = false) -> Value {
            .record(["id": .int(id), "title": .string(String(id)), "header": .bool(header),
                     "fixed": .bool(fixed), "alternate": .bool(alternate)])
        }
        let initial = (0..<10_000).map { row($0, header: $0 == 4 || $0 == 9_000, fixed: $0 == 4, alternate: $0 == 9_500) }
        let view = LoomView(document: doc, initialState: ["rows": .list(initial)], frame: NSRect(x: 0, y: 0, width: 360, height: 240), trust: .app)
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        let runtime = view.runtime
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertEqual(list.stickyRows, [4, 9_000])
        XCTAssertTrue(list.stickyFixed)

        let before = runtime.stats.evaluations
        XCTAssertTrue(runtime.applyListOps("rows", [
            .remove(key: .int(4), at: 4),
            .insert(at: 2, record: row(10_000, header: true)),
            .move(key: .int(9_000), to: 50, from: 9_000),
            .patch(key: .int(9_500), fields: ["title": .string("changed")], at: 9_500),
        ]))
        runtime.set("settings", .record(["enabled": .bool(true), "label": .string("!")]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, [2, 50])
        XCTAssertEqual(list.sectionRows, [2, 50])
        XCTAssertFalse(list.stickyFixed)
        XCTAssertLessThan(runtime.stats.evaluations - before, 1_000)

        runtime.set("showAlternate", .bool(true))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.sectionRows, [2, 50, 9_500])
        runtime.set("settings", .record(["enabled": .bool(false), "label": .string("!")]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertNil(list.stickyRows)
        XCTAssertEqual(list.sectionRows, [9_500])
        runtime.set("settings", .record(["enabled": .bool(true), "label": .string("!")]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, [2, 50])
    }

    func testHeaderPositionsAcrossPageEditsAndMoves() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List {
                for row in rows key row.id {
                    if row.header {
                        Text(str(row.id)).frame(height: 40).sticky(row.fixed ? "fixed" : true)
                    } else if row.section {
                        Text(str(row.id)).frame(height: 40).section()
                    } else {
                        Text(str(row.id)).frame(height: 40)
                    }
                }
            }
        }.fillHeight()
        """)
        func row(_ id: Int) -> Value {
            .record(["id": .int(id), "header": .bool(id % 4 == 0),
                     "section": .bool(id % 4 == 1), "fixed": .bool(id == 100)])
        }
        let initial = Array(0..<80)
        let view = LoomView(document: doc, initialState: ["rows": .list(initial.map(row))], frame: NSRect(x: 0, y: 0, width: 360, height: 240), trust: .app)
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let repeated = (100...103).map { LoomListOp.insert(at: 2, record: row($0)) }
        let ascending = (0..<3).map { LoomListOp.insert(at: 6 + $0, record: row(104 + $0)) }
        XCTAssertTrue(view.runtime.applyListOps("rows", repeated + ascending + [
            .move(key: .int(104), to: 0, from: 6),
            .patch(key: .int(102), fields: ["header": .bool(true)], at: 4)
        ]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        let ids = [104, 0, 1, 103, 102, 101, 100, 105, 106] + Array(initial.dropFirst(2))
        XCTAssertEqual(list.stickyRows, ids.indices.filter { ids[$0] % 4 == 0 || ids[$0] == 102 })
        XCTAssertEqual(list.sectionRows, ids.indices.filter { ids[$0] % 4 <= 1 || ids[$0] == 102 })
        XCTAssertTrue(list.stickyFixed)

        XCTAssertTrue(view.runtime.applyListOps("rows", [
            .remove(key: .int(100), at: 6), .remove(key: .int(101), at: 5),
            .remove(key: .int(105), at: 5), .remove(key: .int(102), at: 4),
            .remove(key: .int(103), at: 3), .remove(key: .int(106), at: 3),
            .remove(key: .int(104), at: 0)
        ]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(view.runtime.value(of: "rows"), .list(initial.map(row)))
        XCTAssertEqual(list.stickyRows, initial.filter { $0 % 4 == 0 })
        XCTAssertEqual(list.sectionRows, initial.filter { $0 % 4 <= 1 })
        XCTAssertFalse(list.stickyFixed)
    }

    func testWholeListReplacementPatchesHeadersOfChangedRowsOutsideTheEditSpan() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List {
                for row in rows key row.id {
                    if row.header {
                        Text(row.title).frame(height: 40).sticky("fixed")
                    } else {
                        Text(row.title).frame(height: 40).fillWidth()
                    }
                }
            }
        }.fillHeight()
        """)
        func row(_ id: Int, header: Bool, title: String = "") -> Value {
            .record(["id": .int(id), "header": .bool(header), "title": .string(title.isEmpty ? String(id) : title)])
        }
        var items = (0..<5_000).map { row($0, header: $0 % 12 == 0) }
        let view = LoomView(document: doc, initialState: ["rows": .list(items)], frame: NSRect(x: 0, y: 0, width: 360, height: 240), trust: .app)
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        let runtime = view.runtime
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertEqual(list.stickyRows, Array(stride(from: 0, to: 5_000, by: 12)))

        items[3] = row(3, header: false, title: "changed")
        items[40] = row(40, header: true)
        items[4_800] = row(4_800, header: false)
        items.remove(at: 2_000)
        runtime.set("rows", .list(items))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        var expected = stride(from: 0, to: 5_000, by: 12).filter { $0 != 4_800 }.map { $0 > 2_000 ? $0 - 1 : $0 }
        expected.append(40)
        XCTAssertEqual(list.stickyRows, expected.sorted())
        XCTAssertTrue(list.stickyFixed)

        items = (0..<4_999).map { row($0, header: $0 % 12 == 0) }
        runtime.set("rows", .list(items))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, Array(stride(from: 0, to: 4_999, by: 12)))
    }

    func testIndexDependentStickyPredicateUsesNewPositions() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List {
                for row, index in rows key row {
                    Text(str(row)).frame(height: 40).sticky(index % 3 == 0 && row % 2 == 0)
                }
            }
        }.fillHeight()
        """)
        let view = LoomView(document: doc, initialState: ["rows": .list((0..<40).map(Value.int))], frame: NSRect(x: 0, y: 0, width: 360, height: 240), trust: .app)
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertEqual(list.stickyRows, [0, 6, 12, 18, 24, 30, 36])
        XCTAssertTrue(view.runtime.applyListOps("rows", [.insert(at: 0, record: .int(41))]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, [3, 9, 15, 21, 27, 33, 39])
        XCTAssertTrue(view.runtime.applyListOps("rows", [
            .insert(at: 0, record: .int(43)),
            .insert(at: 1, record: .int(44)),
            .insert(at: 2, record: .int(45))
        ]))
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(list.stickyRows, [6, 12, 18, 24, 30, 36, 42])
    }
}
