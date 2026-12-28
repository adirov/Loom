#if DEBUG && os(macOS)
import AppKit
import LoomCore
@_spi(LoomBench) @testable import LoomUI
import XCTest

final class RustFirstBounceTests: XCTestCase {
    private func withList(rows: Int, opensAtEnd: Bool = false, _ body: (EventStage, Element, () -> CGFloat?) throws -> Void) throws {
        try EventStage.open(.list((0 ..< rows).map { 30 + $0 % 7 * 5 }, opensAtEnd: opensAtEnd)) { stage in
            try body(stage, stage.element(.scroll)) { stage.view.rustPage?.firstVisibleRow()?.place }
        }
    }

    private func pull(_ stage: EventStage, _ scroll: Element, by distance: CGFloat, atEnd: Bool = false) {
        let edge = atEnd ? scroll.maxScrollOffset : 0
        stage.view.layerScrollMotion.place(scroll, edge + distance)
        stage.show()
        XCTAssertEqual(scroll.overscroll, distance)
    }

    private func checkPulls(_ distances: [CGFloat], rows: Int = 300, opensAtEnd: Bool = false) throws {
        try withList(rows: rows, opensAtEnd: opensAtEnd) { stage, scroll, place in
            XCTAssertEqual(scroll.scrollOffset.y, opensAtEnd ? scroll.maxScrollOffset : 0)
            XCTAssertTrue(rows > 3 ? scroll.maxScrollOffset > 1000 : scroll.maxScrollOffset == 0)
            let rest = try XCTUnwrap(place())
            for distance in distances {
                pull(stage, scroll, by: distance, atEnd: opensAtEnd)
                XCTAssertEqual(try XCTUnwrap(place()), rest - distance, "\(distance)")
            }
        }
    }

    func testAFreshListFollowsAPullAtItsTop() throws { try checkPulls([-2, -40, -182, -15, 0]) }
    func testAListOpenedAtItsEndFollowsAPullThere() throws { try checkPulls([2, 40, 182, 15, 0], opensAtEnd: true) }
    func testAListShorterThanItsWindowFollowsAPullBothWays() throws { try checkPulls([-40, 40, -7, 0], rows: 3) }

    func testAListAtItsEndStaysThereWhenItsHeightChanges() throws {
        let up = Array(stride(from: 388, through: 500, by: 8)) as [CGFloat], all = [390, 420, 500, 440, 380] + up + up.reversed(), rest = Array(repeating: 500, count: 40) as [CGFloat]
        for (start, heights, name, sizes) in [("(anchor: .bottom)", [30, 35, 160, 40, 45], "window", all), ("(anchor: .bottom)", [30, 35, 160, 40, 45], "dragged", all), ("(anchor: .bottom)", [30, 35, 160, 40, 45], "inside", all), ("(anchor: .bottom)", [30, 35, 160, 40, 45], "pulled", all),
                                              ("", [40], "window", up), ("", [40], "dragged", up), ("", [40], "inside", up), ("", [40], "pulled", up + rest)] {
            let list = "ScrollView\(start) { List(spacing: 0) { for item in rows key item.id { Rect().fill(item.color).frame(height: item.height).fillWidth() } } }.fillHeight()", inside = name == "inside"
            let page = EventRecording.Page(loom: ["state rows = []", "state bar = \(inside ? 120 : 0)", "VStack(spacing: 0) { \(list); Rect().fill(\"#336699\").fillWidth().frame(height: bar) }"], width: 300, height: 500, rows: 300, heights: heights)
            let reference: [ShownRows] = try swiftDrawing("resize-\(start.isEmpty ? "top" : "bottom")-\(name)")
            let shown = try EventStage.open(page) { stage in
                let scroll = try stage.element(.scroll), view = stage.view
                if !inside { view.window?.setContentSize(CGSize(width: 300, height: 380)) }
                for _ in 0 ..< 4 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false); stage.show() }
                if name == "dragged" { view.viewWillStartLiveResize() }
                if name == "pulled" { for (by, phase) in [(-4, 1), (-60, 2), (-60, 2), (0, 4)] as [(Int32, Int64)] { stage.clock += EventStage.frame; view.scrollWheel(with: wheel(dy: by, phase: phase, at: stage.clock), at: CGPoint(x: 150, y: 200)); stage.show() } }
                return try sizes.map { height in
                    if inside { set(view, "bar", .int(500 - Int(height))) } else { view.window?.setContentSize(CGSize(width: 300, height: height)) }
                    stage.clock += EventStage.frame
                    view.stepGlideReplay(EventStage.frame)
                    stage.show()
                    return try ShownRows(stage)
                }
            }
            XCTAssertEqual(reference.count, sizes.count)
            let differing = zip(shown, reference).enumerated().compactMap { $0.element.0.difference(from: $0.element.1) == nil ? nil : $0.offset }, gaps = zip(sizes, shown).map { $0 - ($1.rows[299]?.upperBound ?? 0) }
            if start.isEmpty, name == "pulled" { XCTAssertTrue(gaps[0] > 20 && gaps.allSatisfy { $0 < 40 } && gaps.last == 0, "\(gaps)") } else { XCTAssertEqual(differing, [], "\(start) \(name)") }
            if name != "pulled" { XCTAssertEqual(gaps, sizes.map { _ in 0 }, "\(start) \(name)") }
        }
    }

    func testAPullThatGoesOverIntoAScrollEndsWhereTheScrollEnds() throws {
        try withList(rows: 300) { stage, scroll, place in
            pull(stage, scroll, by: -40)
            for offset in [10, 300, 25] as [CGFloat] {
                stage.view.layerScrollMotion.place(scroll, offset)
                stage.show()
                let row = try XCTUnwrap(stage.view.rustPage?.firstVisibleRow())
                let above = (0 ..< row.index).reduce(CGFloat(0)) { $0 + CGFloat(30 + $1 % 7 * 5) }
                XCTAssertEqual(row.place, above - offset, accuracy: 0.01, "\(offset)")
            }
        }
    }
}
#endif
