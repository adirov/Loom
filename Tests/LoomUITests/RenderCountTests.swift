import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

#if !LOOM_NO_SWIFT_ENGINE
final class RenderCountTests: XCTestCase {
    private var windows: [NSWindow] = []

    override func tearDown() {
        closeWindows()
        Renderer.skipsUnchangedRevisits = true
        LoomCaches.purge()
        super.tearDown()
    }

    private func closeWindows() {
        windows.forEach { $0.contentView = nil; $0.close() }
        windows = []
    }

    private static func list(boxed: Bool) -> String {
        """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Circle().fill("#3390EC").frame(width: 36, height: 36)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 0) {
                                    Text(row.title).font(size: 14).lineLimit(1)
                                    Spacer()
                                    Text(row.date).font(size: 12).color("secondary").lineLimit(1)
                                }
                                HStack(spacing: 4) {
                                    Text(row.preview).font(size: 13).color("secondary").lineLimit(1)
                                    Spacer()
                                    if row.badge != "" {
                                        HStack { Text(row.badge).font(size: 11).padding(h: 5) }.frame(minWidth: 20, height: 20).background("#3390EC").cornerRadius(10)
                                    }
                                }
                            }
                        }.padding(h: 8, v: 6)
                    }\(boxed ? ".background(\"#F4F4F4\")" : "")
                }
            }
        }
        """
    }

    private struct Row {
        var id: Int
        var title: String
        var badge: String

        var value: Value {
            .record(["id": .int(id), "title": .string(title), "date": .string("9:\(10 + id % 50)"), "preview": .string("Message number \(id) in this chat"), "badge": .string(badge)])
        }
    }

    private static func rows(_ count: Int) -> [Row] {
        (0 ..< count).map { Row(id: $0, title: "Chat \($0)", badge: $0 % 3 == 0 ? "" : "\($0 % 9 + 1)") }
    }

