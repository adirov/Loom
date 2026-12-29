import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class ListPinsTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession
        private let size: CGSize

        init(_ source: String, height: CGFloat = 100, rightToLeft: Bool = false) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedTextMeasurer(), trust: .app, visibleRowsOnly: true)
            size = CGSize(width: 200, height: height)
            session.engine.rightToLeft = rightToLeft
            layout()
        }

        func layout() {
            _ = session.runtime.flush()
            for list in session.runtime.lazyForEaches { for index in 0..<list.rowCount { session.runtime.realize(list, row: index) } }
            _ = session.runtime.flush()
            session.engine.placePage(session.runtime, in: size, realizedRowsOnly: true)
        }

        func set(_ name: String, _ value: [Int]) {
            session.runtime.set(name, .list(value.map(Value.int)))
            layout()
        }

        func list(_ index: Int = 0) throws -> Element {
            let lists = session.runtime.lazyForEaches
            return try XCTUnwrap(lists.indices.contains(index) ? lists[index] : nil)
        }

        func row(_ key: Int, in list: Element) throws -> Element {
            try XCTUnwrap(list.lazyRows?.first { $0.flatMap { session.runtime.rowKey(of: $0) } == .int(key) } ?? nil)
        }

        func key(_ row: Element?) -> Int? { row.flatMap { session.runtime.rowKey(of: $0)?.asInt } }

        func pin(_ list: Element, held: Bool = false, shown: CGFloat? = nil, settled: Element? = nil, limit: Int = LoomScrollPin.rowLimit) throws -> LoomScrollPin {
            let (scroll, top) = try XCTUnwrap(list.listPlace)
            var pin = LoomScrollPin(scroll, held: held)
            XCTAssertTrue(LoomScrollPin.hasPlacedRows(list))
            pin.pinRows(of: list, top: top, shownOffset: shown ?? pin.offset, settled: settled, limit: limit)
            return pin
        }

        func keep(_ pin: LoomScrollPin, excluding moved: Set<ObjectIdentifier> = []) -> (key: Int?, target: CGFloat)? {
            pin.survivor(excluding: moved).map { (key(pin.rows[$0.index].row), pin.target(keeping: $0.index, at: $0.y)) }
        }
    }

    private func column(_ extra: String = "") -> String {
        """
        state rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
        ScrollView { VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 200, height: 30)
            List(spacing: 0) { for row in rows key row { Rect().frame(width: 200, height: 10 + row * 2) } }.padding(top: 5)
        } }\(extra)
        """
    }

    func testAListKnowsItsScrollAndWhereItStarts() throws {
        let page = try Page(column())
        let place = try XCTUnwrap(try page.list().verticalListPlace)
        XCTAssertTrue(place.scroll === page.session.runtime.root)
        XCTAssertEqual(place.top, 35)
        let rows = "for i in range(0, 3) key i { Rect() }"
        for source in ["ScrollView { HList { \(rows) } }", "ScrollView { ScrollView(.horizontal) { VStack { List { \(rows) } } } }", "List { \(rows) }"] {
            let page = try Page(source)
            XCTAssertNil(try page.list().verticalListPlace, source)
        }
    }

    func testAScrollAtItsEdgeKeepsTheEdge() throws {
        let page = try Page(column()), scroll = page.session.runtime.root!
        for (offset, edge) in [(0, true), (0.5, true), (0.6, false), (-3, true), (40, false)] as [(CGFloat, Bool)] {
            scroll.scrollOffset.y = offset
            let pin = LoomScrollPin(scroll, held: false)
            XCTAssertEqual(pin.edge, edge, "\(offset)")
            XCTAssertEqual(pin.takesRows, !edge)
            XCTAssertFalse(pin.staysAtBottom)
            let held = LoomScrollPin(scroll, held: true)
            XCTAssertFalse(held.edge)
            XCTAssertFalse(held.takesRows)
        }
    }

    func testAChatStaysAtTheBottomOnlyWithContent() throws {
        let page = try Page(column().replacingOccurrences(of: "ScrollView {", with: "ScrollView(anchor: .bottom) {")), scroll = page.session.runtime.root!
        XCTAssertTrue(scroll.anchorsBottom)
        scroll.scrollOffset.y = 60
        scroll.sticksToBottom = true
        var pin = LoomScrollPin(scroll, held: false)
        XCTAssertTrue(pin.edge)
        XCTAssertTrue(pin.staysAtBottom)
        scroll.scrollOffset.y = 85
        XCTAssertEqual(pin.shift, 25)
        XCTAssertFalse(LoomScrollPin(scroll, held: true).staysAtBottom)
        scroll.sticksToBottom = false
        pin = LoomScrollPin(scroll, held: false)
        XCTAssertFalse(pin.edge)
        XCTAssertFalse(pin.staysAtBottom)
        scroll.sticksToBottom = true
        scroll.contentInsetTop = 100
        scroll.contentInsetBottom = scroll.contentSize.height - 100 - scroll.contentLead - 0.5
        XCTAssertFalse(LoomScrollPin(scroll, held: false).populated)
        XCTAssertTrue(LoomScrollPin(scroll, held: false).edge)
        XCTAssertFalse(LoomScrollPin(scroll, held: false).staysAtBottom)
        scroll.contentInsetBottom -= 0.1
        XCTAssertTrue(LoomScrollPin(scroll, held: false).populated)
        scroll.contentLead += 0.2
        XCTAssertFalse(LoomScrollPin(scroll, held: false).populated)
    }

    func testTheRowsOnScreenArePinned() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        XCTAssertEqual(list.rowOffsets, [0, 12, 26, 42, 60, 80, 102, 126, 152, 180, 210, 242])
        scroll.scrollOffset.y = 80
        var pin = try page.pin(list)
        XCTAssertEqual(pin.rows.map { page.key($0.row) }, [4, 5, 6, 7, 8])
        XCTAssertEqual(pin.rows.map(\.y), [77, 95, 115, 137, 161])
        XCTAssertTrue(pin.rows.allSatisfy { $0.list === list })
        XCTAssertEqual(try page.pin(list, limit: 1).rows.map { page.key($0.row) }, [4])
        XCTAssertEqual(try page.pin(list, limit: 3).rows.map { page.key($0.row) }, [4, 5, 6])
        XCTAssertEqual(try page.pin(list, shown: 160).rows.map { page.key($0.row) }, [7, 8, 9, 10, 11])
        scroll.scrollOffset.y = 94.5
        XCTAssertEqual(try page.pin(list, limit: 1).rows.map { page.key($0.row) }, [5])
        scroll.scrollOffset.y = 94.4
        XCTAssertEqual(try page.pin(list, limit: 1).rows.map { page.key($0.row) }, [4])
        scroll.scrollOffset.y = 0
        pin = try page.pin(list)
        XCTAssertEqual(pin.rows.map { page.key($0.row) }, [1, 2, 3, 4, 5])
        XCTAssertEqual(try page.pin(list, shown: -500).rows.count, 0)
        XCTAssertEqual(try page.pin(list, shown: 5000).rows.count, 0)
    }

    func testStickyMissingAndEmptyRowsAreNotPinned() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 80
        list.pinnedRow = (try page.row(4, in: list), 7)
        XCTAssertEqual(try page.pin(list, limit: 2).rows.map { page.key($0.row) }, [5, 6])
        page.session.runtime.unrealize(list, row: 4)
        XCTAssertEqual(try page.pin(list, limit: 2).rows.map { page.key($0.row) }, [6, 7])
        let flat = try Page("ScrollView { List(spacing: 0) { for i in range(0, 12) key i { Rect().frame(width: 200, height: i % 2 == 0 ? 0 : 20) } } }")
        flat.session.runtime.root!.scrollOffset.y = 30
        XCTAssertEqual(try flat.pin(try flat.list()).rows.map { flat.key($0.row) }, [3, 5, 7, 9, 11])
    }

    func testOnlyListsWithPlacedRowsCount() throws {
        let page = try Page(column()), list = try page.list()
        XCTAssertTrue(LoomScrollPin.hasPlacedRows(list))
        list.offsetsValid = false
        XCTAssertFalse(LoomScrollPin.hasPlacedRows(list))
        page.set("rows", [])
        XCTAssertFalse(LoomScrollPin.hasPlacedRows(list))
        page.set("rows", [1, 2])
        XCTAssertTrue(LoomScrollPin.hasPlacedRows(list))
        list.rowOffsets.removeLast()
        XCTAssertFalse(LoomScrollPin.hasPlacedRows(list))
    }

    func testTheRowOfTheLastPassIsPinnedAloneWhileItIsShown() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 80
        let settled = try page.row(11, in: list)
        XCTAssertEqual(try page.pin(list, settled: settled).rows.map { page.key($0.row) }, [11])
        XCTAssertEqual(try page.pin(list, settled: settled).rows.map(\.y), [245])
        list.pinnedRow = (settled, 0)
        XCTAssertEqual(try page.pin(list, settled: settled, limit: 1).rows.map { page.key($0.row) }, [4])
        list.pinnedRow = nil
        list.lazyRows?[10] = nil
        XCTAssertEqual(try page.pin(list, settled: settled, limit: 1).rows.map { page.key($0.row) }, [4])
        list.lazyRows?[10] = settled
        page.session.runtime.unrealize(list, row: 10)
        XCTAssertEqual(try page.pin(list, settled: settled, limit: 1).rows.map { page.key($0.row) }, [4])
        let other = try Page(column())
        XCTAssertEqual(try page.pin(list, settled: try other.row(5, in: try other.list()), limit: 1).rows.map { page.key($0.row) }, [4])
    }

    func testTheFirstRowOnScreenStaysWhenRowsAboveChange() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 80
        for limit in [1, LoomScrollPin.rowLimit] {
            page.set("rows", Array(1...12))
            scroll.scrollOffset.y = 80
            let pin = try page.pin(list, limit: limit)
            XCTAssertEqual(page.keep(pin)?.target, 80)
            page.set("rows", [20, 21] + Array(1...12))
            let added = try XCTUnwrap(page.keep(pin))
            XCTAssertEqual(added.key, 4)
            XCTAssertEqual(added.target, 80 + 50 + 52)
            page.set("rows", Array(3...12))
            let removed = try XCTUnwrap(page.keep(pin))
            XCTAssertEqual(removed.key, 4)
            XCTAssertEqual(removed.target, 80 - 12 - 14)
        }
    }

    func testTheNextRowTakesOverWhenTheFirstOneIsGone() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 80
        let pin = try page.pin(list), single = try page.pin(list, limit: 1)
        let fifth = try page.row(5, in: list)
        page.set("rows", [1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12])
        var kept = try XCTUnwrap(page.keep(pin))
        XCTAssertEqual(kept.key, 5)
        XCTAssertEqual(kept.target, 80 - 18)
        XCTAssertNil(page.keep(single))
        list.lazyRows?[3] = nil
        XCTAssertEqual(page.keep(pin)?.key, 6)
        list.lazyRows?[3] = fifth
        kept = try XCTUnwrap(page.keep(pin, excluding: [ObjectIdentifier(fifth)]))
        XCTAssertEqual(kept.key, 6)
        XCTAssertEqual(kept.target, 80 - 18)
        page.set("rows", [1, 2, 3])
        XCTAssertNil(page.keep(pin))
    }

    func testRowsThatKeptTheirOrderHoldTheListWhenOthersMove() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 80
        let pin = try page.pin(list)
        page.set("rows", [1, 2, 3, 5, 6, 7, 8, 9, 4, 10, 11, 12])
        let kept = try XCTUnwrap(page.keep(pin))
        XCTAssertEqual(kept.key, 5)
        XCTAssertEqual(kept.target, 80 - 18)
    }

    func testTheOffsetStaysInsideTheContentUnlessItWasBeyondIt() throws {
        let page = try Page(column()), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 200
        let pin = try page.pin(list)
        XCTAssertEqual(pin.maxBefore, scroll.maxScrollOffset)
        page.set("rows", Array(1...9))
        XCTAssertEqual(try XCTUnwrap(page.keep(pin)).target, scroll.maxScrollOffset)
        XCTAssertLessThan(scroll.maxScrollOffset, 200)

        page.set("rows", Array(1...12))
        let limit = scroll.maxScrollOffset
        for (offset, free) in [(limit + 0.5, false), (limit + 30, true)] as [(CGFloat, Bool)] {
            page.set("rows", Array(1...12))
            scroll.scrollOffset.y = offset
            scroll.elasticOffsets = true
            let pin = try page.pin(list)
            page.set("rows", Array(2...12))
            XCTAssertEqual(try XCTUnwrap(page.keep(pin)).target, free ? offset - 12 : scroll.maxScrollOffset, "\(offset)")
            scroll.elasticOffsets = false
            XCTAssertEqual(try XCTUnwrap(page.keep(pin)).target, scroll.maxScrollOffset)
        }
        page.set("rows", Array(1...12))
        scroll.scrollOffset.y = -20
        scroll.elasticOffsets = true
        let above = try page.pin(list)
        page.set("rows", [30] + Array(1...12))
        XCTAssertEqual(try XCTUnwrap(page.keep(above)).target, 50)
        scroll.elasticOffsets = false
        XCTAssertEqual(try XCTUnwrap(page.keep(above)).target, 50)
        page.set("rows", Array(1...12))
        XCTAssertEqual(try XCTUnwrap(page.keep(above)).target, 0)
        scroll.elasticOffsets = true
        XCTAssertEqual(try XCTUnwrap(page.keep(above)).target, -20)
    }

    func testRowsOfTwoListsAreKeptFromTopToBottom() throws {
        let page = try Page("""
        state rows = [1, 2, 3]
        state more = [11, 12, 13, 14]
        ScrollView { VStack(alignment: .leading, spacing: 0) {
            List(spacing: 0) { for row in rows key row { Rect().frame(width: 200, height: 20) } }
            List(spacing: 0) { for row in more key row { Rect().frame(width: 200, height: 30) } }
        } }
        """)
        let first = try page.list(0), second = try page.list(1), scroll = page.session.runtime.root!
        scroll.scrollOffset.y = 30
        var pin = LoomScrollPin(scroll, held: false)
        for list in [second, first] {
            pin.pinRows(of: list, top: try XCTUnwrap(list.verticalListPlace).top, shownOffset: 30, settled: nil, limit: 160)
        }
        XCTAssertEqual(pin.rows.map { page.key($0.row) }, [11, 12, 13, 2, 3])
        pin.sortRows()
        XCTAssertEqual(pin.rows.map { page.key($0.row) }, [2, 3, 11, 12, 13])
        XCTAssertEqual(pin.rows.map(\.y), [20, 40, 60, 90, 120])
        page.set("rows", [1, 4, 2, 3])
        let kept = try XCTUnwrap(page.keep(pin))
        XCTAssertEqual(kept.key, 2)
        XCTAssertEqual(kept.target, 50)
    }

    func testAGridKeepsTheFirstCellThatIsLeft() throws {
        let page = try Page("""
        state rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18]
        ScrollView { LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for row in rows key row { Rect().frame(height: 30) } } }
        """)
        let grid = try page.list(), scroll = page.session.runtime.root!
        XCTAssertTrue(grid.isLazyGrid)
        scroll.scrollOffset.y = 45
        let pin = try page.pin(grid)
        XCTAssertEqual(pin.rows.first.flatMap { page.key($0.row) }, 4)
        page.set("rows", Array(1...3) + Array(6...18))
        let kept = try XCTUnwrap(page.keep(pin))
        XCTAssertEqual(kept.key, 6)
        XCTAssertEqual(kept.target, 45)
        let cell = try page.row(6, in: grid)
        XCTAssertEqual(page.keep(pin, excluding: [ObjectIdentifier(cell)])?.key, 7)
        page.set("rows", Array(1...3) + Array(5...12) + [4] + Array(13...18))
        let moved = try page.pin(grid)
        page.set("rows", Array(1...3) + Array(6...18) + [5, 4])
        XCTAssertEqual(moved.rows.first.flatMap { page.key($0.row) }, 5)
        XCTAssertEqual(page.keep(moved)?.key, 5)
        XCTAssertEqual(page.keep(moved)?.target, min(45 + 120, scroll.maxScrollOffset))
    }

    private func strip(rightToLeft: Bool) throws -> Page {
        try Page("""
        state items = [1, 2, 3, 4, 5, 6, 7, 8, 9]
        ScrollView(.horizontal) { HStack(spacing: 0) {
            Rect().frame(width: 15, height: 20)
            HList(spacing: 0) { for item in items key item { Rect().frame(width: 40 + item * 2, height: 20) } }.padding(leading: 10, trailing: 25)
        } }
        """, height: 40, rightToLeft: rightToLeft)
    }

    func testAStripKeepsItsFirstItem() throws {
        for rightToLeft in [false, true] {
            let page = try strip(rightToLeft: rightToLeft), list = try page.list(), scroll = page.session.runtime.root!
            XCTAssertEqual(list.rowOffsets, [0, 42, 86, 132, 180, 230, 282, 336, 392])
            let width = scroll.contentSize.width, end = width - scroll.frame.width
            XCTAssertGreaterThan(end, 200)
            func place(_ start: CGFloat) -> CGFloat { rightToLeft ? end - start : start }
            scroll.scrollOffset.x = place(25 + 100)
            let pin = try page.pin(list, limit: 1)
            XCTAssertTrue(pin.scroll === scroll)
            XCTAssertEqual(pin.rows.map { page.key($0.row) }, [3])
            XCTAssertEqual(pin.rows.first?.y, rightToLeft ? 111 - end : 111)
            XCTAssertEqual(page.keep(pin)?.target, scroll.scrollOffset.x)
            page.set("items", [20, 2, 3, 4, 5, 6, 7, 8, 9])
            let grown = try XCTUnwrap(page.keep(pin)).target
            let newEnd = scroll.contentSize.width - scroll.frame.width
            XCTAssertEqual(newEnd - end, 38)
            XCTAssertEqual(rightToLeft ? newEnd - grown : grown, 125 + 38, accuracy: 1e-9)
        }
    }

    func testTheItemAtTheEdgeAndTheFirstOneAreAnchored() throws {
        let page = try strip(rightToLeft: false), list = try page.list(), scroll = page.session.runtime.root!
        for (offset, row) in [(0, 0), (25, 0), (66.4, 0), (66.9, 1), (67, 1), (111, 2), (416.4, 7), (416.9, 8), (417, 8)] as [(CGFloat, Int)] {
            scroll.scrollOffset.x = offset
            XCTAssertEqual(page.key(try page.pin(list, limit: 1).rows.first?.row), row + 1, "\(offset)")
        }
    }

    func testAStripStaysInsideItsContent() throws {
        let page = try strip(rightToLeft: false), list = try page.list(), scroll = page.session.runtime.root!
        scroll.scrollOffset.x = scroll.contentSize.width - scroll.frame.width
        let last = try page.pin(list)
        XCTAssertGreaterThan(try XCTUnwrap(page.key(last.rows.first?.row)), 1)
        page.set("items", [1, 2, 3, 4, 5, 6])
        XCTAssertEqual(page.keep(last)?.target, scroll.contentSize.width - scroll.frame.width)
        page.set("items", [30, 2, 3, 4, 5, 6, 7, 8, 9])
        scroll.scrollOffset.x = 30
        XCTAssertEqual(page.key(try page.pin(list, limit: 1).rows.first?.row), 30)
        scroll.scrollOffset.x = 150
        let second = try page.pin(list, limit: 1)
        XCTAssertEqual(page.key(second.rows.first?.row), 2)
        page.set("items", [-19, 2, 3, 4, 5, 6, 7, 8, 9])
        XCTAssertEqual(page.keep(second)?.target, 150 - 98)
        page.set("items", [1, 2, 3, 4, 5, 6, 7, 8, 9])
        scroll.scrollOffset.x = 40
        let first = try page.pin(list)
        page.set("items", [2, 3, 4, 5, 6, 7, 8, 9])
        XCTAssertEqual(page.keep(first)?.key, 2)
        XCTAssertEqual(page.keep(first)?.target, 0)
    }

    func testOnlyStripsInAHorizontalScrollAreAnchored() throws {
        let vertical = try Page(column())
        XCTAssertEqual(try vertical.list().listPlace?.scroll.kind, .scroll)
        for source in ["HList { for i in range(0, 3) key i { Rect() } }", "ScrollView(.horizontal) { VStack { List { for i in range(0, 3) key i { Rect() } } } }"] {
            let page = try Page(source)
            XCTAssertNil(try page.list().listPlace, source)
        }
        let page = try strip(rightToLeft: false), list = try page.list()
        XCTAssertEqual(list.listPlace?.scroll.kind, .hscroll)
        XCTAssertNil(list.verticalListPlace)
        XCTAssertTrue(LoomScrollPin.hasPlacedRows(list))
        list.offsetsValid = false
        XCTAssertFalse(LoomScrollPin.hasPlacedRows(list))
        page.set("items", [])
        XCTAssertFalse(LoomScrollPin.hasPlacedRows(list))
    }
}
