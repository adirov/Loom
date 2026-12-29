#if LOOM_PORTABLE
import LoomCompiler
import LoomCore
import LoomLayoutPlans
import LoomNavigation
@testable import LoomUI
import XCTest

final class SplitHostTests: XCTestCase {
    private final class Pane: LoomSplitPane {
        let splitPaneSlot: LoomSplitSlot
        var slot: (CGFloat, CGFloat) = (0, 0) { didSet { layouts += 1 } }
        var layouts = 0, events: [String] = []
        init(width: CGFloat = 100) { splitPaneSlot = LoomSplitSlot(LoomHostView(frame: CGRect(x: 0, y: 0, width: width, height: 300))) }
        func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat) { slot = (leading, trailing) }
        func splitPaneDidAppear(_ animated: Bool) { events.append("shown") }
        func splitPaneDidDisappear(_ animated: Bool) { events.append("hidden") }
    }

    private final class Columns: LoomSplitDelegate, LoomSplitTrailingOwner {
        let window: LoomViewWindow, split: LoomSplit, list = Pane(), chat = Pane(), folders = Pane()
        var width: CGFloat = 300, reserved: CGFloat = 0, time = 0.0, resizes: [LoomLiveResizeEvent] = [], folded = false
        let splitOwnerIsCovered = false, splitOwnerNavigationMinY: CGFloat = 0
        let page = LoomView(document: LoomPlans.split, frame: CGRect(x: 0, y: 0, width: 1400, height: 300))
        var cursors: [LoomSplitCursor] = []

        init(width total: CGFloat) {
            window = LoomViewWindow(size: CGSize(width: total, height: 300))
            split = LoomSplit(frame: window.root.bounds)
            split.collapseToSingle = true
            split.setProportion(LoomSplitProportion(min: 650, max: 1250), state: .dual)
            split.delegate = self
            page.onLiveResize = { [unowned self] in resizes.append($0) }
            chat.splitPaneView.addSubview(page)
            window.root.addSubview(split.view)
            split.layout()
        }

        func splitViewDidNeedSwapToLayout(state: LoomSplitState) {
            split.mustMinimisize = state == .minimisize
            folded = state == .minimisize && !split.isFolding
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

        func addFolders(_ width: CGFloat, side: LoomSplitSidebarSide = .leading) {
            split.clockNow = { [unowned self] in time }
            split.insert(pane: folders, proportion: LoomSplitProportion(min: width, max: width), at: 0)
            split.sidebarSide = side
            split.setSidebarAccessory(pane: folders, side: side, width: width, collapsedWidth: width)
            split.layout()
        }

        func fold(_ width: CGFloat, side: LoomSplitSidebarSide = .leading) {
            split.updateSidebarLayout(animated: true) {
                split.sidebarSide = side
                split.setSidebarAccessory(pane: folders, side: side, width: width, collapsedWidth: width)
            }
        }

        func seam(after seconds: Double, right: Bool = false, line: UInt = #line) -> CGFloat {
            time += seconds
            split.stepAnimations()
            split.layoutSubtreeIfNeeded()
            let list = list.splitPaneView.frame, seam = right ? split.bounds.maxX - list.minX : list.maxX
            XCTAssertEqual(chat.splitPaneView.frame, split.bounds, line: line)
            XCTAssertEqual([chat.slot.0, chat.slot.1], right ? [0, seam + reserved] : [seam, reserved], "both edges of the chat are right", line: line)
            return seam
        }

        func splitTrailingHost(reservedWidth: CGFloat?) -> LoomView? { page }

        func splitViewIsCanMinimisize() -> Bool { true }

        func splitResizeCursor(at point: CGPoint) -> LoomSplitCursor? { cursors.popLast() }

        func splitViewShouldResize(at point: CGPoint) {
            guard split.state == .dual else { return }
            width = min(max(point.x, 300), split.bounds.width - 380)
            split.updateStartSize(size: CGSize(width: width, height: width), pane: list)
        }

        func drag(by distance: CGFloat, during: () -> Void = {}) {
            for (starts, x) in [(true, 0), (false, Double(distance))] {
                split.view.onEmit?("drag", [.bool(false), .bool(starts), .double(5), .double(100), .double(x), .double(0)])
            }
            during()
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

    func testAListThatComesBackLeavesTheTypingToTheChat() {
        final class Chat: LoomScreenHost {
            override func firstResponder() -> LoomFocusTarget? { view }
        }
        let window = LoomViewWindow(size: CGSize(width: 1000, height: 300)), split = LoomSplit(frame: window.root.bounds)
        let list = LoomScreenHost(), chat = Chat(), profile = LoomScreenHost(), modal = NSObject(), width = LoomSplitProportion(min: 300, max: 300)
        window.root.addSubview(split.view)
        split.insert(pane: list, proportion: width, at: 0)
        split.insert(pane: chat, proportion: LoomSplitProportion(min: 380, max: .greatestFiniteMagnitude), at: 1)
        window.router.setResponder(with: modal, priority: .modal) { nil }
        split.remove(pane: list)
        split.insert(pane: list, proportion: width, at: 0)
        XCTAssertTrue(window.router.front?.owner === modal)
        window.router.removeResponder(of: modal)
        window.applyResponder(for: nil)
        XCTAssertTrue(window.focusTarget === chat.view)
        split.insert(pane: profile, proportion: width, at: 2)
        XCTAssertTrue(window.router.front?.owner === profile)
    }

    func testTheDividerWidensTheListAndFoldsIt() {
        let columns = Columns(width: 1000)
        columns.drag(by: 80)
        XCTAssertEqual(frame(columns.list).width, 380)
        XCTAssertEqual(columns.chat.slot.0, 380)
        columns.split.clockNow = { columns.time }
        columns.drag(by: -350) {
            XCTAssertEqual([0, 9, 0.1].map { columns.seam(after: $0) }, [380, 380, 235], "the list folds in a slide while the divider is held")
            XCTAssertFalse(columns.folded)
        }
        XCTAssertEqual(columns.seam(after: 0.2), 90)
        XCTAssertTrue(columns.folded, "the end of the slide is told")
        XCTAssertEqual(columns.split.state, .minimisize)
        XCTAssertEqual(frame(columns.list).width, 90)
        columns.drag(by: 250) {
            XCTAssertEqual([0, 9, 0.1].map { columns.seam(after: $0) }, [90, 90, 195])
            for (x, seams) in [(0, [195, 195, 142]), (260, [142, 142, 221]), (330, [281, 420]), (300, [390, 390])] as [(Double, [CGFloat])] {
                columns.split.view.onEmit?("drag", [.bool(false), .bool(false), .double(5), .double(100), .double(x), .double(0)])
                XCTAssertEqual((seams.count == 3 ? [0, 0, 0.1] : [0, 0.2]).map { columns.seam(after: $0) }, seams, "a slide turns where it stands and ends under the pointer")
            }
        }
        XCTAssertEqual(columns.split.state, .dual)
        XCTAssertFalse(columns.split.isAnimating)
        columns.drag(by: -400) { _ = [0, 0, 0.1].map { columns.seam(after: $0) }; columns.split.applySidebarSide(.trailing, animated: true) }
        XCTAssertTrue(columns.split.isFolding && !columns.folded, "the list goes on folding while it changes its side")
        columns.split.setFrameSize(CGSize(width: 900, height: 300))
        XCTAssertTrue(columns.folded && columns.seam(after: 0, right: true) == 90, "a slide that a resize ends is told too")
    }

    func testADragThatLeavesTheWindowGoesOnWhenItComesBack() {
        let columns = Columns(width: 1000), emit = { columns.split.view.onEmit?("drag", [.bool(false), .bool($0), .double(5), .double(100), .double($1), .double(-900)]) }
        columns.split.clockNow = { columns.time }
        emit(true, 0)
        for (x, state, width) in [(-900, .minimisize, 90), (2000, .dual, 300), (2000, .dual, 620), (100, .dual, 400)] as [(Double, LoomSplitState, CGFloat)] {
            emit(false, x)
            XCTAssertEqual([0, 0, 9].map { columns.seam(after: $0) }.last, width, "\(x)")
            XCTAssertEqual(columns.split.state, state, "\(x)")
        }
        columns.split.view.onEmit?("release", [])
        XCTAssertEqual(columns.split.handleFrame.midX, 400)
    }

    private func narrow(_ panel: Pane) -> LoomSplit {
        let split = LoomSplit(frame: CGRect(x: 0, y: 0, width: 700, height: 300))
        split.setProportion(LoomSplitProportion(min: 650, max: 1250), state: .dual)
        split.insert(pane: panel, proportion: LoomSplitProportion(min: 90, max: 90), at: 0)
        split.setFixed(pane: panel, fixed: true)
        split.layout()
        return split
    }

    private func checkFixed(_ split: LoomSplit, _ panels: Int, line: UInt = #line) {
        XCTAssertEqual(split.fixedPaneCount, panels, line: line)
        XCTAssertEqual(split.fixedLeadingWidth, CGFloat(90 * panels), line: line)
        split.layout()
        XCTAssertEqual(split.state, panels == 0 ? .dual : .minimisize, line: line)
    }

    func testAReleasedFixedPanelGivesItsWidthBackInTheNextLayout() {
        var panel: Pane? = Pane()
        weak var released = panel
        let split = narrow(panel!)
        checkFixed(split, 1)
        panel = nil
        XCTAssertNil(released)
        checkFixed(split, 0)
    }

    func testAPanelStaysFixedWhenItIsRemovedAndComesBack() {
        let panel = Pane(), split = narrow(panel), comeBack = {
            split.remove(pane: panel)
            self.checkFixed(split, 0)
            split.insert(pane: panel, proportion: LoomSplitProportion(min: 90, max: 90), at: 0)
        }
        comeBack()
        checkFixed(split, 1)
        split.remove(pane: panel)
        split.setFixed(pane: panel, fixed: false)
        split.insert(pane: panel, proportion: LoomSplitProportion(min: 90, max: 90), at: 0)
        checkFixed(split, 0)
        split.setSidebarAccessory(pane: panel, side: .leading, width: 90, collapsedWidth: 40)
        split.layout()
        XCTAssertEqual(split.fixedLeadingWidth, 40)
        comeBack()
        checkFixed(split, 1)
    }

    func testOnlyTheDividerShowsAResizePointer() {
        let columns = Columns(width: 1000), split = columns.split
        XCTAssertTrue(split.isHandleActive && split.inHandle(CGPoint(x: 300, y: 100)))
        XCTAssertFalse(split.inHandle(CGPoint(x: 500, y: 100)))
        for (side, folds, x, cursor) in [(.leading, true, 90, "resizeRight"), (.trailing, true, 910, "resizeLeft"), (.trailing, false, 700, "resizeRight")] as [(LoomSplitSidebarSide, Bool, CGFloat, LoomSplitCursor)] {
            split.sidebarSide = side
            folds ? split.needMinimisize() : split.needFullsize()
            split.layout()
            XCTAssertEqual(split.hoverCursor(at: CGPoint(x: x, y: 100)), cursor, "\(side) \(folds)")
        }
        columns.cursors = ["first", "second"]
        XCTAssertEqual(split.hoverCursor(at: CGPoint(x: 700, y: 100)), "second", "the app chooses first and is asked once")
        XCTAssertEqual(columns.cursors, ["first"])
    }

    func testThePageNamesItsPanesFromFrontToBack() {
        let split = LoomSplit(frame: CGRect(x: 0, y: 0, width: 1000, height: 300)), list = Pane(), chat = Pane(), info = Pane()
        func add(_ pane: Pane) { split.add(pane: pane, proportion: LoomSplitProportion(min: 100, max: 100)) }
        add(list)
        add(Pane())
        add(chat)
        for (side, shows) in [(nil, false), (info, true)] as [(Pane?, Bool)] {
            split.setTrailing(pane: side, width: 300, minimumLeadingWidth: 380)
            split.layout()
            XCTAssertEqual(split.view.runtime.value(of: "view"), .record([
                "panes": .list([.record(["slot": .string("pane:1"), "z": .int(0)]), .record(["slot": .string("pane:3"), "z": .int(-2)])]),
                "handle": .null, "backdrop": .null, "trailing": .bool(shows)]))
        }
    }

    func testThePageNamesTheWallpaperOnlyWhenThereIsOneAndEveryChangeOfIt() {
        let columns = Columns(width: 1000), split = columns.split
        func shows(_ phase: Int?, _ inverts: Bool = false, line: UInt = #line) {
            XCTAssertEqual(split.view.runtime.value(of: "wallpaper"), phase.map { .record(["phase": .int($0), "invert": .bool(inverts)]) } ?? .null, line: line)
            XCTAssertEqual(split.view.element(id: "wallpaper") != nil, phase != nil, line: line)
        }
        split.wallpaperPhase = 3
        shows(nil)
        for color in [0x0E1621, 0xFFFFFF] as [UInt32] {
            columns.chat.layouts = 0
            split.wallpaper = .color(LoomTheme.rgb(color))
            XCTAssertEqual(split.view.theme.wallpaper, .color(LoomTheme.rgb(color)))
            XCTAssertGreaterThan(columns.chat.layouts, 0, "another wallpaper renders again")
            shows(3)
        }
        split.wallpaperInverted = true
        shows(3, true)
        split.wallpaperPhase = 4
        shows(4, true)
        split.wallpaper = nil
        shows(nil)
    }

    func testAMotionWaitsForThePendingLayout() {
        let columns = Columns(width: 1400), split = columns.split
        split.clockNow = { columns.time }
        split.setTrailing(pane: Pane(), width: 320, minimumLeadingWidth: 380, animated: true)
        split.layout()
        split.needsLayout = true
        columns.time = 9
        split.stepAnimations()
        XCTAssertEqual(columns.chat.slot.1, 0)
        XCTAssertTrue(split.needsLayout)
        split.layout()
        XCTAssertEqual(columns.chat.slot.1, 320)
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

    func testASidePanelInTheChatPageKeepsToItsEdgeAtEveryWidthOfTheWindow() {
        let columns = Columns(width: 1400), panel = Pane()
        (columns.chat.splitPaneView.autoresizesSubviews, columns.page.autoresizingMask) = (true, [.width, .height])
        columns.split.setTrailing(pane: panel, width: 320, minimumLeadingWidth: 380, owner: columns)
        for width in [1400, 1250, 1530, 1450, 900, 1530] as [CGFloat] {
            columns.split.setFrameSize(CGSize(width: width, height: 300))
            columns.split.layoutSubtreeIfNeeded()
            XCTAssertEqual(columns.page.frame.width, width)
            XCTAssertEqual(panel.splitPaneView.superview?.frame, width == 900 ? nil : CGRect(x: width - 320, y: 0, width: 320, height: 300), "\(width)")
        }
    }

    func testAReplacedSidePanelIsGoneAndTheNewOneFillsItsPlace() {
        let columns = Columns(width: 1400), first = Pane(), second = Pane()
        for (pane, width) in [(first, 320), (second, 400)] as [(Pane, CGFloat)] {
            columns.split.setTrailing(pane: pane, width: width, minimumLeadingWidth: 380)
            columns.split.layout()
        }
        XCTAssertNil(first.splitPaneView.superview)
        XCTAssertEqual(first.events, ["shown", "hidden"])
        columns.split.setTrailing(pane: second, width: 360, minimumLeadingWidth: 380)
        columns.split.layout()
        XCTAssertEqual(second.splitPaneView.superview?.frame, CGRect(x: 1040, y: 0, width: 360, height: 300))
        XCTAssertEqual(second.splitPaneView.frame, CGRect(x: 0, y: 0, width: 360, height: 300))
    }

    func testSidePanelSearchKeepsTheKeyboardWhenOnlyThePanelStopsFitting() throws {
        let columns = Columns(width: 1400), panel = Pane(), split = columns.split
        let search = try LoomCompiler.compile("state query = \"cake\"\nVStack { SearchField(text: $query).id(\"search\") }")
        let view = LoomView(document: search, frame: panel.splitPaneView.bounds, trust: .app)
        panel.splitPaneView.addSubview(view)
        split.setTrailing(pane: panel, width: 320, minimumLeadingWidth: 380, owner: columns)
        split.layout()
        view.updateNow()
        for choseChat in [false, true] {
            XCTAssertTrue(view.focusField(id: "search"))
            let field = try XCTUnwrap(view.focusedOwnInput)
            split.setFrameSize(CGSize(width: 900, height: 300))
            XCTAssertEqual(split.state, .dual)
            XCTAssertNil(view.window)
            if choseChat { columns.window.makeFirstResponder(columns.page) }
            split.setFrameSize(columns.window.root.bounds.size)
            XCTAssertTrue(view.window === columns.window)
            XCTAssertTrue(choseChat ? columns.window.focusTarget === columns.page : view.focusedOwnInput === field)
        }
    }

    func testTheChatSlidesWithTheListWhenTheFoldersChangeTheirWidth() throws {
        for (old, new, side) in [(90, 40, .leading), (40, 90, .leading), (90, 40, .trailing), (40, 90, .trailing)] as [(CGFloat, CGFloat, LoomSplitSidebarSide)] {
            let columns = Columns(width: 1400), split = columns.split, info = Pane(), right = side == .trailing
            columns.reserved = 320
            split.setTrailing(pane: info, width: 320, minimumLeadingWidth: 380, owner: columns)
            columns.addFolders(old, side: side)
            columns.fold(new, side: side)
            let seams = [0, 9, 0.05, 0.05, 0.05, 0.25].map { seconds -> CGFloat in
                let seam = columns.seam(after: seconds, right: right)
                XCTAssertEqual(info.splitPaneView.superview?.frame.maxX, right ? 1400 - seam : 1400)
                return seam
            }
            XCTAssertEqual([seams[0], seams[1], seams[5]], [300 + old, 300 + old, 300 + new])
            XCTAssertEqual(seams[3], 300 + (old + new) / 2, accuracy: 1)
            XCTAssertEqual(Set(seams).count, 5)
            XCTAssertEqual(columns.resizes, [.began], "the chat waits with its other rows until its last width is laid out")
            split.stepAnimations()
            XCTAssertEqual(columns.resizes, [.began, .ended])
        }
    }

    func testThePaneOverTheChatAndItsDimFollowTheSlidingList() {
        let columns = Columns(width: 1400), split = columns.split
        split.setTrailing(pane: Pane(), width: 900, minimumLeadingWidth: 380, overlayWhenNarrow: true)
        columns.addFolders(90, side: .trailing)
        columns.fold(40, side: .trailing)
        for (seconds, edge) in [(0, 1010), (9, 1010), (0.1, 1035), (0.2, 1060)] as [(Double, CGFloat)] {
            XCTAssertEqual(1400 - columns.seam(after: seconds, right: true), edge)
            XCTAssertEqual([split.backdropFrame?.maxX, split.trailingSlot?.maxX], [edge, edge])
        }
    }

    func testASlideTurnsWhereItIsAndEndsAtOnceWithAResizeOrWithoutMotion() {
        defer { LoomPortableInput.shared.reducesMotion = false }
        let columns = Columns(width: 1400)
        columns.addFolders(90)
        columns.fold(40)
        columns.split.setFrameSize(CGSize(width: 1300, height: 300))
        columns.fold(90)
        let half = [0, 0, 0.1].map { columns.seam(after: $0) }[2]
        XCTAssertEqual(half, 365, accuracy: 1)
        columns.fold(40)
        XCTAssertEqual(columns.seam(after: 0), half)
        XCTAssertGreaterThan(columns.seam(after: 0), 340)
        columns.split.setFrameSize(CGSize(width: 1200, height: 300))
        XCTAssertEqual(columns.seam(after: 0), 340)
        columns.fold(90)
        columns.drag(by: 60) {
            _ = [0, 0].map { columns.seam(after: $0) }
            XCTAssertEqual(columns.resizes.last, .began, "the handle takes the slide over")
        }
        LoomPortableInput.shared.reducesMotion = true
        columns.fold(40)
        XCTAssertEqual(columns.seam(after: 0), columns.width + 40)
        XCTAssertEqual(columns.resizes, [.began, .ended, .began, .ended])
        XCTAssertFalse(columns.split.isAnimating)
    }

    func testAPressOnTheDividerWithoutAMoveLeavesTheSlideItsMode() {
        let columns = Columns(width: 1400)
        columns.addFolders(40)
        columns.fold(90)
        for seconds in [0, 0, 0.1] { _ = columns.seam(after: seconds) }
        columns.drag(by: 0) { XCTAssertEqual(columns.resizes, [.began]) }
        XCTAssertEqual(columns.resizes, [.began])
        XCTAssertEqual([0, 0.1].map { columns.seam(after: $0) }, [365, 390])
        columns.split.stepAnimations()
        XCTAssertEqual(columns.resizes, [.began, .ended])
    }

    func testColumnsThatKeepTheirWidthDoNotSlide() {
        let columns = Columns(width: 1400)
        columns.addFolders(90)
        columns.fold(90)
        XCTAssertFalse(columns.split.isAnimating)
        XCTAssertNil(columns.split.clock)
        XCTAssertEqual(columns.resizes, [])
    }

    func testAListThatComesWithTheNewWidthStandsBesideTheChatAtOnce() {
        for (old, new, seam) in [(90, 40, 340), (40, 90, 90)] as [(CGFloat, CGFloat, CGFloat)] {
            let columns = Columns(width: 720)
            columns.addFolders(old)
            columns.fold(new)
            for seconds in [0, 0, 0.1] {
                columns.time += seconds
                columns.split.stepAnimations()
                XCTAssertEqual(columns.chat.slot.0, seam)
            }
        }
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
        let alone = LoomSplit(frame: split.bounds), assumed = LoomFrameClock.assumeVisible
        defer { LoomFrameClock.assumeVisible = assumed }
        LoomFrameClock.assumeVisible = true
        XCTAssertFalse(alone.animationsVisible, "a split without a window is never shown")
        split.isHidden = true
        XCTAssertTrue(split.animationsVisible)
        alone.clockNow = { 0 }
        XCTAssertTrue(alone.animationsVisible)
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
