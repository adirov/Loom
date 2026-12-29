@testable import LoomCore
import XCTest
@testable import LoomUI

final class SwipeWheelTests: XCTestCase {
    func testATrackedSwipeAddsUpAndSwallowsItsMomentum() {
        let host = Host()
        host.under = row()
        host.check(.changed, 5, 0, false, [])
        host.check(.began, 4, 0, true, ["find", "begin 1", "started", "update 4", "claim"])
        host.check(.changed, 5, 0, true, ["update 9", "claim"])
        host.check(.stationary, 0, 0, true, ["claim"])
        host.check(.mayBegin, 0, 0, true, ["find"])
        host.check(.ended, 2, 0, true, ["update 11", "end 11 false"])
        XCTAssertFalse(host.revealWheel.isTracking)
        XCTAssertTrue(host.send(.changed, momentum: .changed))
        XCTAssertTrue(host.send(.changed, momentum: .ended))
        XCTAssertFalse(host.send(.changed, momentum: .changed))
    }

    func testACancelledSwipeIgnoresTheLastDelta() {
        let host = Host()
        host.under = row()
        XCTAssertTrue(host.send(.began, 4))
        host.check(.cancelled, 9, 0, true, ["end 4 true"])
    }

    func testAHorizontalOnlyHostSkipsTheFirstChangeAndKeepsTheEnd() {
        let host = Host()
        host.requiresHorizontalRevealStart = true
        host.under = row()
        host.check(.began, 6, 0, true, ["find", "begin 1", "started", "claim"])
        host.check(.changed, 5, 0, true, ["update 0", "claim"])
        host.check(.changed, 5, 0, true, ["update 5", "claim"])
        host.check(.cancelled, 5, 0, false, ["end 5 false"])
        XCTAssertFalse(host.send(.changed, momentum: .changed))
    }

    func testAHeldEventIsReleasedOnce() {
        let host = Host()
        XCTAssertNil(host.revealWheel.release())
        host.revealWheel.hold("held 7")
        XCTAssertFalse(host.send(.changed, momentum: .changed))
        XCTAssertEqual(host.revealWheel.release(), "held 7")
        XCTAssertNil(host.revealWheel.release())
    }

    func testDirectionNeedsAMostlyHorizontalMove() {
        let host = Host()
        host.under = row()
        host.check(.began, 3, 1, true, ["find", "begin 1", "started", "update 3", "claim"])
        host.check(.began, 0, 0, true, ["close true", "find"])
        host.check(.changed, -3, 1, true, ["begin -1", "started", "update -3", "claim"])
        host.check(.began, 0, 0, true, ["close true", "find"])
        host.check(.changed, 3, 3, false, ["replay held 3"])
        host.revealWheelCandidate = row()
        host.check(.ended, 3, 0, false, [])
        host.isRevealOpen = true
        host.check(.changed, 3, -3, false, ["close true"])
        host.check(.changed, 0, 0, false, [])
        host.check(.began, 0, 5, false, ["find", "close true"])
        host.requiresHorizontalRevealStart = true
        host.check(.began, 2, 1, false, [])
        host.check(.began, 2, 0, true, ["find", "begin 1", "started", "claim"])
    }

    private final class Host: LoomSwipeWheelHost {
        var revealWheel = LoomSwipeWheel<String>()
        var revealWheelCandidate: Element?
        var requiresHorizontalRevealStart = false
        var allowsRevealDirection: ((CGFloat) -> Bool)?
        var isRevealScrollInverted = true
        var isRevealActive: Bool { revealedElement != nil }
        var isRevealOpen = false
        var revealedElement: Element?
        var under: Element?
        var begins = true
        var log: [String] = []

