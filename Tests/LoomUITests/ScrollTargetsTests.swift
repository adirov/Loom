import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollTargetsTests: LoomUITestCase {
    static let behaviour = [
        "scrollElement(id:) finds the vertical ScrollView with that id and answers from a cache until the scroll targets change; an unknown id is nil",
        "scroll(id:toOffset:) moves only the ScrollView with that id; scroll(_:toOffset:) and firstScroll() keep working on the first ScrollView",
        "two ScrollViews of one view scroll independently and keep their own offsets",
        "contentInsets(top:bottom:) insets one ScrollView's content, follows state and leaves its siblings and the view-wide host insets alone",
        "scrollerInsets(top:bottom:) shortens the knob track of that ScrollView only",
        "setScrollInsets keeps applying to the first ScrollView that has no contentInsets of its own",
        "a held scroll position is kept per ScrollView: rows merged above one list keep its anchor while the other list keeps its own, and the legacy single hold still anchors the first ScrollView",
        "a user or programmatic scroll releases only the hold of the ScrollView it moved",
        "without a hold, rows merged above the first row of a list at the top leave the offset at the top",
    ]

    private func makeView(_ source: String, width: CGFloat = 200, height: CGFloat = 300) throws -> LoomView {
        let view = try loomView(source, width: width, height: height)
        view.structuralAnimation = 0
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: width, height: height))
        view.updateNow()
        return view
    }

    private func rows(_ range: ClosedRange<Int>) -> Value { .list(range.map { .int($0) }) }

    private func twoScrollView() throws -> LoomView {
        let view = try makeView(Self.fixture("held-two-scrolls"))
        view.runtime.set("rowsA", rows(1...30))
        view.runtime.set("rowsB", rows(101...130))
        view.updateNow()
        return view
    }

    func testScrollElementFindsScrollsByIdAndFirstScrollStaysTheFirst() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        XCTAssertTrue(a !== b)
        XCTAssertTrue(view.firstScroll() === a)
        XCTAssertTrue(view.scrollElement(id: "a") === a)
        XCTAssertNil(view.scrollElement(id: "missing"))
        XCTAssertNil(view.scrollElement(id: "a1"))
    }

    func testScrollElementFindsAScrollViewAfterItsIdChanges() throws {
        let view = try makeView("""
        state tab = "inbox"
        ScrollView { Rect().frame(height: 900) }.frame(width: 100, height: 100).id(tab)
        """)
        XCTAssertNotNil(view.scrollElement(id: "inbox"))
        XCTAssertNil(view.scrollElement(id: "archive"))

        view.runtime.set("tab", .string("archive"))
        view.updateNow()
        XCTAssertNotNil(view.scrollElement(id: "archive"))
        XCTAssertNil(view.scrollElement(id: "inbox"))
    }

    func testScrollingOneScrollViewLeavesTheOtherAlone() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        XCTAssertTrue(view.scroll(id: "b", toOffset: 120, animated: false))
        XCTAssertEqual(b.scrollOffset.y, 120)
        XCTAssertEqual(a.scrollOffset.y, 0)
        XCTAssertTrue(view.scroll(id: "a", toOffset: 60, animated: false))
        XCTAssertEqual(a.scrollOffset.y, 60)
        XCTAssertEqual(b.scrollOffset.y, 120)
        XCTAssertFalse(view.scroll(id: "missing", toOffset: 10, animated: false))
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 0, animated: false)
        XCTAssertEqual(a.scrollOffset.y, 0)
        XCTAssertEqual(b.scrollOffset.y, 120)
    }

    func testContentInsetsApplyToTheirScrollViewAndFollowState() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        XCTAssertEqual(a.contentInsetTop, 50)
        XCTAssertEqual(a.contentInsetBottom, 10)
        XCTAssertEqual(b.contentInsetTop, 0)
        XCTAssertEqual(b.contentInsetBottom, 0)
        let first = try XCTUnwrap(view.element(id: "a1"))
        let other = try XCTUnwrap(view.element(id: "b101"))
        XCTAssertEqual(view.rect(of: first).minY, 50)
        XCTAssertEqual(view.rect(of: other).minY, 0)
        XCTAssertEqual(a.contentSize.height, 50 + 30 * 40 + 10)
        XCTAssertEqual(b.contentSize.height, 30 * 40)
        view.runtime.set("inset", .int(90))
        view.updateNow()
        XCTAssertEqual(a.contentInsetTop, 90)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "a1"))).minY, 90)
        XCTAssertEqual(a.contentSize.height, 90 + 30 * 40 + 10)
        XCTAssertEqual(b.contentSize.height, 30 * 40)
    }

    func testScrollerInsetsShortenOnlyTheirKnobTrack() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a").flatMap(view.scrollBar))
        let b = try XCTUnwrap(view.scrollElement(id: "b").flatMap(view.scrollBar))
        XCTAssertEqual(a.scrollerInsets.top, 50)
        a.showIndicator(); b.showIndicator()
        XCTAssertEqual(a.scrollerInsets.bottom, 10)
        XCTAssertEqual(b.scrollerInsets.top, 0)
        view.scrollerInsets = NSEdgeInsets(top: 7, left: 0, bottom: 3, right: 0)
        XCTAssertEqual(a.scrollerInsets.top, 50)
        XCTAssertEqual(b.scrollerInsets.top, 7)
        view.runtime.set("inset", .int(80))
        view.updateNow()
        XCTAssertEqual(a.scrollerInsets.top, 80)
    }

    func testHostScrollInsetsStillReachTheFirstScrollWithoutItsOwn() throws {
        let view = try makeView("""
        state rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        ScrollView { List(spacing: 0) { for r in rows key r { Rect().frame(height: 40).fillWidth().id("r\\(r)") } } }.fillWidth().fillHeight().id("only")
        """)
        view.setScrollInsets(top: 30, bottom: 20)
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(scroll.contentInsetTop, 30)
        XCTAssertEqual(scroll.contentInsetBottom, 20)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "r1"))).minY, 30)
        let own = try twoScrollView()
        own.setScrollInsets(top: 5, bottom: 5)
        XCTAssertEqual(try XCTUnwrap(own.firstScroll()).contentInsetTop, 50)
        XCTAssertEqual(try XCTUnwrap(own.firstScroll()).contentInsetBottom, 10)
    }

    func testSharedScrollInsetsDoNotTouchTheStyleOfOtherScrolls() throws {
        let view = try twoScrollView()
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollInsets(top: 12, bottom: 4)
        XCTAssertEqual(b.contentInsetTop, 0)
    }

    func testAJumpRemainsCenteredWhenEarlierRowsAreMeasured() throws {
        let view = try makeView(Self.fixture("held-overestimated"), height: 500)
        let scroll = try XCTUnwrap(view.firstScroll()), landed = expectation(description: "landing")
        view.scroll(scroll, toOffset: 0, position: .init(key: .int(20), offset: 110), animated: true, duration: 0.25) { completed in
            XCTAssertTrue(completed)
            landed.fulfill()
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        view.forceUpdate()
        wait(for: [landed], timeout: 1)
        XCTAssertEqual(try XCTUnwrap(view.renderedRows().first { $0.key == .int(20) }).rect.minY, 110, accuracy: 0.5)
    }

    func testAnUnderestimatedRowCanOpenPartwayThroughItsHeight() throws {
        let view = try makeView(Self.fixture("held-underestimated"), height: 150)
        let position = LoomView.LoomScrollPosition(key: .int(50), offset: -456)
        view.setScrollPosition(position)
        XCTAssertEqual(view.scrollPosition(), position)
    }

    func testHeldPositionsAreKeptPerScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        let anchorA = try XCTUnwrap(view.scrollPosition(of: a))
        let anchorB = try XCTUnwrap(view.scrollPosition(of: b))
        XCTAssertEqual(view.scrollPosition(id: "b"), anchorB)
        XCTAssertNotEqual(anchorA.key, anchorB.key)
        view.setScrollPosition(anchorA, in: a, updateImmediately: false)
        view.setScrollPosition(anchorB, inScrollWithID: "b", updateImmediately: false)
        view.runtime.set("rowsA", rows(-9...30))
        view.runtime.set("rowsB", rows(91...130))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "a1"))).minY, 50, accuracy: 0.5)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b101"))).minY, 0, accuracy: 0.5)
        XCTAssertEqual(a.scrollOffset.y, 10 * 40, accuracy: 0.5)
        XCTAssertEqual(b.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testWithoutAHoldRowsMergedAboveTheTopPushTheViewportDown() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        view.runtime.set("rowsA", rows(-9...30))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 0, accuracy: 0.5)
    }

    func testAProgrammaticScrollReleasesOnlyTheHoldOfItsScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition(of: a)), in: a, updateImmediately: false)
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition(of: b)), in: b, updateImmediately: false)
        view.scroll(a, toOffset: 0, animated: false)
        view.runtime.set("rowsA", rows(-9...30))
        view.runtime.set("rowsB", rows(91...130))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 0, accuracy: 0.5)
        XCTAssertEqual(b.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testAUserScrollReleasesOnlyTheHoldOfItsScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition(of: a)), in: a, updateImmediately: false)
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition(of: b)), in: b, updateImmediately: false)
        view.scrollByUser(a, by: 0)
        view.scrollByUser(a, by: 5)
        view.scrollByUser(a, by: -5)
        view.runtime.set("rowsA", rows(-9...30))
        view.runtime.set("rowsB", rows(91...130))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 0, accuracy: 0.5)
        XCTAssertEqual(b.scrollOffset.y, 10 * 40, accuracy: 0.5)
        view.setScrollPosition(nil, in: b)
        view.scroll(b, toOffset: 0, animated: false)
        view.runtime.set("rowsB", rows(81...130))
        view.updateNow()
        XCTAssertEqual(b.scrollOffset.y, 0, accuracy: 0.5)
    }

    func testScrollingAnotherScrollViewKeepsTheLegacyHold() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition()), updateImmediately: false)
        view.scrollByUser(b, by: 5)
        view.runtime.set("rowsA", rows(-9...30))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testAHoldOnOneScrollViewLeavesTheFastPathsOfTheOtherOpen() throws {
        let view = try twoScrollView()
        let b = try XCTUnwrap(view.scrollElement(id: "b")), page = try XCTUnwrap(view.rustPage)
        func holds(_ id: String) -> UInt8? { var r = page.observe([.string("holdsRow"), .string(id)]); return r?.byte() }
        XCTAssertEqual([holds("a"), holds("b")], [0, 0])
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition(of: b)), in: b, updateImmediately: false)
        XCTAssertEqual([holds("a"), holds("b")], [0, 1])
        view.setScrollPosition(nil, in: b)
        XCTAssertEqual([holds("a"), holds("b")], [0, 0])
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition()), updateImmediately: false)
        XCTAssertEqual([holds("a"), holds("b")], [1, 0])
    }

    func testScrollElementSkipsUnchosenFitsAlternativesAndRemembersMisses() throws {
        let view = try makeView(Self.fixture("scroll-target-choices"))
        XCTAssertNil(view.scrollElement(id: "nothing"))
        XCTAssertNil(view.scrollElement(id: "nothing"))
        XCTAssertNotNil(view.scrollElement(id: "wideScroll"))
        XCTAssertNil(view.scrollElement(id: "narrowScroll"))
    }

    func testScrollTargetsFollowTheShownFitsAlternative() throws {
        let view = try makeView(Self.fixture("scroll-target-width"), width: 400)
        XCTAssertNil(view.scrollElement(id: "wide"))
        XCTAssertTrue(view.firstScroll() === view.scrollElement(id: "narrow"))

        view.setFrameSize(NSSize(width: 600, height: 300))
        view.updateNow()
        let wide = try XCTUnwrap(view.scrollElement(id: "wide"))
        XCTAssertNil(view.scrollElement(id: "narrow"))
        XCTAssertTrue(view.firstScroll() === wide)
    }

    func testTheLegacyHoldStillAnchorsTheFirstScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let anchor = try XCTUnwrap(view.scrollPosition())
        XCTAssertEqual(anchor, view.scrollPosition(of: a))
        view.setScrollPosition(anchor, updateImmediately: false)
        view.runtime.set("rowsA", rows(-9...30))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "a1"))).minY, 50, accuracy: 0.5)
        XCTAssertEqual(a.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testInsetsThatAreNotFiniteAreIgnored() throws {
        let view = try makeView(Self.fixture("scroll-target-insets"))
        let scroll = try XCTUnwrap(view.scrollElement(id: "s"))
        for undefined in [false, true] {
            view.handle("grow", [.bool(undefined)])
            view.updateNow()
            XCTAssertEqual(scroll.contentInsetTop, 0)
            XCTAssertEqual(scroll.contentInsetBottom, 0)
            XCTAssertEqual(scroll.styleScrollerInsets?.top, 0)
            XCTAssertEqual(scroll.styleScrollerInsets?.bottom, 0)
            view.update(force: true)
            XCTAssertEqual(scroll.contentSize.height, 800)
        }
    }

    func testAFocusedButtonIsRevealedBetweenTheContentInsets() throws {
        let view = try makeView("""
        ScrollView {
            VStack(spacing: 0) { for r in range(20) key r { Button("Row \\(r)") {}.frame(height: 40).fillWidth().id("b\\(r)") } }
        }.fillWidth().fillHeight().contentInsets(top: 60, bottom: 50).id("s")
        """)
        let scroll = try XCTUnwrap(view.scrollElement(id: "s"))
        view.focus(try XCTUnwrap(view.element(id: "b5")))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b5"))).maxY, 300 - 50 - 8)
        view.scroll(scroll, toOffset: 300, animated: false)
        view.focus(try XCTUnwrap(view.element(id: "b6")))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b6"))).minY, 60 + 8)
        view.scroll(scroll, toOffset: 0, animated: false)
        view.reveal(try XCTUnwrap(view.element(id: "b5")))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b5"))).maxY, 300 - 50)
        view.scroll(scroll, toOffset: 300, animated: false)
        view.reveal(try XCTUnwrap(view.element(id: "b6")))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b6"))).minY, 60)
    }
}
