import Foundation
@testable import LoomCore
import XCTest

final class ScrollRequestAndNavigationTests: XCTestCase {
    func testParseScrollRequestsAndNonFiniteGuards() {
        XCTAssertNil(LoomScrollRequest.parseScrollTo([]))
        XCTAssertEqual(
            LoomScrollRequest.parseScrollTo([.string("row"), .string("center"), .bool(false), .double(12)]),
            LoomScrollRequest(id: "row", target: .anchor("center", offset: 12), animated: false)
        )
        XCTAssertEqual(
            LoomScrollRequest.parseScrollTo([.string("row"), .string("top"), .bool(true), .double(.nan)]),
            LoomScrollRequest(id: "row", target: .anchor("top", offset: 0), animated: true)
        )

        XCTAssertNil(LoomScrollRequest.parseScrollBy([.string("list")]))
        XCTAssertNil(LoomScrollRequest.parseScrollBy([.string("list"), .double(.infinity)]))
        XCTAssertEqual(
            LoomScrollRequest.parseScrollBy([.string("list"), .double(-40), .bool(false)]),
            LoomScrollRequest(id: "list", target: .by(-40), animated: false)
        )

        XCTAssertNil(LoomScrollRequest.parseScrollToOffset([.string("list"), .double(.nan)]))
        XCTAssertEqual(
            LoomScrollRequest.parseScrollToOffset([.string("list"), .double(125)]),
            LoomScrollRequest(id: "list", target: .offset(125), animated: true)
        )

        XCTAssertEqual(
            LoomScrollRequest.parseScrollReveal([.string("row"), .double(.infinity), .bool(false)]),
            LoomScrollRequest(id: "row", target: .reveal(gap: 0), animated: false)
        )
        XCTAssertEqual(
            LoomScrollRequest.parseScrollReveal([.string("row"), .double(16)]),
            LoomScrollRequest(id: "row", target: .reveal(gap: 16), animated: true)
        )
    }

    func testRightToLeftStripRevealsTheLeadingEndOfAWideElement() {
        func target(at current: CGFloat) -> CGFloat? {
            LoomScrollTargeting.elementTargetOffset(
                elementFrame: CGRect(x: 200 - current, y: 0, width: 150, height: 40),
                viewportFrame: CGRect(x: 0, y: 0, width: 100, height: 40),
                scrollOffset: CGPoint(x: current, y: 0),
                viewportSize: CGSize(width: 100, height: 40),
                insetTop: 0,
                insetBottom: 0,
                horizontal: true,
                rightToLeft: true,
                isPager: false,
                anchor: "",
                offset: 0
            )
        }

        XCTAssertEqual(target(at: 0), 250)
        XCTAssertEqual(target(at: 400), 250)
    }

    func testRevealAndElementTargetingLTRAndRTL() {
        XCTAssertEqual(LoomScrollTargeting.clampedOffset(-10, contentLength: 200, viewportLength: 100), 0)
        XCTAssertEqual(LoomScrollTargeting.clampedOffset(150, contentLength: 200, viewportLength: 100), 100)
        XCTAssertEqual(LoomScrollTargeting.clampedOffset(10, contentLength: 50, viewportLength: 100), 0)
        XCTAssertTrue(LoomScrollTargeting.isEndAnchor("bottom"))
        XCTAssertTrue(LoomScrollTargeting.isEndAnchor("trailing"))
        XCTAssertTrue(LoomScrollTargeting.isEndAnchor("end"))
        XCTAssertFalse(LoomScrollTargeting.isEndAnchor("leading"))

        let viewport = CGRect(x: 0, y: 10, width: 200, height: 100)
        XCTAssertNil(LoomScrollTargeting.revealRowOffset(
            rowFrame: CGRect(x: 0, y: 20, width: 200, height: 30),
            viewportFrame: viewport, scrollOffsetY: 50, insetTop: 10, insetBottom: 10, gap: 4
        ))
        XCTAssertEqual(LoomScrollTargeting.revealRowOffset(
            rowFrame: CGRect(x: 0, y: 90, width: 200, height: 30),
            viewportFrame: viewport, scrollOffsetY: 50, insetTop: 10, insetBottom: 10, gap: 4
        ), 116)

        XCTAssertEqual(LoomScrollTargeting.elementTargetOffset(
            elementFrame: CGRect(x: 0, y: 120, width: 200, height: 20),
            viewportFrame: CGRect(x: 0, y: 0, width: 200, height: 100),
            scrollOffset: CGPoint(x: 0, y: 40),
            viewportSize: CGSize(width: 200, height: 100),
            insetTop: 10, insetBottom: 10,
            horizontal: false, rightToLeft: false, isPager: false,
            anchor: "center", offset: 5
        ), 125)

        XCTAssertEqual(LoomScrollTargeting.elementTargetOffset(
            elementFrame: CGRect(x: 150, y: 0, width: 40, height: 20),
            viewportFrame: CGRect(x: 0, y: 0, width: 100, height: 50),
            scrollOffset: CGPoint(x: 20, y: 0),
            viewportSize: CGSize(width: 100, height: 50),
            insetTop: 0, insetBottom: 0,
            horizontal: true, rightToLeft: true, isPager: false,
            anchor: "leading", offset: 8
        ), 102)

        XCTAssertEqual(LoomScrollTargeting.elementTargetOffset(
            elementFrame: CGRect(x: 150, y: 0, width: 40, height: 20),
            viewportFrame: CGRect(x: 0, y: 0, width: 100, height: 50),
            scrollOffset: CGPoint(x: 20, y: 0),
            viewportSize: CGSize(width: 100, height: 50),
            insetTop: 0, insetBottom: 0,
            horizontal: true, rightToLeft: true, isPager: true,
            anchor: "leading", offset: 8
        ), 178)
    }