        func revealScrollDelta(_ event: CGPoint) -> CGPoint { event }
        func heldRevealScroll(_ event: CGPoint, at point: CGPoint) -> String { "held \(Int(point.x))" }
        func revealElement(at point: CGPoint) -> Element? {
            log.append("find")
            return under
        }
        func beginReveal(_ element: Element, direction: CGFloat) -> Bool {
            log.append("begin \(Int(direction))")
            if begins { revealedElement = element }
            return begins
        }
        func updateReveal(translation: CGFloat, velocity: CGFloat?) { log.append("update \(Int(translation))") }
        func endReveal(translation: CGFloat, velocity: CGFloat?, cancelled: Bool) { log.append("end \(Int(translation)) \(cancelled)") }
        func closeReveal(animated: Bool) { log.append("close \(animated)") }
        func revealScrollStarted() { log.append("started") }
        func claimRevealScroll(_ event: CGPoint) { log.append("claim") }
        func replayRevealScroll(_ held: String) { log.append("replay " + held) }

        func check(_ phase: LoomEventPhase, _ dx: CGFloat, _ dy: CGFloat, _ used: Bool, _ events: [String], file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertEqual(send(phase, dx, dy), used, file: file, line: line)
            XCTAssertEqual(log, events, file: file, line: line)
        }

        func send(_ phase: LoomEventPhase, _ dx: CGFloat = 0, _ dy: CGFloat = 0, momentum: LoomEventPhase = [], at point: CGPoint? = CGPoint(x: 3, y: 0)) -> Bool {
            log = []
            return revealScrollWheel(CGPoint(x: dx, y: dy), phase: phase, momentum: momentum, at: point)
        }
    }

    private func row(rightToLeft: Bool = false) -> Element {
        let row = Element(node: 0, kind: .hstack)
        if rightToLeft { row.storedDirection = Element.directionRTL }
        return row
    }

    func testMomentumIsLeftToTheWheelState() {
        let host = Host()
        host.under = row()
        XCTAssertFalse(host.send(.began, 5, 0, momentum: .changed))
        XCTAssertEqual(host.log, [])
        XCTAssertTrue(host.send(.began, 5))
        XCTAssertTrue(host.send(.changed, 5, momentum: .changed))
        XCTAssertEqual(host.log, [])
    }

    func testMayBeginIsTakenOverARowUnlessTheStartMustBeHorizontal() {
        let host = Host()
        XCTAssertFalse(host.send(.mayBegin))
        host.under = row()
        XCTAssertTrue(host.send(.mayBegin))
        XCTAssertEqual(host.log, ["find"])
        XCTAssertFalse(host.send(.mayBegin, at: nil))
        XCTAssertEqual(host.log, [])
        host.requiresHorizontalRevealStart = true
        XCTAssertFalse(host.send(.mayBegin))
        XCTAssertEqual(host.log, [])
    }

    func testAStrokeStartsTheRowUnderThePointerAndFollowsIt() {
        let host = Host()
        host.under = row()
        XCTAssertTrue(host.send(.began, 5, 1))
        XCTAssertEqual(host.log, ["find", "begin 1", "started", "update 5", "claim"])
        XCTAssertNil(host.revealWheelCandidate)
        XCTAssertTrue(host.send(.changed, 4))
        XCTAssertEqual(host.log, ["update 9", "claim"])
        XCTAssertTrue(host.send(.stationary))
        XCTAssertEqual(host.log, ["claim"])
        XCTAssertTrue(host.send(.mayBegin))
        XCTAssertEqual(host.log, ["find"])
        XCTAssertTrue(host.send(.ended, 2))
        XCTAssertEqual(host.log, ["update 11", "end 11 false"])
        XCTAssertTrue(host.send(.changed, 3, momentum: .ended))
        XCTAssertFalse(host.send(.changed, 3, momentum: .changed))
    }

    func testTheWheelDirectionFollowsTheScrollSetting() {
        let host = Host()
        host.under = row()
        host.isRevealScrollInverted = false
        XCTAssertTrue(host.send(.began, 5))
        XCTAssertEqual(host.log, ["find", "begin -1", "started", "update -5", "claim"])
    }

