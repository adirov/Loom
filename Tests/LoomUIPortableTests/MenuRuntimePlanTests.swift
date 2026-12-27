import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class MenuRuntimePlanTests: XCTestCase {
    func testHeightsAndTimings() {
        XCTAssertEqual(LoomMenuLayout.minWidth, 100)
        XCTAssertEqual(LoomMenuPresenter.AppearMode.click.maxHeight, 600)
        XCTAssertEqual(LoomMenuPresenter.AppearMode.hover.maxHeight, 288)
        XCTAssertEqual(LoomMenuPresenter.submenuDelay, 0.157)
        XCTAssertEqual(LoomMenuPresenter.submenuCancelDelay, 0.1)
        XCTAssertEqual(LoomMenuPresenter.searchReset, 0.3)
        XCTAssertEqual(LoomMenuPresenter.hoverDelay, 0.5)
    }

    func testAMenuScrollsOnlyWhenItIsTallerThanItsLimit() throws {
        let document = try LoomCompiler.compile("state scrolls = false\nRect().frame(width: 120, height: 300).opacity(scrolls ? 1 : 0.5)")
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), trust: .app)
        for (limit, scrolls) in [(600, false), (200, true), (200, true), (600, false)] as [(CGFloat, Bool)] {
            XCTAssertEqual(LoomMenuLayout.measure(view, maxHeight: limit, screenHeight: 900, screenWidth: 900), CGSize(width: 120, height: min(300, limit)))
            XCTAssertEqual(view.runtime.value(of: "scrolls"), .bool(scrolls))
        }
    }

    func testMeasureCapsWideContentToTheScreenWidthAndStillScrollsWhenNeeded() throws {
        let document = try LoomCompiler.compile("state scrolls = false\nRect().frame(width: 400, height: 300).opacity(scrolls ? 1 : 0.5)")
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), trust: .app)
        XCTAssertEqual(LoomMenuLayout.measure(view, maxHeight: 600, screenHeight: 900), CGSize(width: 400, height: 300))
        XCTAssertEqual(LoomMenuLayout.measure(view, maxHeight: 600, screenHeight: 900, screenWidth: 350), CGSize(width: 150, height: 300))
        XCTAssertEqual(view.runtime.value(of: "scrolls"), .bool(false))
        XCTAssertEqual(LoomMenuLayout.measure(view, maxHeight: 200, screenHeight: 900, screenWidth: 350), CGSize(width: 150, height: 200))
        XCTAssertEqual(view.runtime.value(of: "scrolls"), .bool(true))
    }

    func testAMenuWhoseRowsFillTheWidthIsNotAsWideAsTheScreen() throws {
        let document = try LoomCompiler.compile("HStack(spacing: 0) { Rect().frame(width: 120, height: 30) Spacer() }")
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), trust: .app)
        XCTAssertEqual(LoomMenuLayout.measure(view, maxHeight: 600, screenHeight: 900, screenWidth: 900), CGSize(width: 120, height: 30))
    }
}
