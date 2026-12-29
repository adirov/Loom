import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class PagerTravelTests: XCTestCase {
    private func pager(page: Int, width: CGFloat = 220, rightToLeft: Bool = false, pages: Int = 3) throws -> Element {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        state page = \(page)
        Pager(selection: $page) { for i in range(\(pages)) key i { Rect() } }.padding(h: 10)
        """), trust: .untrusted))
        let engine = LoomHostLayout(measurer: ZeroMeasurer())
        engine.rightToLeft = rightToLeft
        let pager = try XCTUnwrap(runtime.root)
        engine.placePage(runtime, in: CGSize(width: width, height: 100))
        return pager
    }

    func testAPageIsAsWideAsThePagerWithoutItsPadding() throws {
        XCTAssertEqual(try pager(page: 0).pageWidth, 200)
        XCTAssertEqual(try pager(page: 0, width: 20).pageWidth, 0)
        XCTAssertEqual(try pager(page: 0, width: 12).pageWidth, 0, "padding wider than the pager leaves no page, not a negative one")
    }

    func testTheSelectedPageRestsWhereTheLayoutPutsIt() throws {
        for rightToLeft in [false, true] {
            for page in 0..<3 {
                let pager = try pager(page: page, rightToLeft: rightToLeft)
                XCTAssertEqual(pager.pagerRest, CGFloat(rightToLeft ? 2 - page : page) * 200)
                XCTAssertEqual(pager.pagerRest, pager.scrollOffset.x)
            }
        }
    }

    func testAnEmptyPagerRestsAtTheStart() throws {
        for rightToLeft in [false, true] {
            let pager = try pager(page: 2, rightToLeft: rightToLeft, pages: 0)
            XCTAssertEqual(pager.pagerRest, 0)
            XCTAssertEqual(pager.pagerOffset(showing: 0), 0)
        }
    }

    func testTheOffsetOfAShownPlaceIsTheOneThatScrollsThere() throws {
        for rightToLeft in [false, true] {
            let pager = try pager(page: 1, rightToLeft: rightToLeft)
            for offset in [CGFloat(-200), -70.5, 0, 35, 200] {
                let x = pager.pagerScroll(page: 1, offset: offset, width: pager.pageWidth)
                XCTAssertEqual(pager.pagerOffset(showing: x), offset)
            }
        }
    }

    func testMovingTheContentLeftTurnsForwardOnlyWhenPagesRunLeftToRight() throws {
        XCTAssertEqual(try pager(page: 1).pagerOffset(showing: 260), -60)
        XCTAssertEqual(try pager(page: 1, rightToLeft: true).pagerOffset(showing: 260), 60)
    }
}
