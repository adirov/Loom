import Foundation
import LoomGeometry
import XCTest

final class MenuPlacementTests: XCTestCase {
    private let visible = CGRect(x: 100, y: 50, width: 800, height: 600)
    private let size = CGSize(width: 240, height: 140)

    func testRootFollowsTheTriggerOrTheLeadingEdgeOfTheButton() {
        let trigger = CGPoint(x: 400, y: 400)
        let button = CGRect(x: 380, y: 380, width: 100, height: 30)
        let click = LoomMenuPlacement.rootFrame(trigger: trigger, button: nil, size: size, bottomAnchor: false, rtl: false)
        let hover = LoomMenuPlacement.rootFrame(trigger: trigger, button: button, size: size, bottomAnchor: false, rtl: false)
        let mirrored = LoomMenuPlacement.rootFrame(trigger: trigger, button: button, size: size, bottomAnchor: true, rtl: true)
        XCTAssertEqual(click, CGRect(origin: CGPoint(x: 382, y: 280), size: size))
        XCTAssertEqual(hover.origin, CGPoint(x: 362, y: 255))
        XCTAssertEqual(mirrored.origin, CGPoint(x: 258, y: 355))
    }

    func testRootAdjustsToAnOffsetScreenButCanExtendAboveFullScreen() {
        let low = CGRect(origin: CGPoint(x: 90, y: 30), size: size)
        let high = CGRect(origin: CGPoint(x: 800, y: 540), size: size)
        func adjusted(_ rect: CGRect, rtl: Bool = false, fullScreen: Bool = false) -> CGPoint {
            LoomMenuPlacement.adjusted(rect, visible: visible, fullScreen: fullScreen, parent: nil, rtl: rtl).origin
        }
        XCTAssertEqual(adjusted(low), CGPoint(x: 140, y: 50))
        XCTAssertEqual(adjusted(low, rtl: true), CGPoint(x: 290, y: 50))
        XCTAssertEqual(adjusted(high), CGPoint(x: 600, y: 510))
        XCTAssertEqual(adjusted(high, fullScreen: true), CGPoint(x: 600, y: 540))
    }

    func testSubmenuFlipsAtEitherEdgeAndOpensFromTheSideFacingItsParent() {
        let panel = CGRect(x: 20, y: 20, width: 200, height: 100)
        let itemSize = CGSize(width: 160, height: 25)
        for rtl in [false, true] {
            let parent = CGRect(x: rtl ? 110 : 670, y: 250, width: 220, height: 260)
            let item = CGRect(x: parent.minX + 20, y: 400, width: 180, height: 30)
            let proposed = LoomMenuPlacement.submenuFrame(item: item, itemSize: itemSize, size: size, rtl: rtl)
            XCTAssertEqual(proposed.origin, CGPoint(x: rtl ? -85 : 825, y: 315))
            let frame = LoomMenuPlacement.adjusted(proposed, visible: visible, fullScreen: false, parent: parent, rtl: rtl)
            XCTAssertEqual(frame.origin, CGPoint(x: rtl ? 290 : 475, y: 315))
            let anchor = LoomMenuPlacement.submenuAnchor(rect: frame, item: item, panel: panel)
            XCTAssertEqual(anchor, CGPoint(x: rtl ? 0 : 200, y: 80))
        }
    }

    func testAnchorUsesTheNearButtonEdgeOrClampsTheCursorToThePanel() {
        let rect = CGRect(origin: CGPoint(x: 200, y: 300), size: size)
        let cursor = CGPoint(x: 100, y: 500)
        let above = CGRect(x: 260, y: 390, width: 40, height: 20)
        let below = CGRect(x: 260, y: 330, width: 40, height: 20)
        XCTAssertEqual(LoomMenuPlacement.anchor(rect: rect, cursor: cursor, button: above), CGPoint(x: 60, y: 70))
        XCTAssertEqual(LoomMenuPlacement.anchor(rect: rect, cursor: cursor, button: below), CGPoint(x: 60, y: 30))
        XCTAssertEqual(LoomMenuPlacement.anchor(rect: rect, cursor: cursor, button: nil), CGPoint(x: 0, y: 100))
    }

    func testTopPanelAlignsToTheVisibleOrOuterEdgeAndStaysInsideTheTopRightCorner() {
        let menu = CGRect(x: 760, y: 350, width: 240, height: 300)
        let panel = CGSize(width: 260, height: 70)
        let inner = LoomMenuPlacement.topPanelFrame(menu: menu, size: panel, extra: 40, alignsToOuterFrame: false)
        let outer = LoomMenuPlacement.topPanelFrame(menu: menu, size: panel, extra: 40, alignsToOuterFrame: true)
        XCTAssertEqual(inner, CGRect(x: 760, y: 585, width: 260, height: 110))
        XCTAssertEqual(outer, inner.offsetBy(dx: 20, dy: 0))
        XCTAssertEqual(LoomMenuPlacement.constrained(outer, to: visible, topPanel: true).origin, CGPoint(x: 640, y: 540))
    }

