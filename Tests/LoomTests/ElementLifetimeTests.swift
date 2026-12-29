import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ElementLifetimeTests: XCTestCase {
    private func lazyList(_ rows: Int = 1000) throws -> (LoomRustSession, Element) {
        let rt = try loomRuntime("""
        state rows = \(rows)
        state selected = -1
        ScrollView { List { for i in range(rows) { HStack { Text("Row \\(i)"); if selected == i { Text("✓") } }.padding(8) } } }
        """)
        var fe: Element!
        rt.root.forEachDescendant { if $0.isLazy { fe = $0 } }
        return (rt, fe)
    }

    private func checkParents(_ e: Element) {
        for c in e.children {
            XCTAssertTrue(c.parent === e)
            checkParents(c)
        }
    }

    func testUnrealizedRowHeldElsewhereLosesItsParent() throws {
        var (rt, fe) = try lazyList()
        for i in 0..<20 { rt.realize(fe, row: i) }
        _ = rt.flush()
        let row = try XCTUnwrap(fe.lazyRows?[3] ?? nil)
        let leaf = try XCTUnwrap(row.children.first?.children.first)
        XCTAssertTrue(row.parent === fe)
        rt.unrealize(fe, row: 3)
        let r = rt.flush()
        XCTAssertTrue(r.removed.contains { $0 === row })
        XCTAssertNil(row.parent)
        XCTAssertTrue(leaf.parent?.parent === row)
        checkParents(rt.root)
        rt = LoomRustSession(document: rt.document)
        fe = rt.root
        XCTAssertNil(row.parent)
        XCTAssertTrue(leaf.parent?.parent === row)
    }

    func testDescendantsOutliveTheirTree() throws {
        var held: [Element] = []
        do {
            let (rt, fe) = try lazyList()
            for i in 0..<30 { rt.realize(fe, row: i) }
            _ = rt.flush()
            let engine = LoomHostLayout(measurer: FixedMeasurer())
            engine.placePage(rt, in: CGSize(width: 300, height: 600))
            rt.root.forEachDescendant { if held.count < 400 { held.append($0) } }
        }
        for e in held {
            var depth = 0
            var p = e.parent
            while let x = p { depth += 1; p = x.parent }
            XCTAssertLessThan(depth, 16)
        }
        XCTAssertTrue(held.contains { $0.parent == nil })
        let lone = held.filter { $0.children.isEmpty }
        held = lone
        for e in held { XCTAssertNil(e.parent, "every ancestor of a held leaf was freed") }
    }

    func testFreeingRowsMidScroll() throws {
        let (rt, fe) = try lazyList(5000)
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        var kept: [Element] = []
        var top = 0
        for i in 0..<40 { rt.realize(fe, row: i) }
        for step in 0..<600 {
            if step % 7 == 0, let r = fe.lazyRows?[top] ?? nil, let child = r.children.first { kept.append(child) }
            rt.unrealize(fe, row: top)
            rt.realize(fe, row: top + 40)
            top += 1
            if step % 50 == 0 { rt.set("selected", .int(top + 5)) }
            let r = rt.flush()
            if r.needsLayout { engine.placePage(rt, in: CGSize(width: 300, height: 600), realizedRowsOnly: true) }
            for e in r.changed { e.dirty = [] }
            if step % 13 == 0 { kept.removeFirst(min(3, kept.count)) }
        }
        checkParents(rt.root)
        for e in kept {
            XCTAssertNil(e.parent, "the unrealised row that held it was freed")
            checkParents(e)
        }
        XCTAssertEqual(fe.children.count, 40)
    }

    func testReorderedLazyRowsRealizeTheirDisplayItems() throws {
        let (rt, fe) = try lazyList(100)
        XCTAssertEqual(fe.rowCount, 100)
        XCTAssertTrue(rt.moveRow(fe, from: 0, to: 5))
        XCTAssertTrue(rt.moveRow(fe, from: 99, to: 0))
        for i in [0, 1, 4, 5, 6, 99] { rt.realize(fe, row: i) }
        _ = rt.flush()
        func item(_ i: Int) -> Value? { (fe.lazyRows?[i] ?? nil)?.locals.dropLast().last }
        XCTAssertEqual(item(0), .int(99))
        XCTAssertEqual(item(1), .int(1))
        XCTAssertEqual(item(5), .int(5))
        XCTAssertEqual(item(6), .int(0))
        XCTAssertEqual(item(99), .int(98))
        rt.unrealize(fe, row: 5)
        rt.unrealize(fe, row: 0)
        XCTAssertEqual(fe.children.count, 4)
        XCTAssertFalse(rt.moveRow(fe, from: 0, to: 100))
    }

    func testBranchSwitchAndKeyedEditsDetachHeldElements() throws {
        let doc = try LoomCompiler.compile("""
        state on = true
        state items = [1, 2, 3, 4, 5]
        VStack {
            if on { VStack { Text("A"); Text("B") } } else { Text("C") }
            for it in items key it { HStack { Text("\\(it)") } }
        }
        """)
        let rt = LoomRustSession(document: doc, lazy: false)
        var branch: Element?
        var rows: [Element] = []
        rt.root.forEachDescendant { e in
            if e.kind == .vstack, e.parent?.kind == .conditional { branch = e }
            if e.kind == .hstack { rows.append(e) }
        }
        let a = try XCTUnwrap(branch?.children.first)
        XCTAssertEqual(rows.count, 5)
        rt.set("on", .bool(false))
        rt.set("items", .list([.int(1), .int(3), .int(5), .int(6)]))
        XCTAssertFalse(rt.flush().removed.isEmpty)
        XCTAssertNil(branch?.parent)
        XCTAssertTrue(a.parent === branch)
        branch = nil
        XCTAssertNil(a.parent)
        let removedRows = rows.filter { row in !row.ancestorChain.contains { $0 === rt.root } }
        XCTAssertEqual(removedRows.count, 2)
        for row in removedRows { XCTAssertNil(row.parent, "the removed row group that held it was freed") }
        checkParents(rt.root)
    }
}

private extension Element {
    var ancestorChain: [Element] {
        var out: [Element] = []
        var p = parent
        while let x = p { out.append(x); p = x.parent }
        return out
    }
}
