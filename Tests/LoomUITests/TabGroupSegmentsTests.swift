import AppKit
import XCTest
@testable import LoomCore
@testable import LoomUI

final class TabGroupSegmentsTests: XCTestCase {
    private func mount(_ source: String, width: CGFloat = 600, height: CGFloat = 200) throws -> LoomView {
        let view = try loomView(source, width: width, height: height)
        let window = makeWindow(view)
        view.updateNow()
        addTeardownBlock {
            window.contentView = nil
            window.close()
        }
        return view
    }
    private func makeView(overlapping: Bool, hidden: Bool = false) throws -> LoomView {
        let titles = overlapping
            ? #"[["id": "a", "title": "One"], ["id": "b", "title": "Two"], ["id": "c", "title": "Three"]]"#
            : #"["One", "Two", "Three"]"#
        return try mount("""
        state selected = 1
        state hidden = \(hidden)
        VStack(alignment: .leading) {
            HStack(spacing: 0) {
                Segments(titles: \(titles), selected: selected\(overlapping ? ", overlapping: true" : ""))
                    .onChange { selected = newValue }
                    .hidden(hidden)
                    .id("s")
            }.accessibility("Filter", role: "tabGroup").id("group")
            Text("After").id("after")
        }
        """)
    }

    private func group(_ view: LoomView) throws -> NSAccessibilityElement {
        try XCTUnwrap(view.accessibilityChildren()?.compactMap { $0 as? NSAccessibilityElement }.first { $0.accessibilityRole() == .tabGroup })
    }

    private func tabs(_ view: LoomView) throws -> [LoomSegmentAccessibilityItem] {
        try XCTUnwrap(group(view).accessibilityChildren()).compactMap { $0 as? LoomSegmentAccessibilityItem }
    }

    private func assertExpanded(overlapping: Bool) throws {
        let view = try makeView(overlapping: overlapping)
        let group = try group(view)
        XCTAssertEqual(group.accessibilityLabel(), "Filter")
        let children = try XCTUnwrap(group.accessibilityChildren())
        XCTAssertEqual(children.count, 3)
        let items = try tabs(view)
        XCTAssertEqual(items.count, 3)
        XCTAssertEqual(items.map { $0.accessibilityRole() }, Array(repeating: .radioButton, count: 3))
        XCTAssertEqual(items.map { $0.accessibilityLabel() }, ["One", "Two", "Three"])
        XCTAssertEqual(items.map { $0.isAccessibilitySelected() }, [false, true, false])
        XCTAssertEqual(items.map { ($0.accessibilityValue() as? NSNumber)?.intValue }, [0, 1, 0])
        XCTAssertEqual(items.map { $0.isAccessibilityEnabled() }, [true, true, true])
        XCTAssertTrue(items.allSatisfy { ($0.accessibilityParent() as AnyObject?) === group })
        XCTAssertTrue(items.allSatisfy { !$0.accessibilityFrame().isEmpty })
    }

    func testOverlappingSegmentsExposeTheirRadioItemsAsTheTabGroupChildren() throws {
        try assertExpanded(overlapping: true)
    }

    func testDefaultSegmentsExposeTheirRadioItemsAsTheTabGroupChildren() throws {
        try assertExpanded(overlapping: false)
    }

