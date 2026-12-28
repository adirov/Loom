import LoomCore
@testable import LoomUI
import XCTest

final class SegmentsWheelRouteTests: XCTestCase {
    private final class Strip: LoomSegmentsWheelTarget {
        var maximumScrollOffset: CGFloat = 100
        var moves: [CGFloat] = []
        var shifts: [Bool] = []
        var accepts = true

        func scrollWheel(deltaX: CGFloat, deltaY: CGFloat, shift: Bool) -> Bool {
            moves.append(deltaX)
            shifts.append(shift)
            return accepts
        }
    }

    private var strip: Strip? = Strip()
    private var wheel = LoomSegmentsWheel<InputEventStub>()
    private var lookups = 0

    private func send(_ event: InputEventStub) -> [InputEventStub]? {
        switch wheel.route(event, target: {
            lookups += 1
            return strip
        }) {
        case .consumed: return nil
        case let .passes(earlier): return earlier
        }
    }

    func testHorizontalGestureWaitsThenScrollsByEverythingItHeldBack() throws {
        let strip = try XCTUnwrap(strip)
        XCTAssertNil(send(InputEventStub(dx: -2, phase: .began)))
        XCTAssertEqual(strip.moves, [])
        XCTAssertNil(send(InputEventStub(dx: -3, dy: -1, phase: .changed)))
        XCTAssertEqual(strip.moves, [-5])
        XCTAssertNil(send(InputEventStub(dx: -1, dy: -30, phase: .changed)))
        XCTAssertNil(send(InputEventStub(dx: -20, momentum: .changed)))
        XCTAssertEqual(strip.moves, [-5, -1, -20])
        XCTAssertNil(send(InputEventStub(momentum: .ended)))
        XCTAssertFalse(wheel.isLatched)
        XCTAssertEqual(lookups, 1)
    }

    func testVerticalGestureReturnsTheHeldEventsInOrderOnce() throws {
        let first = InputEventStub(dy: -1, phase: .began), second = InputEventStub(dy: -2, phase: .changed)
        XCTAssertNil(send(first))
        XCTAssertNil(send(second))
        let earlier = try XCTUnwrap(send(InputEventStub(dx: -1, dy: -3, phase: .changed)))
        XCTAssertEqual(earlier.map(ObjectIdentifier.init), [first, second].map(ObjectIdentifier.init))
        XCTAssertEqual(send(InputEventStub(dx: -40, phase: .changed))?.count, 0)
        XCTAssertEqual(strip?.moves, [])
    }

    func testAShortGestureIsDecidedWhenItEnds() {
        XCTAssertNil(send(InputEventStub(dx: 1, phase: .began)))
        XCTAssertNil(send(InputEventStub(dx: 1, phase: .ended)))
        XCTAssertEqual(strip?.moves, [2])
        XCTAssertNil(send(InputEventStub(dy: 1, phase: .began)))
        XCTAssertEqual(send(InputEventStub(phase: .cancelled))?.count, 1)
        XCTAssertFalse(wheel.isLatched)
    }

    func testBeganAfterMayBeginKeepsTheTouchedStrip() {
        XCTAssertNil(send(InputEventStub(phase: .mayBegin)))
        XCTAssertNil(send(InputEventStub(dx: 1, phase: .began)))
        XCTAssertEqual(lookups, 1)
        XCTAssertNil(send(InputEventStub(dx: 9, phase: .changed)))
        XCTAssertNil(send(InputEventStub(dx: 1, phase: .began)))
        XCTAssertEqual(lookups, 2)
    }

    func testAStripThatCannotScrollOrIsGoneDoesNotLatch() {
        strip?.maximumScrollOffset = 0
        XCTAssertEqual(send(InputEventStub(dx: 9, phase: .began))?.count, 0)
        XCTAssertFalse(wheel.isLatched)
        strip?.maximumScrollOffset = 10
        XCTAssertNil(send(InputEventStub(dx: 9, phase: .began)))
        strip = nil
        XCTAssertFalse(wheel.isLatched)
        XCTAssertEqual(send(InputEventStub(dx: 9, phase: .changed))?.count, 0)
    }

    func testAMouseWheelAsksTheStripForEachEvent() {
        XCTAssertNil(send(InputEventStub(dx: 6, modifiers: .shift)))
        XCTAssertEqual(strip?.shifts, [true])
        strip?.accepts = false
        XCTAssertEqual(send(InputEventStub(dy: 6))?.count, 0)
        XCTAssertEqual(lookups, 2)
        XCTAssertFalse(wheel.isLatched)
    }
}
