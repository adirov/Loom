import LoomCompiler
@testable import LoomCore
import XCTest

final class NotedListMovesTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession
        var moves = LoomNotedListMoves()
        var shown: [Element] = []
        var updates: [LoomAnimatedUpdate] = []
        var isDrawn = false
        private(set) lazy var runtime = session.runtime

        init(axis: String = "", list: String = "List", offset: CGFloat = 0) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile("""
            state rows = range(0, 60)
            ScrollView\(axis) { \(list)(spacing: 0) { for row in rows key row { Rect().frame(width: 20, height: 20) } } }
            """), measurer: FixedMeasurer(), visibleRowsOnly: true)
            layout()
            guard offset > 0 else { return }
            runtime.root.scrollOffset.y = offset
            layout()
        }

        func layout() { _ = session.layout(in: CGSize(width: 100, height: 100)) }

        func row(_ key: Int) -> Element? { runtime.lazyForEaches.first?.children.first { runtime.rowKey(of: $0) == .int(key) } }

        func part(_ key: Int) throws -> Element { try XCTUnwrap(row(key)?.drawnParts.first) }

        func move(_ key: Int, to index: Int) {
            session.flushed = { [unowned self] result, _ in shown += moves.note(result.lazyRowMoves) { _ in isDrawn } }
            session.onAnimatedUpdate = { [unowned self] in updates.append($0) }
            XCTAssertTrue(runtime.applyListOps("rows", [.move(key: .int(key), to: index)]))
            runtime.animateNextFlush(0.4)
            layout()
        }
    }

    func testAMovedRowFadesWhereItLeavesAndWhereItComes() throws {
        let cases: [(key: Int, index: Int, always: Bool, leaves: Bool, comes: Bool)] = [
            (1, 40, false, true, false), (40, 1, false, false, true), (3, 1, false, false, false), (3, 1, true, true, true), (40, 50, true, false, false), (1, 40, true, true, false)
        ]
        for (key, index, always, leaves, comes) in cases {
            let page = try Page(), old = page.row(key), name = "\(key) to \(index), \(always)"
            page.move(key, to: index)
            let fades = page.moves.crossfades(in: page.runtime, whenSeenThroughout: always)
            XCTAssertEqual(fades.count, leaves || comes ? 1 : 0, name)
            XCTAssertEqual(fades.first?.visibleOrigin ?? false, leaves, name)
            XCTAssertEqual(fades.first?.incoming != nil, comes, name)
            XCTAssertTrue(fades.first?.incoming === (comes ? page.row(key) : nil), name)
            XCTAssertTrue(fades.isEmpty || fades[0].outgoing === old, name)
            XCTAssertEqual(page.shown.count, key < 5 ? 1 : 0, name)
        }
    }

    func testARowThatLeavesFadesWhereTheScrollCarriesIt() throws {
        let page = try Page(offset: 200), old = try page.part(12), frame = old.frame
        page.move(12, to: 2)
        XCTAssertEqual(page.runtime.root.scrollOffset.y, 220)
        XCTAssertEqual(page.moves.crossfades(in: page.runtime, whenSeenThroughout: false).map(\.scrollShift), [20])
        let fade = try XCTUnwrap(page.moves.fades(in: page.runtime).first)
        XCTAssertTrue(fade.host === page.runtime.lazyForEaches.first?.layoutParent)
        XCTAssertEqual(fade.leaving.map(\.frame), [frame.offsetBy(dx: 0, dy: 20)])
        XCTAssertTrue(fade.leaving.first?.element === old)
        XCTAssertTrue(fade.coming.isEmpty)
    }

    func testARowThatWaitsOutsideTheScreenOnlyComes() throws {
        let page = try Page()
        XCTAssertNotNil(page.row(5))
        page.move(5, to: 1)
        let fade = try XCTUnwrap(page.moves.fades(in: page.runtime).first)
        XCTAssertTrue(fade.leaving.isEmpty)
        XCTAssertEqual(fade.coming.map(ObjectIdentifier.init), [ObjectIdentifier(try page.part(5))])
    }

    func testARowThatWasNotDrawnEntersFromTheNearestEdge() throws {
        for (key, offset, index, edge) in [(40, 0, 1, 100), (5, 800, 42, -20)] as [(Int, CGFloat, Int, CGFloat)] {
            let page = try Page(offset: offset)
            page.move(key, to: index)
            let entrances = page.moves.entrances(in: page.runtime)
            XCTAssertEqual(entrances.map(\.shift), [edge + page.runtime.root.scrollOffset.y - CGFloat(index * 20)], "\(key)")
            XCTAssertTrue(entrances.first?.row === page.row(key), "\(key)")
        }
    }

    func testARowThatWasDrawnOrEndsOutsideDoesNotEnter() throws {
        for (key, index, isDrawn, enters) in [(5, 1, false, true), (5, 1, true, false), (40, 6, false, false), (40, 50, false, false)] {
            let page = try Page()
            page.isDrawn = isDrawn
            page.move(key, to: index)
            XCTAssertEqual(page.moves.entrances(in: page.runtime).count, enters ? 1 : 0, "\(key) to \(index), \(isDrawn)")
        }
    }

    func testTheFirstMoveOfARowCounts() throws {
        let page = try Page()
        page.move(1, to: 40)
        let list = try XCTUnwrap(page.runtime.lazyForEaches.first)
        XCTAssertTrue(page.moves.note([LoomLazyRowMove(list: list, key: .int(1), row: page.row(3), oldOffset: 60)]).isEmpty)
        XCTAssertEqual(page.moves.crossfades(in: page.runtime, whenSeenThroughout: false).map(\.visibleOrigin), [true])
        XCTAssertEqual(page.moves.rows(in: page.runtime).count, 0)
    }

    func testAMovedRowIsLiftedInEveryList() throws {
        for (axis, list) in [("", "List"), ("(.horizontal)", "HList")] {
            let page = try Page(axis: axis, list: list)
            page.session.hostRules.moveBackdrop = "card"
            page.move(3, to: 1)
            let row = ObjectIdentifier(try page.part(3))
            XCTAssertEqual(page.moves.rows(in: page.runtime).map(ObjectIdentifier.init), [row], list)
            XCTAssertEqual(page.updates.flatMap(\.lifted).map(ObjectIdentifier.init), [row], list)
        }
    }
}
