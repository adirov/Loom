import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RenderCullingTests: XCTestCase {
    private var session: LoomLayoutSession!

    private func load(_ source: String) throws {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        for rows in session.runtime.lazyForEaches { for index in 0..<rows.rowCount { session.runtime.realize(rows, row: index) } }
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 400), realizedRowsOnly: true)
    }

    private func view(_ id: String) throws -> Element {
        let root = try XCTUnwrap(session.runtime.root)
        return try XCTUnwrap(root.style.id == id ? root : root.descendant(id: id), id)
    }

    private func bare(_ kind: NodeKind, _ children: [Element] = []) -> Element {
        let e = Element(node: 0, kind: kind)
        e.children = children
        for child in children { child.parent = e }
        return e
    }

    func testAControlThatAppearsInsideALayoutBoundaryIsSeenFromAbove() throws {
        try load("""
        state on = false
        VStack {
            HStack {
                VStack { if on { Toggle(value: false) } else { Rect().frame(width: 20, height: 20) } }.frame(width: 60, height: 40).id("box")
            }.id("row")
        }
        """)
        let row = try view("row"), views = LoomPlainViews(hosting: [.toggle])
        for on in [false, true, false] {
            session.runtime.set("on", .bool(on))
            _ = session.runtime.flush()
            var toggles = 0
            session.runtime.root.forEachDescendant { if $0.kind == .toggle { toggles += 1 } }
            XCTAssertEqual(toggles, on ? 1 : 0)
            XCTAssertEqual(views.isPlain(row), !on)
            XCTAssertEqual(Flattener.hasFlatKinds(row), !on)
            session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 400), realizedRowsOnly: true)
        }
    }

    func testViewsThatHoldOthersOrANativeControlAreNotPlain() {
        func special(_ views: LoomPlainViews) -> Set<NodeKind> { Set(NodeKind.allCases.filter { !views.isPlain(bare(.vstack, [bare(.rect), bare($0)])) }) }
        let fixed: Set<NodeKind> = [.textField, .scroll, .hscroll, .list, .hlist, .particles]
        var views = LoomPlainViews(hosting: [])
        XCTAssertEqual(special(views), fixed)
        views.host([.toggle, .keyEntry])
        XCTAssertEqual(special(views), fixed.union([.toggle, .keyEntry]))
        for kind in NodeKind.allCases { XCTAssertEqual(NodeKind.allCases.filter(LoomPlainViews(hosting: [kind]).hosts), [kind]) }
        let moved = bare(.rect)
        moved.storedStyle.rotation = 3
        XCTAssertFalse(views.isPlain(bare(.vstack, [bare(.hstack, [moved])])))
    }

    func testALargeTreeIsNotSearchedToItsEnd() {
        let views = LoomPlainViews(hosting: [])
        XCTAssertTrue(views.isPlain(bare(.vstack, (0..<63).map { _ in bare(.rect) })))
        XCTAssertFalse(views.isPlain(bare(.vstack, (0..<64).map { _ in bare(.rect) })))
        XCTAssertTrue(views.isPlain(bare(.vstack, [bare(.hstack, (0..<61).map { _ in bare(.rect) }), bare(.rect)])))
        XCTAssertFalse(views.isPlain(bare(.vstack, [bare(.hstack, (0..<62).map { _ in bare(.rect) }), bare(.rect)])))
    }

    func testAnAnswerIsKeptUntilTheViewOrTheNativeControlsChange() {
        var views = LoomPlainViews(hosting: [])
        let toggle = bare(.toggle), row = bare(.vstack, [toggle])
        XCTAssertTrue(views.isPlain(row))
        toggle.storedStyle.offsetY = 9
        XCTAssertTrue(views.isPlain(row), "answered from memory")
        row.cullPlain = 0
        XCTAssertFalse(views.isPlain(row))
        toggle.storedStyle.offsetY = 0
        XCTAssertFalse(views.isPlain(row), "answered from memory")
        views.host([])
        XCTAssertTrue(views.isPlain(row))
        views.host([.toggle])
        XCTAssertFalse(views.isPlain(row))
        for _ in 0..<(1 << 12) - 3 { views.host([]) }
        XCTAssertTrue(views.isPlain(row))
        XCTAssertEqual(row.cullPlain, 0x2001)
        row.flatKinds = 2
        XCTAssertEqual(row.cullPlain, 0x2001)
        XCTAssertEqual(row.flatKinds, 2)
        toggle.storedStyle.offsetY = 9
        XCTAssertTrue(views.isPlain(row), "the last answer that fits is remembered too")
        views.host([])
        XCTAssertFalse(views.isPlain(row))
        XCTAssertEqual(row.cullPlain, 2)
        XCTAssertEqual(row.flatKinds, 2)
        row.cullPlain = 0
        XCTAssertEqual(row.flatKinds, 0)
    }
}