    func testNavigationPlanFarJumpSettleMayNearAndDisplacement() {
        XCTAssertTrue(LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(
            animated: false, overscrollY: -12, currentOffset: 0.2, target: 0, maxOffset: 100
        ))
        XCTAssertFalse(LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(
            animated: true, overscrollY: -12, currentOffset: 0.2, target: 0, maxOffset: 100
        ))

        let farPlan = LoomScrollNavigationPlan.plan(
            oldOffset: 0, presentedOffset: 10, target: 500,
            viewportHeight: 200, maxOffset: 1000, replacing: false,
            contentPositionY: -10, duration: 0.35, now: 10
        )
        XCTAssertTrue(farPlan.far)
        XCTAssertFalse(farPlan.settleMayNear)
        XCTAssertTrue(farPlan.resetsResiduals)
        XCTAssertEqual(farPlan.farFrom, 300)
        XCTAssertEqual(farPlan.trailFrom, 300)
        XCTAssertEqual(farPlan.trailUntil, 10.4, accuracy: 1e-9)
        XCTAssertEqual(farPlan.startPosition(far: true), -300)

        let settlePlan = LoomScrollNavigationPlan.plan(
            oldOffset: 650, presentedOffset: 650, target: 1000,
            viewportHeight: 200, maxOffset: 1000, replacing: false,
            contentPositionY: -650, duration: 0.35, now: 5
        )
        XCTAssertTrue(settlePlan.far)
        XCTAssertTrue(settlePlan.settleMayNear)
        XCTAssertFalse(settlePlan.resetsResiduals)
        XCTAssertTrue(settlePlan.isBottomTarget)
        XCTAssertFalse(settlePlan.resolvedAfterSettle(presentedOffset: 650, settledOffset: 800, viewportHeight: 200))
        XCTAssertTrue(settlePlan.resolvedAfterSettle(presentedOffset: 650, settledOffset: 900, viewportHeight: 200))

        let replacingPlan = LoomScrollNavigationPlan.plan(
            oldOffset: 100, presentedOffset: 140, target: 160,
            viewportHeight: 200, maxOffset: 1000, replacing: true,
            contentPositionY: -100, duration: 0.35, now: 2
        )
        XCTAssertFalse(replacingPlan.far)
        XCTAssertTrue(replacingPlan.resetsResiduals)
        XCTAssertEqual(replacingPlan.origin, 140)
        XCTAssertEqual(replacingPlan.nearFromPosition, -140)

        XCTAssertEqual(LoomScrollNavigationPlan.displacement(from: -10.2, to: -20.8, contentsScale: 2), 11.0, accuracy: 1e-9)
        XCTAssertEqual(LoomScrollNavigationPlan.remainingDuration(deadline: 12.5, now: 12.1, fallbackDuration: 0.35), 0.4, accuracy: 1e-9)
        XCTAssertEqual(LoomScrollNavigationPlan.remainingDuration(deadline: nil, now: 12.1, fallbackDuration: 0.35), 0.35, accuracy: 1e-9)
        XCTAssertEqual(LoomScrollNavigationPlan.flightRemaining(end: 10, now: 12), 0)
    }

    func testStripWheelRulesAndFlightStep() {
        let strip = Element(node: 0, kind: .hscroll)
        (strip.frame, strip.contentSize, strip.storedStyle.stripWheel, strip.storedStyle.stripPassesWheel) = (CGRect(x: 0, y: 0, width: 100, height: 40), CGSize(width: 400, height: 40), true, true)
        XCTAssertEqual([strip.mapsVerticalWheel(dy: -2, precise: false), strip.takesStripWheel(dx: 0, dy: -2, precise: false), strip.mapsVerticalWheel(dy: -2, precise: true)], [true, true, false])
        strip.scrollOffset.x = 300
        XCTAssertEqual([strip.mapsVerticalWheel(dy: -2, precise: false), strip.takesStripWheel(dx: 0, dy: -2, precise: false)], [false, false])
        let flight = LoomScrollFlight(to: 200, shown: 0, endsAtBottom: false, parts: [(way: -200, curve: LoomScrollFlight.curve(horizontal: true), start: 0)])
        let mid = flight.step(for: strip, at: 0.1), instant = flight.step(for: strip, at: 0.1, reducesMotion: true)
        XCTAssertTrue(!mid.done && mid.offset > 0 && instant.done && instant.offset == 200)
    }
}
