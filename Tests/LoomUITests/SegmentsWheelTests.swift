import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SegmentsWheelTests: XCTestCase {
    private static let source = """
    ScrollView {
        VStack(spacing: 0) {
            Rect().frame(height: 300).fillWidth()
            Segments(titles: ["Posts", "Media", "Files", "Links", "Voice", "Music", "Groups"], selected: 0, fit: true).id("s")
            Rect().frame(height: 400).fillWidth()
        }
    }
    """

    private func make() throws -> (LoomView, Element, CGPoint) {
        let view = try rendered(Self.source, width: 260, height: 400)
        let page = try XCTUnwrap(view.firstScroll())
        let segments = try XCTUnwrap(view.element(id: "s"))
        XCTAssertGreaterThan(try segmentInteraction(view, "s").limit, 0)
        let frame = view.absoluteFrame(segments)
        return (view, page, CGPoint(x: frame.midX, y: frame.midY))
    }

    func testAGestureWaitsForFourPointsThenKeepsTheAxisItChose() throws {
        let (view, page, p) = try make()
        view.scrollWheel(with: wheel(dx: -2, phase: 1), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
        XCTAssertEqual(page.scrollOffset.y, 0)
        view.scrollWheel(with: wheel(dy: -1, dx: -3, phase: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 5)
        view.scrollWheel(with: wheel(dy: -30, dx: -1, phase: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 6)
        XCTAssertEqual(page.scrollOffset.y, 0)
        view.scrollWheel(with: wheel(dx: -20, momentum: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 26)
        view.scrollWheel(with: wheel(momentum: 3), at: p)
    }

    func testAVerticalGestureReplaysItsFirstEventsToThePage() throws {
        let (view, page, p) = try make()
        view.scrollWheel(with: wheel(dy: -2, phase: 1), at: p)
        XCTAssertEqual(page.scrollOffset.y, 0)
        view.scrollWheel(with: wheel(dy: -3, dx: -1, phase: 2), at: p)
        let replayed = page.scrollOffset.y
        XCTAssertGreaterThan(replayed, 0)
        view.scrollWheel(with: wheel(dy: -4, dx: -3, phase: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
        XCTAssertGreaterThan(page.scrollOffset.y, replayed)
    }

    func testAHorizontalGestureIsConsumedAtTheStripsEnd() throws {
        let (view, page, p) = try make()
        view.scrollWheel(with: wheel(dx: 10, phase: 1), at: p)
        view.scrollWheel(with: wheel(dy: -40, dx: 1, phase: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
        XCTAssertEqual(page.scrollOffset.y, 0)
    }

    func testAMouseWheelStillChoosesPerEvent() throws {
        let (view, page, p) = try make()
        view.scrollWheel(with: wheel(dy: -6), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
        XCTAssertEqual(page.scrollOffset.y, 6)
        view.scrollWheel(with: wheel(dx: -15), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 15)
    }
}
