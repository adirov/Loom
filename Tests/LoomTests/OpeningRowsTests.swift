import LoomCompiler
@testable import LoomCore
import XCTest

final class OpeningRowsTests: XCTestCase {
    private enum Shape: CaseIterable {
        case top, bottom, headers, strip, grid

        func source(_ length: String) -> String {
            let row = "Rect().frame(height: \(length)).fillWidth()"
            switch self {
            case .top: return "ScrollView { List(spacing: 0) { for i in items key i { \(row) } } }.fillWidth().fillHeight()"
            case .bottom: return "ScrollView(anchor: .bottom) { List(spacing: 0) { for i in items key i { \(row) } } }.fillWidth().fillHeight()"
            case .headers: return "ScrollView(anchor: .bottom) { List(spacing: 0) { for i in items key i { if i % 7 == 0 { Text(\"Day\").sticky() }\n\(row) } } }.fillWidth().fillHeight()"
            case .strip: return "ScrollView(.horizontal) { List(.horizontal, spacing: 0) { for i in items key i { Rect().frame(width: \(length), height: 40) } } }.fillWidth().fillHeight()"
            case .grid: return "ScrollView { LazyGrid(columns: 4, spacing: 0, rowSpacing: 0, cellHeight: 40) { for i in items key i { Rect().fillWidth() } } }.fillWidth().fillHeight()"
            }
        }
    }

    private static let equal = "40"
    private static let uneven = ["30 + (i * 37) % 90", "i == 0 ? 300 : 30 + (i * 37) % 30", "i == 0 ? 20 : 20 + (i * 53) % 400"]

    private final class Stage {
        let session: LoomLayoutSession
        let size = CGSize(width: 400, height: 400)

        init(_ source: String, later: Bool, items: Int = 400, open: Bool = true) throws {
            let document = try LoomCompiler.compile("state items = []\nstate open = \(open)\nstate seen = 0\nif open { \(source) }")
            session = LoomLayoutSession(document: document, state: ["items": .list((0..<items).map { .int($0) })], measurer: FixedMeasurer(), visibleRowsOnly: true)
            session.hostRules.buildsRowsAheadLater = later
        }

        var rows: Element? { session.runtime.lazyForEaches.first }
        var built: Int { rows?.children.count ?? 0 }
        var scroll: Element? {
            var node = rows?.layoutParent
            while let current = node, !current.kind.isScroll, current.kind != .hscroll { node = current.layoutParent }
            return node
        }

        func frame() {
            if session.awaitsRows { session.buildMoreRows() }
            _ = session.layout(in: size)
        }

        func settle() -> Int {
            var frames = 0
            while session.awaitsRows, frames < 100 {
                frame()
                frames += 1
            }
            return frames
        }

        func scroll(by distance: CGFloat) {
            guard let scroll else { return }
            if scroll.kind == .hscroll { return scroll.scrollOffset.x += distance }
            scroll.scrollOffset.y += distance
            scroll.sticksToBottom = scroll.scrollOffset.y >= scroll.maxScrollOffset - 0.5
        }

        var coversItsMargin: Bool {
            guard let rows, let scroll, let table = rows.lazyRows else { return false }
            let horizontal = scroll.kind == .hscroll
            let offset = horizontal ? scroll.scrollOffset.x : scroll.scrollOffset.y, length = horizontal ? scroll.frame.width : scroll.frame.height
            let ahead = length * LoomLayoutSession.standardLazyMargin, offsets = rows.rowOffsets
            return table.indices.allSatisfy { index in
                let end = index + 1 < offsets.count ? offsets[index + 1] : rows.totalHeight
                return table[index] != nil || end <= offset - ahead + 0.5 || offsets[index] >= offset + length + ahead - 0.5
            }
        }

        var picture: [String] {
            guard let rows, let scroll else { return [] }
            return rows.children.flatMap { row in
                row.layoutChildren.compactMap { child in
                    let frame = LoomFocusTraversal.absoluteFrame(child)
                    guard frame.intersects(LoomFocusTraversal.absoluteFrame(scroll)) else { return nil }
                    return "\(row.locals.last?.asInt ?? -1) \(child.kind) " + [frame.minX, frame.minY, frame.width, frame.height].map { "\(($0 * 1000).rounded() / 1000)" }.joined(separator: " ")
                }
            }
        }
    }

