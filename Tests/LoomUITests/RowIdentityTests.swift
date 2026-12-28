import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RowIdentityTests: LoomUITestCase {
    private static let derived = """
    state rows = []
    state tapped = nil
    ScrollView {
        let shown = filter(rows, r => !r.hidden)
        List(spacing: 0) {
            for row, i in shown key row.key {
                let label = "\\(i):\\(row.title)"
                VStack(spacing: 0) {
                    Text(label).id("label_\\(row.key)")
                    Text(row.subtitle).id("sub_\\(row.key)")
                }.frame(height: 40).fillWidth().id("row_\\(row.key)").onTap { tapped = [row.key, i, count(shown)] }
            }
        }
    }.fillHeight()
    """

    private static let eager = """
    state rows = []
    state tapped = nil
    VStack(spacing: 0) {
        let shown = filter(rows, r => !r.hidden)
        for row, i in shown key row.key {
            let label = "\\(i):\\(row.title)"
            Text(label).frame(height: 20).id("label_\\(row.key)").onTap { tapped = [row.key, i, count(shown)] }
        }
    }
    """

    private static let tinted = """
    state rows = []
    state accent = "a"
    ScrollView {
        let tint = accent + "!"
        List(spacing: 0) {
            for row in rows key row.key {
                HStack(spacing: 4) {
                    Text(row.title).id("title_\\(row.key)")
                    Text(tint).id("tint_\\(row.key)")
                }.frame(height: 40).fillWidth().id("row_\\(row.key)")
            }
        }
    }.fillHeight()
    """

    private static let nested = """
    enum Badge { none, label(string) }
    func applyTo(value, format: fn) = format(value)
    state rows = []
    state accent = "a"
    ScrollView {
        let suffix = accent + "!"
        let decorate = text => text + suffix
        List(spacing: 0) {
            for row in rows key row.key {
                VStack(spacing: 0) {
                    Text(EXPR).id("text_\\(row.key)")
                }.fillWidth().id("row_\\(row.key)")
            }
        }
    }.fillHeight()
    """

    private func record(_ key: Int, title: String? = nil, hidden: Bool = false) -> Value {
        .record([
            "key": .int(key),
            "title": .string(title ?? "Title \(key)"),
            "subtitle": .string("Subtitle \(key)"),
            "hidden": .bool(hidden),
            "views": .int(key * 10),
            "author": .record(["id": .int(key % 7), "name": .string("Author \(key % 7)")]),
            "tags": .list([.string("a"), .string("b")]),
        ])
    }

    private func make(_ source: String, rows: [Value], height: CGFloat = 600) throws -> LoomView {
        let view = try loomView(source, width: 400, height: height, trust: .app)
        keepWindow(view, deferred: true)
        set(view, "rows", .list(rows))
        return view
    }

    private func rowKey(of element: Element) -> Value? {
        var current: Element? = element
        while let e = current, let parent = e.parent {
            if parent.kind == .forEach { return e.key }
            current = parent
        }
        return nil
    }

    private func realizedKeys(_ view: LoomView) -> [Value] {
        guard let fe = view.runtime.lazyForEaches.first else { return [] }
        return (fe.lazyRows ?? []).compactMap { $0?.key }
    }

    private func tap(_ view: LoomView, _ id: String) throws -> Value? {
        let element = try XCTUnwrap(view.element(id: id))
        view.runtime.perform(action: try XCTUnwrap(element.style.onTap), on: element)
        return view.runtime.value(of: "tapped")
    }

    func testUnchangedRecordsOfARepublishedListAreNotEvaluatedOrMarked() throws {
        var rows = (0..<200).map { record($0) }
        let view = try make(Self.derived, rows: rows)
        let realized = realizedKeys(view)
        XCTAssertGreaterThan(realized.count, 10)
        let before = Dictionary(uniqueKeysWithValues: realized.compactMap { key in key.asInt.flatMap { k in view.element(id: "row_\(k)").map { (k, $0) } } })

        rows = rows.map { $0 }
        rows[3] = record(3, title: "Changed")
        let evaluations = view.runtime.stats.evaluations
        let rowUpdates = view.runtime.stats.rowUpdates
        view.runtime.set("rows", .list(rows))
        let result = view.runtime.flush()

        XCTAssertEqual(view.runtime.stats.rowUpdates - rowUpdates, 1)
        XCTAssertLessThanOrEqual(view.runtime.stats.evaluations - evaluations, 12)
        let markedRows = Set(result.changed.compactMap { rowKey(of: $0) })
        XCTAssertEqual(markedRows, [.int(3)])
        view.updateNow()
        XCTAssertEqual(view.element(id: "label_3")?.style.text, "3:Changed")
        XCTAssertEqual(view.element(id: "label_4")?.style.text, "4:Title 4")
        for (key, element) in before { XCTAssertTrue(view.element(id: "row_\(key)") === element, "row \(key) kept its element") }
    }

    func testOnlyTheChangedRowIsRenderedAgain() throws {
        for source in [Self.derived, Self.derived.replacingOccurrences(of: "for row, i in shown", with: "for row, i in rows")] {
            var rows = (0..<200).map { record($0) }
            let view = try make(source, rows: rows)
            XCTAssertGreaterThan(realizedKeys(view).count, 10)

            rows = rows.map { $0 }
            rows[150] = record(150, title: "Offscreen")
            #if !LOOM_NO_SWIFT_ENGINE
            var walked = view.renderer.walkedRows
            #endif
            set(view, "rows", .list(rows))
            #if !LOOM_NO_SWIFT_ENGINE
            XCTAssertLessThanOrEqual(view.renderer.walkedRows - walked, 2)
            #endif

            rows = rows.map { $0 }
            rows[4] = record(4, title: "Visible")
            #if !LOOM_NO_SWIFT_ENGINE
            walked = view.renderer.walkedRows
            #endif
            set(view, "rows", .list(rows))
            #if !LOOM_NO_SWIFT_ENGINE
            XCTAssertLessThanOrEqual(view.renderer.walkedRows - walked, 3)
            #endif
            XCTAssertEqual(view.element(id: "label_4")?.style.text, "4:Visible")
        }
    }

    func testAnUnchangedRowsActionsSeeTheCurrentOuterLocals() throws {
        var rows = (0..<100).map { record($0) }
        let view = try make(Self.derived, rows: rows)
        XCTAssertEqual(try tap(view, "row_7"), .list([.int(7), .int(7), .int(100)]))

        rows = rows.map { $0 }
        rows[90] = record(90, hidden: true)
        rows[91] = record(91, hidden: true)
        let rowUpdates = view.runtime.stats.rowUpdates
        set(view, "rows", .list(rows))
        XCTAssertEqual(view.runtime.stats.rowUpdates - rowUpdates, 0)
        XCTAssertEqual(try tap(view, "row_7"), .list([.int(7), .int(7), .int(98)]))
        XCTAssertEqual(view.element(id: "label_7")?.style.text, "7:Title 7")
    }

    func testAChangedOuterLocalReevaluatesOnlyTheExpressionsThatReadIt() throws {
        let view = try make(Self.tinted, rows: (0..<200).map { record($0) })
        let realized = realizedKeys(view).count
        XCTAssertGreaterThan(realized, 10)
        let evaluations = view.runtime.stats.evaluations
        set(view, "accent", .string("b"))
        XCTAssertLessThanOrEqual(view.runtime.stats.evaluations - evaluations, realized + 2)
        for key in realizedKeys(view).compactMap(\.asInt) {
            XCTAssertEqual(view.element(id: "tint_\(key)")?.style.text, "b!")
            XCTAssertEqual(view.element(id: "title_\(key)")?.style.text, "Title \(key)")
        }
    }

    func testOuterLocalsReadOnlyInsideNestedBodiesUpdateTheRow() throws {
        let cases: [(String, (Int, String) -> String)] = [
            ("join(map(row.tags, t => t + suffix), \",\")", { _, suffix in "a\(suffix),b\(suffix)" }),
            ("decorate(row.title)", { key, suffix in "Title \(key)\(suffix)" }),
            ("applyTo(row.title, t => \"<\" + t + suffix)", { key, suffix in "<Title \(key)\(suffix)" }),
            ("match(Badge.label(row.title), Badge.label, name => name + suffix, \"none\")", { key, suffix in "Title \(key)\(suffix)" }),
            ("row.key % 2 == 0 ? \"\\(row.title)\\(suffix)\" : \"odd\\(suffix)\"", { key, suffix in key % 2 == 0 ? "Title \(key)\(suffix)" : "odd\(suffix)" }),
        ]
        for (expression, expected) in cases {
            var rows = (0..<60).map { record($0) }
            let view = try make(Self.nested.replacingOccurrences(of: "EXPR", with: expression), rows: rows)
            XCTAssertGreaterThan(realizedKeys(view).count, 3, expression)
            func check(_ suffix: String, line: UInt = #line) {
                for key in realizedKeys(view).compactMap(\.asInt) {
                    XCTAssertEqual(view.element(id: "text_\(key)")?.style.text, expected(key, suffix), "\(expression), row \(key)", line: line)
                }
            }
            check("a!")
            set(view, "accent", .string("b"))
            check("b!")
            rows = rows.map { $0 }
            rows[50] = record(50, title: "Offscreen")
            view.runtime.set("rows", .list(rows))
            set(view, "accent", .string("c"))
            check("c!")
        }
    }

    func testInsertsDeletesAndMovesKeepKeyedRowsAndUpdateTheirIndexes() throws {
        var rows = (0..<40).map { record($0) }
        let view = try make(Self.derived, rows: rows)
        let kept = Dictionary(uniqueKeysWithValues: realizedKeys(view).compactMap { key in key.asInt.flatMap { k in view.element(id: "row_\(k)").map { (k, $0) } } })

        rows = rows.map { $0 }
        let moved = rows.remove(at: 10)
        rows.insert(moved, at: 2)
        rows.remove(at: 5)
        rows.insert(record(1000), at: 0)
        rows[12] = record(rows[12].recordKey ?? 0, title: "Edited")
        rows[30] = record(rows[30].recordKey ?? 0, hidden: true)
        set(view, "rows", .list(rows))

        let shown = rows.filter { !(($0.field("hidden")?.isTruthy) ?? false) }
        let reference = try make(Self.derived, rows: shown)
        let realized = realizedKeys(view)
        XCTAssertGreaterThan(realized.count, 10)
        for key in realized.compactMap(\.asInt) {
            XCTAssertEqual(view.element(id: "label_\(key)")?.style.text, reference.element(id: "label_\(key)")?.style.text, "row \(key)")
            if let element = kept[key] { XCTAssertTrue(view.element(id: "row_\(key)") === element, "row \(key) kept its element") }
            let index = shown.firstIndex { $0.recordKey == key } ?? -1
            XCTAssertEqual(try tap(view, "row_\(key)"), .list([.int(key), .int(index), .int(shown.count)]))
        }
        XCTAssertNil(view.element(id: "row_\(rows[30].recordKey ?? 0)"))
        XCTAssertEqual(view.element(id: "label_1000")?.style.text, "0:Title 1000")
    }

    func testEagerRowsFollowOuterLocalsWithoutReevaluatingUnchangedRows() throws {
        var rows = (0..<12).map { record($0) }
        let view = try make(Self.eager, rows: rows)
        rows = rows.map { $0 }
        rows[11] = record(11, hidden: true)
        let rowUpdates = view.runtime.stats.rowUpdates
        set(view, "rows", .list(rows))
        XCTAssertEqual(view.runtime.stats.rowUpdates - rowUpdates, 0)
        XCTAssertNil(view.element(id: "label_11"))
        XCTAssertEqual(try tap(view, "label_4"), .list([.int(4), .int(4), .int(11)]))

        rows = rows.map { $0 }
        rows.swapAt(1, 6)
        set(view, "rows", .list(rows))
        XCTAssertEqual(view.element(id: "label_6")?.style.text, "1:Title 6")
        XCTAssertEqual(view.element(id: "label_1")?.style.text, "6:Title 1")
        XCTAssertEqual(view.element(id: "label_4")?.style.text, "4:Title 4")
        XCTAssertEqual(try tap(view, "label_1"), .list([.int(1), .int(6), .int(11)]))
    }
}

private extension Value {
    var recordKey: Int? { field("key")?.asInt }

    func field(_ name: String) -> Value? {
        guard case let .record(r) = self else { return nil }
        return r[name]
    }
}
