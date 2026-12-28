import LoomCore
import XCTest

final class FingerDragTests: XCTestCase {
    private let start = CGPoint(x: 40, y: 60)
    private var finger = LoomFingerDrag()
    private var asked = 0

    override func setUp() {
        super.setUp()
        (finger, asked) = (LoomFingerDrag(), 0)
    }

    private func follow(_ event: LoomFingerDrag.Event, _ dx: CGFloat = 0, _ reach: LoomFingerReach = .scrolls) -> [LoomFingerDrag.Step] {
        finger.follow(event, at: point(dx)) { p in
            XCTAssertEqual(p, point(dx))
            asked += 1
            return reach
        }
    }

    private func point(_ dx: CGFloat) -> CGPoint { CGPoint(x: start.x + dx, y: start.y) }

    func testAFingerThatDragsAtOncePressesMovesAndReleases() {
        XCTAssertEqual(follow(.down, 0, .dragsAtOnce), [.press(start, lifts: false)])
        XCTAssertTrue(finger.isClaimed)
        XCTAssertEqual(follow(.moved, 1), [.move(point(1))])
        XCTAssertEqual(follow(.moved, 30), [.move(point(30))])
        XCTAssertEqual(follow(.up, 30), [.release(point(30))])
        XCTAssertFalse(finger.isClaimed)
        XCTAssertEqual(asked, 1)
        XCTAssertEqual(follow(.down, 0, .dragsAtOnce), [.press(start, lifts: false)])
        XCTAssertEqual(follow(.up, 5), [.move(point(5)), .release(point(5))])
    }

    func testAHeldFingerKeepsADragThatStartedAtOnce() {
        for reach in [LoomFingerReach.dragsAtOnce, .pressesAtOnce] {
            XCTAssertEqual(follow(.down, 0, reach), [.press(start, lifts: false)])
            XCTAssertTrue(finger.isClaimed)
            XCTAssertEqual(follow(.held, 0, .scrolls), [])
            XCTAssertTrue(finger.isClaimed)
            XCTAssertEqual(follow(.moved, 6), reach == .pressesAtOnce ? [] : [.move(point(6))])
            XCTAssertEqual(follow(.up, 6), reach == .pressesAtOnce ? [.release(start)] : [.release(point(6))])
            XCTAssertFalse(finger.isClaimed)
        }
        XCTAssertEqual(asked, 2)
    }

    func testAHeldFingerDragsOnceItMovesPastItsSlop() {
        XCTAssertEqual(follow(.down, 0, .dragsAfterHold), [])
        XCTAssertFalse(finger.isClaimed)
        XCTAssertEqual(follow(.held, 0, .dragsAfterHold), [])
        XCTAssertTrue(finger.isClaimed)
        XCTAssertEqual(follow(.moved, 8), [])
        XCTAssertEqual(follow(.moved, -9), [.press(start, lifts: true), .move(point(-9))])
        XCTAssertEqual(follow(.moved, 2), [.move(point(2))])
        XCTAssertEqual(follow(.up, 2), [.release(point(2))])
        XCTAssertFalse(finger.isClaimed)
    }

    func testAHeldFingerThatStaysOpensTheMenu() {
        XCTAssertEqual(follow(.held, 0, .dragsAfterHold), [])
        XCTAssertEqual(follow(.moved, 3), [])
        XCTAssertEqual(follow(.up, 3), [.menu(start)])
        XCTAssertFalse(finger.isClaimed)
    }

    func testAFingerThatScrollsIsLeftAlone() {
        for reach in [LoomFingerReach.scrolls, .dragsAfterHold] { XCTAssertEqual(follow(.down, 0, reach), []) }
        for reach in [LoomFingerReach.scrolls, .dragsAtOnce] { XCTAssertEqual(follow(.held, 0, reach), []) }
        for event in [LoomFingerDrag.Event.moved, .up, .cancelled] { XCTAssertEqual(follow(event, 30), []) }
        XCTAssertFalse(finger.isClaimed)
    }

    func testHostPointerButtonsFollowThePrimaryButton() {
        defer { LoomHostPointerButtons.followMouse(kind: 4, button: 0) }
        LoomHostPointerButtons.followMouse(kind: 1, button: 0)
        XCTAssertEqual(LoomHostPointerButtons.pressed, 1)
        LoomHostPointerButtons.followMouse(kind: 2, button: 0)
        XCTAssertEqual(LoomHostPointerButtons.pressed, 0)
        LoomHostPointerButtons.followMouse(kind: 1, button: 1)
        XCTAssertEqual(LoomHostPointerButtons.pressed, 2)
        LoomHostPointerButtons.followMouse(kind: 4, button: 0)
        XCTAssertEqual(LoomHostPointerButtons.pressed, 0)
    }

    func testACancelledFingerTakesBackOnlyWhatItPressed() {
        _ = follow(.down, 0, .dragsAtOnce)
        XCTAssertEqual(follow(.cancelled), [.cancel])
        XCTAssertFalse(finger.isClaimed)
        XCTAssertEqual(follow(.moved, 30), [])
        _ = follow(.held, 0, .dragsAfterHold)
        XCTAssertEqual(follow(.cancelled), [])
        XCTAssertFalse(finger.isClaimed)
    }
}
