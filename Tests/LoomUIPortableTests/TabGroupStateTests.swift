import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class TabGroupStateTests: XCTestCase {
    private let items = [Item(), Item(), Item(), Item()]
    private let layout = LoomTabGroupLayout(size: CGSize(width: 408, height: 48), count: 4, scale: 2)

    private func contents(_ order: [Int] = [0, 1, 2, 3], width: CGFloat = 408) -> LoomTabGroupState.Contents {
        LoomTabGroupState.Contents(size: CGSize(width: width, height: 48), keys: order.map { ObjectIdentifier(items[$0]) }, ids: order.map { "tab\($0)" })
    }

    private func settings(_ selected: Int = 0, reorder: Bool = false, hidden: Bool = false) -> LoomTabGroupState.Settings {
        LoomTabGroupState.Settings(.record(["selected": .int(selected), "reorder": .bool(reorder), "hidden": .bool(hidden)]))
    }

    private func state(_ selected: Int = 0, reorder: Bool = false, elastic: Bool = false) -> LoomTabGroupState {
        var state = LoomTabGroupState(elastic: elastic)
        state.apply(settings(selected, reorder: reorder), contents())
        return state
    }

    private func center(_ index: Int) -> CGPoint { CGPoint(x: 54 + CGFloat(index) * 100, y: 24) }

    private func press(_ state: inout LoomTabGroupState, _ index: Int) {
        let point = center(index)
        state.press(index, at: point, center: point.x, resting: point.x, timestamp: 1, in: layout)
    }

    func testSettingsReadTheRecordAndFallBackToAVisibleFirstTab() {
        XCTAssertEqual(settings(2, reorder: true, hidden: true).selected, 2)
        XCTAssertTrue(settings(reorder: true).reorder && settings(hidden: true).hidden)
        XCTAssertEqual(LoomTabGroupState.Settings(.null), settings())
        XCTAssertEqual(LoomTabGroupState.Settings(.string("tabs")), settings())
    }

    func testTheSelectionFollowsAMovingItemAndAStretchedGroup() {
        let item = CGRect(x: 120, y: 6, width: 60, height: 36)
        XCTAssertEqual(layout.selectionFrame(over: item, at: 1, offset: 10), CGRect(x: 110, y: 6, width: 100, height: 36))
        XCTAssertEqual(layout.selectionFrame(over: item, at: 7, offset: 10), CGRect(x: 130, y: 6, width: 60, height: 36))
        let press = LoomGlassStretch(scaleX: 2, scaleY: 0, tx: 12, ty: 0.003)
        XCTAssertEqual(LoomTabGroupLayout.stretched(item, by: press), CGRect(x: 122, y: 7, width: 60, height: 36))
    }

    func testAPressPreviewsTheTabAndAReleaseSelectsOrRepeatsIt() throws {
        var state = state()
        XCTAssertNil(state.updatePreview())
        press(&state, 2)
        XCTAssertEqual(state.updatePreview(), 2)
        XCTAssertNil(state.updatePreview())
        XCTAssertEqual(state.drag(to: CGPoint(x: center(2).x + 2.5, y: 90), timestamp: 2, in: layout), .still)
        XCTAssertFalse(try XCTUnwrap(state.gesture).isDragging)
        let released = try XCTUnwrap(state.endGesture())
        XCTAssertEqual(state.choose(released), .selected(2))
        XCTAssertEqual(state.choose(released), .repeated(2))
        XCTAssertEqual(state.updatePreview(), -1)
        XCTAssertNil(state.endGesture())
        XCTAssertEqual(state.drag(to: .zero, timestamp: 3, in: layout), .none)
    }

    func testADragMovesTheSelectionBetweenTabs() throws {
        var state = state()
        press(&state, 0)
        XCTAssertEqual(state.drag(to: CGPoint(x: 104, y: 24), timestamp: 9, in: layout), .selects(moved: true))
        XCTAssertEqual(state.shownPosition, 0.5)
        XCTAssertEqual(state.drag(to: CGPoint(x: 104, y: 60), timestamp: 9, in: layout), .selects(moved: false))
        XCTAssertEqual(state.drag(to: CGPoint(x: 340, y: 24), timestamp: 9, in: layout), .selects(moved: true))
        XCTAssertEqual(state.itemScale(3, nativeLens: false, reduceMotion: false), 1.15)
        XCTAssertEqual(state.itemScale(0, nativeLens: false, reduceMotion: false), 1)
        XCTAssertEqual(state.itemScale(3, nativeLens: true, reduceMotion: false), 1)
        XCTAssertEqual(state.itemScale(3, nativeLens: false, reduceMotion: true), 1)
        XCTAssertEqual(state.choose(try XCTUnwrap(state.endGesture())), .selected(3))
        XCTAssertEqual(state.shownPosition, 3)
        XCTAssertEqual(state.itemScale(3, nativeLens: false, reduceMotion: false), 1)
    }

    func testOnlyAHeldPressReordersAndOnlyWhereItIsAllowed() {
        for (allowed, time, reorders) in [(true, 1.3, true), (true, 1.25, false), (false, 1.3, false)] as [(Bool, TimeInterval, Bool)] {
            var state = state(reorder: allowed)
            press(&state, 0)
            let first = state.drag(to: center(1), timestamp: time, in: layout)
            XCTAssertEqual(first, reorders ? .reorders(started: true) : .selects(moved: true))
            XCTAssertEqual(state.drag(to: center(2), timestamp: 9, in: layout), reorders ? .reorders(started: false) : .selects(moved: true))
            XCTAssertEqual(state.reorderGesture != nil, reorders)
            XCTAssertEqual(state.selectionGesture == nil, reorders)
        }
        var single = LoomTabGroupState(elastic: false)
        single.apply(settings(reorder: true), contents([0]))
        press(&single, 0)
        XCTAssertEqual(single.drag(to: center(2), timestamp: 9, in: LoomTabGroupLayout(size: CGSize(width: 408, height: 48), count: 1, scale: 2)), .selects(moved: false))
    }

    func testTheOtherTabsMakeRoomForTheDraggedOne() {
        var state = state(reorder: true)
        press(&state, 0)
        _ = state.drag(to: CGPoint(x: 260, y: 24), timestamp: 5, in: layout)
        XCTAssertEqual((0..<4).map { state.itemCenter($0, width: 80, in: layout) }, [260, 54, 154, 354])
        _ = state.endGesture()
        press(&state, 3)
        _ = state.drag(to: center(1), timestamp: 5, in: layout)
        XCTAssertEqual((0..<4).map { state.itemCenter($0, width: 80, in: layout) }, [54, 254, 354, 154])
        _ = state.endGesture()
        XCTAssertEqual((0..<4).map { state.itemCenter($0, width: 80.5, in: layout) }, [53.75, 153.75, 253.75, 353.75])
    }

    func testAPressOnAMovingTabHoldsItWhereItIsShown() {
        var state = state(reorder: true)
        state.press(1, at: center(1), center: 129, resting: 154, timestamp: 1, in: layout)
        XCTAssertEqual(state.gesture?.heldPosition, 0.75)
        XCTAssertEqual(state.itemCenter(1, width: 80, in: layout), 129)
        XCTAssertEqual(state.itemCenter(2, width: 80, in: layout), 254)
        press(&state, 1)
        XCTAssertNil(state.gesture?.heldPosition)
    }

    func testTheSelectedTabKeepsItsSelectionThroughAReorder() throws {
        for (selected, from, to, result) in [(0, 0, 2, 2), (1, 0, 2, 0), (3, 0, 2, 3), (1, 3, 0, 2), (2, 1, 1, 2)] {
            var state = state(selected, reorder: true)
            press(&state, from)
            _ = state.drag(to: CGPoint(x: center(to).x + (from == to ? 10 : 0), y: 24), timestamp: 5, in: layout)
            state.reorder(try XCTUnwrap(state.reorderGesture))
            XCTAssertEqual(state.selectedIndex, result)
        }
        XCTAssertTrue(layout.keepsReorder(at: CGPoint(x: -15, y: -19)))
        XCTAssertFalse(layout.keepsReorder(at: CGPoint(x: -17, y: 24)))
        XCTAssertFalse(layout.keepsReorder(at: CGPoint(x: 24, y: 69)))
    }

    func testChangesOfTheGroupDecideWhetherThePressSurvives() {
        func change(_ state: LoomTabGroupState, _ settings: LoomTabGroupState.Settings, _ next: LoomTabGroupState.Contents, groupChanged: Bool = false) -> [Bool] {
            let change = state.change(to: settings, next, groupChanged: groupChanged)
            return [change.selects, change.rebuilds, change.cancels]
        }
        let plain = state(), elastic = state(elastic: true), both = state(reorder: true, elastic: true)
        XCTAssertEqual(change(plain, settings(), contents()), [false, false, false])
        XCTAssertEqual(change(plain, settings(), contents(), groupChanged: true), [false, false, true])
        XCTAssertEqual(change(plain, settings(), contents(width: 300)), [false, true, true])
        XCTAssertEqual(change(plain, settings(), contents([0, 1, 2])), [false, true, true])
        XCTAssertEqual(change(plain, settings(hidden: true), contents()), [false, false, true])
        XCTAssertEqual(change(plain, settings(reorder: true), contents()), [false, false, true])
        XCTAssertEqual(change(plain, settings(2), contents([3, 1, 2, 0])), [true, false, false])
        XCTAssertEqual(change(elastic, settings(2), contents()), [true, false, true])
        XCTAssertEqual(change(elastic, settings(), contents([3, 1, 2, 0])), [false, false, true])
        XCTAssertEqual(change(both, settings(2, reorder: true), contents([3, 1, 2, 0])), [true, false, false])
    }

    func testAMissingTabIsNotANewSelectionOnEveryRender() {
        for (selected, count) in [(9, 4), (-1, 4), (1, 0)] {
            var state = LoomTabGroupState(elastic: true)
            let contents = contents(Array(0..<count))
            state.apply(settings(selected), contents)
            XCTAssertEqual(state.change(to: settings(selected), contents, groupChanged: false), LoomTabGroupState.Change(selects: false, rebuilds: false, cancels: false))
        }
        XCTAssertTrue(state(9).change(to: settings(2), contents(), groupChanged: false).selects)
    }

    func testTheSelectionStaysInsideTheTabs() {
        XCTAssertEqual(state(9).selectedIndex, 3)
        XCTAssertEqual(state(-4).selectedIndex, 0)
        XCTAssertEqual(state(.max).selectedIndex, 3)
        var state = state(3)
        state.removeItems()
        XCTAssertEqual(state.count, 0)
        XCTAssertEqual(state.contents.size.width, 408)
        state.apply(settings(2), LoomTabGroupState.Contents())
        XCTAssertEqual(state.selectedIndex, 0)
    }

    private func root(_ source: String) throws -> Element {
        LoomTestPage(document: try LoomCompiler.compile(source), trust: .app).root
    }

    func testTheGroupFindsItsOutermostItemsInOrder() throws {
        let source = """
        VStack {
            HStack {
                HStack {
                    VStack { Text("in").id("tabs.item.inner") }.id("tabs.item.a")
                    HStack { Text("b").id("tabs.item.b") }
                    Text("x").id("other.item.c")
                }.id("tabs.items")
                Text("outside").id("tabs.item.d")
            }.id("tabs")
        }
        """
        let found = try XCTUnwrap(LoomTabGroupElements("tabs", in: root(source)))
        XCTAssertEqual(found.items.map(\.style.id), ["tabs.item.a", "tabs.item.b"])
        XCTAssertEqual(found.container.style.id, "tabs.items")
        XCTAssertTrue(found.container.isDescendant(of: found.group))
        XCTAssertFalse(found.group.isDescendant(of: found.container))
        let bare = try XCTUnwrap(LoomTabGroupElements("tabs", in: root(source.replacingOccurrences(of: "tabs.items", with: "row"))))
        XCTAssertTrue(bare.container === bare.group)
        XCTAssertEqual(bare.items.map(\.style.id), ["tabs.item.a", "tabs.item.b", "tabs.item.d"])
        XCTAssertNil(LoomTabGroupElements("missing", in: try root(source)))
        XCTAssertNil(LoomTabGroupElements("tabs", in: try root(#"VStack { HStack { Text("a").id("tabs.item.a") }.hidden(true).id("tabs") }"#)))
    }

    func testExposedTabsSkipHiddenAndIgnoredBranches() throws {
        let source = """
        VStack {
            HStack {
                VStack { Text("a").id("a"); Text("inner").id("skip") }
                Text("hidden").hidden(true).id("hidden")
                VStack { Text("ignored").id("ignored") }.accessibility("", role: "none")
                VStack { VStack { Text("nested").id("nested") } .id("b") }
                Segments(items: ["1", "2"], selected: 0).id("segments")
            }.id("tabs")
        }
        """
        let group = try XCTUnwrap(LoomTabGroupElements("tabs", in: root(source))).group
        XCTAssertTrue(group.hasSegmentsDescendant)
        let exposed = LoomTabGroupElements.exposed(in: group, hasPagers: false) { ["a", "b", "nested", "hidden", "ignored", "segments"].contains($0.style.id) }
        XCTAssertEqual(exposed.map(\.style.id), ["a", "b", "segments"])
    }
}
