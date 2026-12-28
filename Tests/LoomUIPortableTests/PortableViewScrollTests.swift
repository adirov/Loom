#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class PortableViewScrollTests: XCTestCase {
    private let source = """
    state second = false
    VStack(spacing: 0) {
        ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).id("first")
        if second { ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).id("second") }
    }
    """

    private func open(rendersInitially: Bool = true) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 200), trust: .app, rendersInitially: rendersInitially)
    }

    func testTheFirstScrollAfterAnObserverIsAddedIsReported() throws {
        for rendersInitially in [true, false] {
            let view = try open(rendersInitially: rendersInitially)
            var offsets: [CGFloat] = []
            view.onScroll = { offsets.append($0.scrollOffset.y) }
            XCTAssertTrue(view.scroll(id: "first", toOffset: 100, animated: false))
            view.advanceScrolling()
            XCTAssertEqual(offsets, [100])
            view.runtime.set("second", .bool(true))
            view.updateNow()
            XCTAssertTrue(view.scroll(id: "second", toOffset: 70, animated: false))
            view.advanceScrolling()
            XCTAssertEqual(offsets, [100, 70])
        }
        for rendersInitially in [true, false] {
            let view = try open(rendersInitially: rendersInitially)
            var offsets: [CGFloat] = []
            view.onScroll = { offsets.append($0.scrollOffset.y) }
            view.updateIfPending()
            try XCTUnwrap(view.element(id: "first")).scrollOffset.y = 30
            view.advanceScrolling()
            view.runtime.set("second", .bool(true))
            view.updateNow()
            try XCTUnwrap(view.element(id: "second")).scrollOffset.y = 50
            view.advanceScrolling()
            XCTAssertEqual(offsets, [30, 50])
        }
    }

    func testAnObserverHearsOnlyWhatHappensAfterItIsAdded() throws {
        let view = try open(), scroll = try XCTUnwrap(view.firstScroll())
        var offsets: [CGFloat] = []
        view.onScroll = { offsets.append($0.scrollOffset.y) }
        view.advanceScrolling()
        view.onScroll = nil
        view.scroll(scroll, toOffset: 40, animated: false)
        view.advanceScrolling()
        view.onScroll = { offsets.append($0.scrollOffset.y) }
        view.advanceScrolling()
        XCTAssertEqual(offsets, [])
        view.scroll(scroll, toOffset: 60, animated: false)
        view.onScroll = { offsets.append($0.scrollOffset.y + 1000) }
        view.advanceScrolling()
        XCTAssertEqual(offsets, [1060])
    }

    func testAnUnanimatedScrollDoesNotEndOverscroll() throws {
        let view = try open(), scroll = try XCTUnwrap(view.firstScroll())
        view.updateIfPending()
        let maxOffset = scroll.maxScrollOffset
        scroll.scrollOffset.y = maxOffset + 5
        view.needsLayout = false
        var completions: [Bool] = []
        view.scroll(scroll, toOffset: maxOffset, animated: false) { completions.append($0) }
        XCTAssertEqual(scroll.scrollOffset.y, maxOffset + 5)
        XCTAssertFalse(view.needsLayout)
        XCTAssertEqual(completions, [true])
    }

    func testHoldsWheelTakesPassingVerticalNotchWhileStripHasRoom() throws {
        let view = LoomView(document: try LoomCompiler.compile("ScrollView(.horizontal, wheel: \"pass\") { HStack { Rect().frame(width: 400, height: 40) } }.frame(width: 100, height: 40).id(\"strip\")"),
                            context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 40), trust: .app)
        let strip = try XCTUnwrap(view.element(id: "strip")), notch = InputEventStub(dy: -2, precise: false, over: CGPoint(x: 50, y: 20))
        XCTAssertTrue(view.holdsWheel(notch))
        strip.scrollOffset.x = strip.furthestScrollOffset
        XCTAssertFalse(view.holdsWheel(notch))
    }
}
#endif
