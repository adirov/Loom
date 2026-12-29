import Foundation
@testable import LoomCore
import XCTest

final class ScrollAccessRuleTests: XCTestCase {
    private func area(_ kind: NodeKind, frame: CGSize = CGSize(width: 300, height: 200), content: CGSize, offset: CGPoint = .zero) -> Element {
        let e = Element(node: 0, kind: kind)
        e.frame = CGRect(origin: .zero, size: frame)
        e.contentSize = content
        e.scrollOffset = offset
        return e
    }

    func testOnlyAnAreaWithRoomToScrollIsOneForAScreenReader() {
        XCTAssertTrue(area(.scroll, content: CGSize(width: 300, height: 900)).isScrollArea)
        XCTAssertTrue(area(.hscroll, content: CGSize(width: 900, height: 200)).isScrollArea)
        XCTAssertFalse(area(.scroll, content: CGSize(width: 300, height: 200)).isScrollArea)
        XCTAssertFalse(area(.hscroll, content: CGSize(width: 300, height: 900)).isScrollArea)
        XCTAssertFalse(area(.vstack, content: CGSize(width: 300, height: 900)).isScrollArea)
    }

    func testThePositionIsAWholePercentOfTheWayToTheEnd() {
        let list = area(.scroll, content: CGSize(width: 300, height: 1_200), offset: CGPoint(x: 9, y: 333))
        XCTAssertEqual(list.scrolledPercent, 33)
        list.scrollOffset.y = 1_000
        XCTAssertEqual(list.scrolledPercent, 100)
        list.scrollOffset.y = -40
        XCTAssertEqual(list.scrolledPercent, 0)
        list.scrollOffset.y = 5_000
        XCTAssertEqual(list.scrolledPercent, 100)
    }

    func testAPageIsTheVisiblePartLessASliverAndIsAPercentOfTheWay() {
        let list = area(.scroll, content: CGSize(width: 300, height: 1_200))
        list.contentInsetTop = 10
        XCTAssertEqual(list.pageLength, 166)
        XCTAssertEqual(list.pagePercent, 16.6, accuracy: 0.0001)
        let strip = area(.hscroll, content: CGSize(width: 1_300, height: 200))
        XCTAssertEqual(strip.pageLength, 276)
        XCTAssertEqual(strip.pagePercent, 27.6, accuracy: 0.0001)
        let near = area(.scroll, frame: CGSize(width: 300, height: 220), content: CGSize(width: 300, height: 240))
        XCTAssertEqual(near.pagePercent, 100)
    }

    func testAPageCanStartWhereAGlideIsGoing() {
        let list = area(.scroll, content: CGSize(width: 300, height: 1_200), offset: CGPoint(x: 0, y: 100))
        XCTAssertEqual(list.scrollOffset(turning: .down), 276)
        XCTAssertEqual(list.scrollOffset(turning: .down, from: 400), 576)
        XCTAssertEqual(list.scrollOffset(turning: .up, from: 400), 224)
        XCTAssertNil(list.scrollOffset(turning: .right))
    }

    func testAPercentGivesAnOffsetInsideTheArea() {
        let list = area(.scroll, content: CGSize(width: 300, height: 1_200), offset: CGPoint(x: 0, y: 100))
        XCTAssertEqual(list.scrollOffset(atPercent: 0), 0)
        XCTAssertEqual(list.scrollOffset(atPercent: 25), 250)
        XCTAssertEqual(list.scrollOffset(atPercent: 100), 1_000)
        XCTAssertEqual(list.scrollOffset(atPercent: 400), 1_000)
        XCTAssertEqual(list.scrollOffset(atPercent: -4), 0)
        XCTAssertEqual(list.scrollOffset(atPercent: .nan), 100)
        XCTAssertEqual(list.clampedScrollOffset(1_300), 1_000)
        XCTAssertEqual(list.clampedScrollOffset(-3), 0)
    }
}
