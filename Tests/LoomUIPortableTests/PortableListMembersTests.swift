#if LOOM_PORTABLE
import Foundation
import LoomCompiler
@testable import LoomCore
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableListMembersTests: HeldMotionTestCase {

    private func feed(_ count: Int = 60, at offset: CGFloat, prepare: (LoomView) -> Void = { _ in }) throws -> (view: LoomView, list: Element) {
        let view = try view("""
        state rows = range(0, \(count))
        state tall = -1
        ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 50, height: row == tall ? 50 : 20).id("row" + str(row)) } } }.frame(height: 100).id("list")
        """)
        prepare(view)
        let list = try XCTUnwrap(view.element(id: "list"))
        view.scroll(list, toOffset: offset, animated: false)
        view.updateNow()
        return (view, list)
    }

    private func change(_ view: LoomView, _ name: String, _ value: Value) { view.runtime.set(name, value) }

    private func place(_ view: LoomView, _ id: String, in list: Element) -> CGFloat? {
        view.element(id: id).map { view.rect(of: $0).minY - view.rect(of: list).minY }
    }

    private func built(_ view: LoomView) -> [Int] {
        let rows = view.runtime.lazyForEaches[0].lazyRows ?? []
        return rows.indices.filter { rows[$0] != nil }
    }

    private func updates(of view: LoomView) -> () -> [LoomAnimatedUpdate] {
        var seen: [LoomAnimatedUpdate] = []
        view.surface.session.onAnimatedUpdate = { seen.append($0) }
        return { seen }
    }

    func testRowsStandAtOnceWhenTheHostAsksForNoAnimation() throws {
        let row = "Rect().frame(width: 50, height: row == 0 ? space : 20)"
        let view = try view("meta structuralAnimation = 0.2\nstate space = 0\nScrollView { List { for row in range(0, 10) key row { \(row) } } }.frame(height: 100)")
        let seen = updates(of: view)
        for (duration, space, slides) in [(nil, 5, 1), (0.2, 10, 2), (0, 20, 2)] as [(Double?, Int, Int)] {
            view.structuralAnimation = duration ?? view.structuralAnimation
            change(view, "space", .int(space))
            view.updateNow()
            XCTAssertEqual(seen().count, slides, "\(String(describing: duration))")
        }
    }

    func testEveryMemberStartsAsOnTheMac() throws {
        let view = try view("Rect()")
        XCTAssertEqual(view.lazyViewportPadding, 0.25)
        XCTAssertEqual(view.lazyKeep, 4)
        XCTAssertEqual(view.renderMargins.create, 200)
        XCTAssertEqual(view.renderMargins.keep, 520)
        XCTAssertTrue(view.prewarmsListText)
        XCTAssertTrue(view.shapesOffMain)
        XCTAssertTrue(view.coalescesListScrollUpdates)
        XCTAssertFalse(view.rigidListRows)
        XCTAssertFalse(view.fadesOffscreenListMoves)
        XCTAssertNil(view.listMoveBackdrop)
        XCTAssertEqual(view.fractionalLayerFrameIDs, [])
    }

    func testMembersKeepWhatTheyAreGivenWithinTheLimitsOfTheMac() throws {
        let view = try view("Rect()")
        for (given, kept) in [(CGFloat(1), CGFloat(0.25)), (-1, 0), (.nan, 0.25), (.infinity, 0.25), (0.1, 0.1)] {
            view.lazyViewportPadding = given
            XCTAssertEqual(view.lazyViewportPadding, kept)
        }
        view.renderMargins = (300, 100)
        XCTAssertEqual(view.renderMargins.create, 300)
        XCTAssertEqual(view.renderMargins.keep, 300)
        view.renderMargins = (0, 140)
        XCTAssertEqual(view.renderMargins.keep, 140)
        view.lazyKeep = 10
        view.prewarmsListText = false
        view.shapesOffMain = false
        view.coalescesListScrollUpdates = false
        view.rigidListRows = true
        view.fadesOffscreenListMoves = true
        view.listMoveBackdrop = "card"
        view.fractionalLayerFrameIDs = ["-card"]
        XCTAssertEqual(view.lazyKeep, 10)
        XCTAssertFalse(view.prewarmsListText)
        XCTAssertFalse(view.shapesOffMain)
        XCTAssertFalse(view.coalescesListScrollUpdates)
        XCTAssertTrue(view.rigidListRows)
        XCTAssertTrue(view.fadesOffscreenListMoves)
        XCTAssertEqual(view.listMoveBackdrop, "card")
        XCTAssertEqual(view.fractionalLayerFrameIDs, ["-card"])
    }

    func testAnotherDocumentKeepsTheMembers() throws {
        let view = try view("Rect()")
        view.lazyKeep = 2
        view.rigidListRows = true
        view.listMoveBackdrop = "card"
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }), document: try LoomCompiler.compile("Rect().id(\"other\")"))
        XCTAssertEqual(view.surface.session.hostRules.rowKeep, 2)
        XCTAssertTrue(view.surface.session.hostRules.rigidRows)
        XCTAssertEqual(view.surface.session.hostRules.moveBackdrop, "card")
    }

    func testAnUpdateMayKeepTheScrollOffsetInPlaceOfTheRows() throws {
        let cases: [(name: String, state: String, value: Value, moved: CGFloat)] = [
            ("rows added above", "rows", numbers([100, 101, 102] + Array(0..<60)), 60),
            ("rows removed above", "rows", numbers(Array(3..<60)), -60),
            ("a row above grown", "tall", .int(2), 30)
        ]
        for (name, state, value, moved) in cases {
            let anchored = try feed(at: 210)
            XCTAssertEqual(place(anchored.view, "row10", in: anchored.list), -10, name)
            change(anchored.view, state, value)
            anchored.view.updateNow()
            XCTAssertEqual(anchored.list.scrollOffset.y, 210 + moved, name)
            XCTAssertEqual(place(anchored.view, "row10", in: anchored.list), -10, name)

            let kept = try feed(at: 210)
            change(kept.view, state, value)
            kept.view.updateNow(preservingScrollOffsetOf: kept.list)
            XCTAssertEqual(kept.list.scrollOffset.y, 210, name)
            XCTAssertEqual(place(kept.view, "row10", in: kept.list), -10 + moved, name)
        }
    }

    func testChangesInTheMiddleAndAtTheEndMoveNothingAbove() throws {
        for (name, rows) in [("middle", Array(0..<12) + [100] + Array(12..<60)), ("end", Array(0..<60) + [100])] {
            let kept = try feed(at: 210)
            change(kept.view, "rows", numbers(rows))
            kept.view.updateNow(preservingScrollOffsetOf: kept.list)
            XCTAssertEqual(kept.list.scrollOffset.y, 210, name)
            XCTAssertEqual(place(kept.view, "row10", in: kept.list), -10, name)
            XCTAssertEqual(place(kept.view, "row11", in: kept.list), 10, name)
        }
    }

    func testTheOffsetStaysWhenTheFirstRowShownLeaves() throws {
        let kept = try feed(at: 210)
        change(kept.view, "rows", numbers(Array(0..<10) + Array(11..<60)))
        kept.view.updateNow(preservingScrollOffsetOf: kept.list)
        XCTAssertEqual(kept.list.scrollOffset.y, 210)
        XCTAssertNil(place(kept.view, "row10", in: kept.list))
        XCTAssertEqual(place(kept.view, "row11", in: kept.list), -10)
    }

    func testAKeptOffsetStaysWithinTheContent() throws {
        let kept = try feed(at: 1100)
        change(kept.view, "rows", numbers(Array(0..<30)))
        kept.view.updateNow(preservingScrollOffsetOf: kept.list)
        XCTAssertEqual(kept.list.scrollOffset.y, 500)
    }

    func testOnlyTheNextUpdateKeepsTheOffset() throws {
        let kept = try feed(at: 210)
        change(kept.view, "rows", numbers([100] + Array(0..<60)))
        kept.view.updateNow(preservingScrollOffsetOf: kept.list)
        XCTAssertEqual(kept.list.scrollOffset.y, 210)
        change(kept.view, "rows", numbers([101, 100] + Array(0..<60)))
        kept.view.updateNow()
        XCTAssertEqual(kept.list.scrollOffset.y, 230)
    }

    func testOnlyTheNamedScrollKeepsItsOffset() throws {
        let view = try view("""
        state rows = range(0, 60)
        HStack(spacing: 0) {
            ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 50, height: 20) } } }.frame(width: 50, height: 100).id("left")
            ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 50, height: 20) } } }.frame(width: 50, height: 100).id("right")
        }
        """)
        let left = try XCTUnwrap(view.element(id: "left")), right = try XCTUnwrap(view.element(id: "right"))
        for scroll in [left, right] { view.scroll(scroll, toOffset: 210, animated: false) }
        view.updateNow()
        change(view, "rows", numbers([100] + Array(0..<60)))
        view.updateNow(preservingScrollOffsetOf: left)
        XCTAssertEqual(left.scrollOffset.y, 210)
        XCTAssertEqual(right.scrollOffset.y, 230)
    }

    func testAnAnimatedScrollGoesOnThroughAKeptOffset() throws {
        let kept = try feed(at: 210)
        var finished: Bool?
        kept.view.scroll(kept.list, toOffset: 410, animated: true, duration: 1, timing: .named("linear")) { finished = $0 }
        now += 0.5
        kept.view.advanceScrolling()
        XCTAssertEqual(kept.list.scrollOffset.y, 360, accuracy: 0.5)
        change(kept.view, "rows", numbers([100, 101, 102] + Array(0..<60)))
        kept.view.updateNow(preservingScrollOffsetOf: kept.list)
        XCTAssertEqual(kept.list.scrollOffset.y, 360, accuracy: 0.5)
        now += 0.5
        kept.view.advanceScrolling()
        XCTAssertEqual(kept.list.scrollOffset.y, 410)
        XCTAssertEqual(finished, true)
    }

    func testRowsAreKeptAsFarAsLazyKeepSays() throws {
        for (keep, first) in [(CGFloat(10), 199), (4, 229), (1, 244), (0.25, 247)] {
            let page = try feed(1000, at: 0) { $0.lazyKeep = keep }
            for offset in stride(from: CGFloat(100), through: 5000, by: 100) {
                page.view.scroll(page.list, toOffset: offset, animated: false)
                page.view.updateNow()
            }
            XCTAssertEqual(built(page.view).first, first, "\(keep)")
        }
    }

    func testViewportPaddingMattersOnlyBelowTheMarginOfTheDocument() throws {
        let cases: [(meta: String, padding: CGFloat, rows: ClosedRange<Int>)] = [
            ("", 0, 47...57), ("", 0.25, 47...57), ("meta lazyMargin = 0", 0, 50...55), ("meta lazyMargin = 0", 0.25, 48...56)
        ]
        for (meta, padding, rows) in cases {
            let view = try view("""
            \(meta)
            ScrollView { List(spacing: 0) { for row in range(0, 100) key row { Rect().frame(width: 50, height: 20) } } }.frame(height: 100)
            """)
            view.lazyViewportPadding = padding
            view.lazyKeep = 0.25
            view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 1000, animated: false)
            view.updateNow()
            XCTAssertEqual(built(view), Array(rows), "\(meta) \(padding)")
        }
    }

    func testContentOfARigidRowDoesNotSlideInsideIt() throws {
        for rigid in [false, true] {
            let view = try view("""
            state tall = -1
            ScrollView { List(spacing: 0) { for row in range(0, 10) key row { HStack(spacing: 0) { Rect().frame(width: 10, height: 10).id("dot" + str(row)) }.frame(width: 100, height: row == tall ? 60 : 20).id("row" + str(row)) } } }.frame(height: 100)
            """)
            view.structuralAnimation = 0.3
            view.rigidListRows = rigid
            let seen = updates(of: view)
            change(view, "tall", .int(0))
            view.updateNow()
            let moved = seen().flatMap { $0.places.map(\.element.style.id) }
            XCTAssertTrue(moved.contains("row1"), "\(rigid) \(moved)")
            XCTAssertEqual(moved.contains("dot0"), !rigid, "\(rigid) \(moved)")
        }
    }

    private func moved(_ key: Int, to index: Int, prepare: (LoomView) -> Void) throws -> (view: LoomView, update: LoomAnimatedUpdate) {
        let page = try feed(at: 0, prepare: prepare)
        page.view.structuralAnimation = 0.3
        let seen = updates(of: page.view)
        XCTAssertTrue(page.view.runtime.applyListOps("rows", [.move(key: .int(key), to: index)]))
        page.view.updateNow()
        return (page.view, try XCTUnwrap(seen().last))
    }

    func testAMovedRowWithOneEndOffScreenFades() throws {
        let fades: (LoomView) -> Void = { $0.fadesOffscreenListMoves = true }
        let leaving = try XCTUnwrap(try moved(1, to: 30, prepare: fades).update.fades.first)
        XCTAssertEqual(leaving.leaving.map(\.frame.minY), [20])
        XCTAssertEqual(leaving.coming.count, 0)
        let coming = try moved(30, to: 1, prepare: fades)
        let fade = try XCTUnwrap(coming.update.fades.first)
        XCTAssertEqual(fade.leaving.count, 0)
        XCTAssertEqual(fade.coming.map(\.style.id), ["row30"])
        XCTAssertFalse(coming.update.places.contains { place in fade.coming.contains { $0 === place.element } })
        XCTAssertEqual(try moved(1, to: 3, prepare: fades).update.fades.count, 0)
        XCTAssertEqual(try moved(1, to: 30) { _ in }.update.fades.count, 0)
    }

    func testMovedRowsAreLiftedWhenTheyHaveABackdrop() throws {
        let lifted = try moved(1, to: 3) { $0.listMoveBackdrop = "card" }
        XCTAssertEqual(lifted.update.lifted.map(\.style.id), ["row1"])
        XCTAssertEqual(try moved(1, to: 3) { _ in }.update.lifted.count, 0)
    }
}
#endif
