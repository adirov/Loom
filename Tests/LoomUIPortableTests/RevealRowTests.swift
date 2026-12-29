import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RevealRowTests: XCTestCase {
    private var session: LoomLayoutSession!
    private let viewport = CGRect(x: 0, y: 40, width: 200, height: 200)

    private func page(_ content: String) throws -> Element {
        session = LoomLayoutSession(document: try LoomCompiler.compile("ScrollView { \(content) }"), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        layout()
        var scroll = session.runtime.root.kind == .scroll ? session.runtime.root : nil
        session.runtime.root.forEachDescendant { if scroll == nil, $0.kind == .scroll { scroll = $0 } }
        return try XCTUnwrap(scroll)
    }

    private func layout() {
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200), realizedRowsOnly: true)
    }

    func testAMissingRowIsMadeOnceAndLaidOut() throws {
        let scroll = try page("List(spacing: 0) { for n in range(90) key n { Rect().frame(width: 200, height: 20).id(\"row \\(n)\") } }")
        XCTAssertNil(scroll.descendant(id: "row 60"))
        XCTAssertNotNil(session.runtime.realizeRow(withId: "row 60"))
        layout()
        let row = try XCTUnwrap(scroll.descendant(id: "row 60"))
        XCTAssertEqual(row.style.id, "row 60")
        XCTAssertNil(session.runtime.realizeRow(withId: "row 60"))
        XCTAssertTrue(scroll.descendant(id: "row 60") === row)
        XCTAssertNil(session.runtime.realizeRow(withId: "nobody"))
    }

    func testTheFirstViewWithTheNameBelowTheScrollCounts() throws {
        let scroll = try page("VStack { HStack { Rect().frame(width: 10, height: 10).id(\"twice\") }  Rect().frame(width: 20, height: 20).id(\"twice\")  Rect().id(\"once\") }")
        XCTAssertEqual(scroll.descendant(id: "twice")?.frame.width, 10)
        XCTAssertNotNil(scroll.descendant(id: "once"))
        scroll.updateStyle { $0.id = "self" }
        XCTAssertNil(scroll.descendant(id: "self"), "the scroll is not a row of itself")
    }

    func testAPageThatFitsHasNoPlaceForItsRow() throws {
        let row = CGRect(x: 0, y: viewport.minY + 100, width: 200, height: 20)
        XCTAssertNil(LoomRevealRow.target(of: row, in: try page("Rect().frame(width: 200, height: 190)"), viewport: viewport, scale: 2))
        XCTAssertEqual(LoomRevealRow.target(of: row, in: try page("Rect().frame(width: 200, height: 220)"), viewport: viewport, scale: 2), 10)
    }
}