    @MainActor private func host(boxed: Bool, flat: Bool, rtl: Bool = false, rows: [Row]) throws -> LoomView {
        let document = try LoomCompiler.compile(RenderCountTests.list(boxed: boxed), trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 320, height: 480), trust: .app, rendersInitially: false)
        view.textSystem.sharedBoxes = nil
        if !flat { view.preferLayerBackedListRendering() }
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        windows.append(makeWindow(view))
        set(view, "rows", .list(rows.map(\.value)))
        return view
    }

    private struct Delta: Equatable, CustomStringConvertible {
        var walked = 0, painted = 0, moved = 0, flatPainted = 0, liveText = 0, skipped = 0

        init(_ a: LoomRenderCounters, _ b: LoomRenderCounters) {
            walked = b.walked - a.walked
            painted = b.painted - a.painted + b.motionPainted - a.motionPainted
            moved = b.moved - a.moved
            flatPainted = b.flatPainted - a.flatPainted
            liveText = b.liveTextDrawn - a.liveTextDrawn
            skipped = b.skippedRevisits - a.skippedRevisits
        }

        init(walked: Int, painted: Int, moved: Int, flatPainted: Int = 0, liveText: Int, skipped: Int = 0) {
            self.walked = walked
            self.painted = painted
            self.moved = moved
            self.flatPainted = flatPainted
            self.liveText = liveText
            self.skipped = skipped
        }

        var description: String {
            "walked \(walked) painted \(painted) moved \(moved) flatPainted \(flatPainted) liveText \(liveText) skipped \(skipped)"
        }
    }

    private enum Step: CustomStringConvertible {
        case badge(row: Int, to: String)
        case title(row: Int, to: String)
        case insertAbove(id: Int)
        case removeFirst
        case moveToTop(row: Int)
        case scroll(CGFloat)
        case width(CGFloat)

        var description: String {
            switch self {
            case let .badge(row, to): return "badge \(row) \(to)"
            case let .title(row, to): return "title \(row) \(to)"
            case let .insertAbove(id): return "insert \(id)"
            case .removeFirst: return "remove first"
            case let .moveToTop(row): return "move \(row) to top"
            case let .scroll(dy): return "scroll \(dy)"
            case let .width(w): return "width \(w)"
            }
        }
    }

    @MainActor private func apply(_ step: Step, _ view: LoomView, _ rows: inout [Row]) throws {
        switch step {
        case let .badge(row, to): rows[row].badge = to
        case let .title(row, to): rows[row].title = to
        case let .insertAbove(id): rows.insert(Row(id: id, title: "New \(id)", badge: "1"), at: 0)
        case .removeFirst: rows.removeFirst()
        case let .moveToTop(row): rows.insert(rows.remove(at: row), at: 0)
        case let .scroll(dy):
            view.scroll(try XCTUnwrap(view.firstScroll()), by: dy)
            return
        case let .width(w):
            try XCTUnwrap(view.window).setContentSize(NSSize(width: w, height: 480))
            return
        }
        view.runtime.set("rows", .list(rows.map(\.value)))
    }

    @MainActor private func measure(_ view: LoomView, _ rows: inout [Row], _ step: Step) throws -> Delta {
        let before = view.renderCounters
        try apply(step, view, &rows)
        view.updateNow()
        return Delta(before, view.renderCounters)
    }

    @MainActor private func layers(_ view: LoomView) -> [String] {
        var out: [String] = []
        func visit(_ l: CALayer, _ depth: Int) {
            var line = "\(depth) \(type(of: l)) \(l.frame) \(l.bounds.size) \(l.opacity) \(l.isHidden) \(l.contents != nil) \(l.cornerRadius) \(l.zPosition)"
            if let text = l as? TextLayer { line += " text \(text.box?.string ?? "-") \(text.hasGlyphs)" }
            out.append(line)
            for s in l.sublayers ?? [] { visit(s, depth + 1) }
        }
        visit(view.renderer.root, 0)
        return out
    }

    private struct Shot {
        let layers: [String]
        let pixels: Data
        let delta: Delta
    }

    @MainActor private func record(boxed: Bool, flat: Bool, rtl: Bool, skips: Bool, _ steps: [Step]) throws -> [Shot] {
        Renderer.skipsUnchangedRevisits = skips
        LoomCaches.purge()
        defer { closeWindows(); LoomCaches.purge() }
        var rows = RenderCountTests.rows(60)
        let view = try host(boxed: boxed, flat: flat, rtl: rtl, rows: rows)
        var shots: [Shot] = []
        for step in steps {
            let delta = try measure(view, &rows, step)
            view.layoutSubtreeIfNeeded()
            view.updateNow()
            shots.append(Shot(layers: layers(view), pixels: try pixels(view), delta: delta))
        }
        return shots
    }

    private static let steps: [Step] = [
        .badge(row: 4, to: "7"), .badge(row: 4, to: ""), .badge(row: 4, to: "12"), .title(row: 2, to: "A much longer chat title that truncates"),
        .insertAbove(id: 1000), .moveToTop(row: 6), .removeFirst, .scroll(37), .scroll(300), .moveToTop(row: 12), .scroll(-120), .width(300), .width(320),
    ]

    @MainActor private func compareSkipping(boxed: Bool, flat: Bool, rtl: Bool, file: StaticString = #filePath, line: UInt = #line) throws -> [Delta] {
        let fast = try record(boxed: boxed, flat: flat, rtl: rtl, skips: true, RenderCountTests.steps)
        let full = try record(boxed: boxed, flat: flat, rtl: rtl, skips: false, RenderCountTests.steps)
        XCTAssertEqual(fast.count, full.count, file: file, line: line)
        for (i, (a, b)) in zip(fast, full).enumerated() {
            let note = "\(RenderCountTests.steps[i]) boxed \(boxed) flat \(flat) rtl \(rtl)"
            XCTAssertEqual(a.layers, b.layers, "layers, " + note, file: file, line: line)
            XCTAssertTrue(a.pixels == b.pixels, "pixels, " + note, file: file, line: line)
            XCTAssertEqual(b.delta.skipped, 0, "the full walk skipped, " + note, file: file, line: line)
            XCTAssertEqual(a.delta.painted, b.delta.painted, "painted, " + note, file: file, line: line)
            XCTAssertEqual(a.delta.moved, b.delta.moved, "moved, " + note, file: file, line: line)
            XCTAssertEqual(a.delta.liveText, b.delta.liveText, "live text, " + note, file: file, line: line)
            XCTAssertEqual(a.delta.flatPainted, b.delta.flatPainted, "flat rows, " + note, file: file, line: line)
            if a.layers != b.layers || a.pixels != b.pixels { break }
        }
        for (step, (a, b)) in zip(RenderCountTests.steps, zip(fast, full)) {
            print("render-count boxed \(boxed) flat \(flat) rtl \(rtl) \(step): skipping \(a.delta) | full \(b.delta)")
        }
        return fast.map(\.delta)
    }

    @MainActor func testSkippingUnchangedRowContentKeepsLayersAndPixels() throws {
        for rtl in [false, true] {
            for (boxed, flat) in [(true, false), (false, false), (true, true), (false, true)] {
                _ = try compareSkipping(boxed: boxed, flat: flat, rtl: rtl)
            }
        }
    }

    @MainActor func testCountsPerEventInALayerBackedListWithRowLayers() throws {
        let deltas = try compareSkipping(boxed: true, flat: false, rtl: false)
        XCTAssertEqual(deltas.map(\.description), [
            "walked 8 painted 1 moved 0 flatPainted 0 liveText 1 skipped 5",
            "walked 25 painted 1 moved 12 flatPainted 0 liveText 0 skipped 12",
            "walked 27 painted 3 moved 14 flatPainted 0 liveText 1 skipped 12",
            "walked 14 painted 1 moved 3 flatPainted 0 liveText 1 skipped 2",
            "walked 28 painted 7 moved 20 flatPainted 0 liveText 3 skipped 13",
            "walked 9 painted 0 moved 7 flatPainted 0 liveText 0 skipped 14",
            "walked 15 painted 0 moved 13 flatPainted 0 liveText 0 skipped 13",
            "walked 2 painted 0 moved 0 flatPainted 0 liveText 0 skipped 1",
            "walked 102 painted 45 moved 44 flatPainted 0 liveText 23 skipped 13",
            "walked 22 painted 0 moved 13 flatPainted 0 liveText 0 skipped 20",
            "walked 2 painted 0 moved 0 flatPainted 0 liveText 0 skipped 3",
            "walked 33 painted 22 moved 24 flatPainted 0 liveText 1 skipped 20",
            "walked 33 painted 22 moved 24 flatPainted 0 liveText 1 skipped 20",
        ])
    }

    @MainActor func testCountsPerEventInAFlatList() throws {
        let deltas = try compareSkipping(boxed: true, flat: true, rtl: false)
        XCTAssertEqual(deltas.map(\.description), [
            "walked 3 painted 0 moved 0 flatPainted 1 liveText 0 skipped 1",
            "walked 15 painted 0 moved 9 flatPainted 1 liveText 0 skipped 0",
            "walked 15 painted 0 moved 9 flatPainted 1 liveText 0 skipped 0",
            "walked 3 painted 0 moved 0 flatPainted 1 liveText 0 skipped 1",
            "walked 16 painted 0 moved 14 flatPainted 1 liveText 0 skipped 0",
            "walked 9 painted 0 moved 7 flatPainted 0 liveText 0 skipped 7",
            "walked 15 painted 0 moved 13 flatPainted 0 liveText 0 skipped 0",
            "walked 2 painted 0 moved 0 flatPainted 0 liveText 0 skipped 1",
            "walked 22 painted 0 moved 7 flatPainted 7 liveText 0 skipped 0",
            "walked 22 painted 0 moved 13 flatPainted 0 liveText 0 skipped 0",
            "walked 2 painted 0 moved 0 flatPainted 0 liveText 0 skipped 3",
            "walked 22 painted 1 moved 21 flatPainted 20 liveText 0 skipped 0",
            "walked 22 painted 1 moved 21 flatPainted 20 liveText 0 skipped 0",
        ])
    }
}
#endif
