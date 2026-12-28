import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class WheelGuardTests: PagerSwipeTestCase {
    private func pagerSource(_ overlay: String) -> String {
        """
        state page = 0
        ZStack(alignment: .top) {
            Pager(selection: $page) {
                ScrollView { VStack(spacing: 0) { for i in range(30) { Text("a\\(i)").frame(height: 40) } } }.id("p0")
                ScrollView { VStack(spacing: 0) { for i in range(30) { Text("b\\(i)").frame(height: 40) } } }.id("p1")
            }.fillWidth().fillHeight().id("pager")
            \(overlay)
        }.fillWidth().fillHeight()
        """
    }

    private func element(_ view: LoomView, _ id: String) throws -> Element { try XCTUnwrap(view.element(id: id)) }

    private let overStrip = CGPoint(x: 200, y: 20)
    private let overPages = CGPoint(x: 200, y: 200)

    func testASwipeOverABlockingStripDoesNotPageButOverThePagesItDoes() throws {
        let view = try make(pagerSource("Rect().frame(height: 40).fillWidth().blocksPaging().id(\"strip\")"))
        let pager = try element(view, "pager")
        swipe(view, at: overStrip)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 0)
        XCTAssertEqual(pager.scrollOffset.x, 0)
        XCTAssertNil(try element(view, "p1").renderObject)
        swipe(view, at: overPages)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)
    }

    func testABlockingContainerBlocksPagingOverItsChildren() throws {
        let view = try make(pagerSource("ZStack { Rect().frame(height: 40).fillWidth().id(\"inner\") }.frame(height: 40).fillWidth().blocksPaging().id(\"strip\")"))
        swipe(view, at: overStrip)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 0)
        swipe(view, at: overPages)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)
    }

    func testWithoutTheModifierOrWithItOffTheStripPages() throws {
        for overlay in ["Rect().frame(height: 40).fillWidth().id(\"strip\")", "Rect().frame(height: 40).fillWidth().blocksPaging(false).id(\"strip\")"] {
            let view = try make(pagerSource(overlay))
            swipe(view, at: overStrip)
            XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1, overlay)
        }
    }

    func testABlockingViewBelowThePagerDoesNotBlockIt() throws {
        let source = """
        state page = 0
        ZStack(alignment: .top) {
            Rect().frame(height: 40).fillWidth().blocksPaging().id("under")
            Pager(selection: $page) {
                Rect().id("p0")
                Rect().id("p1")
            }.fillWidth().fillHeight().id("pager")
        }.fillWidth().fillHeight()
        """
        let view = try make(source)
        swipe(view, at: overStrip)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)
    }

    func testOnlyADocumentThatUsesTheModifiersTurnsTheGuardsOn() throws {
        let plain = LoomRuntime(document: try LoomCompiler.compile(pagerSource("Rect().frame(height: 40).fillWidth()")))
        XCTAssertFalse(plain.hasBlocksPaging)
        XCTAssertFalse(plain.hasSwallowsScroll)
        let blocking = LoomRuntime(document: try LoomCompiler.compile(pagerSource("Rect().frame(height: 40).fillWidth().blocksPaging()")))
        XCTAssertTrue(blocking.hasBlocksPaging)
        XCTAssertFalse(blocking.hasSwallowsScroll)
        let swallowing = LoomRuntime(document: try LoomCompiler.compile(pagerSource("Rect().frame(height: 40).fillWidth().swallowsScroll()")))
        XCTAssertFalse(swallowing.hasBlocksPaging)
        XCTAssertTrue(swallowing.hasSwallowsScroll)
    }

    func testOnlyTheFlaggedViewBlocksSoTheMarginsAroundItStillPage() throws {
        let overlay = "ZStack { Rect().frame(width: 100, height: 40).blocksPaging().id(\"pill\") }.fillWidth().frame(height: 40).id(\"strip\")"
        let view = try make(pagerSource(overlay))
        swipe(view, at: CGPoint(x: 200, y: 20))
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 0)
        swipe(view, at: CGPoint(x: 20, y: 20))
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 1)
    }

    func testTheModifiersSurviveTheBinaryFormat() throws {
        let compiled = try LoomCompiler.compile(pagerSource("Rect().frame(height: 40).fillWidth().blocksPaging().swallowsScroll().id(\"strip\")"))
        let decoded = try Document(data: compiled.encoded())
        XCTAssertEqual(decoded, compiled)
        let view = LoomView(document: decoded, frame: NSRect(x: 0, y: 0, width: 400, height: 330))
        view.updateNow()
        let strip = try element(view, "strip")
        XCTAssertTrue(strip.style.blocksPaging)
        XCTAssertTrue(strip.style.swallowsScroll)
        XCTAssertFalse(try element(view, "pager").style.blocksPaging)
    }

    private func scrollSource(_ overlay: String) -> String {
        """
        ZStack(alignment: .top) {
            ScrollView { VStack(spacing: 0) { for i in range(60) { Text("Row \\(i)").frame(height: 40).fillWidth() } } }.id("list")
            \(overlay)
        }.fillWidth().fillHeight()
        """
    }

    private func scrollBy(_ view: LoomView, _ dy: Int32, at p: CGPoint) {
        view.scrollWheel(with: wheel(dy: dy, phase: WheelGuardTests.began, ms: 0), at: p)
        for i in 1...4 { view.scrollWheel(with: wheel(dy: dy, phase: WheelGuardTests.changed, ms: UInt64(16 * i)), at: p) }
        view.scrollWheel(with: wheel(phase: WheelGuardTests.ended, ms: 100), at: p)
        view.layerScrollMotion.flush()
        WheelGuardTests.clock += 10_000_000_000
    }

    func testAnOverlayThatSwallowsScrollStopsTheWheelOverItOnly() throws {
        let view = try make(scrollSource("Rect().frame(height: 100).fillWidth().onTap {}.swallowsScroll().id(\"cover\")"))
        let list = try element(view, "list")
        scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
        XCTAssertEqual(list.scrollOffset.y, 0)
        scrollBy(view, -40, at: CGPoint(x: 200, y: 250))
        XCTAssertGreaterThan(list.scrollOffset.y, 0)
    }

    func testSwallowingAlsoCoversTheChildrenOfTheOverlay() throws {
        let view = try make(scrollSource("ZStack { Text(\"x\").frame(height: 100).fillWidth().id(\"inner\") }.frame(height: 100).fillWidth().swallowsScroll().id(\"cover\")"))
        let list = try element(view, "list")
        scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
        XCTAssertEqual(list.scrollOffset.y, 0)
    }

    func testAnOverlayWithoutTheModifierOrWithItOffLetsTheWheelThrough() throws {
        for overlay in ["Rect().frame(height: 100).fillWidth().onTap {}.id(\"cover\")", "Rect().frame(height: 100).fillWidth().onTap {}.swallowsScroll(false).id(\"cover\")"] {
            let view = try make(scrollSource(overlay))
            let list = try element(view, "list")
            scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
            XCTAssertGreaterThan(list.scrollOffset.y, 0, overlay)
        }
    }

    func testASwallowingOverlayStopsPagerSwipesUnderIt() throws {
        let view = try make(pagerSource("Rect().frame(height: 400).fillWidth().onTap {}.swallowsScroll().id(\"cover\")"))
        swipe(view, at: overPages)
        XCTAssertEqual(view.runtime.value(of: "page")?.asInt, 0)
    }

    func testAnOverlayThatAppearsAndDisappearsFollowsTheCondition() throws {
        let source = """
        state shown = true
        ZStack(alignment: .top) {
            ScrollView { VStack(spacing: 0) { for i in range(60) { Text("Row \\(i)").frame(height: 40).fillWidth() } } }.id("list")
            if shown { Rect().frame(height: 100).fillWidth().onTap {}.swallowsScroll().id("cover") }
        }.fillWidth().fillHeight()
        """
        let view = try make(source)
        let list = try element(view, "list")
        scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
        XCTAssertEqual(list.scrollOffset.y, 0)
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
        XCTAssertGreaterThan(list.scrollOffset.y, 0)
    }

    func testTheFlagOnTheOverlayRootStopsTheWheelOverAFillSizeChild() throws {
        let overlay = "ZStack { Rect().onTap {}.id(\"material\"); VStack(spacing: 0) { Spacer() }.fillWidth().fillHeight().id(\"content\") }.frame(height: 100).fillWidth().swallowsScroll().id(\"premium\")"
        let view = try make(scrollSource(overlay))
        let list = try element(view, "list")
        scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
        XCTAssertEqual(list.scrollOffset.y, 0)
        scrollBy(view, -40, at: CGPoint(x: 200, y: 250))
        XCTAssertGreaterThan(list.scrollOffset.y, 0)
    }

    func testAFlagOnlyOnABackgroundRectIsHiddenByAFillSizeSibling() throws {
        let overlay = "ZStack { Rect().onTap {}.swallowsScroll().id(\"material\"); VStack(spacing: 0) { Spacer() }.fillWidth().fillHeight().id(\"content\") }.frame(height: 100).fillWidth().id(\"premium\")"
        let view = try make(scrollSource(overlay))
        let list = try element(view, "list")
        scrollBy(view, -40, at: CGPoint(x: 200, y: 50))
        XCTAssertGreaterThan(list.scrollOffset.y, 0)
    }
}