    func testPressingAnItemPicksItsSegment() throws {
        for overlapping in [true, false] {
            let view = try makeView(overlapping: overlapping)
            let items = try tabs(view)
            XCTAssertTrue(items[2].accessibilityPerformPress())
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "selected"), .int(2))
            XCTAssertEqual(try tabs(view).map { $0.isAccessibilitySelected() }, [false, false, true])
        }
    }

    func testTheItemsAreStableAcrossQueries() throws {
        let view = try makeView(overlapping: true)
        let first = try tabs(view)
        let second = try tabs(view)
        XCTAssertEqual(first.count, 3)
        XCTAssertTrue(zip(first, second).allSatisfy { $0 === $1 })
    }

    func testAHiddenSegmentsExposesNoItems() throws {
        for overlapping in [true, false] {
            let view = try makeView(overlapping: overlapping, hidden: true)
            XCTAssertEqual(try tabs(view).count, 0)
        }
    }

    func testTheTabGroupIsTheOnlyElementForItsSegments() throws {
        for overlapping in [true, false] {
            let view = try makeView(overlapping: overlapping)
            let top = try XCTUnwrap(view.accessibilityChildren())
            XCTAssertEqual(top.compactMap { $0 as? LoomSegmentAccessibilityItem }.count, 0)
            XCTAssertEqual(top.compactMap { $0 as? NSAccessibilityElement }.filter { $0.accessibilityRole() == .tabGroup }.count, 1)
        }
    }

    func testAGroupWithoutSegmentsKeepsItsRoleChildren() throws {
        let view = try mount("""
        VStack(alignment: .leading) {
            HStack(spacing: 0) {
                Text("a").accessibility("a", role: "radioButton", value: true)
                Text("b").accessibility("b", role: "radioButton", value: false)
            }.accessibility("Tabs", role: "tabGroup").id("group")
        }
        """, width: 300, height: 100)
        let tabGroup = try group(view)
        let children = try XCTUnwrap(tabGroup.accessibilityChildren()?.compactMap { $0 as? NSAccessibilityElement })
        XCTAssertEqual(children.map { $0.accessibilityLabel() }, ["a", "b"])
        XCTAssertEqual(children.compactMap { $0 as? LoomSegmentAccessibilityItem }.count, 0)
    }

    private func checkSlide(_ view: LoomView, segment index: Int, echo: () -> Void = {}) throws -> CGRect {
        let page = try XCTUnwrap(view.rustPage)
        let element = try XCTUnwrap(view.element(id: "s"))
        let now = Date().timeIntervalSince1970
        page.clock = { now }
        page.reducesMotion = false
        click(view, try XCTUnwrap(page.segmentCenter(element, index: index)).point)
        let start = try segmentSelection(view, "s")
        let target = try XCTUnwrap(view.segmentFrames(id: "s").dropFirst(index).first)
        XCTAssertEqual(start.index, index)
        XCTAssertTrue(start.moving)
        echo()
        view.updateNow()
        XCTAssertEqual(try segmentSelection(view, "s").frame, start.frame)
        page.clock = { now + 0.05 }
        page.backingChanged()
        page.sync(.motion)
        let slide = try segmentSelection(view, "s")
        let frame = try XCTUnwrap(slide.frame)
        XCTAssertEqual(slide.index, index)
        XCTAssertTrue(slide.moving, "the echoed selection must not cut the slide short")
        XCTAssertGreaterThan(frame.midX, try XCTUnwrap(start.frame).midX)
        XCTAssertLessThan(frame.midX, target.midX)
        XCTAssertEqual(view.segmentFrames(id: "s").dropFirst(index).first, target)
        return target
    }

    func testAClickedSegmentKeepsSlidingWhenItsBoundSelectionCatchesUp() throws {
        let view = try makeView(overlapping: false)
        _ = try checkSlide(view, segment: 2)
        XCTAssertEqual(view.runtime.value(of: "selected"), .int(2))
    }

    func testAClickedSegmentKeepsSlidingWhenTheHostEchoesTheSelection() throws {
        let view = try mount("""
        state selected = 1
        state titles = ["For You", "Apps", "Services", "Add-ons"]
        VStack(alignment: .leading) {
            HStack(spacing: 0) {
                Segments(titles: titles, selected: selected, compact: true)
                    .onChange { emit("selectTab", newValue) }
                    .id("s")
                Spacer()
            }
        }
        """)
        var picked: [Value] = []
        view.onEmit = { event, args in
            if event == "selectTab", let index = args.first { picked.append(index) }
        }
        let target = try checkSlide(view, segment: 3) {
            XCTAssertEqual(picked, [.int(3)])
            view.runtime.set("selected", .int(3))
        }
        view.runtime.set("titles", .list(["For You", "Apps · 12", "Services · 4", "VM Add-ons · 2"].map(Value.string)))
        view.updateNow()
        let moved = try segmentSelection(view, "s")
        XCTAssertNotEqual(moved.frame, target)
        XCTAssertEqual(moved.frame, try XCTUnwrap(view.segmentFrames(id: "s").last))
        XCTAssertFalse(moved.moving, "a selection that moves without a pick still jumps")
    }
}
