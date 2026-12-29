import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LazyGridTests: LoomUITestCase {
    private func items(_ keys: [Int]) -> Value { .list(keys.map { .record(["id": .int($0)]) }) }

    private func make(_ source: String, keys: [Int], width: CGFloat = 347, height: CGFloat = 400, window windowed: Bool = true) throws -> LoomView {
        let view = try loomView(source, width: width, height: height, encoded: true)
        if windowed { keepWindow(view, deferred: true) }
        set(view, "items", items(keys))
        return view
    }

    private var moving: String { grid(animation: #".transition("grow|shrink").animation(.snappy)"#) }
    private var plain: String { grid() }
    private var reorderable: String { grid(onMove: #".onMove { emit("move", from, to) }"#) }

    private func grid(animation: String = "", onMove: String = "") -> String {
        """
        state items = []
        ScrollView {
            LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                for item in items key item.id {
                    Rect().fill("#3366cc").frame(width: 109, height: 100)\(animation).id("c\\(item.id)")
                }\(onMove)
            }
        }
        """
    }

    @discardableResult private func gridRows(_ view: LoomView) throws -> Element {
        XCTAssertTrue(adoptPlacedRows(view))
        return try XCTUnwrap(view.runtime.lazyForEaches.first)
    }

    private func resize(_ view: LoomView, to width: CGFloat) throws {
        view.setFrameSize(CGSize(width: width, height: 400)); view.updateNow(); try gridRows(view)
    }

    private func frame(_ view: LoomView, _ id: Int) -> CGRect? { view.element(id: "c\(id)")?.frame }

    func testCellsFillColumnsLeftToRightAndRowsTopToBottom() throws {
        let view = try make(plain, keys: Array(0..<7))
        XCTAssertEqual(frame(view, 0), CGRect(x: 0, y: 0, width: 109, height: 100))
        XCTAssertEqual(frame(view, 1), CGRect(x: 119, y: 0, width: 109, height: 100))
        XCTAssertEqual(frame(view, 2), CGRect(x: 238, y: 0, width: 109, height: 100))
        XCTAssertEqual(frame(view, 3), CGRect(x: 0, y: 110, width: 109, height: 100))
        XCTAssertEqual(frame(view, 6), CGRect(x: 0, y: 220, width: 109, height: 100))
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(scroll.contentSize.height, 320)
        let fe = try gridRows(view)
        XCTAssertEqual(fe.rowOffsets, [0, 0, 0, 110, 110, 110, 220])
        XCTAssertEqual(fe.gridGeometry?.columns, 3)
        XCTAssertEqual(fe.gridGeometry?.cellWidth, 109)
    }

    func testAdaptiveColumnsFollowMinCellWidth() throws {
        let view = try make("""
        state items = []
        ScrollView {
            LazyGrid(minCellWidth: 90, spacing: 10) {
                for item in items key item.id { Rect().fill("#3366cc").frame(height: 50).id("c\\(item.id)") }
            }
        }
        """, keys: Array(0..<10), width: 400)
        let fe = try gridRows(view)
        XCTAssertEqual(fe.gridGeometry?.columns, 4)
        XCTAssertEqual(fe.gridGeometry?.cellWidth, 92.5)
        XCTAssertEqual(frame(view, 5), CGRect(x: 102.5, y: 60, width: 92.5, height: 50))
    }

    func testRowHeightIsTheTallestCellAndRowSpacingSeparatesRows() throws {
        let view = try make("""
        state items = []
        ScrollView {
            LazyGrid(columns: 2, spacing: 4, rowSpacing: 12) {
                for item in items key item.id { Rect().fill("#3366cc").frame(height: item.id == 1 ? 80 : 40).id("c\\(item.id)") }
            }
        }
        """, keys: [0, 1, 2, 3], width: 204)
        XCTAssertEqual(frame(view, 0), CGRect(x: 0, y: 0, width: 100, height: 40))
        XCTAssertEqual(frame(view, 1), CGRect(x: 104, y: 0, width: 100, height: 80))
        XCTAssertEqual(frame(view, 2), CGRect(x: 0, y: 92, width: 100, height: 40))
        XCTAssertEqual(view.firstScroll()?.contentSize.height, 132)
    }

    func testSectionHeadersSpanTheWidthAndStartANewRow() throws {
        let view = try make("""
        state items = []
        ScrollView {
            LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                for item in items key item.id {
                    if item.id % 10 == 0 {
                        Text("Section \\(item.id)").frame(height: 30).fillWidth().section().id("c\\(item.id)")
                    } else {
                        Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\\(item.id)")
                    }
                }
            }
        }
        """, keys: [0, 1, 2, 3, 4, 10, 11])
        XCTAssertEqual(frame(view, 0), CGRect(x: 0, y: 0, width: 347, height: 30))
        XCTAssertEqual(frame(view, 1), CGRect(x: 0, y: 40, width: 109, height: 100))
        XCTAssertEqual(frame(view, 4), CGRect(x: 0, y: 150, width: 109, height: 100))
        XCTAssertEqual(frame(view, 10), CGRect(x: 0, y: 260, width: 347, height: 30))
        XCTAssertEqual(frame(view, 11), CGRect(x: 0, y: 300, width: 109, height: 100))
        let fe = try gridRows(view)
        XCTAssertEqual(fe.sectionRows, [0, 5])
        XCTAssertNil(fe.gridColumn(5))
        XCTAssertEqual(fe.gridColumn(6), 0)
    }

    func testStickySectionHeadersPin() throws {
        let view = try make("""
        state items = []
        ScrollView {
            LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                for item in items key item.id {
                    if item.id % 100 == 0 {
                        Text("Section").frame(height: 30).fillWidth().background(.background).sticky().id("c\\(item.id)")
                    } else {
                        Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\\(item.id)")
                    }
                }
            }
        }
        """, keys: Array(0..<300))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 1000)
        view.updateNow()
        let fe = try gridRows(view)
        XCTAssertEqual(fe.sectionRows, [0, 100, 200])
        XCTAssertEqual(try view.runtime.headers(fe).sticky, [0, 100, 200])
        XCTAssertNotNil(fe.pinnedHeader)
    }

    func testOnlyCellsNearTheViewportAreRealised() throws {
        let view = try make(plain, keys: Array(0..<6000))
        let fe = try gridRows(view)
        XCTAssertLessThan(fe.children.count, 60)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 100_000)
        view.updateNow(); try gridRows(view)
        let realised = fe.children.compactMap { $0.locals.last?.asInt }
        XCTAssertLessThan(realised.count, 80)
        let firstVisible = Int(100_000 / 110) * 3
        XCTAssertTrue(realised.contains(firstVisible))
        XCTAssertTrue(realised.contains(firstVisible + 2))
        XCTAssertEqual(scroll.contentSize.height, 2000 * 110 - 10)
    }

    func testRowStraddlingTheTopRealisesEveryColumn() throws {
        let view = try make(plain, keys: Array(0..<600))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 2250)
        view.updateNow()
        let realised = Set(try gridRows(view).children.compactMap { $0.locals.last?.asInt })
        let row = Int(2250 / 110) * 3
        XCTAssertTrue(realised.isSuperset(of: [row, row + 1, row + 2]))
        for i in row..<(row + 12) { XCTAssertNotNil(view.attachmentLayers(id: "c\(i)").first, "cell \(i)") }
    }

    private func fixedSections(
        columns: String = "minCellWidth: 120",
        rowSpacing: CGFloat = 8,
        cellHeight: CGFloat = 96,
        header: String = #"Text("Album").frame(height: 32)"#
    ) -> String {
        """
        state items = []
        ScrollView {
            LazyGrid(\(columns), spacing: 8, rowSpacing: \(rowSpacing), cellHeight: \(cellHeight)) {
                for item in items key item.id {
                    if item.id % 61 == 0 {
                        \(header).fillWidth().sticky().id("c\\(item.id)")
                    } else {
                        Rect().fill("#3366cc").frame(height: 96).fillWidth().id("c\\(item.id)")
                    }
                }
            }
        }
        """
    }

    func testWidthOnlyResizeReusesFixedSectionOffsetsUntilColumnsChange() throws {
        let view = try make(fixedSections(), keys: Array(0..<300), width: 776, window: false)
        let grid = try gridRows(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 100)
        view.updateNow(); try gridRows(view)
        try resize(view, to: 800)
        let pin = try XCTUnwrap(grid.pinnedHeader)
        let offsets = grid.rowOffsets
        let height = scroll.contentSize.height
        XCTAssertEqual(grid.gridGeometry?.columns, 6)
        XCTAssertEqual(offsets[7], 144)
        try resize(view, to: 848)
        XCTAssertEqual(grid.rowOffsets, offsets)
        XCTAssertEqual(scroll.contentSize.height, height)
        XCTAssertTrue(grid.pinnedHeader?.row === pin.row)
        XCTAssertEqual(grid.pinnedHeader?.dy, pin.dy)
        XCTAssertEqual(frame(view, 0)?.width, 848)
        XCTAssertEqual(frame(view, 7)?.width, grid.gridGeometry?.cellWidth)
        try resize(view, to: 918)
        XCTAssertEqual(grid.gridGeometry?.columns, 7)
        XCTAssertEqual(grid.rowOffsets[7], 40)
        XCTAssertLessThan(scroll.contentSize.height, height)
    }

    func testFixedGridReflowsWhenSectionTextWraps() throws {
        let text = String(repeating: "Trip photos and illustrations ", count: 4)
        let source = fixedSections(columns: "columns: 6", header: "Text(\"\(text)\").font(size: 16)")
        let view = try make(source, keys: Array(0..<30), width: 1130, window: false)
        let grid = try gridRows(view)
        let first = grid.rowOffsets[1]
        try resize(view, to: 510)
        let header = try XCTUnwrap(frame(view, 0))
        XCTAssertGreaterThan(grid.rowOffsets[1], first)
        XCTAssertEqual(grid.rowOffsets[1], header.maxY + 8)
        XCTAssertEqual(frame(view, 1)?.minY, grid.rowOffsets[1])
    }

    func testFixedGridChangesSectionsDuringResize() throws {
        var keys = Array(0..<100)
        let view = try make(fixedSections(), keys: keys, width: 776, window: false)
        let grid = try gridRows(view)
        keys.swapAt(4, 61)
        view.runtime.set("items", items(keys))
        try resize(view, to: 848)
        XCTAssertEqual(grid.sectionRows, [0, 4])
        XCTAssertEqual(grid.rowOffsets[4], 144)
        XCTAssertEqual(grid.rowOffsets[5], 184)
        XCTAssertEqual(frame(view, 61)?.width, 848)
        XCTAssertEqual(frame(view, 5)?.minY, 184)
    }

    func testFixedGridResizeAfterPartialReflowRestoresFractionalOffsets() throws {
        let source = fixedSections(rowSpacing: 8.3, cellHeight: 96.1)
        var keys = Array(0..<120)
        let view = try make(source, keys: keys, width: 776, window: false)
        let grid = try gridRows(view)
        let offsets = grid.rowOffsets
        keys[100] = 1001
        set(view, "items", items(keys))
        try resize(view, to: 848)
        XCTAssertEqual(grid.rowOffsets, offsets)
        try resize(view, to: 776)
        XCTAssertEqual(grid.rowOffsets, offsets)
    }

    func testUniformCellHeightKnowsEveryOffsetWithoutRealising() throws {
        let view = try make("""
        state items = []
        ScrollView {
            LazyGrid(columns: 4, spacing: 2, cellHeight: 60) {
                for item in items key item.id { Rect().fill("#3366cc").id("c\\(item.id)") }
            }
        }
        """, keys: Array(0..<4001), width: 406)
        let fe = try gridRows(view)
        XCTAssertEqual(fe.rowOffsets[4000], 1000 * 62)
        XCTAssertEqual(view.firstScroll()?.contentSize.height, 1001 * 62 - 2)
        XCTAssertEqual(frame(view, 5), CGRect(x: 102, y: 62, width: 100, height: 60))
    }

    func testRowHeightHintPlacesUnrealisedRows() throws {
        let doc = try LoomCompiler.compile(plain.replacingOccurrences(of: "frame(width: 109, height: 100)", with: "frame(width: 109, height: item.id < 3 ? 50 : 100)"))
        let view = LoomView(document: try Document(data: doc.encoded()), frame: NSRect(x: 0, y: 0, width: 347, height: 300))
        view.runtime.rowHeightHint = { _, item in
            guard case let .record(r) = item, let id = r["id"]?.asInt else { return nil }
            return id < 3 ? 50 : 100
        }
        set(view, "items", items(Array(0..<900)))
        let fe = try gridRows(view)
        XCTAssertEqual(fe.rowOffsets[3], 60)
        XCTAssertEqual(fe.rowOffsets[897], 60 + 298 * 110)
        XCTAssertEqual(view.firstScroll()?.contentSize.height, 60 + 299 * 110 - 10)
    }

    func testRemovingACellKeepsTheOthersLayersAndMovesThemAcrossRows() throws {
        let view = try make(moving, keys: Array(0..<9), window: false)
        let b = try XCTUnwrap(view.element(id: "c1")?.renderObject as? LoomLayer)
        let d = try XCTUnwrap(view.element(id: "c3")?.renderObject as? LoomLayer)
        let dStart = d.position
        set(view, "items", items(Array(1..<9)))
        XCTAssertTrue(view.element(id: "c1")?.renderObject === b)
        XCTAssertTrue(view.element(id: "c3")?.renderObject === d)
        XCTAssertEqual(frame(view, 1)?.origin, CGPoint(x: 0, y: 0))
        XCTAssertEqual(frame(view, 3)?.origin, CGPoint(x: 238, y: 0))
        let move = try XCTUnwrap(d.animation(forKey: "position"))
        XCTAssertEqual((move.value(forKey: "fromValue") as? NSValue)?.pointValue, dStart)
        XCTAssertTrue(move is CASpringAnimation)
        XCTAssertNotNil(b.animation(forKey: "position"))
    }

    func testDeletedCellShrinksAndInsertedCellGrows() throws {
        let view = try make(moving, keys: Array(0..<9), window: false)
        let a = try XCTUnwrap(view.element(id: "c0")?.renderObject as? LoomLayer)
        set(view, "items", items([100] + Array(1..<9)))
        XCTAssertNotNil(a.animation(forKey: "retireScale"))
        XCTAssertNotNil(a.animation(forKey: "retire"))
        let n = try XCTUnwrap(view.element(id: "c100")?.renderObject as? LoomLayer)
        XCTAssertNotNil(n.animation(forKey: "appear"))
    }

    func testCellsRealisedByScrollingDoNotAnimateIn() throws {
        let view = try make(moving, keys: Array(0..<600))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 3000)
        view.updateNow()
        let row = Int(3000 / 110) * 3
        let l = try XCTUnwrap(view.attachmentLayers(id: "c\(row + 1)").first)
        XCTAssertNil(l.animationKeys())
        XCTAssertNil(l.animation(forKey: "appear"))
        XCTAssertNil(l.animation(forKey: "position"))
    }

    func testSecondUpdateRetargetsFromThePresentedPosition() throws {
        let view = try make(moving, keys: Array(0..<9), window: false)
        let d = try XCTUnwrap(view.element(id: "c4")?.renderObject as? LoomLayer)
        set(view, "items", items(Array(1..<9)))
        let mid = d.presentation()?.position ?? d.position
        set(view, "items", items(Array(2..<9)))
        let move = try XCTUnwrap(d.animation(forKey: "position"))
        let from = try XCTUnwrap((move.value(forKey: "fromValue") as? NSValue)?.pointValue)
        XCTAssertEqual(from.x, mid.x, accuracy: 0.5)
        XCTAssertEqual(from.y, mid.y, accuracy: 0.5)
        XCTAssertEqual(frame(view, 4)?.origin, CGPoint(x: 238, y: 0))
    }

    func testInsertAboveTheViewportKeepsTheVisibleRowsInPlace() throws {
        let view = try make(plain, keys: Array(0..<600))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 2200); view.updateNow(); view.rustPage?.flushPendingSync()
        let anchor = Int(2200 / 110) * 3 + 3
        let before = try XCTUnwrap(view.rustPage?.rect(of: "c\(anchor)", skipHidden: false)).minY
        set(view, "items", items([-3, -2, -1] + Array(0..<600))); view.rustPage?.flushPendingSync()
        let after = try XCTUnwrap(view.rustPage?.rect(of: "c\(anchor)", skipHidden: false)).minY
        XCTAssertEqual(before, after, accuracy: 0.5)
    }

    func testEditKeepsWorkProportionalToTheVisibleCells() throws {
        let view = try make(plain, keys: Array(0..<30000))
        let fe = try gridRows(view)
        let created = view.runtime.liveElements
        set(view, "items", items(Array(1..<30000))); try gridRows(view)
        XCTAssertLessThan(abs(view.runtime.liveElements - created), 10)
        XCTAssertLessThan(fe.children.count, 80)
        XCTAssertEqual(fe.rowOffsets[3], 110)
    }

    func testFixedWidthGridInsideAListKeepsItsColumns() throws {
        let view = try make(Self.fixture("platform-scroll-grid"), keys: Array(0..<6), width: 400)
        XCTAssertEqual(view.element(id: "c1").map { view.rect(of: $0) }?.minX, 16 + 110)
        XCTAssertEqual(frame(view, 4)?.size.width, 100)
    }

    func testListWithoutColumnsStaysAList() throws {
        let view = try make("""
        state items = []
        ScrollView { List(spacing: 0) { for item in items key item.id { Rect().frame(height: 20).fillWidth().id("c\\(item.id)") } } }
        """, keys: [0, 1])
        XCTAssertNil(try gridRows(view).gridGeometry)
        XCTAssertEqual(frame(view, 1), CGRect(x: 0, y: 20, width: 347, height: 20))
    }

    func testLazyGridNeedsColumns() {
        XCTAssertThrowsError(try LoomCompiler.compile("LazyGrid(spacing: 4) { Text(\"a\") }"))
        XCTAssertNoThrow(try LoomCompiler.compile("ScrollView { LazyGrid(3) { Text(\"a\") } }"))
    }

    func testEagerGridWithoutLazyRows() throws {
        let view = try rendered("""
        LazyGrid(columns: 2, spacing: 6) {
            Rect().frame(height: 30).id("a")
            Rect().frame(height: 30).id("b")
            Rect().frame(height: 30).id("c")
        }
        """, width: 206, height: 200)
        XCTAssertEqual(view.element(id: "b")?.frame, CGRect(x: 106, y: 0, width: 100, height: 30))
        XCTAssertEqual(view.element(id: "c")?.frame, CGRect(x: 0, y: 36, width: 100, height: 30))
    }

    private func mouse(_ type: NSEvent.EventType, _ p: NSPoint, in view: LoomView) -> NSEvent { event(view, type, p, at: 0) }

    private func center(_ view: LoomView, _ id: Int) throws -> NSPoint {
        let r = view.rect(of: try XCTUnwrap(view.element(id: "c\(id)")))
        return NSPoint(x: r.midX, y: r.midY)
    }

    func testDraggingACellReordersAcrossRowsAndEmitsTheMove() throws {
        let view = try make(reorderable, keys: Array(0..<9))
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let start = try center(view, 0)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x + 6, y: start.y), in: view))
        let lift = try XCTUnwrap(view.reorder?.lift)
        let origin = lift.plate.position
        let target = try center(view, 4)
        view.mouseDragged(with: mouse(.leftMouseDragged, target, in: view))
        XCTAssertEqual(lift.plate.position.x - origin.x, target.x - start.x, accuracy: 1)
        XCTAssertEqual(lift.plate.position.y - origin.y, target.y - start.y, accuracy: 1)
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertEqual(fe.displayOrder, [1, 2, 3, 4, 0, 5, 6, 7, 8])
        XCTAssertEqual(frame(view, 1)?.origin, CGPoint(x: 0, y: 0))
        XCTAssertEqual(frame(view, 3)?.origin, CGPoint(x: 238, y: 0))
        XCTAssertEqual(frame(view, 0)?.origin, CGPoint(x: 119, y: 110))
        view.mouseUp(with: mouse(.leftMouseUp, target, in: view))
        let end = Date().addingTimeInterval(5)
        while Date() < end, moves.isEmpty { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(moves, ["move:0,4"])
    }

    func testDraggingACellInAnEagerGridTakesTheColumnAndRowUnderThePointer() throws {
        let view = try make("""
        state items = []
        Grid(3, spacing: 10) {
            for item in items key item.id {
                Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\\(item.id)")
            }.onMove { emit("move", from, to) }
        }
        """, keys: Array(0..<6))
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let start = try center(view, 0)
        let sameRow = try center(view, 2), nextRow = try center(view, 4)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x + 6, y: start.y), in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, sameRow, in: view))
        XCTAssertEqual(try rowHole(view), 2)
        view.mouseDragged(with: mouse(.leftMouseDragged, nextRow, in: view))
        XCTAssertEqual(try rowHole(view), 4)
        view.mouseUp(with: mouse(.leftMouseUp, nextRow, in: view))
        let end = Date().addingTimeInterval(5)
        while Date() < end, moves.isEmpty { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(moves, ["move:0,4"])
    }

    func testDraggingACellInARightToLeftGridTakesTheColumnUnderThePointer() throws {
        let view = try make(reorderable, keys: Array(0..<9))
        view.userInterfaceLayoutDirection = .rightToLeft
        view.updateNow()
        XCTAssertEqual(frame(view, 0)?.origin, CGPoint(x: 238, y: 0))
        let start = try center(view, 0)
        let target = try center(view, 5)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x - 6, y: start.y), in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, target, in: view))
        XCTAssertEqual(try displayedKeys(view, gridRows(view)), [1, 2, 3, 4, 5, 0, 6, 7, 8])
        XCTAssertEqual(frame(view, 0)?.origin, CGPoint(x: 0, y: 110))
        view.cancelReorder(revert: true)
    }

    func testDragStaysInsideItsSection() throws {
        let view = try make("""
        state items = []
        ScrollView {
            LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                for item in items key item.id {
                    if item.id % 10 == 0 {
                        Text("S").frame(height: 30).fillWidth().section().id("c\\(item.id)")
                    } else {
                        Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\\(item.id)")
                    }
                }.onMove { emit("move", from, to) }
            }
        }
        """, keys: [0, 1, 2, 3, 10, 11, 12])
        let fe = try gridRows(view)
        XCTAssertEqual(view.moveRange(fe, around: 2), 1...3)
        XCTAssertEqual(view.moveRange(fe, around: 5), 5...6)
        XCTAssertNil(view.moveRange(fe, around: 4))
        XCTAssertEqual(fe.gridIndex(at: CGPoint(x: 130, y: 10)), 0)
        XCTAssertEqual(fe.gridIndex(at: CGPoint(x: 130, y: 60)), 2)
        XCTAssertEqual(fe.gridIndex(at: CGPoint(x: 300, y: 160)), 4)
        XCTAssertEqual(fe.gridIndex(at: CGPoint(x: 300, y: 250)), 6)
    }

    func testDraggingARowReordersAPlainLazyList() throws {
        let view = try make(Self.fixture("platform-scroll-reorder"), keys: Array(0..<500))
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertTrue(fe.isLazy)
        XCTAssertLessThan(fe.children.count, 100)
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let start = try center(view, 2)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x, y: start.y + 25), in: view))
        XCTAssertNotNil(view.reorder?.lift)
        let target = try center(view, 5)
        view.mouseDragged(with: mouse(.leftMouseDragged, target, in: view))
        XCTAssertEqual(fe.displayOrder?.prefix(7).map { $0 }, [0, 1, 3, 4, 5, 2, 6])
        XCTAssertEqual(frame(view, 3)?.minY, 80)
        view.mouseUp(with: mouse(.leftMouseUp, target, in: view))
        let end = Date().addingTimeInterval(5)
        while Date() < end, moves.isEmpty { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(moves, ["move:2,5"])
    }

    private func rowHole(_ view: LoomView) throws -> Int {
        var reply = try XCTUnwrap(view.runtime.pageSession?.handle?.observe([.string("rowHole")]))
        return try XCTUnwrap(reply.count())
    }

    private func displayedKeys(_ view: LoomView, _ fe: Element, all: Bool = false) throws -> [Int] {
        let page = try XCTUnwrap(view.runtime.pageSession), node = Value.int(Int(fe.node))
        let window: Value = .list([node, .int(0), .int(fe.rowCount)])
        if all { XCTAssertNotNil(page.accept([.string("projectChanges"), .list([window])])) }
        var r = try XCTUnwrap(page.handle?.observe([.string("rowOrder"), node, .int(0)]))
        _ = try XCTUnwrap(r.count())
        XCTAssertEqual(r.byte(), 1)
        var keys: [Int] = []
        while !r.isAtEnd {
            keys.append(try XCTUnwrap(r.value()?.asInt))
            _ = try XCTUnwrap(r.integer(8))
            _ = try XCTUnwrap(r.value())
        }
        if all { XCTAssertEqual(keys.count, fe.rowCount) }
        return keys
    }

    private func makeListWithFixedEnds() throws -> LoomView {
        let view = try make(Self.fixture("platform-scroll-fixed-ends"), keys: Array(0..<500))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 4000)
        view.updateNow()
        let fe = try gridRows(view)
        XCTAssertFalse(fe.isLazyRowRealized(50))
        XCTAssertFalse(fe.isLazyRowRealized(499))
        let start = try center(view, 105)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x, y: start.y + 25), in: view))
        view.rustPage?.flushPendingSync()
        XCTAssertNotNil(view.rustPage?.liftHost)
        return view
    }

    func testAutoscrolledDragStopsAtAFixedRowThatWasOffScreen() throws {
        let view = try makeListWithFixedEnds()
        let scroll = try XCTUnwrap(view.firstScroll())
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        for _ in 0..<60 where scroll.scrollOffset.y > 0 {
            view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: 100, y: -100), in: view))
        }
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        XCTAssertEqual(try rowHole(view), 1)
        XCTAssertEqual(try displayedKeys(view, fe).prefix(3).map { $0 }, [0, 105, 1])
    }

    func testOneLongDragEventCrossesUnrealisedRowsUpToTheFixedRow() throws {
        for (y, hole) in [(CGFloat(-5000), 1), (CGFloat(21000), 498)] {
            let view = try makeListWithFixedEnds()
            let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
            view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: 100, y: y), in: view))
            XCTAssertEqual(try rowHole(view), hole)
            let displayed = try displayedKeys(view, fe, all: true)
            var expected = Array(0..<500)
            expected.insert(expected.remove(at: 105), at: hole)
            XCTAssertEqual(displayed, expected)
            XCTAssertEqual(displayed.dropFirst(hole).first, 105)
            XCTAssertEqual(displayed.first, 0)
            XCTAssertEqual(displayed.last, 499)
        }
    }

    func testAccessibilityMoveUsesTheDataIndexOfALazyRow() throws {
        let view = try make(Self.fixture("platform-scroll-data-index"), keys: Array(0..<500))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 4000)
        view.updateNow()
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let row = try XCTUnwrap(gridRows(view).lazyRows?[105])
        XCTAssertTrue(view.accessibilityMove(row, by: 1))
        XCTAssertEqual(moves, ["move:105,106"])
    }

    func testRevealFindsAnUnrealisedRow() throws {
        let view = try make(Self.fixture("platform-scroll-unrealized"), keys: Array(0..<2000))
        XCTAssertNil(view.element(id: "c1500"))
        XCTAssertTrue(view.reveal(id: "c1500", animated: false, flash: false))
        let scroll = try XCTUnwrap(view.firstScroll())
        let row = try XCTUnwrap(view.element(id: "c1500"))
        let y = view.rect(of: row).minY
        XCTAssertGreaterThanOrEqual(y, -0.5)
        XCTAssertLessThanOrEqual(y + 40, 400.5)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 10000)
        XCTAssertTrue(view.reveal(id: "c1001", animated: false, flash: false))
        XCTAssertNotNil(view.element(id: "c1001"))
        XCTAssertFalse(view.reveal(id: "missing", animated: false, flash: false))
    }

    func testHorizontalRevealRealisesAnUnrealisedColumn() throws {
        let view = try loomView(Self.fixture("platform-scroll-column"), width: 300, height: 30)
        set(view, "items", items(Array(0..<300)))
        let cell = try XCTUnwrap(view.element(id: "c250"))
        let r = view.rect(of: cell)
        XCTAssertGreaterThanOrEqual(r.minX, -0.5)
        XCTAssertLessThanOrEqual(r.maxX, 300.5)
        set(view, "selected", .string("c20"))
        let r2 = view.rect(of: try XCTUnwrap(view.element(id: "c20")))
        XCTAssertGreaterThanOrEqual(r2.minX, -0.5)
        XCTAssertLessThanOrEqual(r2.maxX, 300.5)
    }

    func testResizeKeepsLeadingCellOfPartiallyVisibleRow() throws {
        let source = plain.replacingOccurrences(of: "columns: 3", with: "minCellWidth: 100")
        let view = try make(source, keys: Array(0..<600), window: false)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 2320)
        view.updateNow()
        let before = try XCTUnwrap(view.rustPage?.rect(of: "c63", skipHidden: false)).minY
        XCTAssertEqual(before, -10, accuracy: 0.5)
        view.setFrameSize(CGSize(width: 550, height: 400))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.rustPage?.rect(of: "c63", skipHidden: false)).minY, before, accuracy: 0.5)
    }
}
