import CLoomBridge
@testable import LoomCore
import XCTest

final class ScrollerTests: XCTestCase {
    private let scroller = LoomScrollBar(start: 10, track: 200, visible: 300, content: 1200)

    func testTheKnobTakesTheVisibleShareOfTheTrack() {
        XCTAssertEqual(loom_bar_length(scroller, 0), 50)
        XCTAssertEqual(loom_bar_length(scroller, 900), 50)
        XCTAssertEqual(loom_bar_length(LoomScrollBar(start: 0, track: 200, visible: 200, content: 100_000), 0), 24)
        XCTAssertEqual(loom_bar_length(LoomScrollBar(start: 0, track: 6, visible: 200, content: 1000), 0), 6)
    }

    func testTheKnobShrinksWhileTheContentIsPastAnEnd() {
        XCTAssertEqual(loom_bar_length(scroller, -10), 40)
        XCTAssertEqual(loom_bar_length(scroller, 915), 35)
        XCTAssertEqual(loom_bar_length(scroller, -500), 8)
        XCTAssertEqual(loom_bar_length(LoomScrollBar(start: 0, track: 6, visible: 200, content: 1000), -500), 6)
    }

    func testTheKnobStaysInTheTrack() {
        XCTAssertEqual(loom_bar_position(scroller, -30, 50), 10)
        XCTAssertEqual(loom_bar_position(scroller, 450, 50), 85)
        XCTAssertEqual(loom_bar_position(scroller, 2000, 50), 160)
    }

    func testADragKeepsTheGrabbedPointUnderThePointer() {
        XCTAssertEqual(loom_bar_offset(scroller, 110, 0.5, 50), 450)
        XCTAssertEqual(loom_bar_offset(scroller, 0, 0.5, 50), 0)
        XCTAssertEqual(loom_bar_offset(scroller, 500, 0.5, 50), 900)
        XCTAssertEqual(loom_bar_offset(LoomScrollBar(start: 0, track: 24.5, visible: 30, content: 90), 0.5, 0, 24), 30)
    }

    func testAPressHoldsTheKnobJumpsOrPages() {
        for (point, jumps, grab, moves) in [(85.0, false, 0.0, false), (95, true, 0.2, false), (135, false, 1, false), (40, true, 0.5, true)] {
            let press = loom_bar_press(point, 85, 50, jumps, 276)
            XCTAssertTrue(press.holds)
            XCTAssertEqual(press.amount, grab)
            XCTAssertEqual(press.moves, moves)
        }
        for (point, distance) in [(40.0, -276.0), (136, 276)] {
            let press = loom_bar_press(point, 85, 50, false, 276)
            XCTAssertFalse(press.holds)
            XCTAssertEqual(press.amount, distance)
        }
    }

    func testTheBarIsNeededForMoreThanAPointOfOverflow() {
        XCTAssertFalse(loom_bar_needed(LoomScrollBar(start: 0, track: 200, visible: 200, content: 201)))
        XCTAssertTrue(loom_bar_needed(LoomScrollBar(start: 0, track: 200, visible: 200, content: 202)))
    }

    func testTheSizesOfTheBar() {
        XCTAssertEqual([LoomScroller.reach, LoomScroller.width, LoomScroller.hoverWidth, LoomScroller.inset], [12, 3, 7, 2])
    }

    func testTheBarStaysASecondAndThenFades() {
        XCTAssertEqual(LoomScroller.strength(after: 0), 1)
        XCTAssertEqual(LoomScroller.strength(after: 1), 1)
        XCTAssertEqual(LoomScroller.strength(after: 1.15), 0.5, accuracy: 0.001)
        XCTAssertEqual(LoomScroller.strength(after: 2), 0)
    }

    func testTrackHitZoneRespectsInsetsAndWideSkinnedKnob() throws {
        let style = LoomScrollIndicator.Style(width: 14, radius: 2, inset: 4, day: nil, night: nil, hoverWidth: 16)
        let track = try XCTUnwrap(LoomScrollTrack(width: 200, height: 200, contentHeight: 1000, scrollerInsets: (12, 16), chromeInsets: (0, 0), style: style))
        XCTAssertEqual([CGPoint(x: 195, y: 11), CGPoint(x: 195, y: 12), CGPoint(x: 195, y: 184), CGPoint(x: 180, y: 50), CGPoint(x: 179, y: 50)].map { track.contains($0) }, [false, true, false, true, false])
        XCTAssertEqual(track.rect(at: 0, expanded: false, scale: 2).minX, 182)
        XCTAssertEqual(track.offset(at: 184, grab: 1), 800, accuracy: 0.01)
    }
}
