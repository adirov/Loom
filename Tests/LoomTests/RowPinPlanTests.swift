import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class RowPinPlanTests: XCTestCase {
    private func rows(_ heights: [CGFloat], origin: CGFloat = 0, keys: [Int]? = nil) -> LoomPinRows {
        var offsets: [CGFloat] = [], y: CGFloat = 0
        for height in heights {
            offsets.append(y)
            y += height
        }
        let keys = keys ?? Array(heights.indices)
        let indices = Dictionary(uniqueKeysWithValues: keys.enumerated().map { (Value.int($1), $0) })
        return LoomPinRows(offsets: offsets, heights: heights, origin: origin, indices: indices)
    }

    private func spec(_ fields: [String: Value]) throws -> LoomRowPinSpec {
        try XCTUnwrap(LoomRowPinSpec(.record(LoomRecord(fields))))
    }

    private func scrollView(_ scroll: Element, _ offset: CGFloat, content: CGFloat, list: LoomPinRows) -> LoomRowPinScrollView {
        scroll.scrollOffset.y = offset
        scroll.contentSize = CGSize(width: 200, height: content)
        return LoomRowPinScrollView(scroll: scroll, rows: list)
    }

    func testPlacementAlongAPathKeepsBothHostFormulas() throws {
        let pin = try spec(["from": .int(1), "to": .int(2), "line": .double(0.3)])
        let plan = LoomRowPinPlan([(pin, 10)], rows: rows([20.3, 20, 100, 45, 45]), viewport: 80)
        let item = try XCTUnwrap(plan.items[0])
        let glides: [[CGFloat]] = [[], [0], [0, 30], [12, -8, 0], [400]]
        for offset in [CGFloat(-20), 0, 8, 30.3, 70, 150] {
            let base = plan.placement(item, at: offset, scale: 2, glide: [])
            for glide in glides {
                let old = plan.placement(item, at: offset, scale: 2, glide: glide)
                let along = plan.placement(item, at: offset, scale: 2, heldAlong: [offset] + glide.map { offset + $0 }, awayAt: offset)
                XCTAssertEqual(along.top, old.top)
                XCTAssertEqual(along.shift, old.shift)
                XCTAssertEqual(along.leader, old.leader)
                XCTAssertEqual(along.heldAway, old.heldAway)
            }
            for way in [[], [offset], [offset, offset + 20, offset + 80]] as [[CGFloat]] {
                let end = way.last ?? offset
                let old = way.isEmpty ? base : plan.placement(item, at: end, scale: 2, glide: way.map { $0 - end })
                let along = plan.placement(item, at: offset, scale: 2, heldAlong: way.isEmpty ? [offset] : way, awayAt: end)
                XCTAssertEqual(along.top, base.top)
                XCTAssertEqual(along.shift, base.shift)
                XCTAssertEqual(along.leader, base.leader)
                XCTAssertEqual(along.heldAway, old.heldAway)
            }
        }
        XCTAssertEqual(plan.placement(item, at: 0, scale: 2, heldAlong: [0, 70], awayAt: 0).heldAway, false)
        XCTAssertEqual(plan.placement(item, at: 0, scale: 2, heldAlong: [0, 70], awayAt: 70).heldAway, true)
        XCTAssertNil(plan.placement(item, at: 0, scale: 2, heldAlong: [0], awayAt: 0).heldAway)
        let base = plan.placement(item, at: 0, scale: 2, glide: [])
        XCTAssertEqual(plan.shift(base, origin: 100, own: 7, rowTop: 3), base.shift + 90)
    }

    func testHeldChangesAreSortedRemovedFirstAndRememberedWithoutAHandler() throws {
        var state = LoomRowPinHeldState()
        XCTAssertEqual(state.update(["b": false, "a": true]).map { "\($0.id) \($0.held) \($0.away)" }, ["a true true", "b true false"])
        XCTAssertEqual(state.update(["b": false, "a": true]), [])
        XCTAssertEqual(state.update(["a": false]).map { "\($0.id) \($0.held) \($0.away)" }, ["b false false", "a true false"])
        let document = try LoomCompiler.compile("""
        state log = []
        on rowPinHeld(id, held, away) { log = log + ["\\(id) \\(held) \\(away)"] }
        Rect()
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        var reported = LoomRowPinHeldState()
        XCTAssertTrue(LoomRowPinHeldState.report(reported.update(["z": false, "a": true]), to: runtime))
        XCTAssertEqual(runtime.value(of: "log")?.asList?.compactMap(\.asString), ["a true true", "z true false"])
        XCTAssertTrue(LoomRowPinHeldState.report(reported.update(["a": false]), to: runtime))
        XCTAssertEqual(runtime.value(of: "log")?.asList?.compactMap(\.asString), ["a true true", "z true false", "z false false", "a true false"])
        XCTAssertFalse(LoomRowPinHeldState.report(reported.update(["a": false]), to: runtime))
        let plain = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("Rect()"), trust: .app))
        var silent = LoomRowPinHeldState()
        XCTAssertFalse(LoomRowPinHeldState.report(silent.update(["a": true]), to: plain))
        XCTAssertEqual(silent.update(["a": true]), [])
        XCTAssertEqual(silent.update([:]).map(\.id), ["a"])
    }

    func testScrollStateCountsOnlyReaderMovementAndRestsOnce() throws {
        let scroll = Element(node: 0, kind: .scroll, scope: .empty)
        scroll.frame = CGRect(x: 0, y: 0, width: 200, height: 300)
        let base = rows([CGFloat](repeating: 50, count: 40))
        let prepended = rows([CGFloat](repeating: 50, count: 41), keys: [-1] + Array(0 ..< 40))
        var moving = LoomRowPinScrollState()
        XCTAssertNil(moving.moved(to: scrollView(scroll, 0, content: 2000, list: base), handler: true))
        XCTAssertEqual(moving.moved(to: scrollView(scroll, 50, content: 2000, list: base), handler: true)?.starts, true)
        XCTAssertEqual(moving.moved(to: scrollView(scroll, 90, content: 2000, list: base), handler: true)?.starts, false)
        XCTAssertTrue(moving.moving)
        XCTAssertTrue(moving.rested())
        XCTAssertFalse(moving.moving)
        XCTAssertFalse(moving.rested())
        var still = LoomRowPinScrollState()
        XCTAssertNil(still.moved(to: scrollView(scroll, 0, content: 2000, list: base), handler: true))
        XCTAssertNil(still.moved(to: scrollView(scroll, 0, content: 2500, list: base), handler: true))
        XCTAssertNil(still.moved(to: scrollView(scroll, 0, content: 2500, list: prepended), handler: true))
        var sameDistance = LoomRowPinScrollState()
        XCTAssertNil(sameDistance.moved(to: scrollView(scroll, 0, content: 2000, list: base), handler: true))
        XCTAssertNil(sameDistance.moved(to: scrollView(scroll, 50, content: 2050, list: base), handler: true))
        var kept = LoomRowPinScrollState()
        XCTAssertNil(kept.moved(to: scrollView(scroll, 0, content: 2050, list: base), handler: true))
        XCTAssertNil(kept.moved(to: scrollView(scroll, 50, content: 2050, list: prepended), handler: true))
        XCTAssertEqual(kept.moved(to: scrollView(scroll, 80, content: 2050, list: base), handler: true)?.starts, true)
        var silent = LoomRowPinScrollState()
        XCTAssertNil(silent.moved(to: scrollView(scroll, 0, content: 2000, list: base), handler: true))
        XCTAssertNil(silent.moved(to: scrollView(scroll, 100, content: 2000, list: base), handler: false))
        XCTAssertFalse(silent.moving)
        XCTAssertNil(silent.moved(to: scrollView(scroll, 100, content: 2000, list: base), handler: true))
        XCTAssertEqual(silent.moved(to: scrollView(scroll, 150, content: 2000, list: base), handler: true)?.starts, true)
        silent.reset()
        XCTAssertTrue(silent.moving)
        XCTAssertNil(silent.moved(to: scrollView(scroll, 200, content: 2000, list: base), handler: true))
    }

    func testCollectFindsTheRootAndPinsBelowTransparentParents() throws {
        let root = Element(node: 0, kind: .zstack, scope: .empty)
        root.frame = CGRect(x: 0, y: 10, width: 200, height: 300)
        root.updateStyle { $0.rowPin = .record(LoomRecord(["from": .int(0), "id": .string("root")])) }
        let group = Element(node: 1, kind: .group, scope: .empty)
        group.frame = CGRect(x: 0, y: 40, width: 200, height: 300)
        group.parent = root
        let stack = Element(node: 2, kind: .vstack, scope: .empty)
        stack.frame = CGRect(x: 0, y: 20, width: 200, height: 300)
        stack.parent = group
        let pin = Element(node: 3, kind: .rect, scope: .empty)
        pin.frame = CGRect(x: 0, y: 5, width: 30, height: 20)
        pin.parent = stack
        pin.updateStyle { $0.rowPin = .record(LoomRecord(["from": .int(1), "to": .int(2), "id": .string("pin")])) }
        let plain = Element(node: 4, kind: .rect, scope: .empty)
        plain.parent = stack
        stack.children = [pin, plain]
        group.children = [stack]
        root.children = [group]
        var entries: [LoomRowPinEntry] = [(element: pin, spec: try spec(["from": .int(9)]), top: 99)]
        LoomRowPinPlan.collect(in: root, into: &entries)
        XCTAssertEqual(entries.map { $0.spec.id }, ["root", "pin"])
        XCTAssertEqual(entries.map { $0.top }, [0, 30])
        XCTAssertTrue(entries[0].element === root)
        XCTAssertTrue(entries[1].element === pin)
    }

    func testRowCacheFindsListRowsKeysAndFollowsKeyChanges() throws {
        let document = try LoomCompiler.compile("""
        state rows = range(20)
        state salt = 0
        ScrollView { List(spacing: 0) { for row in rows key row + salt { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
        """)
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), trust: .app, visibleRowsOnly: true)
        let size = CGSize(width: 200, height: 300)
        let root = session.layout(in: size)
        let scroll = try XCTUnwrap(root.firstScrollDescendant)
        var cache = LoomRowPinRowCache()
        XCTAssertNil(cache.rows(of: Element(node: 0, kind: .scroll, scope: .empty), in: session.runtime))
        let first = try XCTUnwrap(cache.rows(of: scroll, in: session.runtime))
        XCTAssertEqual(first.offsets.count, 20)
        XCTAssertEqual(first.heights, Array(repeating: CGFloat(50), count: 20))
        XCTAssertEqual(first.index(of: .int(7)), 7)
        XCTAssertEqual(first.offsets[7], 350)
        let items = (0 ..< 20).map { Value.int($0) }
        session.runtime.set("rows", .list([items[7]] + items.enumerated().filter { $0.offset != 7 }.map(\.element)))
        _ = session.layout(in: size)
        let swapped = try XCTUnwrap(cache.rows(of: scroll, in: session.runtime))
        XCTAssertEqual(swapped.index(of: .int(7)), 0)
        XCTAssertEqual(swapped.index(of: .int(0)), 1)
        XCTAssertEqual(swapped.offsets[0], 0)
        session.runtime.set("salt", .int(10))
        _ = session.layout(in: size)
        cache.reset()
        let salted = try XCTUnwrap(cache.rows(of: scroll, in: session.runtime))
        XCTAssertNil(salted.index(of: .int(0)))
        XCTAssertEqual(salted.index(of: .int(17)), 0)
        XCTAssertEqual(salted.index(of: .int(10)), 1)
        cache.reset()
        let kept = try XCTUnwrap(cache.rows(of: scroll, in: session.runtime))
        XCTAssertEqual(kept.index(of: .int(17)), 0)
        XCTAssertEqual(kept.index(of: .int(16)), 7)
        XCTAssertEqual(kept.offsets[7], 350)
    }

    func testRowPinTopSkipsTransparentParentsAndFirstScrollHonoursFits() throws {
        let root = Element(node: 0, kind: .zstack, scope: .empty)
        root.frame = CGRect(x: 0, y: 10, width: 100, height: 100)
        let stack = Element(node: 1, kind: .vstack, scope: .empty)
        stack.frame = CGRect(x: 0, y: 20, width: 100, height: 80)
        stack.parent = root
        let group = Element(node: 2, kind: .group, scope: .empty)
        group.frame = CGRect(x: 0, y: 33, width: 100, height: 80)
        group.parent = stack
        let conditional = Element(node: 3, kind: .conditional, scope: .empty)
        conditional.frame = CGRect(x: 0, y: 44, width: 100, height: 80)
        conditional.parent = group
        let leaf = Element(node: 4, kind: .rect, scope: .empty)
        leaf.frame = CGRect(x: 0, y: 7, width: 100, height: 10)
        leaf.parent = conditional
        XCTAssertEqual(leaf.rowPinTop, 30)
        let fits = Element(node: 5, kind: .fits, scope: .empty)
        let rect = Element(node: 6, kind: .rect, scope: .empty)
        let scroll = Element(node: 7, kind: .scroll, scope: .empty)
        rect.parent = fits
        scroll.parent = fits
        fits.children = [rect, scroll]
        fits.fitsChoice = 0
        XCTAssertNil(fits.firstScrollDescendant)
        fits.fitsChoice = 1
        XCTAssertTrue(fits.firstScrollDescendant === scroll)
    }

    func testReleaseFallsBackToOldRowsWhenThePinWasNotPlaced() throws {
        let pin = try spec(["from": .int(1), "to": .int(2)])
        let oldRows = rows([20, 30, 50])
        let plan = LoomRowPinPlan([(pin, 10)], rows: rows([20, 30, 60]), viewport: 100)
        let item = try XCTUnwrap(plan.items[0])
        let end = item.pin.placed(at: 30)
        let fromRows = try XCTUnwrap(end.release(from: nil, rows: oldRows, spec: pin, height: 10, viewport: 100, offset: 0, previousTop: nil, to: 0))
        let start = try XCTUnwrap(pin.pin(in: oldRows, height: 10, viewport: 100)?.placed(at: 0))
        let expected = try XCTUnwrap(end.release(from: start, previousTop: nil, to: 0))
        XCTAssertEqual(fromRows.progress, expected.progress)
        XCTAssertEqual(fromRows.values, expected.values)
        let known = LoomSpanPin(start: 50, end: 150, height: 10, line: 0)
        let fromKnown = try XCTUnwrap(end.release(from: known, rows: oldRows, spec: pin, height: 10, viewport: 100, offset: 0, previousTop: 12, to: 0))
        let expectedKnown = try XCTUnwrap(end.release(from: known, previousTop: 12, to: 0))
        XCTAssertEqual(fromKnown.progress, expectedKnown.progress)
        XCTAssertEqual(fromKnown.values, expectedKnown.values)
        XCTAssertNil(end.release(from: nil, rows: nil, spec: pin, height: 10, viewport: 100, offset: 0, previousTop: nil, to: 0))
    }

    func testRowPinStatePrunesRemovedPinsResetsScrollAndControlsHopsAndRelease() throws {
        let state = LoomRowPinState()
        let scroll = Element(node: 0, kind: .scroll, scope: .empty)
        scroll.frame = CGRect(x: 0, y: 0, width: 200, height: 300)
        scroll.contentSize = CGSize(width: 200, height: 2000)
        let list = rows([CGFloat](repeating: 50, count: 40))

        let root = Element(node: 1, kind: .zstack, scope: .empty)
        let leader0 = Element(node: 2, kind: .rect, scope: .empty)
        leader0.frame = CGRect(x: 0, y: 0, width: 200, height: 20)
        leader0.updateStyle { $0.rowPin = .record(LoomRecord(["id": .string("d0"), "from": .int(0), "to": .int(9), "line": .int(8)])) }
        let leader1 = Element(node: 3, kind: .rect, scope: .empty)
        leader1.frame = CGRect(x: 0, y: 0, width: 200, height: 20)
        leader1.updateStyle { $0.rowPin = .record(LoomRecord(["id": .string("d1"), "from": .int(10), "to": .int(19), "line": .int(8)])) }
        let topic = Element(node: 4, kind: .rect, scope: .empty)
        topic.frame = CGRect(x: 0, y: 0, width: 200, height: 20)
        topic.updateStyle { $0.rowPin = .record(LoomRecord(["id": .string("topic"), "from": .int(2), "until": .null, "line": .int(8), "level": .int(1)])) }
        for child in [leader0, leader1, topic] {
            child.parent = root
            root.children.append(child)
        }

        state.collect(in: root)
        scroll.scrollOffset.y = 440
        _ = state.place(scroll: scroll, rows: list, scale: 1, heldAlong: [440], awayAt: 440, allowHop: true)
        XCTAssertEqual(state.shift(for: topic, following: true), 28)
        XCTAssertNil(state.shift(for: topic, following: false))

        scroll.scrollOffset.y = 460
        var hops: [CGFloat] = []
        _ = state.place(scroll: scroll, rows: list, scale: 1, heldAlong: [460], awayAt: 460, allowHop: true) { _, step in
            if step.element === topic, let hop = step.hop { hops.append(hop) }
        }
        XCTAssertEqual(hops, [-32])

        scroll.scrollOffset.y = 440
        hops = []
        _ = state.place(scroll: scroll, rows: list, scale: 1, heldAlong: [440], awayAt: 440, allowHop: false) { _, step in
            if step.element === topic, let hop = step.hop { hops.append(hop) }
        }
        XCTAssertEqual(hops, [])

        state.hold(list: LoomRowPinList(scroll: scroll, rows: list))
        scroll.scrollOffset.y = 460
        _ = state.place(scroll: scroll, rows: list, scale: 1, heldAlong: [460], awayAt: 460, allowHop: true) { _, step in
            if step.element === topic, let hop = step.hop { hops.append(hop) }
        }
        XCTAssertEqual(hops, [])
        let released = state.release(duration: 1, canAnimate: true)
        XCTAssertTrue(released.contains { $0.element === topic && $0.values == [-32, 0] })
        XCTAssertNil(state.before)

        state.hold(list: LoomRowPinList(scroll: scroll, rows: list))
        XCTAssertEqual(state.release(duration: 1, canAnimate: false).count, 0)
        XCTAssertNil(state.before)

        topic.updateStyle { $0.rowPin = .null }
        state.collect(in: root)
        XCTAssertNil(state.placed[ObjectIdentifier(topic)])

        _ = state.scrollState.moved(to: LoomRowPinScrollView(scroll: scroll, rows: list), handler: true)
        state.resetSource()
        XCTAssertTrue(state.placed.isEmpty)
        scroll.scrollOffset.y = 500
        XCTAssertNil(state.scrollState.moved(to: LoomRowPinScrollView(scroll: scroll, rows: list), handler: true))
    }
}
