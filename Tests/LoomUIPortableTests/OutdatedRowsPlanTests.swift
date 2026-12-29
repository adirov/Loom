import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class OutdatedRowsPlanTests: XCTestCase {
    private func makeList() throws -> (LoomLayoutSession, Element) {
        let document = try LoomCompiler.compile("""
        state query = "before"
        ScrollView {
            List(spacing: 0) {
                for n in range(10) key n {
                    Text(query).frame(height: 10)
                    Rect().frame(height: n == 7 ? 400 : 10)
                }
            }
        }
        """)
        let session = LoomLayoutSession(document: document, measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
        for index in 0..<list.rowCount { session.runtime.realize(list, row: index) }
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 600))
        func settle(_ element: Element) {
            element.dirty = []
            element.touched = false
            for child in element.children { settle(child) }
        }
        settle(session.runtime.root)

        XCTAssertEqual(list.rowOffsets, [0, 20, 40, 60, 80, 100, 120, 140, 550, 570])
        let row = try XCTUnwrap(list.children.first { $0.locals.last?.asInt == 7 })
        XCTAssertEqual(row.layoutChildren.map { $0.frame.minY }, [140, 150])
        XCTAssertEqual(row.layoutChildren.map { $0.frame.maxY }, [150, 550])

        session.runtime.set("query", .string("after"))
        _ = session.runtime.flush()
        XCTAssertTrue(OutdatedRows.mayRelease(list))
        return (session, list)
    }

    func testKeepsARowWithOnlyItsSecondChildInTheViewport() throws {
        let (session, list) = try makeList()
        defer { withExtendedLifetime(session) {} }
        let plan = OutdatedRows(viewport: 100, top: 300, margin: 1,
                                needsShaping: { $0.style.text == "after" }, isHeld: { _ in false })
        XCTAssertEqual(plan.indices(in: list), [0, 1, 2, 3, 4, 5, 6, 8, 9])
    }

    func testShiftedAnchorProtectsRowsBeforeCheckingTheReleaseThreshold() throws {
        let (session, list) = try makeList()
        defer { withExtendedLifetime(session) {} }
        var visited = 0
        let plan = OutdatedRows(viewport: 100, top: 300, margin: 0,
                                needsShaping: { _ in visited += 1; return true }, isHeld: { _ in false })
        list.rowOffsets = [0, 20, 40, 60, 80, 100, 120, 240, 450, 550]
        list.offsetsValid = true
        XCTAssertEqual(plan.indices(in: list), [0, 1, 2, 3, 4, 5, 6, 9])
        XCTAssertEqual(visited, 8)
        visited = 0
        list.rowOffsets[9] = 470
        list.offsetsValid = true
        XCTAssertTrue(plan.indices(in: list).isEmpty)
        XCTAssertEqual(visited, 0)
    }
}
