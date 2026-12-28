import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListDiffTests: XCTestCase {
    static let source = """
    state items = []
    ScrollView {
        List(spacing: SPACING) {
            for item, i in items key item.id {
                Rect().fill(item.c).frame(height: item.h).fillWidth()BODY
            }
        }
    }
    """

    struct Row: Equatable {
        var id: Int
        var h: Double
    }

    func value(_ rows: [Row]) -> Value {
        .list(rows.map { .record(["id": .int($0.id), "c": .string("#3366cc"), "h": .double($0.h)]) })
    }

    func make(_ rows: [Row], spacing: Int = 0, body: String = "") throws -> (LoomView, NSWindow) {
        let source = ListDiffTests.source.replacingOccurrences(of: "SPACING", with: String(spacing)).replacingOccurrences(of: "BODY", with: body)
        let view = try loomView(source, width: 400, height: 600, encoded: true)
        view.structuralAnimation = 0.2
        let window = makeWindow(view, style: [.titled])
        set(view, "items", value(rows))
        return (view, window)
    }

    func lazyList(_ view: LoomView) -> Element? { view.runtime.lazyForEaches.first }

    func check(_ view: LoomView, _ rows: [Row], spacing: CGFloat, _ context: String, file: StaticString = #filePath, line: UInt = #line) {
        guard let fe = lazyList(view) else { return XCTFail("no lazy list", file: file, line: line) }
        let n = rows.count
        XCTAssertEqual(fe.rowCount, n, context, file: file, line: line)
        XCTAssertEqual(fe.rowOffsets.count, n, context, file: file, line: line)
        XCTAssertEqual(fe.rowHeights.count, n, context, file: file, line: line)
        guard n > 0, fe.rowOffsets.count == n, fe.rowHeights.count == n else { return }
        var realised = 0
        for (i, r) in (fe.lazyRows ?? []).enumerated() {
            guard let row = r else { continue }
            realised += 1
            XCTAssertEqual(row.locals.last?.asInt, i, "\(context): row index", file: file, line: line)
            XCTAssertEqual(row.key, .int(rows[i].id), "\(context): row \(i) key", file: file, line: line)
            if case let .record(rec) = row.locals[row.locals.count - 2] {
                XCTAssertEqual(rec["h"]?.asDouble, rows[i].h, "\(context): row \(i) item", file: file, line: line)
            }
            XCTAssertEqual(fe.rowHeights[i], CGFloat(rows[i].h), "\(context): row \(i) measured height", file: file, line: line)
            XCTAssertTrue(fe.children.contains { $0 === row }, "\(context): row \(i) is a child", file: file, line: line)
            for c in row.children { XCTAssertEqual(c.locals.last?.asInt, i, "\(context): row \(i) child locals", file: file, line: line) }
        }
        XCTAssertEqual(realised, fe.children.count, "\(context): children are the realised rows", file: file, line: line)
        XCTAssertGreaterThan(realised, 0, context, file: file, line: line)
        let estimate = fe.rowHeightEstimate
        XCTAssertEqual(fe.rowOffsets[0], 0, context, file: file, line: line)
        var y: CGFloat = 0
        for i in 0..<n {
            if abs(fe.rowOffsets[i] - y) > 0.01 {
                XCTFail("\(context): offset \(i) is \(fe.rowOffsets[i]), expected \(y)", file: file, line: line)
                return
            }
            let h = fe.rowHeights[i]
            y += (h > 0 ? h : estimate) + (i + 1 < n ? spacing : 0)
        }
        XCTAssertEqual(fe.totalHeight, y, accuracy: 0.01, "\(context): total height", file: file, line: line)
    }

    func testFindLocatesOneContiguousEdit() {
        var rng = SystemRandomNumberGenerator()
        for _ in 0..<2000 {
            let m = Int.random(in: 0...40, using: &rng)
            let old = (0..<m).map { Value.int($0) }
            let start = Int.random(in: 0...m, using: &rng)
            let removed = Int.random(in: 0...(m - start), using: &rng)
            let added = Int.random(in: 0...5, using: &rng)
            var new = old
            new.replaceSubrange(start..<(start + removed), with: (0..<added).map { Value.int(1000 + $0) })
            let edit = LazyEdit.find(old, new)
            XCTAssertLessThanOrEqual(edit.start, edit.oldEnd)
            XCTAssertLessThanOrEqual(edit.start, edit.newEnd)
            XCTAssertEqual(m - edit.oldEnd, new.count - edit.newEnd)
            XCTAssertEqual(Array(old[..<edit.start]), Array(new[..<edit.start]), "\(start) \(removed) \(added)")
            XCTAssertEqual(Array(old[edit.oldEnd...]), Array(new[edit.newEnd...]), "\(start) \(removed) \(added)")
            XCTAssertLessThanOrEqual(edit.oldEnd - edit.start, removed, "minimal: \(start) \(removed) \(added)")
            XCTAssertLessThanOrEqual(edit.newEnd - edit.start, added, "minimal: \(start) \(removed) \(added)")
        }
    }

    func testFindTreatsEqualFreshValuesAsUnchanged() {
        let old: [Value] = (0..<100).map { .record(["id": .int($0), "t": .string("row \($0)")]) }
        var new: [Value] = (0..<100).map { .record(["id": .int($0), "t": .string("row \($0)")]) }
        new.insert(.record(["id": .int(-1)]), at: 50)
        XCTAssertEqual(LazyEdit.find(old, new), LazyEdit(start: 50, oldEnd: 50, newEnd: 51))
    }

    func testRandomEditsKeepRowsOffsetsAndHeightsConsistent() throws {
        for spacing in [0, 3] {
            var g = SplitMix(seed: UInt64(17 + spacing))
            var rows = (0..<400).map { Row(id: $0, h: [22, 44, 44, 66][$0 % 4]) }
            let (view, window) = try make(rows, spacing: spacing)
            defer { window.close() }
            var nextId = 10_000
            let scroll = try XCTUnwrap(view.firstScroll())
            for step in 0..<160 {
                let op = Int(g.next() % 9)
                let n = rows.count
                switch op {
                case 0 where n > 0:
                    rows.remove(at: Int(g.next() % UInt64(n)))
                case 1:
                    let k = Int(g.next() % 4) + 1
                    let at = Int(g.next() % UInt64(n + 1))
                    rows.insert(contentsOf: (0..<k).map { _ in nextId += 1; return Row(id: nextId, h: [22, 44, 88][nextId % 3]) }, at: at)
                case 2 where n > 0:
                    let i = Int(g.next() % UInt64(n))
                    rows[i].h = rows[i].h == 44 ? 88 : 44
                case 3 where n > 2:
                    let from = Int(g.next() % UInt64(n)), to = Int(g.next() % UInt64(n - 1))
                    rows.insert(rows.remove(at: from), at: to)
                case 4 where n > 10:
                    let a = Int(g.next() % UInt64(n / 2)), b = n / 2 + Int(g.next() % UInt64(n / 2))
                    rows.remove(at: b)
                    nextId += 1
                    rows.insert(Row(id: nextId, h: 44), at: a)
                case 5:
                    view.scroll(scroll, by: CGFloat(Int(g.next() % 4000)) - 1500)
                    continue
                case 6 where n > 0:
                    let i = Int(g.next() % UInt64(n))
                    let k = min(n - i, Int(g.next() % 30) + 1)
                    rows.removeSubrange(i..<(i + k))
                case 7:
                    nextId += 1
                    rows.append(Row(id: nextId, h: 44))
                default:
                    nextId += 1
                    rows.insert(Row(id: nextId, h: 22), at: 0)
                }
                set(view, "items", value(rows))
                check(view, rows, spacing: CGFloat(spacing), "spacing \(spacing) step \(step) op \(op)")
                if rows.isEmpty { rows = [Row(id: 1, h: 44)] }
            }
        }
    }

    func testIndexShiftUpdatesRowsThatReadTheIndex() throws {
        let rows = (0..<30).map { Row(id: $0, h: 44) }
        let (view, window) = try make(rows, body: ".id(\"r\\(i)\")")
        defer { window.close() }
        var next = rows
        next.insert(Row(id: 500, h: 44), at: 2)
        set(view, "items", value(next))
        check(view, next, spacing: 0, "index readers")
        let fe = try XCTUnwrap(lazyList(view))
        for case let row? in fe.lazyRows ?? [] {
            let i = try XCTUnwrap(row.locals.last?.asInt)
            XCTAssertEqual(row.children.first?.style.id, "r\(i)")
        }
    }

    func testKeysThatReadTheIndexFallBackToTheFullDiff() throws {
        let source = """
        state items = []
        ScrollView {
            List(spacing: 0) {
                for item, i in items key i {
                    Rect().fill(item.c).frame(height: item.h).fillWidth()
                }
            }
        }
        """
        let view = try loomView(source, width: 400, height: 600, encoded: true)
        let window = makeWindow(view, style: [.titled])
        defer { window.close() }
        var rows = (0..<40).map { Row(id: $0, h: 44) }
        set(view, "items", value(rows))
        rows.insert(Row(id: 99, h: 88), at: 1)
        set(view, "items", value(rows))
        let fe = try XCTUnwrap(lazyList(view))
        for (i, r) in (fe.lazyRows ?? []).enumerated() {
            guard let row = r else { continue }
            XCTAssertEqual(row.key, .int(i))
            XCTAssertEqual(fe.rowHeights[i], CGFloat(rows[i].h), "row \(i)")
        }
    }

    func testTenThousandRowInsertDoesNotWalkTheList() throws {
        let rows = (0..<10_000).map { Row(id: $0, h: 44) }
        let (view, window) = try make(rows)
        defer { window.close() }
        #if !LOOM_NO_SWIFT_ENGINE
        let walks = view.layoutEngine.listWalks
        #endif
        var next = rows
        next.insert(Row(id: -1, h: 44), at: 3)
        next.remove(at: 600)
        next[5].h = 88
        set(view, "items", value(next))
        #if !LOOM_NO_SWIFT_ENGINE
        XCTAssertEqual(view.layoutEngine.listWalks, walks, "offsets are patched, not rebuilt")
        #endif
        let fe = try XCTUnwrap(lazyList(view))
        XCTAssertEqual(fe.rowOffsets[9_999 - 1], 9_998 * 44 + 44)
    }
}

struct SplitMix {
    var state: UInt64
    init(seed: UInt64) { state = seed }
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}
