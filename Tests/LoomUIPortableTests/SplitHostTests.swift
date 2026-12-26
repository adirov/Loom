#if LOOM_PORTABLE
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class SplitHostTests: HeldMotionTestCase {
    private final class Pane: LoomSplitPane {
        let splitPaneSlot: LoomSplitSlot
        var slot: (CGFloat, CGFloat) = (0, 0) { didSet { layouts += 1 } }
        var layouts = 0, events: [String] = [], onSlot: (() -> Void)?
        init(width: CGFloat = 100) { splitPaneSlot = LoomSplitSlot(LoomHostView(frame: CGRect(x: 0, y: 0, width: width, height: 300))) }
        func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat) {
            slot = (leading, trailing)
            onSlot?()
        }
        func splitPaneDidAppear(_ animated: Bool) { events.append("shown") }
        func splitPaneDidDisappear(_ animated: Bool) { events.append("hidden") }
    }

    private final class Columns: LoomSplitDelegate {
        let window: LoomViewWindow, split: LoomSplit, list = Pane(), chat = Pane()
        var width: CGFloat = 300, states: [LoomSplitState] = [], cursor: LoomSplitCursor?, asked = 0

        init(width total: CGFloat) {
            window = LoomViewWindow(size: CGSize(width: total, height: 300))
            split = LoomSplit(frame: window.root.bounds)
            split.collapseToSingle = true
            split.setProportion(LoomSplitProportion(min: 650, max: 1250), state: .dual)
            split.delegate = self
            window.root.addSubview(split.view)
            split.layout()
        }

        func splitViewDidNeedSwapToLayout(state: LoomSplitState) {
            states.append(state)
            split.mustMinimisize = state == .minimisize
            let size = state == .minimisize ? 90 : width
            if state == .single {
                if split.contains(pane: list) { split.remove(pane: list) }
            } else if split.contains(pane: list) {
                split.updateStartSize(size: CGSize(width: size, height: size), pane: list)
            } else {
                split.insert(pane: list, proportion: LoomSplitProportion(min: size, max: size), at: 0)
            }
            if !split.contains(pane: chat) { split.insert(pane: chat, proportion: LoomSplitProportion(min: 380, max: .greatestFiniteMagnitude), at: state == .single ? 0 : 1) }
        }

        func splitViewIsCanMinimisize() -> Bool { true }
        func splitResizeCursor(at point: CGPoint) -> LoomSplitCursor? {
            asked += 1
            return cursor
        }

        func splitViewShouldResize(at point: CGPoint) {
            guard split.state == .dual else { return }
            width = min(max(point.x, 300), split.bounds.width - 380)
            split.updateStartSize(size: CGSize(width: width, height: width), pane: list)
        }

        func drag(by distance: CGFloat) {
            split.view.onEmit?("drag", [.bool(false), .bool(true), .double(5), .double(100), .double(0), .double(0)])
            split.view.onEmit?("drag", [.bool(false), .bool(false), .double(5), .double(100), .double(Double(distance)), .double(0)])
            split.view.onEmit?("release", [])
            split.layout()
        }
    }

    private func frame(_ pane: Pane) -> CGRect { pane.splitPaneView.frame }

    func testAWideWindowShowsTheListBesideTheChatAndANarrowOneOnlyTheChat() {
        let columns = Columns(width: 1000)
        XCTAssertEqual(columns.split.state, .dual)
        XCTAssertTrue(columns.list.splitPaneView.superview === columns.split.view && columns.chat.splitPaneView.superview === columns.split.view)
        XCTAssertEqual(frame(columns.list), CGRect(x: 0, y: 0, width: 300, height: 300))
        XCTAssertEqual(columns.chat.slot.0, 300)
        XCTAssertTrue(LoomSplit.owning(columns.list) === columns.split)
        columns.split.setFrameSize(CGSize(width: 500, height: 300))
        XCTAssertEqual(columns.split.state, .single)
        XCTAssertNil(columns.list.splitPaneView.superview)
        XCTAssertEqual(columns.list.events, ["shown", "hidden"])
        columns.split.layoutSubtreeIfNeeded()
        XCTAssertEqual(columns.chat.slot.0, 0)
        XCTAssertEqual(frame(columns.chat).width, 500)
    }

    func testANewSizeLaysThePanesOutOnce() {
        let columns = Columns(width: 1000)
        for width in [1100, 1200] {
            columns.chat.layouts = 0
            columns.split.setFrameSize(CGSize(width: width, height: 300))
            XCTAssertEqual(columns.chat.layouts, 1)
            XCTAssertEqual(columns.split.bounds.width, CGFloat(width))
            columns.split.layout()
            XCTAssertEqual(columns.chat.layouts, 2, "the next layout is not skipped")
        }
    }

    func testTheListLiesAboveTheChatAlsoWhenItComesBack() throws {
        let columns = Columns(width: 1000), split = columns.split
        func listIsAbove() throws -> Bool {
            split.view.updateNow()
            let views = split.view.subviews
            let list = try XCTUnwrap(views.firstIndex { $0 === columns.list.splitPaneView }), chat = try XCTUnwrap(views.firstIndex { $0 === columns.chat.splitPaneView })
            return list > chat
        }
        XCTAssertTrue(try listIsAbove())
        split.setFrameSize(CGSize(width: 500, height: 300))
        split.setFrameSize(CGSize(width: 1000, height: 300))
        XCTAssertTrue(try listIsAbove())
    }

    func testTheDividerWidensTheListAndFoldsIt() {
        let columns = Columns(width: 1000)
        columns.drag(by: 80)
        XCTAssertEqual(frame(columns.list).width, 380)
        XCTAssertEqual(columns.chat.slot.0, 380)
        columns.drag(by: -350)
        XCTAssertEqual(columns.split.state, .minimisize)
        XCTAssertEqual(frame(columns.list).width, 90)
        columns.drag(by: 250)
        XCTAssertEqual(columns.split.state, .dual)
    }

    func testOnlyTheDividerShowsAResizePointer() {
        let split = Columns(width: 1000).split
        XCTAssertTrue(split.isHandleActive && split.inHandle(CGPoint(x: 300, y: 100)))
        XCTAssertFalse(split.inHandle(CGPoint(x: 500, y: 100)))
    }

    func testTheSideOfTheListFollowsTheReadingDirection() {
        let columns = Columns(width: 1000)
        columns.split.userInterfaceLayoutDirection = .rightToLeft
        columns.split.layout()
        XCTAssertEqual(frame(columns.list).minX, 700)
        XCTAssertEqual(columns.chat.slot.0, 0)
        XCTAssertEqual(columns.chat.slot.1, 300)
    }

    func testASidePanelTakesItsPlaceAndLeavesIt() {
        let columns = Columns(width: 1400), info = Pane()
        columns.split.setTrailing(pane: info, width: 320, minimumLeadingWidth: 380)
        columns.split.layout()
        XCTAssertEqual(columns.chat.slot.1, 320)
        XCTAssertEqual(info.splitPaneView.superview?.frame, CGRect(x: 1080, y: 0, width: 320, height: 300))
        columns.split.setTrailing(pane: nil, width: 320, minimumLeadingWidth: 380)
        columns.split.layout()
        XCTAssertEqual(columns.chat.slot.1, 0)
        XCTAssertNil(info.splitPaneView.superview)
        XCTAssertEqual(info.events, ["shown", "hidden"])
    }

    func testSplitHiddenHoverCursorAndVisibilityFollowHostState() {
        let columns = Columns(width: 1000), split = columns.split
        XCTAssertEqual(split.hoverCursor(at: CGPoint(x: 300, y: 100)), "resizeLeft")
        XCTAssertNil(split.hoverCursor(at: CGPoint(x: 500, y: 100)))
        XCTAssertTrue(split.animationsVisible)
        split.isHidden = true
        XCTAssertTrue(split.view.isHidden)
        XCTAssertFalse(split.animationsVisible)
        split.isHidden = false
        XCTAssertFalse(split.view.isHidden)
        XCTAssertTrue(split.animationsVisible)
    }

    func testAnimationsRunOnlyInASplitThatIsSeen() {
        let hiding: [(Columns) -> Void] = [
            { $0.split.isHidden = true }, { $0.window.isVisible = false }, { $0.window.isMiniaturized = true }, { $0.split.setFrameSize(.zero) }, { $0.split.view.removeFromSuperview() },
        ]
        defer { LoomFrameClock.assumeVisible = false }
        for (index, hide) in hiding.enumerated() {
            let columns = Columns(width: 1000), split = columns.split
            hide(columns)
            LoomFrameClock.assumeVisible = false
            XCTAssertFalse(split.animationsVisible, "\(index)")
            LoomFrameClock.assumeVisible = true
            XCTAssertEqual(split.animationsVisible, split.window != nil, "\(index)")
            split.clockNow = { 0 }
            XCTAssertTrue(split.animationsVisible, "\(index)")
        }
    }

    func testTheResizePointerShowsWhereTheListCanGo() {
        let columns = Columns(width: 1000), split = columns.split, point = CGPoint(x: 5, y: 3), rail = Pane(width: 90), fixed = Pane(width: 60)
        for (pane, width) in [(rail, 90), (fixed, 60)] as [(Pane, CGFloat)] {
            split.insert(pane: pane, proportion: LoomSplitProportion(min: width, max: width), at: 0)
            split.setFixed(pane: pane, fixed: true)
        }
        split.setSidebarAccessory(pane: rail, side: .leading, width: 90, collapsedWidth: 56)
        for (side, wide, folded, x) in [(LoomSplitSidebarSide.leading, "resizeLeft", "resizeRight", 5), (.trailing, "resizeRight", "resizeLeft", 1055)] as [(LoomSplitSidebarSide, String, String, CGFloat)] {
            split.sidebarSide = side
            for (minimize, cursor) in [(false, wide), (true, folded)] {
                if minimize { split.needMinimisize() } else { split.needFullsize() }
                XCTAssertEqual(split.resizeCursor, cursor)
                XCTAssertEqual(split.sidebarResizePoint(point), CGPoint(x: x, y: 3))
            }
        }
        (columns.cursor, columns.asked) = ("custom", 0)
        XCTAssertEqual(split.resizeCursor, "custom")
        XCTAssertEqual(columns.asked, 1)
    }

    func testFoldingTheListTellsTheHostAlsoWhenNothingChanged() {
        let columns = Columns(width: 1000)
        for (minimize, states) in [(false, [LoomSplitState.dual]), (true, [.minimisize, .minimisize]), (true, [.minimisize]), (false, [.dual])] {
            columns.states = []
            if minimize { columns.split.needMinimisize() } else { columns.split.needFullsize() }
            columns.split.layout()
            XCTAssertEqual(columns.states, states)
        }
    }

    private static let still: [(Columns) -> Void] = [{ $0.window.isVisible = false }, { $0.window.inLiveResize = true }]

    func testTheListSlidesToItsNewSideOnlyWhereItIsSeen() {
        defer { LoomView.input.reducesMotion = false }
        for (index, change) in ([{ _ in }] + Self.still + [{ _ in LoomView.input.reducesMotion = true }, { _ in }]).enumerated() {
            let columns = Columns(width: 1400)
            LoomView.input.reducesMotion = false
            change(columns)
            columns.split.applySidebarSide(.trailing, animated: index < 4)
            XCTAssertEqual(columns.list.splitPaneView.isSliding, index == 0, "\(index)")
        }
    }

    func testASingleChatMakesRoomForTheRailFromWhereItIs() {
        let columns = Columns(width: 500), split = columns.split, rail = Pane(width: 90), chat = columns.chat.splitPaneView
        split.insert(pane: rail, proportion: LoomSplitProportion(min: 90, max: 90), at: 0)
        func move(_ side: LoomSplitSidebarSide, animated: Bool = true) {
            split.updateSidebarLayout(animated: animated) { split.setSidebarAccessory(pane: rail, side: side, width: 90, collapsedWidth: 56) }
        }
        move(.trailing, animated: false)
        XCTAssertEqual(split.state, .single)
        move(.leading)
        XCTAssertEqual(chat.shownFrame.minX, -90, accuracy: 0.01)
        pass(0.1)
        let shown = chat.shownFrame.minX
        XCTAssertTrue(shown > -89 && shown < -1)
        move(.trailing)
        XCTAssertEqual(chat.shownFrame.minX, shown + 90, accuracy: 0.01)
        pass(0.1)
        move(.trailing)
        pass(0.11)
        XCTAssertFalse(chat.isSliding)
        split.updateSidebarLayout(animated: true) { split.setFrameSize(CGSize(width: 1400, height: 300)) }
        XCTAssertEqual(split.state, .dual)
        XCTAssertFalse(chat.isSliding)
    }

    func testASidePanelSlidesInOnlyWhereItIsSeenAndWaitsForTheLayout() {
        for (index, change) in ([{ _ in }] + Self.still).enumerated() {
            let columns = Columns(width: 1400), split = columns.split, info = Pane()
            var time = 0.0, steps = 0
            split.setTrailing(pane: info, width: 320, minimumLeadingWidth: 380, animated: true)
            change(columns)
            split.layoutSubtreeIfNeeded()
            XCTAssertEqual(split.isAnimating, index == 0, "\(index)")
            guard index == 0 else { continue }
            split.clockNow = { time }
            time = LoomHostClock.now + 0.1
            columns.list.onSlot = {
                steps += 1
                split.stepAnimations()
            }
            split.layout()
            XCTAssertEqual(steps, 1)
            XCTAssertFalse(split.needsLayout)
            let reserved = columns.chat.slot.1
            split.needsLayout = true
            time += 0.02
            split.stepAnimations()
            XCTAssertEqual(columns.chat.slot.1, reserved)
            columns.list.onSlot = nil
            split.layoutSubtreeIfNeeded()
            XCTAssertGreaterThan(columns.chat.slot.1, reserved)
            time += 10
            split.stepAnimations()
            split.setTrailing(pane: info, width: 320, minimumLeadingWidth: 380, animated: true)
            split.layoutSubtreeIfNeeded()
            split.setFrameSize(CGSize(width: 500, height: 300))
            split.layoutSubtreeIfNeeded()
            XCTAssertFalse(split.isAnimating)
        }
    }

    func testSectionsHostsPagesMountsAndReplacesContent() {
        let window = LoomViewWindow(size: CGSize(width: 400, height: 300))
        let sections = LoomSections(frame: window.root.bounds, count: 3, selected: 0)
        XCTAssertTrue(LoomSections.hosting(sections.view) === sections)
        XCTAssertEqual(sections.count, 3)
        XCTAssertNil(sections.content(at: 0))
        XCTAssertNil(sections.content(at: 9))
        XCTAssertFalse(sections.isInWindow)
        XCTAssertFalse(sections.isOwnWindow(window))
        window.root.addSubview(sections.view)
        XCTAssertTrue(sections.isInWindow)
        XCTAssertTrue(sections.isOwnWindow(window))
        XCTAssertFalse(sections.isOwnWindow(nil))
        XCTAssertEqual(sections.pointInView(CGPoint(x: 20, y: 30)), CGPoint(x: 20, y: 30))

        let first = LoomHostView(frame: .zero), second = LoomHostView(frame: .zero), replacement = LoomHostView(frame: .zero)
        sections.setContent(first, at: 0)
        sections.setContent(second, at: 1)
        XCTAssertTrue(sections.content(at: 0) === first)
        XCTAssertTrue(first.superview === sections.view)
        XCTAssertEqual(first.frame, window.root.bounds)
        XCTAssertEqual(first.alphaValue, 1)
        XCTAssertTrue(sections.host.hasContent(0))
        XCTAssertNotNil(sections.host.slot(0))
        XCTAssertNil(sections.host.slot(2))

        sections.select(1, animated: false)
        XCTAssertEqual(sections.selectedIndex, 1)
        XCTAssertTrue(second.superview === sections.view)
        XCTAssertNil(first.superview)

        sections.setContent(replacement, at: 1)
        XCTAssertTrue(sections.content(at: 1) === replacement)
        XCTAssertTrue(replacement.superview === sections.view)
        XCTAssertNil(second.superview)

        let fixed0 = LoomHostView(frame: .zero), fixed1 = LoomHostView(frame: .zero)
        let fixed = LoomSections(frame: window.root.bounds, pages: [fixed0, fixed1], selected: 0)
        XCTAssertTrue(fixed0.superview === fixed.view)
        fixed.setContent(LoomHostView(frame: .zero), at: 0)
        XCTAssertTrue(fixed.content(at: 0) === fixed0)
        fixed.host.explicitRightToLeft = true
        XCTAssertTrue(fixed.rightToLeft)
        XCTAssertEqual(fixed.pageFrame(1).minX, -400)
    }
}
#endif
