import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LazyDragKeyTests: LoomUITestCase {
    private func makeView() throws -> LoomView {
        return shown(try loomView("""
        state items = map(range(0, 300), i => ["id": i, "v": 0])
        state moves = []
        state ends = []
        state pressUps = []
        state pressDowns = 0
        ScrollView {
            LazyGrid(columns: 3, spacing: 2, cellHeight: 60) {
                for it in items key it.id {
                    Rect().fillWidth().frame(height: 60)
                        .onPress { if pressed { pressDowns += 1 } else { pressUps = pressUps + [it.v] } }
                        .onDrag { if ended { ends = ends + [[it.v, dx, dy]] } else { moves = moves + [it.v] } }
                        .id("tile-\\(it.id)")
                }
            }
        }.frame(width: 300, height: 300)
        """, width: 300, height: 300, encoded: true))
    }

    private func recycleFirstRow(_ view: LoomView) throws {
        XCTAssertTrue(adoptPlacedRows(view))
        let grid = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let before = try XCTUnwrap(grid.lazyRows?[0])
        view.runtime.unrealize(grid, row: 0)
        XCTAssertTrue(view.runtime.realize(grid, row: 200) === before)
        view.updateNow()
        let after = try XCTUnwrap(view.runtime.realize(grid, row: 0))
        XCTAssertFalse(after === before)
        view.updateNow()
        XCTAssertNotNil(after.parent)
    }

    func testMovesAndOneEndReachTheRecreatedItemWithTheSameKey() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 20, y: 20)))
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 40, y: 20)))
        try recycleFirstRow(view)
        view.runtime.set("items", .list((0..<300).map { .record(["id": .int($0), "v": .int(1)]) }))
        view.updateNow()
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 60, y: 30)))
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 80, y: 40)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 80, y: 40)))
        XCTAssertEqual(list(view, "moves"), [.int(0), .int(1), .int(1)])
        XCTAssertEqual(list(view, "ends"), [.list([.int(1), .double(60), .double(20)])])
        XCTAssertEqual(list(view, "pressUps"), [.int(1)])
        XCTAssertEqual(view.runtime.value(of: "pressDowns")?.asInt, 1)
    }

    func testTheOriginalHandlerFinishesWhenTheKeyIsGone() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 20, y: 20)))
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 40, y: 20)))
        view.runtime.set("items", .list((1..<300).map { .record(["id": .int($0), "v": .int(1)]) }))
        view.updateNow()
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 60, y: 20)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 60, y: 20)))
        XCTAssertEqual(list(view, "moves"), [.int(0), .int(0)])
        XCTAssertEqual(list(view, "ends").count, 1)
        XCTAssertEqual(list(view, "pressUps"), [.int(0)])
    }
}