    private func pair(_ source: String) throws -> (now: Stage, later: Stage) {
        let stages = (now: try Stage(source, later: false), later: try Stage(source, later: true))
        stages.now.frame()
        stages.later.frame()
        return stages
    }

    private func compare(_ stages: (now: Stage, later: Stage), _ name: String, line: UInt = #line) {
        XCTAssertFalse(stages.now.picture.isEmpty, name, line: line)
        XCTAssertEqual(stages.now.picture, stages.later.picture, name, line: line)
    }

    func testEqualRowsFollowInTheNextFramesAndEndAsBefore() throws {
        for shape in Shape.allCases where shape != .headers {
            let stages = try pair(shape.source(Self.equal)), first = stages.later.built
            compare(stages, "\(shape)")
            XCTAssertLessThan(first, stages.now.built, "\(shape)")
            XCTAssertFalse(stages.now.session.awaitsRows, "\(shape)")
            var built = first, frames = 0
            while stages.later.session.awaitsRows, frames < 10 {
                stages.later.frame()
                compare(stages, "\(shape) \(frames)")
                XCTAssertLessThanOrEqual(stages.later.built - built, first, "\(shape) \(frames)")
                built = stages.later.built
                frames += 1
            }
            XCTAssertEqual(frames, shape == .bottom ? 1 : 2, "\(shape)")
            XCTAssertEqual(stages.later.rows?.children.compactMap { $0.locals.last?.asInt }, stages.now.rows?.children.compactMap { $0.locals.last?.asInt }, "\(shape)")
            XCTAssertEqual(stages.later.rows?.rowOffsets, stages.now.rows?.rowOffsets, "\(shape)")
            XCTAssertEqual(stages.later.scroll?.scrollOffset, stages.now.scroll?.scrollOffset, "\(shape)")
            XCTAssertEqual(stages.later.scroll?.maxScrollOffset, stages.now.scroll?.maxScrollOffset, "\(shape)")
        }
    }

    func testUnevenRowsStayInPlaceAndCoverTheMarginInTheEnd() throws {
        for shape in Shape.allCases where shape != .grid {
            for length in Self.uneven + [Self.equal] {
                let stages = try pair(shape.source(length))
                compare(stages, "\(shape) \(length)")
                var frames = 0
                while stages.later.session.awaitsRows, frames < 10 {
                    stages.later.frame()
                    compare(stages, "\(shape) \(length) \(frames)")
                    frames += 1
                }
                XCTAssertFalse(stages.later.session.awaitsRows, "\(shape) \(length)")
                XCTAssertTrue(stages.now.coversItsMargin, "\(shape) \(length)")
                XCTAssertTrue(stages.later.coversItsMargin, "\(shape) \(length)")
            }
        }
    }

    func testShortRowsAfterALongOneFollowLater() throws {
        let stages = try pair(Shape.top.source("i == 0 ? 100 : 20"))
        compare(stages, "opening")
        XCTAssertLessThan(stages.later.built, stages.now.built)
        XCTAssertTrue(stages.later.session.awaitsRows)
        XCTAssertGreaterThan(stages.later.settle(), 0)
        compare(stages, "settled")
        XCTAssertTrue(stages.later.coversItsMargin)
    }

    func testAFlingRightAfterTheOpeningShowsTheSame() throws {
        for shape in Shape.allCases {
            for length in [Self.equal, Self.uneven[0]] {
                for distance in [CGFloat(9), 70, 190, 400] {
                    let stages = try pair(shape.source(length)), way = shape == .bottom || shape == .headers ? -distance : distance
                    if stages.later.session.awaitsRows {
                        stages.later.session.buildAllRows()
                        _ = stages.later.session.layout(in: stages.later.size)
                    }
                    XCTAssertFalse(stages.later.session.awaitsRows)
                    for frame in 0..<12 {
                        for stage in [stages.now, stages.later] {
                            stage.scroll(by: way)
                            stage.frame()
                        }
                        compare(stages, "\(shape) \(length) \(distance) \(frame)")
                    }
                }
            }
        }
    }