    func testTopPanelAnchorSwitchesAtTheOverlapAndClampsToBothEdges() {
        let menu = CGRect(origin: CGPoint(x: 200, y: 300), size: size)
        func anchor(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            let frame = CGRect(x: 250, y: y, width: 200, height: 80)
            return LoomMenuPlacement.topPanelAnchor(menu: menu, frame: frame, cursor: CGPoint(x: x, y: 420))
        }
        XCTAssertEqual(anchor(240, 400), .zero)
        XCTAssertEqual(anchor(480, 399.5), CGPoint(x: 200, y: 80))
        XCTAssertEqual(anchor(300, 410), CGPoint(x: 50, y: 0))
    }

    func testAppearanceOriginFlipsBeforeClampingAndUsesTheLayerAnchor() {
        let bounds = CGRect(x: 0, y: 0, width: 200, height: 100)
        let pivot = CGPoint(x: 0.25, y: 0.5)
        let anchor = CGPoint(x: 220, y: 25)
        XCTAssertEqual(LoomMenuPlacement.appearanceOrigin(anchor: anchor, bounds: bounds, anchorPoint: pivot, flipped: false),
                       CGPoint(x: 150, y: -25))
        XCTAssertEqual(LoomMenuPlacement.appearanceOrigin(anchor: anchor, bounds: bounds, anchorPoint: pivot, flipped: true),
                       CGPoint(x: 150, y: 25))
    }

    func testResizingKeepsTheTopLeftCornerAndAddsInsetsAroundTheContent() {
        let old = CGRect(origin: CGPoint(x: -50, y: 300), size: size)
        let frame = LoomMenuPlacement.resizedFrame(old, content: CGSize(width: 120, height: 180))
        XCTAssertEqual(frame, CGRect(x: -50, y: 220, width: 160, height: 220))
    }

    func testOnlyTheResizedMenuIsRaisedToTheLowerScreenEdge() {
        let frame = CGRect(origin: CGPoint(x: 70, y: 20), size: size)
        XCTAssertEqual(LoomMenuPlacement.constrained(frame, to: visible, topPanel: false).origin, CGPoint(x: 100, y: 50))
        XCTAssertEqual(LoomMenuPlacement.constrained(frame, to: visible, topPanel: true).origin, CGPoint(x: 100, y: 20))
    }

    func testConstrainedShrinksMenusWiderThanTheVisibleFrame() {
        let wide = CGRect(origin: CGPoint(x: 100, y: 200), size: CGSize(width: 900, height: size.height))
        let clipped = LoomMenuPlacement.constrained(wide, to: visible, topPanel: false)
        XCTAssertEqual(clipped.size.width, visible.width)
        XCTAssertEqual(clipped.maxX, visible.maxX)
    }

    func testSubmenuPlacementStaysInsideANarrowVisibleFrame() {
        let narrow = CGRect(x: 100, y: 50, width: 300, height: 600)
        let parent = CGRect(x: 250, y: 250, width: 120, height: 260)
        let item = CGRect(x: 270, y: 400, width: 80, height: 30)
        let itemSize = CGSize(width: 80, height: 30)
        let proposed = LoomMenuPlacement.submenuFrame(item: item, itemSize: itemSize, size: size, rtl: false)
        let adjusted = LoomMenuPlacement.adjusted(proposed, visible: narrow, fullScreen: false, parent: parent, rtl: false)
        let reach = narrow.insetBy(dx: -LoomMenuPlacement.inset, dy: -LoomMenuPlacement.inset)
        let frame = LoomMenuPlacement.constrained(adjusted, to: reach, topPanel: false)
        XCTAssertLessThanOrEqual(frame.maxX, reach.maxX + 0.5)
        XCTAssertGreaterThanOrEqual(frame.minX, reach.minX - 0.5)
    }

    func testAMenuTurnsBackAtTheEdgeOfItsWindow() {
        XCTAssertEqual(LoomMenuPlacement.fit(40, length: 120, limit: 400), 40)
        XCTAssertEqual(LoomMenuPlacement.fit(350, length: 120, limit: 400), 230)
        XCTAssertEqual(LoomMenuPlacement.fit(80, length: 120, limit: 150, margin: 4), 26)
    }

    func testFlippedTopPanelContentCentersHorizontally() {
        let frame = CGRect(x: 0, y: 0, width: 200, height: 110)
        XCTAssertEqual(LoomMenuPlacement.topPanelContentFrame(in: frame, content: CGSize(width: 120, height: 40), extra: 30, flipped: true),
                       CGRect(x: 40, y: 40, width: 120, height: 40))
    }
}
