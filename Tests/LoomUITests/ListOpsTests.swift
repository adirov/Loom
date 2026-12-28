import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListOpsTests: XCTestCase {
    private struct SimpleRNG {
        var state: UInt64
        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state
        }
        mutating func int(_ bound: Int) -> Int {
            guard bound > 0 else { return 0 }
            return Int(next() % UInt64(bound))
        }
        mutating func bool(_ percent: Int = 50) -> Bool {
            int(100) < percent
        }
    }

    private struct Item: Equatable {
        let id: Int
        var sortKey: Int
        var title: String
        var badge: String
        var height: Double
        var sticky: Bool

        var value: Value {
            .record([
                "id": .string("k\(id)"),
                "title": .string(title),
                "badge": .string(badge),
                "height": .double(height),
                "sticky": .bool(sticky),
                "next": .string(""),
            ])
        }
    }

    private func recordId(_ value: Value) -> Value? {
        guard case let .record(r) = value else { return nil }
        return r["id"]
    }

    private func applyLocally(_ list: [Value], _ ops: [LoomListOp]) -> [Value] {
        var out = list
        func index(of key: Value, hint: Int?) -> Int? {
            if let h = hint, h >= 0, h < out.count, recordId(out[h]) == key { return h }
            return out.firstIndex { recordId($0) == key }
        }
        for op in ops {
            switch op {
            case let .insert(at, rec):
                out.insert(rec, at: max(0, min(out.count, at)))
            case let .remove(key, at):
                if let idx = index(of: key, hint: at) { out.remove(at: idx) }
            case let .move(key, to, from):
                if let src = index(of: key, hint: from), out.count > 1 {
                    let dst = max(0, min(out.count - 1, to))
                    if src != dst { out.insert(out.remove(at: src), at: dst) }
                }
            case let .update(key, rec, at):
                if let idx = index(of: key, hint: at) { out[idx] = rec }
            case let .patch(key, fields, at):
                if let idx = index(of: key, hint: at), case var .record(r) = out[idx] {
                    for (k, v) in fields { r[k] = v }
                    out[idx] = .record(r)
                }
            }
        }
        return out
    }

    private func snapshot(_ e: Element) -> String {
        var out = "\(e.kind):\(e.style.id):\(e.style.text):\(Int(round(e.frame.minX))),\(Int(round(e.frame.minY))),\(Int(round(e.frame.width))),\(Int(round(e.frame.height)))"
        if e.isLazy {
            let ordered = (e.lazyRows ?? []).enumerated().compactMap { i, r in r.map { (i, $0) } }
            out += "[lazy:\(e.rowCount):\(Int(round(e.totalHeight)))|" + ordered.map { "\($0.0)=\(snapshot($0.1))" }.joined(separator: ";") + "]"
        } else if !e.children.isEmpty {
            out += "(" + e.children.map(snapshot).joined(separator: ",") + ")"
        }
        return out
    }

    private func firstForEach(in root: Element) -> Element? {
        if root.kind == .forEach { return root }
        for c in root.children {
            if let f = firstForEach(in: c) { return f }
        }
        return nil
    }

    private func firstScroll(in root: Element) -> Element? {
        if root.kind == .scroll { return root }
        for c in root.children {
            if let s = firstScroll(in: c) { return s }
        }
        return nil
    }

    private func makeView(_ source: String, initial: [String: Value], width: CGFloat = 400, height: CGFloat = 600, trust: LoomTrust = .untrusted) throws -> LoomView {
        let doc = try LoomCompiler.compile(source)
        let view = LoomView(document: doc, initialState: initial, trust: trust)
        view.frame = NSRect(x: 0, y: 0, width: width, height: height)
        view.updateNow()
        return view
    }

    func testContiguousSplicesKeepRetainedRowsAndSequentialIndices() throws {
        let initial = (0..<1_000).map(Value.int)
        let view = try makeView(Self.fixture("list-ops-contiguous"), initial: ["rows": .list(initial)])
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let retained = try XCTUnwrap(fe.lazyRows?[5])
        let reinserted = try XCTUnwrap(fe.lazyRows?[0])
        let repeated = (0..<100).map { LoomListOp.insert(at: 0, record: .int(-1 - $0)) }
        let ascending = (0..<100).map { LoomListOp.insert(at: $0, record: .int(-101 - $0)) }
        let descendingRemoval = (0..<100).reversed().map { LoomListOp.remove(key: .int(-101 - $0), at: $0) }
        let repeatedRemoval = (0..<100).reversed().map { LoomListOp.remove(key: .int(-1 - $0), at: 0) }
        let ops = repeated + ascending + descendingRemoval + repeatedRemoval + [
            .remove(key: .int(0), at: 0),
            .insert(at: 1, record: .int(0)),
            .insert(at: 2, record: .int(-201))
        ]
        XCTAssertTrue(view.runtime.applyListOps("rows", ops))
        view.updateNow()
        let expected: [Value] = [.int(1), .int(0), .int(-201)] + Array(initial.dropFirst(2))
        XCTAssertEqual(view.runtime.value(of: "rows"), .list(expected))
        XCTAssertTrue(fe.lazyRows?[1] === reinserted)
        XCTAssertTrue(fe.lazyRows?[6] === retained)
        XCTAssertEqual(retained.locals.last, .int(6))
        XCTAssertEqual(fe.rowOffsets[6], 6 * 44)
    }

    func testMergeSortedAndKeyedFuzz() {
        var rng = SimpleRNG(state: 0xC0FFEE123456789A)
        var nextId = 1
        var current: [Item] = []

        for step in 0..<1500 {
            var next = current
            let mode = step % 3
            let ops = rng.int(8)
            for _ in 0..<ops {
                let kind = rng.int(5)
                if kind == 0 || next.isEmpty {
                    let id = nextId
                    nextId += 1
                    let item = Item(id: id, sortKey: rng.int(500), title: "t\(id)", badge: rng.bool(30) ? "\(rng.int(9))" : "", height: Double([30, 44, 60, 70][rng.int(4)]), sticky: rng.bool(10))
                    next.insert(item, at: rng.int(next.count + 1))
                } else if kind == 1 && !next.isEmpty {
                    next.remove(at: rng.int(next.count))
                } else if kind == 2 && !next.isEmpty {
                    let i = rng.int(next.count)
                    next[i].badge = "\(rng.int(100))"
                    if rng.bool(40) { next[i].title = "u\(step)_\(i)" }
                } else if kind == 3 && next.count > 1 {
                    let a = rng.int(next.count)
                    let b = rng.int(next.count)
                    next.insert(next.remove(at: a), at: b)
                    next[b].sortKey = rng.int(500)
                } else if kind == 4 && next.count > 10 {
                    next.removeAll()
                }
            }
            let comesBefore: ((Item, Item) -> Bool)?
            if mode == 0 {
                next.sort { $0.sortKey != $1.sortKey ? $0.sortKey > $1.sortKey : $0.id > $1.id }
                comesBefore = { $0.sortKey != $1.sortKey ? $0.sortKey > $1.sortKey : $0.id > $1.id }
            } else if mode == 1 {
                next.sort { $0.sortKey != $1.sortKey ? $0.sortKey < $1.sortKey : $0.id < $1.id }
                comesBefore = { $0.sortKey != $1.sortKey ? $0.sortKey < $1.sortKey : $0.id < $1.id }
            } else {
                comesBefore = nil
            }

            let listOps = LoomListMerge.diff(
                left: current,
                right: next,
                id: { $0.id },
                isEqual: { $0 == $1 },
                comesBefore: comesBefore,
                key: { .string("k\($0.id)") },
                record: { $0.value }
            )
            let beforeVals = current.map(\.value)
            let expectedVals = next.map(\.value)
            let actualVals = applyLocally(beforeVals, listOps)
            XCTAssertEqual(actualVals, expectedVals, "step=\(step) mode=\(mode) ops=\(listOps)")
            current = next
        }
    }

    func testOpsVsFullSetEquivalenceLazyAndAnchored() throws {
        for (anchor, spacing) in [("", 0), ("", 4), ("bottom", 0)] {
            let anchorMod = anchor.isEmpty ? "" : ".anchor(.bottom)"
            let src = try Self.fixture("list-ops-anchored").replacingOccurrences(of: "__anchorMod__", with: String(describing: anchorMod)).replacingOccurrences(of: "__spacing__", with: String(describing: spacing))
            var rng = SimpleRNG(state: 0x1234ABCD ^ UInt64(spacing * 17 + anchor.count))
            var nextId = 1
            func makeItem(_ sortKey: Int) -> Item {
                let id = nextId
                nextId += 1
                return Item(id: id, sortKey: sortKey, title: "Row \(id)", badge: rng.bool(40) ? "\(rng.int(20))" : "", height: Double([36, 44, 60, 70, 92][rng.int(5)]), sticky: anchor.isEmpty && rng.bool(10))
            }
            var current = (0..<80).map { makeItem(1000 - $0 * 10) }
            let initialVals = Value.list(current.map(\.value))
            let opsView = try makeView(src, initial: ["items": initialVals])
            let fullView = try makeView(src, initial: ["items": initialVals])

            for step in 0..<180 {
                if rng.bool(35), let s1 = firstScroll(in: opsView.runtime.root), let s2 = firstScroll(in: fullView.runtime.root) {
                    let dy = CGFloat(rng.int(600) - 250)
                    opsView.scroll(s1, by: dy)
                    fullView.scroll(s2, by: dy)
                    opsView.updateNow()
                    fullView.updateNow()
                }
                var next = current
                let opKind = rng.int(6)
                switch opKind {
                case 0:
                    let at = rng.int(next.count + 1)
                    next.insert(makeItem(rng.int(1200)), at: at)
                case 1 where next.count > 1:
                    next.remove(at: rng.int(next.count))
                case 2 where !next.isEmpty:
                    let idx = rng.int(next.count)
                    next[idx].badge = rng.bool(50) ? "\(rng.int(99))" : ""
                    if rng.bool(30) { next[idx].height = Double([44, 70, 96][rng.int(3)]) }
                case 3 where next.count > 2:
                    let a = rng.int(next.count)
                    let b = rng.int(next.count)
                    var moved = next.remove(at: a)
                    moved.badge = "\(step)"
                    next.insert(moved, at: b)
                case 4:
                    let k = min(4, next.count)
                    for _ in 0..<k where !next.isEmpty { next.remove(at: rng.int(next.count)) }
                    for _ in 0..<3 { next.insert(makeItem(rng.int(1200)), at: rng.int(next.count + 1)) }
                default:
                    if !next.isEmpty {
                        let idx = rng.int(next.count)
                        next[idx].title = "Edited \(step)"
                    }
                }
                let ops = LoomListMerge.diff(
                    left: current,
                    right: next,
                    id: { $0.id },
                    isEqual: { $0 == $1 },
                    comesBefore: nil,
                    key: { .string("k\($0.id)") },
                    record: { $0.value }
                )
                if !ops.isEmpty {
                    XCTAssertTrue(opsView.runtime.applyListOps("items", ops))
                }
                fullView.runtime.set("items", .list(next.map(\.value)))
                opsView.updateNow()
                fullView.updateNow()

                XCTAssertEqual(opsView.runtime.value(of: "items"), fullView.runtime.value(of: "items"), "step \(step) value mismatch")
                let fe1 = try XCTUnwrap(firstForEach(in: opsView.runtime.root))
                let fe2 = try XCTUnwrap(firstForEach(in: fullView.runtime.root))
                let sc1 = try XCTUnwrap(firstScroll(in: opsView.runtime.root))
                let sc2 = try XCTUnwrap(firstScroll(in: fullView.runtime.root))
                XCTAssertEqual(fe1.rowCount, fe2.rowCount, "step \(step) count mismatch")
                XCTAssertEqual(fe1.totalHeight, fe2.totalHeight, accuracy: 0.5, "step \(step) totalHeight mismatch")
                XCTAssertEqual(sc1.scrollOffset.y, sc2.scrollOffset.y, accuracy: 0.5, "step \(step) scrollOffset mismatch")
                let expectedSticky = next.enumerated().compactMap { $0.element.sticky ? $0.offset : nil }
                if anchor.isEmpty {
                    XCTAssertEqual(fe1.stickyRows ?? [], expectedSticky, "step \(step) sticky ground-truth mismatch")
                    XCTAssertEqual(fe1.sectionRows ?? [], expectedSticky, "step \(step) section ground-truth mismatch")
                }
                XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "step \(step) tree mismatch")
                current = next
            }
        }
    }

    func testOpsVsFullSetRecordFieldAndEager() throws {
        let src = try Self.fixture("list-ops-record-field")

        func makeRec(_ id: String, title: String, badge: String, next: String) -> Value {
            .record(["id": .string(id), "title": .string(title), "badge": .string(badge), "next": .string(next)])
        }

        var head: [Value] = [makeRec("h0", title: "Archive", badge: "", next: "p0")]
        var pinned: [Value] = [
            makeRec("p0", title: "Pin 0", badge: "1", next: "p1"),
            makeRec("p1", title: "Pin 1", badge: "", next: "r0"),
        ]
        var rest: [Value] = (0..<40).map { i in
            makeRec("r\(i)", title: "Chat \(i)", badge: i % 3 == 0 ? "\(i)" : "", next: i + 1 < 40 ? "r\(i + 1)" : "")
        }

        func pack() -> Value { .record(["head": .list(head), "pinned": .list(pinned), "rest": .list(rest)]) }
        let opsView = try makeView(src, initial: ["rows": pack(), "selected": .string("p0")])
        let fullView = try makeView(src, initial: ["rows": pack(), "selected": .string("p0")])

        func syncAndVerify(_ label: String) {
            fullView.runtime.set("rows", pack())
            opsView.updateNow()
            fullView.updateNow()
            XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"), label)
            XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), label)
        }

        pinned[0] = makeRec("p0", title: "Pin 0", badge: "9", next: "p1")
        opsView.runtime.applyListOps("rows", field: "pinned", [.patch(key: .string("p0"), fields: ["badge": .string("9")], at: 0)])
        syncAndVerify("patch pinned[0]")

        rest.remove(at: 2)
        rest[1] = makeRec("r1", title: "Chat 1", badge: "", next: "r3")
        opsView.runtime.applyListOps("rows", field: "rest", [
            .remove(key: .string("r2"), at: 2),
            .patch(key: .string("r1"), fields: ["next": .string("r3")], at: 1),
        ])
        syncAndVerify("remove rest[2]")

        rest.insert(makeRec("r2", title: "Chat 2", badge: "5", next: "r3"), at: 2)
        rest[1] = makeRec("r1", title: "Chat 1", badge: "", next: "r2")
        opsView.runtime.applyListOps("rows", field: "rest", [
            .insert(at: 2, record: makeRec("r2", title: "Chat 2", badge: "5", next: "r3")),
            .patch(key: .string("r1"), fields: ["next": .string("r2")], at: 1),
        ])
        syncAndVerify("insert rest[2]")

        let moved = rest.remove(at: 4)
        var movedUpdated = moved
        if case var .record(r) = movedUpdated {
            r["badge"] = .string("77")
            r["next"] = .string("r0")
            movedUpdated = .record(r)
        }
        rest.insert(movedUpdated, at: 0)
        if case var .record(r) = pinned[1] {
            r["next"] = .string("r4")
            pinned[1] = .record(r)
        }
        if case var .record(r) = rest[4] {
            r["next"] = .string("r5")
            rest[4] = .record(r)
        }
        opsView.runtime.applyListOps("rows", field: "pinned", [.patch(key: .string("p1"), fields: ["next": .string("r4")], at: 1)])
        opsView.runtime.applyListOps("rows", field: "rest", [
            .move(key: .string("r4"), to: 0, from: 4),
            .patch(key: .string("r4"), fields: ["badge": .string("77"), "next": .string("r0")], at: 0),
            .patch(key: .string("r3"), fields: ["next": .string("r5")], at: 4),
        ])
        syncAndVerify("move rest[4]->rest[0]")

        pinned.removeAll()
        opsView.runtime.applyListOps("rows", field: "pinned", [.remove(key: .string("p1"), at: 1), .remove(key: .string("p0"), at: 0)])
        syncAndVerify("pinned -> empty")

        pinned = [makeRec("p9", title: "New Pin", badge: "3", next: "r4")]
        opsView.runtime.applyListOps("rows", field: "pinned", [.insert(at: 0, record: pinned[0])])
        syncAndVerify("pinned -> non-empty")

        head.removeAll()
        opsView.runtime.applyListOps("rows", field: "head", [.remove(key: .string("h0"), at: 0)])
        syncAndVerify("head -> empty")
    }

    func testFieldLevelLocalDirtinessE208() throws {
        let src = try Self.fixture("list-ops-local-field")
        let initial: [Value] = (0..<20).map { i in
            .record([
                "id": .string("r\(i)"),
                "title": .string("Title \(i)"),
                "date": .string("12:0\(i % 10)"),
                "preview": .string("Preview \(i)"),
                "sender": .string("Sender \(i)"),
                "badge": .string("1"),
                "muted": .bool(false),
                "extra1": .string("a"),
                "extra2": .string("b"),
                "extra3": .string("c"),
            ])
        }
        let view = try makeView(src, initial: ["rows": .list(initial)])
        let evalsBefore = view.runtime.stats.evaluations

        XCTAssertTrue(view.runtime.applyListOps("rows", [.patch(key: .string("r0"), fields: ["badge": .string("42")], at: 0)]))
        _ = view.runtime.flush()
        let evalsAfterBadge = view.runtime.stats.evaluations - evalsBefore
        XCTAssertLessThanOrEqual(evalsAfterBadge, 3, "field patch evaluated too many expressions: \(evalsAfterBadge)")

        let row0 = try XCTUnwrap(view.element(id: "r0"))
        let tapAction = try XCTUnwrap(row0.style.onTap)
        view.runtime.perform(action: tapAction, on: row0)
        XCTAssertEqual(view.runtime.value(of: "tapped"), .string("42"))

        let evalsBeforeMuted = view.runtime.stats.evaluations
        XCTAssertTrue(view.runtime.applyListOps("rows", [.patch(key: .string("r0"), fields: ["muted": .bool(true)], at: 0)]))
        _ = view.runtime.flush()
        let evalsAfterMuted = view.runtime.stats.evaluations - evalsBeforeMuted
        XCTAssertLessThanOrEqual(evalsAfterMuted, 5, "bind cascade evaluated too many expressions: \(evalsAfterMuted)")
        XCTAssertEqual(row0.style.opacity, 0.5, accuracy: 0.001)
    }

    func testUnhintedKeyedOpsAt5000() throws {
        let src = try Self.fixture("list-ops-unhinted")
        var expected: [Value] = (0..<5000).map { i in
            .record(["id": .string("u\(i)"), "title": .string("User \(i)"), "badge": .string("")])
        }
        let view = try makeView(src, initial: ["rows": .list(expected)])

        let ops: [LoomListOp] = [
            .patch(key: .string("u3456"), fields: ["badge": .string("9")]),
            .remove(key: .string("u1234")),
            .move(key: .string("u4999"), to: 0),
            .insert(at: 2500, record: .record(["id": .string("uNew"), "title": .string("New"), "badge": .string("1")])),
            .update(key: .string("u2"), record: .record(["id": .string("u2"), "title": .string("Changed 2"), "badge": .string("8")])),
            .remove(key: .string("uNew")),
        ]
        XCTAssertTrue(view.runtime.applyListOps("rows", ops))
        view.updateNow()

        expected = applyLocally(expected, ops)
        XCTAssertEqual(view.runtime.value(of: "rows"), .list(expected))
        let fe = try XCTUnwrap(firstForEach(in: view.runtime.root))
        XCTAssertEqual(fe.rowCount, expected.count)
        XCTAssertEqual(view.element(id: "u4999")?.style.text, "User 4999:")
        XCTAssertEqual(view.element(id: "u2")?.style.text, "Changed 2:8")
    }

    func testInterleavedOpsAndFullSetBeforeFlush() throws {
        let src = try Self.fixture("list-ops-interleaved")
        func rec(_ i: Int, _ t: String) -> Value { .record(["id": .string("r\(i)"), "title": .string(t)]) }
        let initial = [rec(0, "a"), rec(1, "b"), rec(2, "c")]
        let view = try makeView(src, initial: ["rows": .list(initial)])

        view.runtime.applyListOps("rows", [.patch(key: .string("r0"), fields: ["title": .string("a1")], at: 0)])
        let overrideList = [rec(1, "b2"), rec(3, "d")]
        view.runtime.set("rows", .list(overrideList))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "rows"), .list(overrideList))
        XCTAssertEqual(view.element(id: "r1")?.style.text, "b2")
        XCTAssertEqual(view.element(id: "r3")?.style.text, "d")
        XCTAssertNil(view.element(id: "r0"))

        view.runtime.set("rows", .list([rec(1, "b3"), rec(3, "d")]))
        view.runtime.applyListOps("rows", [.patch(key: .string("r3"), fields: ["title": .string("d2")], at: 1)])
        view.updateNow()
        XCTAssertEqual(view.element(id: "r1")?.style.text, "b3")
        XCTAssertEqual(view.element(id: "r3")?.style.text, "d2")
    }

    func testScrollBetweenOpsAndFlushRealizesConsistentRows() throws {
        let src = try Self.fixture("list-ops-realize")
        func rec(_ i: Int) -> Value { .record(["id": .string("r\(i)"), "title": .string("t\(i)")]) }
        var current = (0..<300).map { $0 }
        let opsView = try makeView(src, initial: ["rows": .list(current.map(rec))])
        let fullView = try makeView(src, initial: ["rows": .list(current.map(rec))])
        var rng = SimpleRNG(state: 0x5EED)
        for step in 0..<40 {
            var next = current
            for _ in 0..<3 { next.remove(at: rng.int(min(40, next.count))) }
            next.insert(1000 + step, at: rng.int(20))
            let moved = next.remove(at: rng.int(next.count))
            next.insert(moved, at: 0)
            let ops = LoomListMerge.diff(left: current, right: next, id: { $0 }, isEqual: { $0 == $1 }, key: { .string("r\($0)") }, record: rec)
            XCTAssertTrue(opsView.runtime.applyListOps("rows", ops))
            fullView.runtime.set("rows", .list(next.map(rec)))
            let fe1 = try XCTUnwrap(firstForEach(in: opsView.runtime.root))
            let fe2 = try XCTUnwrap(firstForEach(in: fullView.runtime.root))
            let unrealized = (fe1.lazyRows ?? []).enumerated().filter { $0.element == nil && $0.offset < 80 }.map(\.offset)
            for i in unrealized.prefix(4) {
                let row = opsView.runtime.realize(fe1, row: i)
                _ = fullView.runtime.realize(fe2, row: i)
                if let row { XCTAssertEqual(opsView.runtime.rowKey(of: row), .string("r\(current[i])"), "step \(step) realized \(i) before the flush") }
            }
            let s1 = try XCTUnwrap(firstScroll(in: opsView.runtime.root))
            let s2 = try XCTUnwrap(firstScroll(in: fullView.runtime.root))
            let dy = CGFloat(rng.int(900) - 300)
            opsView.scroll(s1, by: dy)
            fullView.scroll(s2, by: dy)
            opsView.updateNow()
            fullView.updateNow()
            let fe = try XCTUnwrap(firstForEach(in: opsView.runtime.root))
            for (i, row) in (fe.lazyRows ?? []).enumerated() {
                guard let row else { continue }
                XCTAssertEqual(opsView.runtime.rowKey(of: row), .string("r\(next[i])"), "step \(step) row \(i)")
            }
            XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "step \(step) tree mismatch")
            current = next
        }
    }

    func testDefaultListOpsEnabledAndKeyedListSlotDiscovery() throws {
        if ProcessInfo.processInfo.environment["TG_LOOM_LIST_OPS"] != "0" {
            XCTAssertTrue(LoomListOps.enabled)
        }
        let src = try Self.fixture("list-ops-slot-discovery")
        let doc = try LoomCompiler.compile(src)
        let discovered = doc.keyedListSlots
        let byTarget = Dictionary(uniqueKeysWithValues: discovered.map { ("\($0.slotName).\($0.field ?? "")", $0) })

        XCTAssertEqual(byTarget["direct."]?.keyPath, ["id"])
        XCTAssertEqual(byTarget["direct."]?.isLazy, true)
        XCTAssertEqual(byTarget["data.rows"]?.keyPath, ["id"])
        XCTAssertEqual(byTarget["data.nested"]?.keyPath, ["meta", "id"])
        XCTAssertNotNil(byTarget["data.compound"])
        XCTAssertNil(byTarget["data.compound"]?.keyPath)
        XCTAssertEqual(byTarget["data.grid"]?.keyPath, ["id"])
        XCTAssertEqual(byTarget["data.horiz"]?.keyPath, [])

        XCTAssertNil(byTarget["data.unkeyed"])
        XCTAssertNil(byTarget["data.indexed"])
        XCTAssertNil(byTarget["data.slotKeyed"])
        XCTAssertNil(byTarget["data.eagerOnly"])
        XCTAssertNil(byTarget["data.conflict"])

        let rt = LoomRuntime(document: doc)
        XCTAssertEqual(rt.keyedListSlots, discovered)
    }

    private func runOffMain(_ queue: DispatchQueue, _ body: @escaping () -> Void) {
        let done = DispatchSemaphore(value: 0)
        var onMain = true
        queue.async {
            onMain = Thread.isMainThread
            body()
            done.signal()
        }
        done.wait()
        XCTAssertFalse(onMain)
    }

    private func drainMain(after queue: DispatchQueue) {
        queue.sync {}
        awaitMain()
    }

    private func deliverSymmetric(on queue: DispatchQueue, ops: @escaping () -> Void, full: @escaping () -> Void) {
        runOffMain(queue) { ops() }
        DispatchQueue.main.async { full() }
        awaitMain()
    }

    func testGenericOffMainPropertyDirectAndAnchoredLists() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = true

        let bgQueue = DispatchQueue(label: "loom.test.offmain.direct")
        for (anchor, spacing) in [("", 0), ("", 4), ("bottom", 0)] {
            let anchorMod = anchor.isEmpty ? "" : ".anchor(.bottom)"
            let src = try Self.fixture("list-ops-off-main-anchored").replacingOccurrences(of: "__anchorMod__", with: String(describing: anchorMod)).replacingOccurrences(of: "__spacing__", with: String(describing: spacing))
            let decl = LoomLibrary(name: "testOffMain", summary: "", functions: [
                LoomFunction("items", kind: .source, summary: ""),
            ])
            let doc = try LoomCompiler.compile(src, libraries: LoomLibraries([decl]))
            XCTAssertEqual(doc.keyedListSlots.count, 1)

            var opsEmit: ((Value) -> Void)?
            var fullEmit: ((Value) -> Void)?
            let opsLibs = LoomLibraries([decl])
            opsLibs.implementSource("testOffMain.items") { _, _, update in
                opsEmit = update
                return { opsEmit = nil }
            }
            let fullLibs = LoomLibraries([decl])
            fullLibs.implementSource("testOffMain.items") { _, _, update in
                fullEmit = update
                return { fullEmit = nil }
            }

            var opsCtx = LoomUIContext(theme: .light, localize: { $0 })
            opsCtx.libraries = opsLibs
            var fullCtx = LoomUIContext(theme: .light, localize: { $0 })
            fullCtx.libraries = fullLibs
            let opsView = LoomView(document: doc, context: opsCtx, frame: NSRect(x: 0, y: 0, width: 400, height: 600), startsSources: true)
            let fullView = LoomView(document: doc, context: fullCtx, frame: NSRect(x: 0, y: 0, width: 400, height: 600), startsSources: true)
            opsView.prefetchBudget = 0
            fullView.prefetchBudget = 0
            opsView.updateNow()
            fullView.updateNow()

            var rng = SimpleRNG(state: 0xBEEF0001 ^ UInt64(spacing * 31 + anchor.count * 7))
            var nextId = 1
            func makeItem() -> Item {
                let id = nextId
                nextId += 1
                return Item(id: id, sortKey: rng.int(1000), title: "R\(id)", badge: rng.bool(40) ? "\(rng.int(30))" : "", height: Double([34, 44, 62, 84][rng.int(4)]), sticky: anchor.isEmpty && rng.bool(10))
            }
            var current = (0..<60).map { _ in makeItem() }
            let seedVal = Value.list(current.map(\.value))
            deliverSymmetric(on: bgQueue, ops: { opsEmit?(seedVal) }, full: { fullEmit?(seedVal) })
            opsView.updateNow()
            fullView.updateNow()

            for step in 0..<140 {
                if rng.bool(35), let s1 = firstScroll(in: opsView.runtime.root), let s2 = firstScroll(in: fullView.runtime.root) {
                    let dy = CGFloat(rng.int(500) - 220)
                    opsView.scroll(s1, by: dy)
                    fullView.scroll(s2, by: dy)
                    opsView.updateNow()
                    fullView.updateNow()
                }
                var next = current
                var overrideValue: Value? = nil
                let kind = rng.int(10)
                switch kind {
                case 0:
                    next.insert(makeItem(), at: rng.int(next.count + 1))
                case 1 where !next.isEmpty:
                    next.remove(at: rng.int(next.count))
                case 2 where !next.isEmpty:
                    let i = rng.int(next.count)
                    next[i].badge = rng.bool(50) ? "\(rng.int(99))" : ""
                    if rng.bool(35) { next[i].height = Double([36, 52, 90][rng.int(3)]) }
                    if anchor.isEmpty && rng.bool(25) { next[i].sticky.toggle() }
                case 3 where next.count > 2:
                    let a = rng.int(next.count)
                    let b = rng.int(next.count)
                    var moved = next.remove(at: a)
                    moved.title = "M\(step)"
                    next.insert(moved, at: b)
                case 4:
                    let k = min(4, next.count)
                    for _ in 0..<k where !next.isEmpty { next.remove(at: rng.int(next.count)) }
                    for _ in 0..<3 { next.insert(makeItem(), at: rng.int(next.count + 1)) }
                case 5:
                    break
                case 6 where next.count > 4:
                    next = (0..<max(8, next.count)).map { _ in makeItem() }
                case 7:
                    if next.isEmpty {
                        next = (0..<25).map { _ in makeItem() }
                    } else {
                        next.removeAll()
                    }
                case 8 where !next.isEmpty:
                    var vals = next.map(\.value)
                    let idx = rng.int(vals.count)
                    if case var .record(rec) = vals[idx] {
                        rec["extraShapeField"] = .int(step)
                        vals[idx] = .record(rec)
                    }
                    overrideValue = .list(vals)
                default:
                    if next.count >= 2 {
                        var vals = next.map(\.value)
                        vals[0] = vals[1]
                        overrideValue = .list(vals)
                    }
                }

                let published = overrideValue ?? .list(next.map(\.value))
                deliverSymmetric(on: bgQueue, ops: { opsEmit?(published) }, full: { fullEmit?(published) })
                if rng.bool(20), let s1 = firstScroll(in: opsView.runtime.root), let s2 = firstScroll(in: fullView.runtime.root) {
                    let dy = CGFloat(rng.int(400) - 200)
                    opsView.scroll(s1, by: dy)
                    fullView.scroll(s2, by: dy)
                }
                opsView.updateNow()
                fullView.updateNow()

                XCTAssertEqual(opsView.runtime.value(of: "items"), fullView.runtime.value(of: "items"), "anchor=\(anchor) spacing=\(spacing) step=\(step) value mismatch")
                let fe1 = try XCTUnwrap(firstForEach(in: opsView.runtime.root))
                let fe2 = try XCTUnwrap(firstForEach(in: fullView.runtime.root))
                let sc1 = try XCTUnwrap(firstScroll(in: opsView.runtime.root))
                let sc2 = try XCTUnwrap(firstScroll(in: fullView.runtime.root))
                XCTAssertEqual(fe1.rowCount, fe2.rowCount, "anchor=\(anchor) step=\(step) rowCount")
                XCTAssertEqual(fe1.totalHeight, fe2.totalHeight, accuracy: 0.5, "anchor=\(anchor) step=\(step) totalHeight")
                XCTAssertEqual(sc1.scrollOffset.y, sc2.scrollOffset.y, accuracy: 0.5, "anchor=\(anchor) step=\(step) scrollOffset")
                let expectedSticky = (published.asList ?? []).enumerated().compactMap { i, v -> Int? in
                    if case let .record(r) = v, r["sticky"] == .bool(true) { return i }
                    return nil
                }
                XCTAssertEqual(fe1.stickyRows ?? [], expectedSticky, "anchor=\(anchor) step=\(step) ops stickyRows")
                XCTAssertEqual(fe2.stickyRows ?? [], expectedSticky, "anchor=\(anchor) step=\(step) full stickyRows")
                XCTAssertEqual(fe1.sectionRows ?? [], fe2.sectionRows ?? [], "anchor=\(anchor) step=\(step) sectionRows")
                XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "anchor=\(anchor) step=\(step) tree")

                if overrideValue == nil {
                    current = next
                } else {
                    let reset = (0..<40).map { _ in makeItem() }
                    current = reset
                    let rv = Value.list(reset.map(\.value))
                    deliverSymmetric(on: bgQueue, ops: { opsEmit?(rv) }, full: { fullEmit?(rv) })
                    opsView.updateNow()
                    fullView.updateNow()
                }
            }
        }
    }

    func testGenericOffMainRecordFieldsNestedKeyAndLazyGridProperty() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = true

        let bgQueue = DispatchQueue(label: "loom.test.offmain.grid")
        let src = try Self.fixture("list-ops-off-main-grid")
        let doc = try LoomCompiler.compile(src)
        XCTAssertEqual(doc.keyedListSlots.map(\.keyPath), [["meta", "id"]])

        struct GridItem {
            let id: String
            var title: String
            var header: Bool
            var value: Value {
                .record([
                    "meta": .record(["id": .string(id)]),
                    "title": .string(title),
                    "header": .bool(header),
                ])
            }
        }

        var rng = SimpleRNG(state: 0xFACE9876)
        var nextId = 1
        func makeGridItem(header: Bool? = nil) -> GridItem {
            let id = "g\(nextId)"
            nextId += 1
            return GridItem(id: id, title: "Cell \(nextId)", header: header ?? rng.bool(15))
        }

        var headerText = "H0"
        var editing = false
        var current = (0..<45).map { i in makeGridItem(header: i % 10 == 0) }
        func pack(_ list: [Value]? = nil, extraOuter: Bool = false) -> Value {
            var dict: [String: Value] = [
                "header": .string(headerText),
                "editing": .bool(editing),
                "items": .list(list ?? current.map(\.value)),
            ]
            if extraOuter { dict["extra"] = .bool(true) }
            return .record(dict)
        }

        let opsView = try makeView(src, initial: ["data": pack()])
        let fullView = try makeView(src, initial: ["data": pack()])
        opsView.prefetchBudget = 0
        fullView.prefetchBudget = 0

        for step in 0..<120 {
            if rng.bool(35), let s1 = firstScroll(in: opsView.runtime.root), let s2 = firstScroll(in: fullView.runtime.root) {
                let dy = CGFloat(rng.int(400) - 180)
                opsView.scroll(s1, by: dy)
                fullView.scroll(s2, by: dy)
                opsView.updateNow()
                fullView.updateNow()
            }
            var extraOuter = false
            switch rng.int(8) {
            case 0:
                headerText = "H\(step)"
                editing.toggle()
            case 1:
                current.insert(makeGridItem(), at: rng.int(current.count + 1))
                if rng.bool(40) { headerText = "H\(step)" }
            case 2 where !current.isEmpty:
                current.remove(at: rng.int(current.count))
            case 3 where !current.isEmpty:
                let i = rng.int(current.count)
                current[i].title = "U\(step)"
                if rng.bool(45) { current[i].header.toggle() }
            case 4 where current.count > 2:
                let a = rng.int(current.count)
                let b = rng.int(current.count)
                current.insert(current.remove(at: a), at: b)
            case 5:
                current = (0..<30).map { i in makeGridItem(header: i % 7 == 0) }
            case 6:
                extraOuter = true
            default:
                if !current.isEmpty {
                    let i = rng.int(current.count)
                    current[i].header.toggle()
                    editing.toggle()
                }
            }
            let payload = pack(extraOuter: extraOuter)
            deliverSymmetric(on: bgQueue, ops: { opsView.publish("data", payload) }, full: { fullView.runtime.set("data", payload) })
            opsView.updateNow()
            fullView.updateNow()

            XCTAssertEqual(opsView.runtime.value(of: "data"), fullView.runtime.value(of: "data"), "grid step \(step) value")
            let fe1 = try XCTUnwrap(firstForEach(in: opsView.runtime.root))
            let fe2 = try XCTUnwrap(firstForEach(in: fullView.runtime.root))
            let sc1 = try XCTUnwrap(firstScroll(in: opsView.runtime.root))
            let sc2 = try XCTUnwrap(firstScroll(in: fullView.runtime.root))
            XCTAssertEqual(fe1.rowCount, fe2.rowCount, "grid step \(step) count")
            XCTAssertEqual(fe1.totalHeight, fe2.totalHeight, accuracy: 0.5, "grid step \(step) height")
            XCTAssertEqual(sc1.scrollOffset.y, sc2.scrollOffset.y, accuracy: 0.5, "grid step \(step) offset")
            XCTAssertEqual(fe1.sectionRows ?? [], fe2.sectionRows ?? [], "grid step \(step) sections")
            XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "grid step \(step) tree")
        }
    }

    func testGenericOffMainCompoundKeyInterleavedMainAndDisabledToggle() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = true

        let bgQueue = DispatchQueue(label: "loom.test.offmain.interleaved")
        let src = """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.kind + ":" + row.id {
                    Text(row.title).frame(height: 40).fillWidth().id(row.kind + ":" + row.id)
                }
            }
        }.fillHeight()
        """
        func makeRec(_ kind: String, _ id: Int, _ title: String) -> Value {
            .record(["kind": .string(kind), "id": .string("\(id)"), "title": .string(title)])
        }
        let initial = (0..<20).map { makeRec($0 % 2 == 0 ? "a" : "b", $0, "T\($0)") }
        let opsView = try makeView(src, initial: ["rows": .list(initial)])
        let fullView = try makeView(src, initial: ["rows": .list(initial)])
        opsView.prefetchBudget = 0
        fullView.prefetchBudget = 0

        XCTAssertEqual(opsView.runtime.keyedListSlots.count, 1)
        XCTAssertNil(opsView.runtime.keyedListSlots[0].keyPath)

        var step1 = initial
        step1[2] = makeRec("a", 2, "Edited2")
        var step2 = step1
        step2.insert(makeRec("c", 99, "Inserted"), at: 1)
        var step3 = step2
        step3.remove(at: 5)

        runOffMain(bgQueue) {
            opsView.publish("rows", .list(step1))
            opsView.publish("rows", .list(step2))
        }
        let mainOverride = [makeRec("m", 1, "Main1"), makeRec("m", 2, "Main2")]
        opsView.runtime.set("rows", .list(mainOverride))
        fullView.runtime.set("rows", .list(mainOverride))
        opsView.updateNow()
        fullView.updateNow()
        deliverSymmetric(on: bgQueue, ops: { opsView.publish("rows", .list(step3)) }, full: { fullView.runtime.set("rows", .list(step3)) })
        opsView.updateNow()
        fullView.updateNow()

        XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"))
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))

        LoomListOps.enabled = false
        var step4 = step3
        step4[0] = makeRec("a", 0, "DisabledOpsEdit")
        deliverSymmetric(on: bgQueue, ops: { opsView.publish("rows", .list(step4)) }, full: { fullView.runtime.set("rows", .list(step4)) })
        opsView.updateNow()
        fullView.updateNow()
        XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"))
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))

        LoomListOps.enabled = true
        var step5 = step4
        step5[1] = makeRec("c", 99, "ReEnabledOpsEdit")
        deliverSymmetric(on: bgQueue, ops: { opsView.publish("rows", .list(step5)) }, full: { fullView.runtime.set("rows", .list(step5)) })
        opsView.updateNow()
        fullView.updateNow()
        XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"))
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))
    }

    func testRemovedStashReinsertSyncsIndex() throws {
        let src = """
        state rows = []
        state tapped = -1
        ScrollView {
            List(spacing: 0) {
                for row, i in rows key row.id {
                    Text(row.title + "#" + str(i)).frame(height: 40).fillWidth().id(row.id).onTap { tapped = i }
                }
            }
        }.fillHeight()
        """
        func rec(_ id: String, _ title: String) -> Value {
            .record(["id": .string(id), "title": .string(title)])
        }
        let initial = [rec("a", "A"), rec("b", "B"), rec("c", "C")]
        let opsView = try makeView(src, initial: ["rows": .list(initial)])
        let fullView = try makeView(src, initial: ["rows": .list(initial)])
        opsView.prefetchBudget = 0
        fullView.prefetchBudget = 0

        let next = [rec("c", "C2"), rec("a", "A"), rec("b", "B")]
        XCTAssertTrue(opsView.runtime.applyListOps("rows", [
            .remove(key: .string("c"), at: 2),
            .insert(at: 0, record: rec("c", "C2")),
        ]))
        fullView.runtime.set("rows", .list(next))
        opsView.updateNow()
        fullView.updateNow()

        XCTAssertEqual(opsView.element(id: "c")?.style.text, "C2#0")
        XCTAssertEqual(opsView.element(id: "a")?.style.text, "A#1")
        XCTAssertEqual(opsView.element(id: "b")?.style.text, "B#2")
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))
        let cEl = try XCTUnwrap(opsView.element(id: "c"))
        opsView.runtime.perform(action: try XCTUnwrap(cEl.style.onTap), on: cEl)
        XCTAssertEqual(opsView.runtime.value(of: "tapped"), .int(0))
    }

    func testGenericOffMain5000RowSinglePatchMainWork() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = true

        let bgQueue = DispatchQueue(label: "loom.test.offmain.5000")
        let src = """
        state data = ["ready": false, "items": []]
        ScrollView {
            List(spacing: 0) {
                for row in data.items key row.id {
                    HStack(spacing: 4) {
                        Text(row.title)
                        Text(row.badge)
                    }.frame(height: 50).fillWidth().id(row.id)
                }
            }
        }.fillHeight()
        """
        let view = try loomView(src, width: 400, height: 600)
        view.prefetchBudget = 0
        view.updateNow()

        var rows: [Value] = (0..<5000).map { i in
            .record(["id": .string("r\(i)"), "title": .string("Row \(i)"), "badge": .string("")])
        }
        let initial = Value.record(["ready": .bool(true), "items": .list(rows)])
        runOffMain(bgQueue) { view.publish("data", initial) }
        drainMain(after: bgQueue)
        view.updateNow()

        rows[1] = .record(["id": .string("r1"), "title": .string("Row 1"), "badge": .string("99")])
        let updated = Value.record(["ready": .bool(true), "items": .list(rows)])
        let evalsBefore = view.runtime.stats.evaluations
        runOffMain(bgQueue) { view.publish("data", updated) }
        drainMain(after: bgQueue)
        view.updateNow()
        let evalsDelta = view.runtime.stats.evaluations - evalsBefore

        XCTAssertLessThanOrEqual(evalsDelta, 6)
        XCTAssertEqual(view.runtime.value(of: "data"), updated)
        let row1 = try XCTUnwrap(view.element(id: "r1"))
        let texts = row1.children.map(\.style.text)
        XCTAssertEqual(texts, ["Row 1", "99"])
    }

    func testOffMainPublishQueuedAcrossRuntimeReplacementReachesNewRuntime() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = true
        let src = """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id {
                    Text(row.title).frame(height: 30).fillWidth().id(row.id)
                }
            }
        }.fillHeight()
        """
        func rows(_ tag: String) -> Value {
            .list((0..<40).map { .record(["id": .string("r\($0)"), "title": .string("\(tag)\($0)")]) })
        }
        let view = try makeView(src, initial: [:])
        let bgQueue = DispatchQueue(label: "loom.listops.replacement")
        runOffMain(bgQueue) { view.publish("rows", rows("a")) }
        drainMain(after: bgQueue)
        XCTAssertEqual(view.runtime.value(of: "rows"), rows("a"))

        let retired = view.runtime
        runOffMain(bgQueue) { view.publish("rows", rows("b")) }
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("state extra = 0\n" + src))
        XCTAssertFalse(retired === view.runtime)
        drainMain(after: bgQueue)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "rows"), rows("b"))
        XCTAssertEqual(view.element(id: "r3")?.style.text, "b3")

        runOffMain(bgQueue) { view.publish("rows", rows("c")) }
        drainMain(after: bgQueue)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "rows"), rows("c"))
    }

    func testOffMainSourceValueQueuedBeforeCancelIsDropped() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = true
        let src = """
        import testCancel
        state items = [] from testCancel.items()
        ScrollView {
            List(spacing: 0) {
                for row in items key row.id {
                    Text(row.title).frame(height: 30).fillWidth().id(row.id)
                }
            }
        }.fillHeight()
        """
        let decl = LoomLibrary(name: "testCancel", summary: "", functions: [LoomFunction("items", kind: .source, summary: "")])
        let doc = try LoomCompiler.compile(src, libraries: LoomLibraries([decl]))
        var emit: ((Value) -> Void)?
        let libraries = LoomLibraries([decl])
        libraries.implementSource("testCancel.items") { _, _, update in
            emit = update
            return { emit = nil }
        }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let view = LoomView(document: doc, context: context, frame: NSRect(x: 0, y: 0, width: 400, height: 600), startsSources: true)
        view.updateNow()
        func rows(_ tag: String) -> Value {
            .list((0..<30).map { .record(["id": .string("r\($0)"), "title": .string("\(tag)\($0)")]) })
        }
        let bgQueue = DispatchQueue(label: "loom.listops.cancel")
        let live = try XCTUnwrap(emit)
        runOffMain(bgQueue) { live(rows("a")) }
        drainMain(after: bgQueue)
        XCTAssertEqual(view.runtime.value(of: "items"), rows("a"))

        runOffMain(bgQueue) { live(rows("b")) }
        view.runtime.stopSources()
        drainMain(after: bgQueue)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "items"), rows("a"))
        XCTAssertEqual(view.element(id: "r3")?.style.text, "a3")
    }
}
