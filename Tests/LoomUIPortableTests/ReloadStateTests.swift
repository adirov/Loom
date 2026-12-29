import LoomCompiler
import LoomCore
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class ReloadStateTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession

        init(_ source: String, state: [String: Value] = [:], rightToLeft: Bool = false) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), state: state, measurer: ZeroTextMeasurer(), trust: .app, visibleRowsOnly: true)
            session.engine.rightToLeft = rightToLeft
            layout()
        }

        func layout() {
            _ = session.runtime.flush()
            for list in session.runtime.lazyForEaches { for index in 0..<list.rowCount { session.runtime.realize(list, row: index) } }
            _ = session.runtime.flush()
            session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 400), realizedRowsOnly: true)
        }

        func element(_ id: String) throws -> Element { try XCTUnwrap(session.runtime.root.descendant(id: id), id) }

        func restore(_ state: LoomReloadState) {
            if let row = state.rowOffset(in: session.runtime) { row.scroll.scrollOffset.y = row.offset }
            state.restoreScrolls(in: session.runtime) { $0.scrollPosition = $1 }
        }
    }

    func testSecretSlotsStayBehind() throws {
        let page = try Page("""
        state name = "Ann"
        state password = ""
        TextField("Password", text: $password).secure()
        """)
        page.session.runtime.set("name", "Bob")
        page.session.runtime.set("password", "secret")
        page.layout()
        XCTAssertEqual(LoomReloadState(page.session.runtime).slots, ["name": "Bob"])
    }

    private func screen(row: Int = 40, header: Int = 0, first: Int = 0, side: String = "side", strip: String = "strip") -> String {
        """
        VStack(spacing: 0) {
            ScrollView { VStack(spacing: 0) {
                Rect().frame(height: \(header))
                List(spacing: 0) { for i in range(\(first), 60) key i { Rect().frame(height: \(row)) } }
            } }.frame(height: 200).fillWidth()
            ScrollView { Rect().frame(height: 900) }.id("\(side)").frame(height: 80).fillWidth()
            ScrollView { Rect().frame(height: 900) }.frame(height: 80).fillWidth()
            ScrollView(.horizontal) { HStack { Rect().frame(width: 900, height: 30) } }.id("\(strip)").fillWidth()
        }
        """
    }

    private func scrolled() throws -> LoomReloadState {
        let page = try Page(screen()), scrolls = page.session.runtime.root.children
        scrolls[0].scrollOffset.y = 410
        scrolls[1].scrollOffset.y = 70
        scrolls[2].scrollOffset.y = 90
        scrolls[3].scrollOffset.x = 120
        return LoomReloadState(page.session.runtime)
    }

    func testTheFirstListKeepsItsRowAndTheOthersTheirOffset() throws {
        let state = try scrolled()
        let next = try Page(screen(row: 50, header: 30))
        next.restore(state)
        XCTAssertEqual(next.session.runtime.root.children[0].scrollOffset.y, 30 + 10 * 50 + 10, "row 10 is still ten points above the edge")
        XCTAssertEqual(try next.element("side").scrollOffset.y, 70)
        XCTAssertEqual(next.session.runtime.root.children[2].scrollOffset.y, 0, "a second scroll view without an id can't be found again")
        XCTAssertEqual(try next.element("strip").scrollOffset.x, 120)
    }

    func testAListWhoseRowIsGoneStartsAtItsTop() throws {
        let state = try scrolled()
        let next = try Page(screen(first: 20, side: "renamed", strip: "side"))
        next.restore(state)
        XCTAssertNil(state.rowOffset(in: next.session.runtime))
        XCTAssertEqual(next.session.runtime.root.children[0].scrollOffset.y, 0)
        XCTAssertEqual(try next.element("renamed").scrollOffset.y, 0)
        XCTAssertEqual(try next.element("side").scrollOffset, .zero, "a strip doesn't take the offset of a column")
    }

    func testAPlainScrollViewKeepsItsOffset() throws {
        func source(_ height: Int) -> String { "ScrollView { Rect().frame(height: \(height)) }.fillWidth().fillHeight()" }
        let page = try Page(source(900))
        page.session.runtime.root.scrollOffset.y = 130
        let state = LoomReloadState(page.session.runtime), next = try Page(source(1000))
        next.restore(state)
        XCTAssertEqual(next.session.runtime.root.scrollOffset.y, 130)
    }

    func testAMirroredStripKeepsItsDistanceFromTheLeadingEdge() throws {
        func source(_ width: Int) -> String { "VStack { ScrollView(.horizontal) { HStack { Rect().frame(width: \(width), height: 30) } }.id(\"strip\").fillWidth() }" }
        let page = try Page(source(900), rightToLeft: true)
        try page.element("strip").scrollOffset.x = 600
        let state = LoomReloadState(page.session.runtime), next = try Page(source(1000), rightToLeft: true)
        next.restore(state)
        XCTAssertEqual(try next.element("strip").scrollOffset.x, 700)
    }
}
