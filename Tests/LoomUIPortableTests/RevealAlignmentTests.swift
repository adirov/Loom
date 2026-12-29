import CLoomBridge
import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class RevealAlignmentTests: XCTestCase {
    func testOnlyARowOutOfSightNeedsAScroll() throws {
        let document = try LoomCompiler.compile(#"""
        state gone = -1
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40)
            ScrollView {
                VStack(spacing: 0) { for n in range(20) key n { Rect().frame(width: 200, height: 30).hidden(n == gone).id("row-\(n)") } }
            }.frame(height: 100).id("scroll")
        }
        """#)
        let page = try XCTUnwrap(LoomHeadlessPage.start(document: document, trust: .app))
        let handle = try XCTUnwrap(page.pageSession?.handle)
        let size = CGSize(width: 200, height: 140)
        func needsScroll(_ id: String) -> Bool {
            let name = Array(id.utf8)
            return loom_scroll_enqueue(handle.id, name, name.count, 6, [], 0, 0, false, false).scroll >= 0
        }
        func rows() -> [Int] { (0..<20).filter { needsScroll("row-\($0)") } }
        XCTAssertTrue(page.step(in: size))
        XCTAssertEqual(page.frame("scroll"), CGRect(x: 0, y: 40, width: 200, height: 100))
        XCTAssertEqual(rows(), Array(3..<20))
        let scroll = Array("scroll".utf8)
        XCTAssertTrue(loom_scroll_enqueue(handle.id, scroll, scroll.count, 2, [], 0, 20, false, true).taken)
        XCTAssertTrue(page.step(in: size))
        XCTAssertEqual(rows(), [0] + Array(4..<20))
        page.set("gone", .int(9))
        XCTAssertTrue(page.step(in: size))
        XCTAssertEqual(rows(), [0] + Array(4..<20).filter { $0 != 9 })
        XCTAssertFalse(needsScroll("scroll"))
    }

    func testPendingRevealTakeCompletionIsSingleShot() {
        var called = 0
        let pending = LoomPendingReveal(id: "row-1", mode: .minimal(edge: .top, previous: "row-0")) {
            called += 1
        }
        let first = pending.takePlacementCompletion()
        XCTAssertNotNil(first)
        XCTAssertNil(pending.takePlacementCompletion())
        first?()
        XCTAssertEqual(called, 1)
    }

    func testAnimationStartNearAndFarClamping() {
        XCTAssertNil(LoomMinimalRevealMath.animationStart(presentedOffset: nil, target: 100, viewportHeight: 200, maxScrollOffset: 500))

        let near = LoomMinimalRevealMath.animationStart(presentedOffset: 250, target: 100, viewportHeight: 200, maxScrollOffset: 500)
        XCTAssertEqual(near?.offset, 250)
        XCTAssertEqual(near?.near, true)

        let farDown = LoomMinimalRevealMath.animationStart(presentedOffset: 0, target: 400, viewportHeight: 200, maxScrollOffset: 500)
        XCTAssertEqual(farDown?.offset, 200)
        XCTAssertEqual(farDown?.near, false)

        let farUp = LoomMinimalRevealMath.animationStart(presentedOffset: 700, target: 100, viewportHeight: 200, maxScrollOffset: 500)
        XCTAssertEqual(farUp?.offset, 300)
        XCTAssertEqual(farUp?.near, false)
    }
}
