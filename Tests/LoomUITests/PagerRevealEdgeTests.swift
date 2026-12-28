import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class PagerRevealEdgeTests: PagerSwipeTestCase {
    static let behaviour = [
        "a swipe over a reveal row inside a Pager reveals it as before when the row has no edge: option",
        "with edge: n the row claims a horizontal swipe only within n points of its leading or trailing side, and the pager takes a swipe that starts farther in",
        "while a row with edge: is open the pager does not page",
        "outside a Pager edge: still limits where a swipe starts the reveal",
    ]

    private func source(edge: String, pager: Bool = true) -> String {
        let list = """
        ScrollView {
            List(spacing: 0) {
                for i in range(12) {
                    Rect().fill(.card).frame(height: 60).fillWidth()
                        .reveal(leading: [["id": "read", "title": "Read", "color": "#8e8e93"]], trailing: [["id": "pin", "title": "Pin", "color": "#34c759"]]\(edge)) { emit("reveal", i, action) }
                }
            }
        }.fillWidth().fillHeight()
        """
        guard pager else { return "state page = 0\n" + list }
        return """
        state page = 0
        Pager(selection: $page) {
            \(list)
            ScrollView { VStack(spacing: 0) { for i in range(12) { Text("b\\(i)").frame(height: 60) } } }.fillWidth().fillHeight()
        }.fillWidth().fillHeight().id("pager")
        """
    }

    private let middle = CGPoint(x: 200, y: 100)
    private let nearTrailing = CGPoint(x: 380, y: 100)

    func testWithoutEdgeTheRowKeepsTheSwipeAndThePagerStaysPut() throws {
        let view = try make(source(edge: ""))
        swipe(view, at: middle, finish: false)
        XCTAssertTrue(view.isRevealActive)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 0)
    }

    func testTheMiddleOfAnEdgeRowPagesAndTheEdgeReveals() throws {
        let view = try make(source(edge: ", edge: 60"))
        swipe(view, at: middle)
        XCTAssertFalse(view.isRevealActive)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)

        let edge = try make(source(edge: ", edge: 60"))
        swipe(edge, at: nearTrailing, finish: false)
        XCTAssertTrue(edge.isRevealActive)
        XCTAssertEqual(edge.runtime.value(of: "page")?.asInt, 0)
    }

    func testADisabledRevealRowLeavesTheSwipeToThePager() throws {
        let view = try make(source(edge: "").replacingOccurrences(of: "emit(\"reveal\", i, action) }", with: "emit(\"reveal\", i, action) }.disabled(true)"))
        swipe(view, at: middle)
        XCTAssertFalse(view.isRevealActive)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)
    }

    func testTheEdgeFollowsState() throws {
        let view = try make("state w = 60\n" + source(edge: ", edge: w"))
        swipe(view, at: middle)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)
        let wide = try make("state w = 250\n" + source(edge: ", edge: w"))
        swipe(wide, at: middle, finish: false)
        XCTAssertTrue(wide.isRevealActive)
        XCTAssertEqual(wide.runtime.value(of: "page")?.asInt, 0)
    }

    func testAnOpenEdgeRowKeepsThePagerFromPaging() throws {
        let view = try make(source(edge: ", edge: 60"))
        swipe(view, at: nearTrailing)
        XCTAssertTrue(view.isRevealOpen || view.isRevealActive)
        swipe(view, at: CGPoint(x: 200, y: 250))
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 0)
    }

    func testOutsideAPagerEdgeStillLimitsWhereTheRevealStarts() throws {
        let view = try make(source(edge: ", edge: 60", pager: false))
        swipe(view, at: middle, finish: false)
        XCTAssertFalse(view.isRevealActive)
        let edge = try make(source(edge: ", edge: 60", pager: false))
        swipe(edge, at: nearTrailing, finish: false)
        XCTAssertTrue(edge.isRevealActive)
        let plain = try make(source(edge: "", pager: false))
        swipe(plain, at: middle, finish: false)
        XCTAssertTrue(plain.isRevealActive)
    }
}
