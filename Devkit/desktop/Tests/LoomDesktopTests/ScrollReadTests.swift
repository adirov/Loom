import XCTest
@testable import LoomRenderer

final class ScrollReadTests: ScreenTestCase {
    func testReadingTheScrolledListKeepsThePresentedRowsWithoutAnotherLayout() throws {
        let screen = try open("""
        ScrollView { List(spacing: 0) { for i in range(300) key i {
            Rect().frame(height: 30).fillWidth().id("row" + str(i))
        } } }.fillWidth().fillHeight()
        """, held: true)
        let page = try XCTUnwrap(screen.hostedPage)
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertTrue(screen.scroll(CGPoint(x: 50, y: 50), dx: 0, dy: -420, precise: true))
        let shown = try XCTUnwrap(page.scrollOffset)
        XCTAssertEqual(shown.y, 420)
        let before = screen.session.lastUpdate
        screen.wakeForReading()
        XCTAssertEqual(screen.session.lastUpdate, before)
        XCTAssertEqual(screen.runtime.root.scrollOffset, shown)
        XCTAssertNotNil(find(screen, "row14"))
    }
}
