import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LazyFarJumpTests: XCTestCase {
    static let source = """
    state rows = []
    ScrollView {
        List(spacing: 0) {
            for row in rows key row.key {
                if row.kind == "post" {
                    ZStack(alignment: .topLeading) {
                        Rect().fill(row.color).frame(height: row.height).fillWidth()
                    }.fillWidth().id("row_\\(row.key)")
                } else {
                    ZStack {}.frame(height: row.height).fillWidth().id("stub_\\(row.key)")
                }
            }
        }.fillWidth()
    }.fillWidth().fillHeight()
    """

    struct Feed {
        var heights: [CGFloat]
        var posts: [Bool]

        init(count: Int, posts: Int) {
            var state: UInt64 = 0x9E37_79B9_7F4A_7C15
            heights = (0..<count).map { _ in
                state = state &* 6364136223846793005 &+ 1442695040888963407
                return [96, 132, 203, 427, 473, 577, 160][Int((state >> 33) % 7)]
            }
            self.posts = (0..<count).map { $0 < posts }
        }

        func top(_ index: Int) -> CGFloat { heights[..<index].reduce(0, +) }

        var value: Value {
            .list(heights.indices.map { i in
                .record(["key": .int(i), "kind": .string(posts[i] ? "post" : "stub"), "height": .double(Double(heights[i])),
                         "color": .string(i % 2 == 0 ? "#3366cc" : "#66cc33")])
            })
        }

        mutating func post(_ range: Range<CGFloat>) {
            var y: CGFloat = 0
            for i in heights.indices {
                if y < range.upperBound, y + heights[i] > range.lowerBound { posts[i] = true }
                y += heights[i]
            }
        }
    }

    private func set(_ view: LoomView, _ feed: Feed) {
        view.runtime.set("rows", feed.value)
        view.updateNow()
    }

    func makeView(_ feed: Feed, size: NSSize) throws -> (LoomView, NSWindow) {
        let document = try Document(data: LoomCompiler.compile(LazyFarJumpTests.source).encoded())
        let view = LoomView(document: document, frame: NSRect(origin: .zero, size: size))
        let window = makeWindow(view, style: [.titled])
        view.runtime.rowHeightHint = { _, item in
            guard case let .record(record) = item, let height = record["height"]?.asDouble else { return nil }
            return CGFloat(height)
        }
        set(view, feed)
        return (view, window)
    }

    func pump(_ view: LoomView, seconds: Double) {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline || view.hasPendingPrefetch && Date() < deadline.addingTimeInterval(5) {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.004))
        }
    }

    private func paintRows(_ view: LoomView, _ list: Element) throws -> Range<Int> {
        view.rustPage?.flushPendingSync()
        var r = try XCTUnwrap(view.runtime.pageSession?.handle?.observe([.string("paintRows"), .int(Int(list.node))]))
        return try XCTUnwrap(r.count())..<XCTUnwrap(r.count())
    }

    private func blankRows(_ view: LoomView, _ scroll: Element) throws -> [Int] {
        let visible = try XCTUnwrap(view.rustPage?.visibleRows(in: scroll)?.range)
        XCTAssertFalse(visible.isEmpty)
        return visible.filter { !view.attachmentLayers(id: "row_\($0)").contains { $0.superlayer != nil } }
    }

    private func undrawnCreatedRows(_ view: LoomView, _ list: Element, _ feed: Feed) throws -> [Int] {
        try paintRows(view, list).filter { i in
            if !feed.posts[i] { return view.rustPage?.rect(of: "stub_\(i)", skipHidden: false)?.height != feed.heights[i] }
            return !view.attachmentLayers(id: "row_\(i)").contains { $0.superlayer != nil }
        }
    }

    func testFarJumpLandsWithEveryVisibleRowDrawnWhenLandingRowsArriveMidFlight() throws {
        for landing in [792, 770, 640] {
            var feed = Feed(count: 800, posts: 12)
            let (view, window) = try makeView(feed, size: NSSize(width: 640, height: 708))
            defer { window.close() }
            guard let scroll = view.firstScroll(), let list = view.runtime.lazyForEaches.first else { return XCTFail("no list") }
            pump(view, seconds: 0.05)
            let viewport = scroll.frame.height
            let final = min(feed.top(landing) - 12, scroll.contentSize.height - viewport)
            let start = final - min(final - scroll.scrollOffset.y, viewport * 0.6)
            feed.post(start..<(start + viewport))
            set(view, feed)
            view.scroll(scroll, toOffset: start, animated: false)
            view.scroll(scroll, toOffset: final, animated: true, duration: 0.22)
            feed.post((start + viewport)..<(final + viewport + 600))
            set(view, feed)
            XCTAssertEqual(try undrawnCreatedRows(view, list, feed), [], "landing on row \(landing): rows counted as created without layers")
            pump(view, seconds: 0.5)
            XCTAssertEqual(scroll.scrollOffset.y, final, accuracy: 0.5, "landing on row \(landing)")
            XCTAssertEqual(try blankRows(view, scroll), [], "landing on row \(landing): visible rows without layers")
            view.scroll(scroll, by: 1)
            XCTAssertEqual(try blankRows(view, scroll), [], "landing on row \(landing): after a 1 pt scroll")
        }
    }

    func testRowReplacedOutsideTheCreateBandIsNotCountedAsCreatedUntilDrawn() throws {
        var feed = Feed(count: 400, posts: 400)
        feed.heights = [CGFloat](repeating: 144, count: 400)
        let (view, window) = try makeView(feed, size: NSSize(width: 400, height: 600))
        defer { window.close() }
        guard let scroll = view.firstScroll(), let list = view.runtime.lazyForEaches.first else { return XCTFail("no list") }
        view.scroll(scroll, toOffset: 3100, animated: false)
        pump(view, seconds: 0.05)
        let index = 27, created = try paintRows(view, list)
        XCTAssertTrue(created.contains(index), "row \(index) is created ahead, created \(created)")
        XCTAssertGreaterThan(try XCTUnwrap(view.rustPage?.rect(of: "row_\(index)", skipHidden: false)).minY, scroll.frame.height)
        XCTAssertFalse(view.attachmentLayers(id: "row_\(index)").isEmpty)
        view.scroll(scroll, toOffset: 2950, animated: true, duration: 0.3)
        feed.posts[index] = false
        set(view, feed)
        XCTAssertGreaterThan(try XCTUnwrap(view.rustPage?.rect(of: "stub_\(index)", skipHidden: false)).minY, scroll.frame.height + view.renderer.createMargin, "row \(index) lies outside the create band")
        XCTAssertFalse(try paintRows(view, list).contains(index))
        XCTAssertEqual(try undrawnCreatedRows(view, list, feed), [])
        feed.posts[index] = true
        set(view, feed)
        XCTAssertEqual(try undrawnCreatedRows(view, list, feed), [])
        pump(view, seconds: 0.4)
        XCTAssertEqual(try undrawnCreatedRows(view, list, feed), [])
        for _ in 0..<12 { view.scroll(scroll, by: 40) }
        XCTAssertLessThan(try XCTUnwrap(view.rustPage?.rect(of: "row_\(index)", skipHidden: false)).minY, scroll.frame.height, "row \(index) scrolled into view")
        XCTAssertEqual(try blankRows(view, scroll), [])
    }
}
