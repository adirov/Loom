#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class RustLeavingViewTests: RustPageTestCase {
    private static let size = CGSize(width: 240, height: 120)
    private static let points = stride(from: 3, to: 240, by: 9).flatMap { x in stride(from: 3, to: 120, by: 9).map { CGPoint(x: x, y: $0) } }

    private func page(_ content: String) -> String {
        """
        meta structuralAnimation = 0
        state shown = true
        state taps = 0
        state below = 0
        ZStack(alignment: "topLeading") {
            Rect().fillWidth().fillHeight().background("#ffffff")
            \(content)
        }.frame(width: 240, height: 120)
        """
    }

    private func leave(_ name: String, _ content: String, spare: Int = 24) throws {
        let seen = try compareDrawing(page(content), size: Self.size, at: Self.points, tolerance: 40, spare: spare) { hand in
            hand.view.runtime.set("shown", .bool(false)); hand.view.updateNow()
            try hand.look("\(name) early", after: 0.5)
            try hand.look("\(name) late", after: 0.7)
            try hand.look("\(name) gone", after: 1.3)
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        }
        XCTAssertEqual(Set(["open", "\(name) early", "\(name) late", "\(name) gone"].map { seen[$0] }).count, 4, name)
    }

    func testAViewThatFadesOutIsSeenUntilItsEnd() throws {
        try leave("fade", ##"if shown { Rect().frame(width: 180, height: 80).background("#c02020").transition("|fade/2/linear") }"##)
    }

    func testAViewThatShrinksIsSeenUntilItsEnd() throws {
        try leave("shrink", ##"if shown { Rect().frame(width: 180, height: 80).background("#2040c0").transition("|shrink@0.1/2/linear") }"##)
    }

    func testAViewThatMovesOutStaysInsideTheClipOfItsParent() throws {
        try leave("move", ##"ZStack { if shown { Rect().frame(width: 120, height: 60).background("#209040").transition("|slideLeading/2/linear") } }.frame(width: 160, height: 60).cornerRadius(12).background("#d0d0d0").clip()"##)
    }

    func testARowThatLeavesFadesBelowItsNeighbours() throws {
        try leave("row", ##"VStack(spacing: 0) { for item in shown ? [1, 2, 3] : [1, 3] key item { Rect().frame(width: item == 2 ? 200 : 120, height: 30).background(item == 2 ? "#c02020" : "#606060").transition("|fade/2/linear") } }"##)
    }

    func testAParentThatLeavesFadesWithItsContents() throws {
        try leave("parent", ##"if shown { VStack(spacing: 4) { Rect().frame(width: 150, height: 30).background("#2040c0"); Rect().frame(width: 90, height: 30).background("#c0a020") }.padding(8).background("#303030").transition("|fade/2/linear") }"##)
    }

    func testALayoutThatWakesDuringTheFadeShowsOneCopy() throws {
        let content = ##"if shown { Rect().frame(width: 180, height: 80).background("#c02020").transition("|fade/2/linear") }"##
        try compareDrawing(page(content), size: Self.size, at: Self.points, tolerance: 40, spare: 24) { hand in
            hand.view.runtime.set("shown", .bool(false)); hand.view.updateNow()
            try hand.look("before", after: 0.4)
            hand.view.wakeSwiftLayout()
            try hand.look("after", after: 0.4)
            try hand.look("gone", after: 1.7)
        }
    }

    func testAViewThatLeavesTakesNoClicks() throws {
        let content = ##"""
        Rect().frame(width: 200, height: 90).background("#e0e0e0").onTap { below += 1 }
        if shown { Rect().frame(width: 200, height: 90).background("#c02020").onTap { taps += 1 }.transition("|fade/2/linear") }
        """##
        let hand = try playPage(page(content), size: Self.size) { hand in
            try hand.send(.leftMouseDown, 60, 40); try hand.send(.leftMouseUp, 60, 40)
            hand.view.runtime.set("shown", .bool(false)); hand.view.updateNow()
            try hand.look("leaving", after: 0.3)
            try hand.send(.leftMouseDown, 60, 40); try hand.send(.leftMouseUp, 60, 40)
        }
        XCTAssertEqual(["taps", "below"].map { hand.view.runtime.value(of: $0) }, [.int(1), .int(1)])
    }

    func testThePageRestsWhenTheLastViewIsGone() throws {
        _ = try playPage(page(##"if shown { Rect().frame(width: 180, height: 80).background("#c02020").transition("|fade/0.3/linear") }"##), size: Self.size) { hand in
            let root = try XCTUnwrap(hand.view.layer)
            func count(_ layer: CALayer) -> Int { (layer.sublayers ?? []).reduce(1) { $0 + count($1) } }
            let before = count(root)
            hand.view.runtime.set("shown", .bool(false)); hand.view.updateNow()
            try hand.look("leaving", after: 0.1)
            try hand.look("gone", after: 0.6)
            XCTAssertLessThan(count(root), before)
            XCTAssertTrue(hand.view.rustDeferredLayout)
        }
    }
}
#endif