    func testANewStrokeClosesTheTrackedRowAndLooksOnlyWhenItMayStart() {
        let host = Host()
        host.under = row()
        XCTAssertTrue(host.send(.began, 5))
        XCTAssertFalse(host.send(.began, 0, 0, at: nil))
        XCTAssertEqual(host.log, ["close true"])
        XCTAssertFalse(host.revealWheel.isTracking)
        host.revealedElement = nil
        host.requiresHorizontalRevealStart = true
        XCTAssertFalse(host.send(.began, 5, 1))
        XCTAssertEqual(host.log, [])
        XCTAssertTrue(host.send(.began, 5, 0))
        XCTAssertEqual(host.log, ["find", "begin 1", "started", "claim"])
        XCTAssertTrue(host.send(.changed, 7))
        XCTAssertEqual(host.log, ["update 0", "claim"])
        XCTAssertFalse(host.send(.ended, 7))
        XCTAssertEqual(host.log, ["end 0 false"])
    }

    func testAnEndPassesOnWhenTheStartMustBeHorizontal() {
        let host = Host()
        host.requiresHorizontalRevealStart = true
        host.revealedElement = row()
        host.revealWheelCandidate = row()
        XCTAssertFalse(host.send(.ended, 5))
        XCTAssertFalse(host.send(.cancelled, 5))
        XCTAssertEqual(host.log, [])
        XCTAssertNotNil(host.revealWheelCandidate)
    }

    func testAVerticalStrokeWithoutACandidateClosesAnOpenRow() {
        let host = Host()
        XCTAssertFalse(host.send(.changed, 0, 5))
        XCTAssertEqual(host.log, [])
        host.revealedElement = row()
        XCTAssertFalse(host.send(.changed, 0, 5))
        XCTAssertEqual(host.log, [])
        host.isRevealOpen = true
        XCTAssertFalse(host.send(.changed, 5, 1))
        XCTAssertEqual(host.log, [])
        XCTAssertFalse(host.send(.changed, 0, 5))
        XCTAssertEqual(host.log, ["close true"])
    }

    func testAStrokeWithoutMotionIsHeldUntilItMoves() {
        let host = Host()
        host.under = row()
        XCTAssertTrue(host.send(.began))
        XCTAssertEqual(host.log, ["find"])
        XCTAssertTrue(host.send(.changed))
        XCTAssertTrue(host.send(.stationary))
        XCTAssertEqual(host.log, [])
        XCTAssertNotNil(host.revealWheelCandidate)
        host.isRevealOpen = true
        XCTAssertFalse(host.send(.changed, 1, 5))
        XCTAssertEqual(host.log, ["replay held 3", "close true"])
        XCTAssertNil(host.revealWheelCandidate)
        XCTAssertTrue(host.send(.began))
        XCTAssertFalse(host.send(.ended, 5))
        XCTAssertEqual(host.log, [])
        XCTAssertNil(host.revealWheel.release())
    }

    func testOnlyTheStartOfAStrokeIsHeld() {
        let host = Host()
        host.revealWheelCandidate = row()
        XCTAssertFalse(host.send(.began, at: nil))
        XCTAssertNil(host.revealWheel.release())
        host.revealWheelCandidate = row()
        XCTAssertTrue(host.send(.changed))
        XCTAssertNil(host.revealWheel.release())
    }

    func testTheDirectionIsAskedInReadingOrderAndNotForTheOpenRow() {
        let host = Host(), right = row(rightToLeft: true)
        var asked: [CGFloat] = []
        host.allowsRevealDirection = {
            asked.append($0)
            return false
        }
        host.under = right
        XCTAssertFalse(host.send(.began, 5))
        XCTAssertEqual(asked, [-1])
        XCTAssertEqual(host.log, ["find"])
        host.under = row()
        XCTAssertFalse(host.send(.began, 5))
        XCTAssertEqual(asked, [-1, 1])
        host.revealedElement = host.under
        XCTAssertTrue(host.send(.began, 5))
        XCTAssertEqual(asked, [-1, 1])
        XCTAssertEqual(host.log, ["find", "begin 1", "started", "update 5", "claim"])
    }

    func testARowThatDoesNotBeginPassesTheStrokeOn() {
        let host = Host()
        host.under = row()
        host.begins = false
        XCTAssertFalse(host.send(.began, 5))
        XCTAssertEqual(host.log, ["find", "begin 1"])
        XCTAssertFalse(host.revealWheel.isTracking)
        XCTAssertFalse(host.send(.changed, 5))
        XCTAssertEqual(host.log, [])
    }
}