    func testRowsReplacedAwayFromTheStartAreBuiltAtOnce() throws {
        for shape in [Shape.top, .bottom] {
            for length in [Self.equal, Self.uneven[0]] {
                let stages = try pair(shape.source(length))
                _ = stages.later.settle()
                for stage in [stages.now, stages.later] {
                    stage.scroll(by: shape == .top ? 3000 : -3000)
                    stage.frame()
                    stage.session.runtime.set("items", .list((1000..<1400).map { .int($0) }))
                    stage.frame()
                }
                XCTAssertFalse(stages.later.session.awaitsRows, "\(shape) \(length)")
                XCTAssertTrue(stages.later.coversItsMargin, "\(shape) \(length)")
                if length == Self.equal { compare(stages, "\(shape)") }
            }
        }
    }

    func testRowsReplacedAtTheEndStartWithTheirWindow() throws {
        let stages = try pair(Shape.bottom.source(Self.equal))
        _ = stages.later.settle()
        for stage in [stages.now, stages.later] {
            stage.session.runtime.set("items", .list((1000..<1400).map { .int($0) }))
            stage.frame()
        }
        compare(stages, "replaced")
        XCTAssertLessThan(stages.later.built, stages.now.built)
        XCTAssertTrue(stages.later.session.awaitsRows)
    }

    func testAListThatLoadsMoreAtItsEndOrHearsItsRowsAppearIsBuiltAtOnce() throws {
        let row = "Rect().frame(height: 40).fillWidth()"
        for source in ["ScrollView { List(spacing: 0) { for i in items key i { \(row) } } }.loadMore(id: \"items\", hasMore: true, loading: false, token: 1).fillWidth().fillHeight()",
                       "ScrollView { List(spacing: 0) { for i in items key i { \(row).onAppear { seen = i } } } }.fillWidth().fillHeight()"] {
            let stages = try pair(source)
            compare(stages, source)
            XCTAssertEqual(stages.later.built, stages.now.built, source)
            XCTAssertFalse(stages.later.session.awaitsRows, source)
        }
    }

    func testAShortListAsksForNoFrame() throws {
        for shape in Shape.allCases {
            let stage = try Stage(shape.source(Self.equal), later: true, items: 3)
            stage.frame()
            XCTAssertEqual(stage.built, 3, "\(shape)")
            XCTAssertFalse(stage.session.awaitsRows, "\(shape)")
        }
    }

    func testAListWithoutRowsOrOutOfSightAsksForNoFrame() throws {
        for stage in [try Stage(Shape.top.source(Self.equal), later: true, items: 0), try Stage(Shape.top.source(Self.equal), later: true, open: false)] {
            stage.frame()
            XCTAssertFalse(stage.session.awaitsRows)
        }
    }

    func testAListThatOpensAgainStartsWithItsWindow() throws {
        let stage = try Stage(Shape.bottom.source(Self.equal), later: true)
        stage.frame()
        let first = stage.built
        XCTAssertEqual(stage.settle(), 1)
        for open in [false, true] {
            stage.session.runtime.set("open", .bool(open))
            stage.frame()
        }
        XCTAssertEqual(stage.built, first)
        XCTAssertEqual(stage.settle(), 1)
    }

    func testOnlyRowsThatFollowAreToldApart() throws {
        let stage = try Stage(Shape.bottom.source(Self.equal), later: true)
        stage.frame()
        XCTAssertTrue(stage.session.takeLaterRows().isEmpty)
        let first = Set((stage.rows?.children ?? []).map(ObjectIdentifier.init))
        stage.session.runtime.set("items", .list((0..<401).map { .int($0) }))
        stage.frame()
        let added = try XCTUnwrap(stage.rows?.children.first { $0.locals.last?.asInt == 400 }), later = stage.session.takeLaterRows()
        XCTAssertFalse(later.isEmpty)
        XCTAssertFalse(later.contains(ObjectIdentifier(added)))
        XCTAssertTrue(later.isDisjoint(with: first))
        XCTAssertTrue(stage.session.takeLaterRows().isEmpty)
    }

    func testARowAddedWhileTheRestIsBuiltIsShownAtOnce() throws {
        for shape in [Shape.top, .bottom] {
            for length in [Self.equal, Self.uneven[0]] {
                let stages = try pair(shape.source(length))
                for stage in [stages.now, stages.later] {
                    stage.session.runtime.set("items", .list((0..<401).map { .int($0) }))
                    stage.frame()
                }
                compare(stages, "\(shape) \(length)")
                _ = stages.later.settle()
                compare(stages, "\(shape) \(length) settled")
            }
        }
    }
}
