import AppKit
import LoomCore
@testable import LoomCompiler
@testable import LoomTools
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class SegmentsWidthTests: XCTestCase {
    func testThemedCompactSegmentsUseIndividualWidthsAndKeepTheirSelectionSpring() throws {
        let source = """
        state selected = 0
        VStack(alignment: .leading) {
            Segments(titles: ["Auto", "Chat Completions", "Responses"], selected: selected, compact: true).id("styled")
            Segments(titles: ["A", "B"], selected: 0, compact: true, overlapping: true).id("tabs")
        }
        """
        var theme = LoomTheme.dark
        theme.compactSegmentStyle = LoomCompactSegmentStyle(
            height: 26, fontSize: 12, minimumSlotWidth: 62, titleInset: 11, selectionInset: 2, springDuration: 0.35,
            track: .token("surface"), selection: .token("card"), inactiveText: .token("secondary")
        )
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: theme, localize: { $0 }),
                            frame: NSRect(x: 0, y: 0, width: 400, height: 150))
        view.updateNow()
        let styled = try XCTUnwrap(view.element(id: "styled"))
        let segments = try XCTUnwrap(styled.renderObject as? SegmentsLayer)
        let tabs = try XCTUnwrap(view.element(id: "tabs"))
        XCTAssertEqual(view.rect(of: tabs).height, 30)
        XCTAssertEqual(view.rect(of: styled).height, 26)
        XCTAssertEqual(segments.slotFrames[0], CGRect(x: 0, y: 0, width: 62, height: 26))
        XCTAssertEqual(segments.selectionLayer.frame, CGRect(x: 2, y: 2, width: 58, height: 22))
        XCTAssertGreaterThan(segments.slotFrames[1].width, segments.slotFrames[2].width)
        XCTAssertEqual(view.rect(of: styled).width, segments.slotFrames[2].maxX)
        XCTAssertEqual(segments.backgroundColor, theme.colors["surface"])
        XCTAssertEqual(segments.selectionLayer.backgroundColor, theme.colors["card"])
        XCTAssertNil(segments.surface?.glass)
        XCTAssertNil(segments.lens.layers)

        let previousColor = try XCTUnwrap(segments.labelLayers[1].contents)
        let segmentBoundary = CGPoint(x: segments.slotFrames[0].maxX + 1, y: 8)
        segments.press(at: segmentBoundary)
        XCTAssertEqual(segments.selectionLayer.frame, segments.slotFrames[1].insetBy(dx: 2, dy: 2))
        XCTAssertFalse((segments.labelLayers[1].contents as AnyObject?) === (previousColor as AnyObject))
        XCTAssertNil(segments.release(at: CGPoint(x: segmentBoundary.x, y: 70)))
        XCTAssertEqual(segments.selectedIndex, 0)

        hold(LoomSelectionLens.reduceMotion, { false }) { LoomSelectionLens.reduceMotion = $0 }
        segments.press(at: segmentBoundary)
        XCTAssertEqual(segments.release(at: segmentBoundary)?.index, 1)
        view.runtime.set("selected", .int(1))
        view.updateNow()
        let spring = try XCTUnwrap(segments.selectionLayer.animation(forKey: "position") as? CASpringAnimation)
        XCTAssertEqual(spring.duration / Double(spring.speed), 0.35, accuracy: 0.0001)

        LoomSelectionLens.reduceMotion = { true }
        view.runtime.set("selected", .int(0))
        view.updateNow()
        XCTAssertNil(segments.selectionLayer.animation(forKey: "position"))

        theme.compactSegmentStyle = LoomCompactSegmentStyle(
            height: 26, fontSize: 12, minimumSlotWidth: 62, titleInset: 11, selectionInset: 2, springDuration: 0.35,
            track: .token("surface"), selection: .token("card"), inactiveText: .token("secondary"), rightToLeft: true
        )
        view.update(theme: LoomUIContext(theme: theme, localize: { $0 }))
        view.updateNow()
        let mirrored = try XCTUnwrap(styled.renderObject as? SegmentsLayer)
        let slots = mirrored.slotFrames
        XCTAssertEqual(slots[0].maxX, mirrored.bounds.width)
        XCTAssertEqual(slots[2].minX, 0)
        mirrored.press(at: CGPoint(x: slots[0].midX, y: 13))
        let point = CGPoint(x: slots[2].midX, y: 13)
        mirrored.drag(to: point)
        XCTAssertEqual(mirrored.release(at: point)?.index, 2)
    }

    func testRightToLeftViewsStartSegmentsAtTheTrailingEdge() throws {
        let source = """
        VStack(alignment: .leading) {
            Segments(titles: ["One", "Two", "Three"], selected: 0).frame(width: 300).id("plain")
            Segments(titles: ["A", "B"], selected: 0, compact: true, overlapping: true).id("tabs")
        }
        """
        let normal = try rendered(source, width: 400, height: 150), view = try loomView(source, width: 400, height: 150)
        view.userInterfaceLayoutDirection = .rightToLeft
        view.updateNow()
        let frame = view.rect(of: try XCTUnwrap(view.element(id: "plain"))), tabs = view.rect(of: try XCTUnwrap(view.element(id: "tabs")))
        let ltr = normal.segmentFrames(id: "plain"), rtl = view.segmentFrames(id: "plain")
        let ltrTabs = normal.segmentFrames(id: "tabs"), rtlTabs = view.segmentFrames(id: "tabs")
        guard ltr.count == 3, rtl.count == 3, ltrTabs.count == 2, rtlTabs.count == 2 else { return XCTFail("Missing segment slots") }
        let left = try XCTUnwrap(segmentSelection(normal, "plain").frame).midX
        let right = try XCTUnwrap(segmentSelection(view, "plain").frame).midX
        XCTAssertLessThan(ltr[0].minX, ltr[2].minX)
        XCTAssertEqual(rtl[0].maxX, frame.width - ltr[0].minX)
        XCTAssertGreaterThan(rtl[0].minX, rtl[2].minX)
        XCTAssertEqual(right, frame.width - left, accuracy: 0.5)
        XCTAssertEqual(rtlTabs[0].maxX, tabs.width - ltrTabs[0].minX)
        var picks: [Int] = []
        view.onSegmentPick = { _, index in picks.append(index) }
        for slot in rtl { click(view, CGPoint(x: frame.minX + slot.midX, y: frame.minY + slot.midY)) }
        XCTAssertEqual(picks, [0, 1, 2])
    }

    func testDefaultWidthFitsLongTitlesAndKeepsExplicitWidths() throws {
        let url = try temporaryFolder()
        try """
        state t = 0
        VStack(alignment: .leading, spacing: 8) {
            Segments(titles: ["All", "Missed", "Channels"], selected: t).id("long")
            Segments(titles: ["A", "B"], selected: t).id("short")
            Segments(titles: ["All", "Missed", "Channels"], selected: t).fillWidth().id("fill")
            Segments(titles: ["All", "Missed", "Channels"], selected: t).frame(width: 150).id("fixed")
            Segments(titles: ["Themes & Wallpapers", "Zones & Account", "Localization"], selected: t, compact: true).id("wide")
        }
        """.write(to: url.appendingPathComponent("s.loom"), atomically: true, encoding: .utf8)
        try """
        test "widths" {
            expect(element("long").frame.width > 210 && element("long").frame.width < 400)
            expect(element("short").frame.width == 142)
            expect(element("fill").frame.width == 400)
            expect(element("fixed").frame.width == 150)
            expect(element("wide").frame.width == 400)
        }
        """.write(to: url.appendingPathComponent("s.test.loom"), atomically: true, encoding: .utf8)
        let report = try LoomDeveloperTools().test(url.appendingPathComponent("s.loom"))
        XCTAssertEqual(report.passed, 1, "\(report.tests.compactMap(\.error))")
    }

    func testHugeSelectionDoesNotCrashSelectionOrGlassSegments() throws {
        let enabled = LoomMetalGlass.enabled
        defer { LoomMetalGlass.enabled = enabled }
        LoomMetalGlass.enabled = true
        let source = """
        state selected = 0.0
        VStack {
            Segments(titles: ["A", "B"], selected: selected).id("plain")
            Segments(titles: ["A", "B"], selected: selected, glassSize: "regular").id("glass")
        }
        """
        let view = try loomView(source, width: 300, height: 120)
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        set(view, "selected", .double(1e300))
        XCTAssertTrue(view.automationSelect(try XCTUnwrap(view.element(id: "plain")), index: 0))
    }

    func testPickingTheTitleThatIsShownIsNoChange() throws {
        for (value, index, picks) in [(1, 1, ".."), (5, 2, ".."), (-3, 0, ".."), (-1, 0, "0.0.")] {
            let view = try rendered("""
            state picks = ""
            Segments(titles: ["All", "Missed", "Out"], selected: \(value)).onChange { picks = picks + "\\(newValue)" }.onTap { picks = picks + "." }.id("tabs")
            """, width: 300, height: 120)
            let segments = try XCTUnwrap(view.element(id: "tabs"))
            XCTAssertTrue(view.segmentActions(for: segments)[index].handler())
            XCTAssertTrue(view.automationSelect(segments, index: index))
            XCTAssertEqual(view.runtime.value(of: "picks"), .string(picks), "\(value)")
        }
    }

    func testANegativeSelectionShowsNoPillAndEverySegmentCanBePicked() throws {
        let source = """
        state tab = -1
        VStack { Segments(titles: ["All", "Missed", "Out"], selected: tab).onChange { tab = newValue }.id("tabs") }
        """
        let view = try rendered(source, width: 300, height: 120)
        let frame = view.rect(of: try XCTUnwrap(view.element(id: "tabs")))
        let first = CGPoint(x: frame.minX + (try XCTUnwrap(view.segmentFrames(id: "tabs").first)).midX, y: frame.minY + 20)
        var picks: [Int] = []
        view.onSegmentPick = { _, index in picks.append(index) }
        XCTAssertNil(try segmentSelection(view).index)
        XCTAssertNil(try segmentSelection(view).frame)
        view.mouseDown(with: event(view, .leftMouseDown, first))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: first.x, y: frame.minY + 90)))
        XCTAssertTrue(picks.isEmpty)
        XCTAssertNil(try segmentSelection(view).frame)
        click(view, first)
        XCTAssertEqual(picks, [0])
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
        set(view, "tab", .int(2))
        XCTAssertEqual(try segmentSelection(view).index, 2)
        XCTAssertNotNil(try segmentSelection(view).frame)
        set(view, "tab", .int(-1))
        XCTAssertNil(try segmentSelection(view).index)
        XCTAssertNil(try segmentSelection(view).frame)
    }
}
