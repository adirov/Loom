import Foundation
@testable import LoomCore
import XCTest

final class TextActionAndQuoteRulesTests: XCTestCase {
    func testTextActionHandlerAndIdentity() throws {
        let root = Element(node: 0, kind: .vstack)
        root.updateStyle { $0.onTextAction = 9 }
        let mid = Element(node: 1, kind: .vstack)
        mid.parent = root
        let leaf = Element(node: 2, kind: .text)
        leaf.parent = mid
        let other = Element(node: 3, kind: .text)

        let found = try XCTUnwrap(LoomTextActionRules.handler(of: leaf))
        XCTAssertTrue(found.owner === root)
        XCTAssertEqual(found.action, 9)
        XCTAssertNil(LoomTextActionRules.handler(of: other))

        var hit = LoomTextActionHit(element: leaf, index: 1, id: "open")
        XCTAssertTrue(hit.isSame(as: LoomTextActionHit(element: leaf, index: 1, id: "open")))
        for changed in [LoomTextActionHit(element: leaf, index: 2, id: "open"), LoomTextActionHit(element: leaf, index: 1, id: "copy"), LoomTextActionHit(element: other, index: 1, id: "open"), nil] {
            XCTAssertFalse(hit.isSame(as: changed))
        }
        hit.element = nil
        XCTAssertFalse(hit.isSame(as: hit))
    }

    func testTextActionFirstHitPrefersAreasAndHoverTransitions() throws {
        struct Item {
            let isArea: Bool
            let frame: CGRect
        }
        let items = [
            Item(isArea: false, frame: CGRect(x: 0, y: 0, width: 100, height: 20)),
            Item(isArea: true, frame: CGRect(x: 10, y: 0, width: 20, height: 20)),
            Item(isArea: true, frame: CGRect(x: 15, y: 0, width: 20, height: 20))
        ]
        let inside = CGPoint(x: 18, y: 10)
        let areaHit = try XCTUnwrap(LoomTextActionRules.firstHit(in: items, isArea: \.isArea) { _, item in item.frame.contains(inside) ? item.frame : nil })
        XCTAssertEqual(areaHit.index, 1)
        let outside = CGPoint(x: 50, y: 10)
        let rangeHit = try XCTUnwrap(LoomTextActionRules.firstHit(in: items, isArea: \.isArea) { _, item in item.frame.contains(outside) ? item.frame : nil })
        XCTAssertEqual(rangeHit.index, 0)
        XCTAssertNil(LoomTextActionRules.firstHit(in: items, isArea: \.isArea) { _, item in item.frame.contains(CGPoint(x: 200, y: 10)) ? item.frame : nil })

        let frame = CGRect(x: 4, y: 8, width: 20, height: 12)
        XCTAssertEqual(LoomTextActionRules.arguments(phase: "tap", id: "mention", payload: .int(42), frame: frame), [.string("tap"), .string("mention"), .int(42), .double(4), .double(8), .double(20), .double(12)])
        XCTAssertNil(LoomTextActionRules.hoverTransition(from: nil as Int?, to: nil, isSame: { $0 == $1 }))
        XCTAssertNil(LoomTextActionRules.hoverTransition(from: 2, to: 2, isSame: { $0 == $1 }))
        let entered = try XCTUnwrap(LoomTextActionRules.hoverTransition(from: nil as Int?, to: 1, isSame: { $0 == $1 }))
        XCTAssertNil(entered.exit)
        XCTAssertEqual(entered.enter, 1)
        let switched = try XCTUnwrap(LoomTextActionRules.hoverTransition(from: 1, to: 2, isSame: { $0 == $1 }))
        XCTAssertEqual(switched.exit, 1)
        XCTAssertEqual(switched.enter, 2)
        let exited = try XCTUnwrap(LoomTextActionRules.hoverTransition(from: 2, to: nil, isSame: { $0 == $1 }))
        XCTAssertEqual(exited.exit, 2)
        XCTAssertNil(exited.enter)
    }

    func testQuoteMetricsAndStripeGeometry() {
        let frame = CGRect(x: 10, y: 20, width: 120, height: 60)
        XCTAssertEqual(TextQuoteMetrics.backgroundAlpha(code: false), 0.1)
        XCTAssertEqual(TextQuoteMetrics.backgroundAlpha(code: true), 0.25)
        XCTAssertEqual(TextQuoteMetrics.headerFillAlpha, 0.2)
        XCTAssertTrue(TextQuoteMetrics.opensHeader(link: "https://example.org", header: "Title"))
        XCTAssertFalse(TextQuoteMetrics.opensHeader(link: "https://example.org", header: ""))
        XCTAssertFalse(TextQuoteMetrics.opensHeader(link: "https://example.org", header: nil))
        XCTAssertFalse(TextQuoteMetrics.opensHeader(link: nil, header: "Title"))
        XCTAssertNil(TextQuoteMetrics.headerFrame(in: frame, hasHeader: false))
        XCTAssertEqual(TextQuoteMetrics.headerFrame(in: frame, hasHeader: true), CGRect(x: 10, y: 20, width: 120, height: TextQuoteMetrics.headerBar))
        XCTAssertEqual(TextQuoteMetrics.barFrame(in: frame), CGRect(x: 10, y: 20, width: TextQuoteMetrics.bar, height: 60))
        XCTAssertEqual(TextQuoteMetrics.barFrame(in: frame, width: 5), CGRect(x: 10, y: 20, width: 5, height: 60))
        XCTAssertEqual(TextQuoteMetrics.headerOrigin(in: frame, ascent: 10, height: 14), CGPoint(x: 10 + TextQuoteMetrics.headerInset, y: 20 + TextQuoteMetrics.headerBaseline(ascent: 10, height: 14)))

        let shortBar = CGRect(x: 0, y: 0, width: 3, height: 4)
        let tallBar = CGRect(x: 10, y: 20, width: 3, height: 60)
        XCTAssertEqual(TextQuoteStripes.radius(shortBar), 2)
        XCTAssertEqual(TextQuoteStripes.radius(shortBar, maxRadius: 5), 2)
        XCTAssertEqual(TextQuoteStripes.radius(tallBar), TextQuoteMetrics.radius)
        XCTAssertEqual(TextQuoteStripes.radius(tallBar, maxRadius: 5), 5)

        let stripes = TextQuoteStripes(secondaryAlpha: TextQuoteStripes.monochromeBaseAlpha, hasTertiary: false)
        XCTAssertTrue(stripes.isMonochrome)
        XCTAssertEqual(stripes.parallelogram(34, in: tallBar), [CGPoint(x: 10, y: 37), CGPoint(x: 13, y: 34), CGPoint(x: 13, y: 43), CGPoint(x: 10, y: 46)])
        XCTAssertEqual(stripes.shape(34, in: tallBar), stripes.parallelogram(34, in: tallBar))
        for point in stripes.shape(16, in: shortBar) {
            XCTAssertGreaterThanOrEqual(point.x, shortBar.minX - 1e-9)
            XCTAssertLessThanOrEqual(point.x, shortBar.maxX + 1e-9)
            XCTAssertGreaterThanOrEqual(point.y, shortBar.minY - 1e-9)
            XCTAssertLessThanOrEqual(point.y, shortBar.maxY + 1e-9)
        }
    }
}
