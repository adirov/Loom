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
        func style(rightToLeft: Bool) -> LoomCompactSegmentStyle {
            LoomCompactSegmentStyle(height: 26, fontSize: 12, minimumSlotWidth: 62, titleInset: 11, selectionInset: 2, springDuration: 0.35, track: .token("surface"), selection: .token("card"), inactiveText: .token("secondary"), rightToLeft: rightToLeft)
        }
        var theme = LoomTheme.dark
        theme.compactSegmentStyle = style(rightToLeft: false)
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 400, height: 150))
        let page = try XCTUnwrap(view.rustPage), root = try XCTUnwrap(view.layer)
        page.reducesMotion = false
        view.updateNow()
        let frame = view.rect(of: try XCTUnwrap(view.element(id: "styled"))), tabs = view.rect(of: try XCTUnwrap(view.element(id: "tabs")))
        func all(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(all) }
        func mounted(_ area: CGRect) -> [(layer: CALayer, frame: CGRect)] {
            all(root).map { ($0, $0.convert($0.bounds, to: root)) }.filter { $0.1.width > 0 && area.contains($0.1) }.map { ($0.0, $0.1.offsetBy(dx: -area.minX, dy: -area.minY)) }
        }
        func fills() -> [(layer: CALayer, frame: CGRect)] { page.flushPendingSync(); return mounted(frame).filter { $0.layer.backgroundColor != nil } }
        func bytes(_ color: CGColor?) -> [UInt8] { (color?.components ?? []).map { UInt8(($0 * 255).rounded()) } }
        func inks() -> [[UInt8]] {
            mounted(frame).compactMap(\.layer.contents).map { pixels($0 as! CGImage) }.map { image in stride(from: 0, to: image.count, by: 4).map { Array(image[$0..<$0 + 4]) }.max { $0[3] < $1[3] } ?? [] }
        }
        let text = bytes(theme.colors["text"]), secondary = bytes(theme.colors["secondary"]), labels = mounted(frame).filter { $0.layer.sublayers?.first?.contents != nil }.map(\.frame)
        var slots = view.segmentFrames(id: "styled"), picks: [Int] = []
        view.onSegmentPick = { _, index in picks.append(index) }
        guard slots.count == 3, labels.count == 3, fills().count == 2 else { return XCTFail("\(frame) \(slots) \(labels) \(fills().map(\.frame))") }
        XCTAssertEqual([tabs.height, frame.height], [30, 26])
        XCTAssertEqual(slots[0], CGRect(x: 0, y: 0, width: 62, height: 26))
        XCTAssertEqual(slots.map(\.width), [62, labels[1].width + 22, labels[2].width + 22])
        XCTAssertGreaterThan(slots[1].width, slots[2].width)
        XCTAssertEqual(frame.width, slots[2].maxX)
        XCTAssertEqual(fills().map(\.frame), [CGRect(origin: .zero, size: frame.size), CGRect(x: 2, y: 2, width: 58, height: 22)])
        XCTAssertEqual(try segmentSelection(view, "styled").frame, fills()[1].frame)
        XCTAssertEqual(fills().map { bytes($0.layer.backgroundColor) }, [bytes(theme.colors["surface"]), bytes(theme.colors["card"])])
        XCTAssertEqual(inks(), [text, secondary, secondary])
        XCTAssertEqual([frame, tabs].map { area in mounted(area).contains { $0.layer is LoomGlassLayer } }, [false, true])
        let boundary = CGPoint(x: frame.minX + slots[0].maxX + 1, y: frame.minY + 8)
        view.mouseDown(with: event(view, .leftMouseDown, boundary))
        XCTAssertEqual(fills()[1].frame, slots[1].insetBy(dx: 2, dy: 2))
        XCTAssertEqual(inks(), [secondary, text, secondary])
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: boundary.x, y: frame.minY + 70)))
        XCTAssertEqual(try segmentSelection(view, "styled").index, 0)
        click(view, boundary)
        XCTAssertEqual(picks, [1])
        set(view, "selected", .int(1))
        XCTAssertEqual(try XCTUnwrap(fills()[1].layer.animation(forKey: "transform.translation.x")).duration, 0.35, accuracy: 0.0001)
        page.reducesMotion = true
        set(view, "selected", .int(0))
        XCTAssertEqual(fills()[1].frame, slots[0].insetBy(dx: 2, dy: 2))
        XCTAssertNil(fills()[1].layer.animationKeys())
        theme.compactSegmentStyle = style(rightToLeft: true)
        view.update(theme: LoomUIContext(theme: theme, localize: { $0 }))
        view.updateNow()
        slots = view.segmentFrames(id: "styled")
        XCTAssertEqual(slots.map(\.minX), [212, 86, 0])
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: frame.minX + slots[0].midX, y: frame.minY + 13)))
        let point = CGPoint(x: frame.minX + slots[2].midX, y: frame.minY + 13)
        view.mouseDragged(with: event(view, .leftMouseDragged, point))
        view.mouseUp(with: event(view, .leftMouseUp, point))
        XCTAssertEqual(picks, [1, 2])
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
