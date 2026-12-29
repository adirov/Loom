import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListMoveAnimationTests: XCTestCase {
    private func view(_ rows: String = "ScrollView { List(spacing: 0) { for row in rows key row { ZStack { Rect().fill(\"#ff0000\").frame(width: 40, height: 20) }.frame(width: 100, height: 20).id(\"row\" + str(row)) } } }.frame(height: 100)",
                      prepare: (LoomView) -> Void) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("state rows = range(0, 60)\n" + rows), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        view.trust = .app; view.structuralAnimation = 0.4
        prepare(view); view.updateNow()
        return view
    }

    private func move(_ key: Int, to index: Int, in view: LoomView) {
        XCTAssertTrue(view.runtime.applyListOps("rows", [.move(key: .int(key), to: index)]))
        view.updateNow(); view.rustPage?.flushPendingSync()
    }

    private func retiring(_ view: LoomView) -> CALayer? { view.layer?.sublayers?.first { $0.animation(forKey: "retire") != nil } }

    private func layer(_ view: LoomView, _ row: Int) throws -> CALayer {
        try XCTUnwrap(view.attachmentLayers(id: "row\(row)").first, "\(row)")
    }

    private func slide(_ layer: CALayer, axis: KeyPath<CGPoint, CGFloat> = \.y) -> CGFloat? {
        (layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CABasicAnimation }.first { $0.keyPath == "position" }
            .flatMap { a in (a.fromValue as? NSValue).map { $0.pointValue[keyPath: axis] - (a.isAdditive ? 0 : layer.position[keyPath: axis]) } }
    }

    func testARowThatLeavesTheScreenFadesWhereItWas() throws {
        let view = try view { $0.fadesOffscreenListMoves = true }
        let place = try layer(view, 1).convert(CGPoint.zero, to: view.layer)
        move(1, to: 40, in: view)
        let old = try XCTUnwrap(retiring(view)), copy = try XCTUnwrap(old.sublayers?.first)
        XCTAssertFalse(view.attachmentLayers(id: "row1").contains(copy))
        XCTAssertNotNil(old.superlayer)
        XCTAssertEqual(copy.convert(CGPoint.zero, to: view.layer), place)
        let fade = try XCTUnwrap(old.animation(forKey: "retire") as? CABasicAnimation)
        XCTAssertEqual(fade.keyPath, "opacity")
        XCTAssertEqual(fade.fromValue as? Float, 1)
        XCTAssertEqual(fade.toValue as? Float, 0)
        XCTAssertEqual(fade.duration, 0.4)
        XCTAssertEqual(slide(try layer(view, 2)), 20)
    }

    func testAMovedRowDoesNotPlayTheExitOfAViewThatIsRemoved() throws {
        let view = try view("ScrollView { List(spacing: 0) { for row in rows key row { ZStack { Rect().fill(\"#ff0000\").frame(width: 40, height: 20) }.frame(width: 100, height: 20).transition(\"|shrink/0.7\").id(\"row\" + str(row)) } } }.frame(height: 100)") {
            $0.fadesOffscreenListMoves = true
        }
        _ = try layer(view, 1)
        move(1, to: 40, in: view)
        let old = try XCTUnwrap(retiring(view))
        XCTAssertEqual(old.animation(forKey: "retire")?.duration, 0.4)
        XCTAssertNil(old.animation(forKey: "retireScale"))
    }

    func testARowThatComesOntoTheScreenFadesInItsPlace() throws {
        let view = try view { $0.fadesOffscreenListMoves = true }
        move(40, to: 1, in: view)
        let new = try layer(view, 40), fade = try XCTUnwrap(new.animation(forKey: CALayer.listMoveEntrance) as? CABasicAnimation)
        XCTAssertEqual(fade.keyPath, "opacity")
        XCTAssertEqual(fade.fromValue as? Int, 0)
        XCTAssertEqual(fade.toValue as? Float, 1)
        XCTAssertEqual(fade.duration, 0.4)
        XCTAssertNil(slide(new))
        XCTAssertEqual(slide(try layer(view, 1)), -20)
    }

    func testARowThatFadesInStandsOnItsBackdrop() throws {
        let view = try view { ($0.fadesOffscreenListMoves, $0.listMoveBackdrop) = (true, "card") }
        move(40, to: 1, in: view)
        let new = try layer(view, 40), cover = try XCTUnwrap(new.sublayers?.last), fade = try XCTUnwrap(cover.animation(forKey: "retire") as? CABasicAnimation)
        XCTAssertNil(new.animation(forKey: CALayer.listMoveEntrance))
        XCTAssertEqual([new.animation(forKey: LoomView.listMoveBackdropKey)?.duration, new.animation(forKey: LoomView.listMoveRaiseKey)?.duration, fade.duration], [0.4, 0.4, 0.4])
        XCTAssertEqual([fade.fromValue as? Int, fade.toValue as? Int], [1, 0])
        XCTAssertEqual(cover.frame, new.bounds); XCTAssertEqual(cover.bounds.size, CGSize(width: 100, height: 20))
        XCTAssertNotNil(cover.backgroundColor)
    }

    func testARowThatStaysOnTheScreenFadesOnlyWhenTheHostAsksForIt() throws {
        for (offscreen, always) in [(true, false), (false, true), (true, true)] {
            let view = try view { ($0.fadesOffscreenListMoves, $0.crossfadesListMoves) = (offscreen, always) }
            let old = try layer(view, 3)
            move(3, to: 1, in: view)
            let new = try layer(view, 3)
            XCTAssertEqual((retiring(view)?.sublayers?.first ?? old) === new, !always)
            XCTAssertEqual(retiring(view) != nil, always)
            XCTAssertEqual(new.animation(forKey: CALayer.listMoveEntrance) != nil, always)
            XCTAssertEqual(slide(new), always ? nil : 40)
        }
    }

    func testAMovedRowFadesWhereAScrollThatKeepsTheOtherRowsPutsIt() throws {
        let view = try view { $0.fadesOffscreenListMoves = true }
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 200)
        view.updateNow()
        let place = try layer(view, 12).convert(CGPoint.zero, to: view.layer).y + scroll.scrollOffset.y
        move(12, to: 2, in: view)
        XCTAssertEqual(scroll.scrollOffset.y, 220)
        let old = try XCTUnwrap(retiring(view)), copy = try XCTUnwrap(old.sublayers?.first)
        XCTAssertFalse(view.attachmentLayers(id: "row12").contains(copy))
        XCTAssertNotNil(old.animation(forKey: "retire"))
        XCTAssertEqual(copy.convert(CGPoint.zero, to: view.layer).y + scroll.scrollOffset.y, place + 20)
    }

    func testARowFromOutsideSlidesInFromTheEdgeWhenTheHostAsksForIt() throws {
        for (key, scrolled, index, edge) in [(40, 0, 1, 100), (5, 800, 42, -20)] as [(Int, CGFloat, Int, CGFloat)] {
            for enters in [true, false] {
                let view = try view { ($0.listMoveBackdrop, $0.animatesEnteringListMoves) = ("card", enters) }
                view.lazyKeep = 0.25
                let scroll = try XCTUnwrap(view.firstScroll())
                if scrolled > 0 { view.scroll(scroll, by: scrolled); view.updateNow() }
                move(key, to: index, in: view)
                XCTAssertEqual(slide(try layer(view, key)), enters ? edge + scroll.scrollOffset.y - CGFloat(index * 20) : nil, "\(key) \(enters)")
            }
        }
    }

    func testARowThatWasDrawnSlidesFromItsPlaceAndNotFromTheEdge() throws {
        let view = try view { $0.animatesEnteringListMoves = true }
        move(3, to: 1, in: view)
        let layer = try layer(view, 3)
        XCTAssertEqual(slide(layer), 40)
        XCTAssertEqual((layer.animationKeys() ?? []).filter { (layer.animation(forKey: $0) as? CABasicAnimation)?.keyPath == "position" }.count, 1)
    }

    func testAMovedRowIsRaisedOnItsBackdrop() throws {
        for enters in [false, true] {
            let view = try view { ($0.listMoveBackdrop, $0.animatesEnteringListMoves) = ("card", enters) }
            move(3, to: 1, in: view)
            let moved = try layer(view, 3), other = try layer(view, 1)
            XCTAssertEqual((moved.animation(forKey: LoomView.listMoveRaiseKey) as? CABasicAnimation)?.fromValue as? CGFloat, moved.zPosition + 1)
            XCTAssertEqual([LoomView.listMoveRaiseKey, LoomView.listMoveBackdropKey].map { moved.animation(forKey: $0)?.duration }, [0.4, 0.4])
            XCTAssertEqual(moved.bounds.size, CGSize(width: 100, height: 20))
            XCTAssertNil(other.animation(forKey: LoomView.listMoveRaiseKey))
        }
        let crossfading = try view { ($0.listMoveBackdrop, $0.crossfadesListMoves) = ("card", true) }
        move(3, to: 1, in: crossfading)
        XCTAssertNil(try layer(crossfading, 3).animation(forKey: LoomView.listMoveRaiseKey))
    }

    func testAMovedRowOfAHorizontalListIsRaisedToo() throws {
        let view = try view("ScrollView(.horizontal) { HList(spacing: 0) { for row in rows key row { ZStack { Rect().fill(\"#ff0000\").frame(width: 20, height: 40) }.frame(width: 20, height: 100).id(\"row\" + str(row)) } } }.frame(width: 100, height: 100)") {
            $0.listMoveBackdrop = "card"
        }
        move(3, to: 1, in: view)
        let moved = try layer(view, 3)
        XCTAssertEqual(slide(moved, axis: \.x), 40)
        XCTAssertNotNil(moved.animation(forKey: LoomView.listMoveRaiseKey))
        XCTAssertNil(try layer(view, 1).animation(forKey: LoomView.listMoveRaiseKey))
    }
}
