import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HeldRowTests: XCTestCase {
    private final class Page {
        let runtime: LoomRustSession
        private let engine = LoomHostLayout(measurer: ZeroTextMeasurer())

        init(_ source: String) throws {
            runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .app))
            layout()
        }

        func layout(building: Bool = true) {
            runtime.restoreDeferredFlush()
            _ = runtime.flush()
            if building {
                for list in runtime.lazyForEaches { for index in 0..<list.rowCount { runtime.realize(list, row: index) } }
                _ = runtime.flush()
            }
            engine.placePage(runtime, in: CGSize(width: 200, height: 200), realizedRowsOnly: true)
        }

        func set(_ name: String, _ rows: ClosedRange<Int>, building: Bool = true) {
            runtime.set(name, .list(rows.map { .int($0) }))
            layout(building: building)
        }

        func element(_ id: String) throws -> Element { try XCTUnwrap(runtime.root.style.id == id ? runtime.root : runtime.root.descendant(id: id), id) }

        func shown(_ key: Int, in scroll: Element) throws -> CGFloat {
            for rows in runtime.lazyForEaches {
                guard let (owner, top) = rows.verticalListPlace, owner === scroll, let index = runtime.lazyIndex(of: .int(key), in: rows) else { continue }
                return top + rows.rowOffsets[index] - scroll.scrollOffset.y
            }
            return try XCTUnwrap(nil, "row \(key)")
        }

        func keep(_ held: inout LoomHeldRow, in scroll: Element) throws -> CGFloat? {
            let place = try XCTUnwrap(held.place(in: scroll, of: runtime))
            held.index = place.index
            if let target = place.target { scroll.scrollOffset.y = target }
            return place.target
        }
    }

    private func column() throws -> (page: Page, scroll: Element) {
        let page = try Page("""
        state rows = [\((1...30).map(String.init).joined(separator: ", "))]
        ScrollView { List(spacing: 0) { for r in rows key r { Rect().frame(width: 200, height: 40) } }.padding(top: 10) }.fillWidth().fillHeight().id("list")
        """)
        let scroll = try page.element("list")
        XCTAssertEqual(scroll.maxScrollOffset, 30 * 40 + 10 - 200)
        return (page, scroll)
    }

    private func listView(localize: @escaping (String) -> String = { $0 }) throws -> LoomView {
        let document = try LoomCompiler.compile("""
        state first = 0
        ScrollView { List(spacing: 0) { for r in range(first, 40) key l10n("row") + str(r) { Rect().frame(width: 100, height: 20) } } }.frame(height: 100).id("list")
        """)
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: localize), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        view.updateNow()
        return view
    }

    func testADeferredHoldDoesNotShowTheInsertBeforeItsRowIsInPlace() throws {
        for named in [false, true] {
            let view = try listView()
            let scroll = try XCTUnwrap(view.firstScroll())
            let position = try XCTUnwrap(view.scrollPosition(of: scroll))
            var offsets: [CGFloat] = []
            view.onUpdate = { _ in offsets.append(scroll.scrollOffset.y) }
            view.runtime.set("first", .int(-3))
            if named {
                XCTAssertTrue(view.setScrollPosition(position, inScrollWithID: "list", updateImmediately: false))
            } else {
                view.setScrollPosition(position, updateImmediately: false)
            }
            XCTAssertTrue(offsets.isEmpty)
            view.updateNow()
            XCTAssertEqual(offsets, [60])
            XCTAssertEqual(view.scrollPosition(of: scroll), position)
        }
    }

    func testReleasingTheMainHoldLeavesAnExplicitHoldOnTheSameList() throws {
        let view = try listView()
        let scroll = try XCTUnwrap(view.firstScroll())
        let position = try XCTUnwrap(view.scrollPosition())
        view.setScrollPosition(position, in: scroll, updateImmediately: false)
        view.setScrollPosition(position, updateImmediately: false)
        view.setScrollPosition(nil)
        view.runtime.set("first", .int(-3))
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 60)
    }

    func testEvaluatingTheKeyCanReleaseTheHold() throws {
        for main in [true, false] {
            var release: (() -> Void)?
            let view = try listView { release?(); return $0 }
            let scroll = try XCTUnwrap(view.firstScroll())
            let position = try XCTUnwrap(view.scrollPosition())
            for settling in [false, true] {
                if main { view.setScrollPosition(position, updateImmediately: false) }
                else { view.setScrollPosition(position, in: scroll, updateImmediately: false) }
                if settling { _ = view.placeHeldRows() }
                scroll.scrollOffset.y = 20
                release = { [weak view] in view?.releaseHeldPositionForNavigation(scroll) }
                if settling { view.rebaseHeldRows() } else { XCTAssertFalse(view.placeHeldRows()) }
                release = nil
                XCTAssertEqual(scroll.scrollOffset.y, 20)
                XCTAssertTrue(view.heldRows.isEmpty)
            }
        }
    }

    func testTheFirstScrollFollowsTheNewDocumentAndItsVisibleAlternative() throws {
        let view = try listView()
        let old = try XCTUnwrap(view.firstScroll())
        let document = try LoomCompiler.compile("""
        ViewThatFits {
            HStack { ScrollView { Rect().frame(height: 900) }.frame(width: 100, height: 100).id("wide") }.frame(minWidth: 200)
            ScrollView { Rect().frame(height: 900) }.frame(width: 100, height: 100).id("narrow")
        }
        """)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: document)
        view.updateNow()
        XCTAssertFalse(view.firstScroll() === old)
        XCTAssertEqual(view.firstScroll()?.style.id, "narrow")
        view.frame.size.width = 300
        view.updateNow()
        XCTAssertEqual(view.firstScroll()?.style.id, "wide")
    }

    func testTheHeldRowStaysWhereItIsShownWhileRowsAboveItChange() throws {
        let (page, scroll) = try column()
        scroll.scrollOffset.y = 210
        var held = LoomHeldRow(key: .int(7), offset: 40)
        XCTAssertEqual(try page.shown(7, in: scroll), 40)
        XCTAssertNil(try page.keep(&held, in: scroll), "nothing has moved")
        XCTAssertEqual(held.index, 6)
        page.set("rows", -9...30)
        XCTAssertEqual(try page.keep(&held, in: scroll), 610)
        XCTAssertEqual(held.index, 16)
        XCTAssertEqual(try page.shown(7, in: scroll), 40)
        page.set("rows", 5...30)
        XCTAssertEqual(try page.keep(&held, in: scroll), 50)
        XCTAssertEqual(try page.shown(7, in: scroll), 40)
        page.set("rows", 5...60)
        XCTAssertNil(try page.keep(&held, in: scroll), "rows below do not matter")
    }

    func testTheListStopsAtItsEnds() throws {
        let (page, scroll) = try column()
        scroll.scrollOffset.y = 210
        var first = LoomHeldRow(key: .int(2), offset: 90), last = LoomHeldRow(key: .int(29), offset: 90)
        XCTAssertEqual(try page.keep(&first, in: scroll), 0)
        XCTAssertNil(try page.keep(&first, in: scroll))
        XCTAssertEqual(try page.keep(&last, in: scroll), scroll.maxScrollOffset)
        XCTAssertNil(try page.keep(&last, in: scroll))
        XCTAssertEqual([first.offset, last.offset], [90, 90])
    }

    func testARowThatCannotReachItsPlaceIsHeldWhereItCameToRest() throws {
        let (page, scroll) = try column()
        var held = LoomHeldRow(key: .int(2), offset: 90)
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime), "the row was not found yet")
        XCTAssertNil(try page.keep(&held, in: scroll))
        held.offset = try XCTUnwrap(held.settledOffset(in: scroll, of: page.runtime))
        XCTAssertEqual(held.offset, 50)
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime))
        page.set("rows", -9...30)
        XCTAssertEqual(try page.keep(&held, in: scroll), 400)
        XCTAssertEqual(try page.shown(2, in: scroll), 50)
        held.offset = 50.009
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime))
        held.offset = 49.98
        XCTAssertEqual(held.settledOffset(in: scroll, of: page.runtime), 50)
    }

    func testOnlyABuiltRowWithTheSameKeySettles() throws {
        let (page, scroll) = try column()
        var held = LoomHeldRow(key: .int(7), offset: 0)
        held.index = 6
        XCTAssertEqual(held.settledOffset(in: scroll, of: page.runtime), 250)
        held.index = 5
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime))
        held.index = 30
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime))
        page.set("rows", 40...60, building: false)
        held = LoomHeldRow(key: .int(47), offset: 0)
        XCTAssertNotNil(try page.keep(&held, in: scroll), "a row is found by its key before it is built")
        XCTAssertEqual(held.index, 7)
        held.offset = 5
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime))
        page.layout()
        XCTAssertNotNil(held.settledOffset(in: scroll, of: page.runtime))
        page.runtime.set("rows", .list([]))
        _ = page.runtime.flush()
        XCTAssertNil(held.settledOffset(in: scroll, of: page.runtime))
    }

    func testARowThatIsGoneOrNotLaidOutMovesNothing() throws {
        let (page, scroll) = try column()
        XCTAssertNil(LoomHeldRow(key: .int(31), offset: 0).place(in: scroll, of: page.runtime))
        page.runtime.set("rows", .list((1...40).map { .int($0) }))
        _ = page.runtime.flush()
        let rows = try XCTUnwrap(page.runtime.lazyForEaches.first)
        rows.rowOffsets.removeLast(rows.rowOffsets.count - 30)
        XCTAssertNil(LoomHeldRow(key: .int(31), offset: 0).place(in: scroll, of: page.runtime))
        XCTAssertNotNil(LoomHeldRow(key: .int(30), offset: 0).place(in: scroll, of: page.runtime))
    }

    func testTheRowFoundLastIsPreferredAmongRowsWithOneKey() throws {
        let page = try Page("""
        ScrollView { List(spacing: 0) { for r in range(30) key r % 5 { Rect().frame(width: 200, height: 40) } } }.fillWidth().fillHeight().id("list")
        """)
        let scroll = try page.element("list")
        var held = LoomHeldRow(key: .int(2), offset: 0)
        held.index = 12
        XCTAssertEqual(try page.keep(&held, in: scroll), 480)
        held.index = nil
        XCTAssertEqual(try page.keep(&held, in: scroll), 80)
    }

    func testEveryListOfTheScrollViewIsSearchedAndNoOther() throws {
        let page = try Page("""
        HStack(alignment: .top, spacing: 0) {
            ScrollView { List(spacing: 0) { for r in range(20) key r { Rect().frame(width: 60, height: 40) } } }.frame(width: 60, height: 200).id("other")
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Rect().frame(width: 60, height: 30)
                    List(spacing: 0) { for r in range(5) key r { Rect().frame(width: 60, height: 20) } }.padding(top: 8)
                    ScrollView(.horizontal) { HList(spacing: 0) { for r in range(20, 25) key r { Rect().frame(width: 60, height: 20) } } }.frame(width: 60, height: 20)
                    HList(spacing: 0) { for r in range(50, 52) key r { Rect().frame(width: 30, height: 20) } }.frame(width: 60, height: 20)
                    ScrollView(.horizontal) { List(spacing: 0) { for r in range(30, 35) key r { Rect().frame(width: 60, height: 20) } } }.frame(width: 60, height: 100)
                    List(spacing: 0) { for r in range(10, 20) key r { Rect().frame(width: 60, height: 40) } }.padding(top: 3)
                }.padding(top: 7)
            }.frame(width: 60, height: 200).id("own")
            List(spacing: 0) { for r in range(40, 43) key r { Rect().frame(width: 60, height: 20) } }.frame(width: 60)
        }
        """)
        let own = try page.element("own"), other = try page.element("other")
        XCTAssertEqual(own.maxScrollOffset, 7 + 30 + 108 + 20 + 20 + 100 + 403 - 200)
        func target(_ key: Int, in scroll: Element) -> CGFloat? {
            LoomHeldRow(key: .int(key), offset: 0).place(in: scroll, of: page.runtime)?.target
        }
        XCTAssertEqual(target(3, in: own), 7 + 30 + 8 + 60)
        XCTAssertEqual(target(3, in: other), 120)
        XCTAssertEqual(target(12, in: own), 7 + 30 + 108 + 20 + 20 + 100 + 3 + 80)
        for key in [22, 32, 41, 51] { XCTAssertNil(target(key, in: own), "\(key)") }
        XCTAssertEqual(page.runtime.lazyForEaches.compactMap { $0.verticalListPlace?.top }, [0, 45, 288])
        var held = LoomHeldRow(key: .int(3), offset: 0)
        held.index = 3
        XCTAssertEqual(held.settledOffset(in: own, of: page.runtime), 105)
        XCTAssertEqual(held.settledOffset(in: other, of: page.runtime), 120)
    }
}
