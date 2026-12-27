import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomUI

final class SplitTestPane: LoomSplitPane {
    let view: NSView
    var insets = NSEdgeInsets()
    var slot: (CGFloat, CGFloat) = (0, 0)
    var events: [String] = []
    var overlay = false
    var dismissed = 0

    init(width: CGFloat = 100) {
        view = NSView(frame: NSRect(x: 0, y: 0, width: width, height: 300))
    }

    var splitPaneSlot: LoomSplitSlot { LoomSplitSlot(view) }
    var splitPaneInsets: NSEdgeInsets { insets }
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat) { slot = (leading, trailing) }
    func splitPaneWillAppear(_ animated: Bool) { events.append("willAppear") }
    func splitPaneDidAppear(_ animated: Bool) { events.append("didAppear") }
    func splitPaneWillDisappear(_ animated: Bool) { events.append("willDisappear") }
    func splitPaneDidDisappear(_ animated: Bool) { events.append("didDisappear") }
    func splitPaneSetOverlayMode(_ overlay: Bool) { self.overlay = overlay }
    func splitPaneDismissOverlay() { dismissed += 1 }
}

private final class SplitTestOwner: LoomSplitTrailingOwner {
    let host = NavigationBarStyle.surface(frame: NSRect(x: 0, y: 0, width: 1100, height: 650))
    var splitOwnerIsCovered = false
    var splitOwnerNavigationMinY: CGFloat { 0 }
    func splitTrailingHost(reservedWidth: CGFloat?) -> LoomView? { host }
}

private final class SplitTestWindow: NSWindow {
    var pointer = NSPoint.zero
    override var mouseLocationOutsideOfEventStream: NSPoint { pointer }
}

private final class DragDelegate: LoomSplitDelegate {
    weak var split: LoomSplit?
    let leading = SplitTestPane(width: 300)
    let trailing = SplitTestPane(width: 400)
    var fullWidth: CGFloat = 300
    var compact = false
    var resizePoints: [CGFloat] = []
    var states: [LoomSplitState] = []

    func splitViewDidNeedSwapToLayout(state: LoomSplitState) {
        guard let split else { return }
        states.append(state)
        compact = state == .minimisize
        split.mustMinimisize = compact
        switch state {
        case .dual, .minimisize:
            let width = compact ? 90 : fullWidth
            if split.contains(pane: leading) {
                split.updateStartSize(size: NSSize(width: width, height: width), pane: leading)
            } else {
                split.insert(pane: leading, proportion: LoomSplitProportion(min: width, max: width), at: split.fixedPaneCount)
            }
        case .single:
            if split.contains(pane: leading) { split.remove(pane: leading) }
        default:
            return
        }
        if !split.contains(pane: trailing) {
            split.insert(pane: trailing, proportion: LoomSplitProportion(min: 380, max: .greatestFiniteMagnitude), at: split.fixedPaneCount + (state == .single ? 0 : 1))
        }
    }

    func splitViewIsCanMinimisize() -> Bool { true }

    func splitViewShouldResize(at point: NSPoint) {
        guard let split else { return }
        resizePoints.append(point.x)
        if !compact {
            let width = round(min(max(point.x - split.fixedLeadingWidth, 300), split.frame.width - 380 - split.fixedLeadingWidth))
            fullWidth = width
            split.updateStartSize(size: NSSize(width: width, height: width), pane: leading)
        }
    }

    func show(_ folders: SplitTestPane, in split: LoomSplit) {
        split.setProportion(.init(min: 650, max: 1250), state: .dual)
        self.split = split
        split.delegate = self
        split.insert(pane: folders, proportion: .init(min: 90, max: 90), at: 0)
    }

    func splitResizeCursor(at point: NSPoint) -> NSCursor? { compact ? .resizeRight : .resizeLeftRight }
}

private extension LoomSplit {
    func resize(to width: CGFloat) {
        setFrameSize(NSSize(width: width, height: bounds.height))
        layout()
    }

    func show(_ pane: SplitTestPane?, animated: Bool = false, overlay: Bool = false, owner: SplitTestOwner? = nil) {
        setTrailing(pane: pane, width: pane == nil ? 0 : 358, minimumLeadingWidth: pane == nil ? 0 : 380, animated: animated, overlayWhenNarrow: overlay, owner: owner)
        layoutSubtreeIfNeeded()
    }
}

private final class DragFixture {
    let window: SplitTestWindow
    let split: LoomSplit
    let delegate = DragDelegate()
    var handle: NSRect { split.handleFrame }
    private let sidebar: SplitTestPane?
    private var eventNumber = 0

    init(width: CGFloat = 1000, fixedLeadingWidth: CGFloat = 0, savedWidth: CGFloat = 300, compact: Bool = false, side: LoomSplitSidebarSide = .leading, folderCollapsedWidth: CGFloat? = nil, folderSide: LoomSplitSidebarSide = .trailing) throws {
        window = SplitTestWindow(contentRect: NSRect(x: -10000, y: -10000, width: width, height: 300), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        split = LoomSplit(frame: NSRect(x: 0, y: 0, width: width, height: 300))
        split.collapseToSingle = true
        split.sidebarSide = side
        split.mustMinimisize = compact
        split.setProportion(LoomSplitProportion(min: 650, max: 1250), state: .dual)
        window.contentView = split.view
        delegate.split = split
        delegate.fullWidth = savedWidth
        split.delegate = delegate
        if fixedLeadingWidth > 0 {
            let pane = SplitTestPane(width: fixedLeadingWidth)
            sidebar = pane
            split.add(pane: pane, proportion: LoomSplitProportion(min: fixedLeadingWidth, max: fixedLeadingWidth))
            if let folderCollapsedWidth {
                split.userInterfaceLayoutDirection = .leftToRight
                split.setSidebarAccessory(pane: pane, side: folderSide, width: fixedLeadingWidth, collapsedWidth: folderCollapsedWidth)
            } else {
                split.setFixed(pane: pane, fixed: true)
            }
        } else {
            sidebar = nil
        }
        split.layoutSubtreeIfNeeded()
        split.layout()
        XCTAssertEqual(split.handleFrame.width, 10)
        window.pointer = NSPoint(x: split.handleFrame.midX, y: 150)
        window.orderBack(nil)
    }

    var width: CGFloat { delegate.leading.view.frame.width }

    func send(_ type: NSEvent.EventType, x: CGFloat) throws {
        window.pointer = NSPoint(x: x, y: 150)
        eventNumber += 1
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: window.pointer, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: eventNumber, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
        window.sendEvent(event)
        split.layoutSubtreeIfNeeded()
        split.layout()
    }

    func begin() throws {
        let x = handle.midX
        try send(.leftMouseDown, x: x)
        try send(.leftMouseDragged, x: x - 10)
    }

    func expandAfterCollapse() throws {
        try begin()
        try drag(to: 80, width: 90, state: .minimisize)
        try drag(to: 220, state: .dual)
        XCTAssertTrue(split.isHandleActive)
    }

    func drag(to x: CGFloat, width: CGFloat? = nil, state: LoomSplitState? = nil, line: UInt = #line) throws {
        try send(.leftMouseDragged, x: x)
        if let width { XCTAssertEqual(self.width, width, line: line) }
        if let state { XCTAssertEqual(split.state, state, line: line) }
    }

    deinit {
        window.close()
    }
}

final class SplitTests: XCTestCase {
    private var previousCursor: NSCursor!

    override func setUp() {
        super.setUp()
        previousCursor = NSCursor.current
        let reduceMotion = LoomAccessibilityDisplay.reduceMotion
        LoomAccessibilityDisplay.reduceMotion = { false }
        addTeardownBlock { LoomAccessibilityDisplay.reduceMotion = reduceMotion }
    }

    override func tearDown() {
        previousCursor.set()
        super.tearDown()
    }

    func testDualLayoutFramesAndSlots() {
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 1000, height: 600))
        let sidebar = SplitTestPane(), left = SplitTestPane(), right = SplitTestPane()
        right.insets = NSEdgeInsets(top: 10, left: 0, bottom: 5, right: 0)
        split.add(pane: sidebar, proportion: LoomSplitProportion(min: 70, max: 70))
        split.setFixed(pane: sidebar, fixed: true)
        split.add(pane: left, proportion: LoomSplitProportion(min: 300, max: 300))
        split.add(pane: right, proportion: LoomSplitProportion(min: 380, max: .greatestFiniteMagnitude))
        split.layout()
        XCTAssertEqual(sidebar.view.frame, NSRect(x: 0, y: 0, width: 70, height: 600))
        XCTAssertEqual(left.view.frame, NSRect(x: 70, y: 0, width: 300, height: 600))
        XCTAssertEqual(right.view.frame, NSRect(x: 0, y: 10, width: 1000, height: 585))
        XCTAssertEqual(right.slot.0, 370)
        XCTAssertEqual(right.slot.1, 0)
        XCTAssertEqual(split.fixedLeadingWidth, 70)
        XCTAssertEqual(split.fixedPaneCount, 1)
        XCTAssertTrue(split.view.subviews.firstIndex(of: right.view)! < split.view.subviews.firstIndex(of: left.view)!)
        XCTAssertTrue(split.view.subviews.firstIndex(of: left.view)! < split.view.subviews.firstIndex(of: sidebar.view)!)
    }

    func testSplitPaintsNoBackgroundOverTheWallpaperBehindIt() {
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 1000, height: 600))
        split.add(pane: SplitTestPane(), proportion: LoomSplitProportion(min: 300, max: 300))
        split.layout()
        XCTAssertEqual(split.view.backgroundToken, "clear")
        XCTAssertEqual(split.view.content.backgroundColor?.alpha ?? 0, 0)
        split.view.theme = .dark
        split.layout()
        XCTAssertEqual(split.view.content.backgroundColor?.alpha ?? 0, 0)
    }

    func testColumnPlanUpdatesWithSkinMetrics() {
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 700, height: 400))
        let list = SplitTestPane(), main = SplitTestPane()
        split.state = .dual
        split.add(pane: list, proportion: LoomSplitProportion(min: 400, max: 400))
        split.add(pane: main, proportion: LoomSplitProportion(min: 300, max: .greatestFiniteMagnitude))
        split.layout()
        XCTAssertEqual(main.slot.0, 350)
        split.layoutTokens = ["splitContentMinimum": 420, "splitHandleWidth": 16]
        split.layout()
        XCTAssertEqual(list.view.frame.width, 280)
        XCTAssertEqual(main.slot.0, 280)
        XCTAssertEqual(split.handleFrame, CGRect(x: 272, y: 0, width: 16, height: 400))
        split.layoutTokens = [:]
        split.layout()
        XCTAssertEqual(main.slot.0, 350)
        XCTAssertEqual(split.handleFrame.width, 10)
    }

    func testStateMachineFollowsWidth() {
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 1000, height: 600))
        split.setProportion(LoomSplitProportion(min: 650, max: 1250), state: .dual)
        split.setProportion(LoomSplitProportion(min: 1250, max: .greatestFiniteMagnitude), state: .triple)
        split.layout()
        XCTAssertEqual(split.state, .dual)
        split.resize(to: 1400)
        XCTAssertEqual(split.state, .triple)
        split.resize(to: 500)
        XCTAssertEqual(split.state, .minimisize)
        XCTAssertTrue(split.isAutoMinimisize)
        split.collapseToSingle = true
        split.layout()
        XCTAssertEqual(split.state, .single)
        XCTAssertFalse(split.isAutoMinimisize)
    }

    func testFolderAccessoryFramesInDualCollapsedAndSingleLayouts() {
        for direction in [NSUserInterfaceLayoutDirection.leftToRight, .rightToLeft] {
            for side in [LoomSplitSidebarSide.leading, .trailing] {
                let rtl = direction == .rightToLeft
                let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 1000, height: 600))
                let delegate = DragDelegate()
                let folders = SplitTestPane(width: 90)
                split.userInterfaceLayoutDirection = direction
                split.collapseToSingle = true
                delegate.show(folders, in: split)
                split.setSidebarAccessory(pane: folders, side: side, width: 90, collapsedWidth: 56)
                let foldersOnRight = (side == .trailing) != rtl
                let foldersAfterSidebar = side == .trailing
                folders.insets = .init(top: 8, left: foldersOnRight ? 0 : 8, bottom: 8, right: foldersOnRight ? 8 : 0)
                func placed(_ rect: NSRect) -> NSRect {
                    rtl ? NSRect(x: split.bounds.width - rect.maxX, y: rect.minY, width: rect.width, height: rect.height) : rect
                }
                func leadingSlot() -> CGFloat { rtl ? delegate.trailing.slot.1 : delegate.trailing.slot.0 }
                func handleX() -> CGFloat { rtl ? split.bounds.width - split.handleFrame.midX : split.handleFrame.midX }

                split.layout()
                XCTAssertEqual(split.state, .dual)
                XCTAssertEqual(folders.view.frame, placed(NSRect(x: foldersAfterSidebar ? 300 : 8, y: 8, width: 82, height: 584)))
                XCTAssertEqual(delegate.leading.view.frame, placed(NSRect(x: foldersAfterSidebar ? 0 : 90, y: 0, width: 300, height: 600)))
                XCTAssertEqual(leadingSlot(), 390)
                XCTAssertEqual(handleX(), 390)

                split.needMinimisize()
                split.layout()
                XCTAssertEqual(split.state, .minimisize)
                XCTAssertEqual(folders.view.frame, placed(NSRect(x: foldersAfterSidebar ? 90 : 8, y: 8, width: 48, height: 584)))
                XCTAssertEqual(delegate.leading.view.frame, placed(NSRect(x: foldersAfterSidebar ? 0 : 56, y: 0, width: 90, height: 600)))
                XCTAssertEqual(leadingSlot(), 146)
                XCTAssertEqual(handleX(), 146)

                split.setFrameSize(NSSize(width: 500, height: 600))
                split.needFullsize()
                split.layout()
                XCTAssertEqual(split.state, .single)
                XCTAssertEqual(folders.view.frame, placed(NSRect(x: foldersAfterSidebar ? 410 : 8, y: 8, width: 82, height: 584)))
                XCTAssertEqual(leadingSlot(), foldersAfterSidebar ? 0 : 90)
                XCTAssertEqual(delegate.trailing.view.frame.width - delegate.trailing.slot.0 - delegate.trailing.slot.1, 410)
                XCTAssertEqual(delegate.trailing.view.frame.width, 500)
                XCTAssertTrue(split.handleFrame.isEmpty)
            }
        }
    }

    func testFolderAccessoryFollowsTrailingChatListAndKeepsTrailingOverlayInChat() {
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 1200, height: 600))
        let delegate = DragDelegate()
        let folders = SplitTestPane(width: 90)
        let topics = SplitTestPane(width: 300)
        split.userInterfaceLayoutDirection = .leftToRight
        split.sidebarSide = .trailing
        delegate.show(folders, in: split)
        split.setTrailing(pane: topics, width: 300, minimumLeadingWidth: 380)

        for side in [LoomSplitSidebarSide.leading, .trailing] {
            split.setSidebarAccessory(pane: folders, side: side, width: 90, collapsedWidth: 56)
            split.layout()
            XCTAssertEqual(folders.view.frame.minX, side == .leading ? 810 : 1110)
            XCTAssertEqual(delegate.leading.view.frame.minX, side == .leading ? 900 : 810)
            XCTAssertEqual(split.handleFrame.midX, 810)
            XCTAssertEqual(delegate.trailing.view.frame.width, 1200)
            XCTAssertEqual(delegate.trailing.slot.0, 0)
            XCTAssertEqual(delegate.trailing.slot.1, 300 + 390)
            XCTAssertEqual(topics.view.superview?.frame.maxX, 810)
        }
    }

    #if DEBUG
    func testLiveFolderSwitchKeepsPaneSelectionAndScroll() {
        let window = makeWindow(frame: NSRect(x: -10000, y: -10000, width: 1000, height: 300))
        defer { window.close() }
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 1000, height: 300))
        window.contentView = split.view
        window.orderFront(nil)
        let delegate = DragDelegate()
        let folders = SplitTestPane(width: 90)
        folders.view.wantsLayer = true
        delegate.leading.view.wantsLayer = true
        let scroll = NSScrollView(frame: folders.view.bounds)
        let chatScroll = NSScrollView(frame: delegate.leading.view.bounds)
        let selected = NSButton(checkboxWithTitle: "Work", target: nil, action: nil)
        scroll.documentView = NSView(frame: NSRect(x: 0, y: 0, width: 90, height: 700))
        chatScroll.documentView = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 1000))
        scroll.documentView?.addSubview(selected)
        selected.state = .on
        folders.view.addSubview(scroll)
        delegate.leading.view.addSubview(chatScroll)
        split.userInterfaceLayoutDirection = .leftToRight
        delegate.show(folders, in: split)
        split.setSidebarAccessory(pane: folders, side: .leading, width: 90, collapsedWidth: 56)
        split.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        scroll.contentView.scroll(to: NSPoint(x: 0, y: 175))
        chatScroll.contentView.scroll(to: NSPoint(x: 0, y: 204))

        var time: CFTimeInterval = 0
        split.clockNow = { time }
        split.updateSidebarLayout(animated: true) {
            split.setSidebarAccessory(pane: folders, side: .trailing, width: 90, collapsedWidth: 56)
        }
        for (seconds, x) in [(0, 0), (0, 0), (0.1, 150), (0.1, 300)] as [(CFTimeInterval, CGFloat)] {
            time += seconds
            split.stepAnimations()
            split.layoutSubtreeIfNeeded()
            XCTAssertEqual([folders.view.frame.minX, delegate.leading.view.frame.minX], [x, 90 - x * 0.3])
            XCTAssertEqual([delegate.trailing.view.frame.minX, delegate.trailing.slot.0], [0, 390])
        }
        XCTAssertEqual(folders.view.frame.minX, 300)
        XCTAssertTrue(folders.view.superview === split.view)
        XCTAssertEqual(folders.events, ["willAppear", "didAppear"])
        XCTAssertEqual(delegate.leading.events, ["willAppear", "didAppear"])
        XCTAssertEqual(selected.state, .on)
        XCTAssertEqual(scroll.contentView.bounds.minY, 175)
        XCTAssertEqual(chatScroll.contentView.bounds.minY, 204)
    }
    #endif

    func testExpansionKeepsReceivingDraggedEventsWithoutAnotherMouseDown() throws {
        let fixture = try DragFixture()
        try fixture.expandAfterCollapse()
        let delivered = fixture.delegate.resizePoints.count
        try fixture.send(.leftMouseDragged, x: 500)
        XCTAssertEqual(fixture.delegate.resizePoints.count, delivered + 1)
        XCTAssertEqual(fixture.width, 500)
        try fixture.drag(to: 350, width: 350)
        try fixture.send(.leftMouseUp, x: 350)
    }

    func testMultipleCollapseExpansionCyclesWorkInOneGesture() throws {
        let fixture = try DragFixture()
        try fixture.begin()
        for _ in 0 ..< 3 {
            try fixture.drag(to: 80, state: .minimisize)
            try fixture.drag(to: 220, state: .dual)
            try fixture.drag(to: 480, width: 480)
        }
        try fixture.send(.leftMouseUp, x: 480)
    }

    func testExpandedGestureCanReverseAfterHittingMaximumWidth() throws {
        let fixture = try DragFixture()
        try fixture.expandAfterCollapse()
        try fixture.drag(to: 900, width: 620)
        try fixture.drag(to: 450, width: 450)
        try fixture.send(.leftMouseUp, x: 450)
    }

    func testFixedSidebarDoesNotInterruptExpandedGesture() throws {
        let fixture = try DragFixture(fixedLeadingWidth: 70)
        try fixture.expandAfterCollapse()
        try fixture.drag(to: 570, width: 500)
        try fixture.drag(to: 430, width: 360)
        XCTAssertEqual(fixture.split.fixedLeadingWidth, 70)
        try fixture.send(.leftMouseUp, x: 430)
    }

    func testDifferentFolderWidthsKeepTheCollapseDragThresholdStable() throws {
        let fixture = try DragFixture(fixedLeadingWidth: 90, folderCollapsedWidth: 56)
        try fixture.begin()
        try fixture.drag(to: 180, state: .minimisize)
        XCTAssertEqual(fixture.handle.midX, 146)
        try fixture.drag(to: 175, state: .minimisize)
        try fixture.drag(to: 200, state: .dual)
        try fixture.drag(to: 205, state: .dual)
        try fixture.send(.leftMouseUp, x: 205)
    }

    func testTheListFoldsAndComesBackAtAHundredPointsOfItsOwnWidth() throws {
        for folders: CGFloat in [90, 0] {
            let fixture = try DragFixture(fixedLeadingWidth: folders, folderCollapsedWidth: folders, folderSide: .leading)
            XCTAssertEqual(fixture.handle.midX, folders + 300)
            try fixture.begin()
            for (width, state): (CGFloat, LoomSplitState) in [
                (150, .dual), (101, .dual), (100, .minimisize), (99, .minimisize), (100, .dual), (100, .minimisize), (150, .dual)
            ] {
                try fixture.send(.leftMouseDragged, x: folders + width)
                XCTAssertEqual(fixture.split.state, state, "Unexpected state at width \(width) beside \(folders)")
            }
            try fixture.send(.leftMouseUp, x: folders + 150)
        }
    }

    func testNormalResizeKeepsMinimumAndMaximumLimits() throws {
        let fixture = try DragFixture()
        try fixture.begin()
        try fixture.drag(to: 450, width: 450)
        try fixture.drag(to: 150, width: 300)
        try fixture.drag(to: 950, width: 620)
        try fixture.send(.leftMouseUp, x: 380)
    }

    func testAHandleDragRunsThePanesLoomViewsAsALiveResizeUntilTheMouseIsReleased() throws {
        let fixture = try DragFixture()
        let pane = fixture.delegate.leading.view
        let source = "ScrollView { VStack(spacing: 0) { for i in range(40) { Text(\"Row \\(i) with a line long enough to wrap in a narrow sidebar\").padding(8) } } }.fillWidth().fillHeight()"
        let loom = LoomView(document: try LoomCompiler.compile(source), frame: pane.bounds)
        loom.autoresizingMask = [.width, .height]
        pane.addSubview(loom)
        loom.updateNow()
        try fixture.begin()
        XCTAssertFalse(loom.isLiveResizing, "pressing the handle is not a resize yet")
        try fixture.drag(to: 450, width: 450)
        XCTAssertEqual(loom.frame.width, 450)
        XCTAssertTrue(loom.isLiveResizing)
        XCTAssertTrue(loom.layoutEngine.visibleResizeOnly)
        try fixture.send(.leftMouseDragged, x: 420)
        XCTAssertEqual(loom.frame.width, 420)
        XCTAssertTrue(loom.isLiveResizing)
        try fixture.send(.leftMouseUp, x: 420)
        XCTAssertFalse(loom.isLiveResizing)
        XCTAssertFalse(loom.layoutEngine.visibleResizeOnly)
        XCTAssertFalse(loom.layoutEngine.hasDeferredResize)
        try fixture.begin()
        try fixture.send(.leftMouseDragged, x: 380)
        XCTAssertTrue(loom.isLiveResizing, "the next drag is another live resize")
        try fixture.send(.leftMouseUp, x: 380)
        XCTAssertFalse(loom.isLiveResizing)
    }

    func testMainWindowResizeAndReopenKeepTheMountedContentAndRestorePreferences() throws {
        final class FocusableView: NSView {
            override var acceptsFirstResponder: Bool { true }
        }

        let fixture = try DragFixture()
        let content = fixture.delegate.trailing
        let sidebarFocus = FocusableView(frame: NSRect(x: 10, y: 10, width: 50, height: 20))
        let contentFocus = FocusableView(frame: sidebarFocus.frame)
        fixture.delegate.leading.view.addSubview(sidebarFocus)
        content.view.addSubview(contentFocus)
        XCTAssertTrue(fixture.window.makeFirstResponder(sidebarFocus))
        XCTAssertTrue(fixture.window.firstResponder === sidebarFocus)
        XCTAssertTrue(fixture.window.makeFirstResponder(contentFocus))

        try fixture.begin()
        try fixture.send(.leftMouseDragged, x: 437)
        try fixture.send(.leftMouseUp, x: 437)
        let restored = try DragFixture(savedWidth: fixture.delegate.fullWidth, compact: fixture.delegate.compact)
        XCTAssertEqual(restored.width, 437)
        XCTAssertEqual(restored.split.state, .dual)

        fixture.split.resize(to: 649)
        XCTAssertEqual(fixture.split.state, .single)
        XCTAssertEqual(content.slot.0, 0)
        XCTAssertFalse(fixture.split.isHandleActive)
        XCTAssertTrue(fixture.window.firstResponder === contentFocus)
        fixture.split.resize(to: 1000)
        XCTAssertEqual(fixture.width, 437)
        XCTAssertEqual(content.events, ["willAppear", "didAppear"])

        try fixture.begin()
        try fixture.send(.leftMouseDragged, x: 99)
        try fixture.send(.leftMouseUp, x: 99)
        XCTAssertTrue(fixture.window.firstResponder === contentFocus)
        let compact = try DragFixture(savedWidth: fixture.delegate.fullWidth, compact: fixture.delegate.compact)
        XCTAssertEqual(compact.split.state, .minimisize)
        XCTAssertEqual(compact.width, 90)
        compact.split.needFullsize()
        compact.split.layout()
        XCTAssertEqual(compact.width, fixture.delegate.fullWidth)
    }

    func testTrailingSidebarMirrorsTheHandleAndKeepsTheFolderRailAndOverlayInPlace() throws {
        let fixture = try DragFixture(fixedLeadingWidth: 70, side: .trailing)
        let main = fixture.delegate.trailing
        XCTAssertEqual(fixture.handle.midX, 700)
        XCTAssertEqual(main.view.frame.width, 1000)
        XCTAssertEqual(main.slot.0, 70)
        XCTAssertEqual(main.slot.1, 300)

        try fixture.begin()
        try fixture.drag(to: 548, width: 452)
        try fixture.drag(to: 974, state: .minimisize)
        XCTAssertEqual(fixture.handle.midX, 910)
        try fixture.drag(to: 880, state: .dual)
        try fixture.send(.leftMouseUp, x: 880)

        let topics = SplitTestPane()
        fixture.split.setTrailing(pane: topics, width: 400, minimumLeadingWidth: 380, overlayWhenNarrow: true)
        fixture.split.layout()
        XCTAssertTrue(topics.overlay)
        XCTAssertEqual(topics.view.superview?.frame.maxX, fixture.handle.midX)
        fixture.split.sidebarSide = .leading
        fixture.split.layout()
        XCTAssertEqual(main.view.frame.width, 1000)
        XCTAssertEqual(main.slot.0, 370)
        XCTAssertEqual(topics.view.superview?.frame.maxX, 1000)
    }

    func testRightToLeftMovesTheLeadingSidebarToTheRightAndFollowsTheInterface() throws {
        defer { LoomView.setInterfaceRightToLeft(false) }
        let fixture = try DragFixture(fixedLeadingWidth: 70, side: .leading)
        let main = fixture.delegate.trailing
        XCTAssertEqual(fixture.handle.midX, 370)
        LoomView.setInterfaceRightToLeft(true)
        XCTAssertTrue(fixture.split.needsLayout)
        fixture.split.layout()
        XCTAssertEqual(fixture.handle.midX, 700)
        XCTAssertEqual(fixture.delegate.leading.view.frame.minX, 700)
        XCTAssertEqual(main.slot.0, 70)
        XCTAssertEqual(main.slot.1, 300)
        fixture.split.userInterfaceLayoutDirection = .leftToRight
        fixture.split.layout()
        XCTAssertEqual(fixture.handle.midX, 370)
        XCTAssertEqual(main.slot.0, 370)
    }

    func testResizeWithNoTrailingPaneDoesNotScheduleAnotherLayout() throws {
        let fixture = try DragFixture()
        fixture.split.layoutSubtreeIfNeeded()
        XCTAssertFalse(fixture.split.needsLayout)
        fixture.split.setTrailing(pane: nil, width: 0, minimumLeadingWidth: 0)
        XCTAssertFalse(fixture.split.needsLayout)
    }

    func testWindowResizeMovesThePanesWithoutADocumentPass() throws {
        let fixture = try DragFixture()
        let split = fixture.split
        let renders = split.view.renderer.renders
        for width in [1010, 1040, 990, 1200] as [CGFloat] {
            split.setFrameSize(NSSize(width: width, height: 300))
            split.layoutSubtreeIfNeeded()
            XCTAssertEqual(fixture.delegate.leading.view.frame, NSRect(x: 0, y: 0, width: 300, height: 300))
            XCTAssertEqual(fixture.delegate.trailing.view.frame, NSRect(x: 0, y: 0, width: width, height: 300))
            XCTAssertEqual(fixture.delegate.trailing.slot.0, 300)
            XCTAssertEqual(split.handleFrame, NSRect(x: 295, y: 0, width: 10, height: 300))
        }
        XCTAssertEqual(split.view.renderer.renders, renders, "a resize that moves no drawn element renders nothing")
        XCTAssertTrue(split.view.hitTest(NSPoint(x: 1100, y: 150)) === fixture.delegate.trailing.view)
        XCTAssertTrue(split.view.hitTest(NSPoint(x: 300, y: 150)) === split.view)
    }

    func testTheHandleHoldsItsDocumentPlaceDuringADragAndCatchesUpOnRelease() throws {
        let fixture = try DragFixture()
        let view = fixture.split.view
        func drawn() throws -> CGRect { view.rect(of: try XCTUnwrap(view.element(id: "handle"))) }
        let start = try drawn()
        XCTAssertEqual(start, fixture.handle)
        try fixture.begin()
        try fixture.drag(to: 420, width: 420)
        XCTAssertEqual(fixture.handle.midX, 420)
        XCTAssertEqual(try drawn(), start)
        try fixture.send(.leftMouseUp, x: 420)
        XCTAssertEqual(try drawn(), fixture.handle)
        XCTAssertTrue(fixture.split.view.hitTest(NSPoint(x: 420, y: 150)) === fixture.split.view)
        XCTAssertTrue(fixture.split.view.hitTest(NSPoint(x: 300, y: 150)) === fixture.delegate.leading.view)
    }

    func testHitsOutsideTheHandleReachThePanes() throws {
        let fixture = try DragFixture()
        XCTAssertTrue(fixture.split.view.hitTest(NSPoint(x: fixture.handle.midX, y: 150)) === fixture.split.view)
        XCTAssertTrue(fixture.split.view.hitTest(NSPoint(x: 50, y: 150)) === fixture.delegate.leading.view)
        XCTAssertTrue(fixture.split.view.hitTest(NSPoint(x: 700, y: 150)) === fixture.delegate.trailing.view)
        try fixture.send(.leftMouseDown, x: 700)
        try fixture.drag(to: 80, state: .dual)
        try fixture.send(.leftMouseUp, x: 80)
    }

    func testExpansionNotifiesDelegateOnce() throws {
        let fixture = try DragFixture()
        fixture.split.needMinimisize()
        fixture.split.layout()
        fixture.delegate.states.removeAll()
        fixture.split.needFullsize()
        fixture.split.layout()
        XCTAssertEqual(fixture.delegate.states, [.dual])
        XCTAssertEqual(fixture.split.state, .dual)
        XCTAssertTrue(fixture.split.isHandleActive)
    }

    func testExpansionInNarrowWindowChoosesSingleAndTripleRemovesHandle() throws {
        let fixture = try DragFixture()
        fixture.split.needMinimisize()
        fixture.split.layout()
        fixture.split.setFrameSize(NSSize(width: 600, height: 300))
        fixture.split.needFullsize()
        fixture.split.layout()
        XCTAssertEqual(fixture.split.state, .single)
        XCTAssertFalse(fixture.split.isHandleActive)
        fixture.split.setFrameSize(NSSize(width: 1000, height: 300))
        fixture.split.setProportion(LoomSplitProportion(min: 650, max: 800), state: .dual)
        fixture.split.setProportion(LoomSplitProportion(min: 800, max: .greatestFiniteMagnitude), state: .triple)
        fixture.split.needFullsize()
        fixture.split.layout()
        XCTAssertEqual(fixture.split.state, .triple)
        XCTAssertFalse(fixture.split.isHandleActive)
    }

    private func trailingSplit(width: CGFloat) -> (LoomSplit, SplitTestPane, NSWindow, (CFTimeInterval) -> Void) {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: width, height: 650))
        let split = LoomSplit(frame: window.contentView!.bounds)
        split.canChangeState = false
        let main = SplitTestPane()
        split.add(pane: main, proportion: LoomSplitProportion(min: width, max: .greatestFiniteMagnitude))
        window.contentView = split.view
        var time: CFTimeInterval = 0
        split.clockNow = { time }
        return (split, main, window, { time += $0; split.stepAnimations(); split.layoutSubtreeIfNeeded() })
    }

    func testTrailingShowsReservesAndOverlays() {
        let (split, main, window, _) = trailingSplit(width: 1100)
        defer { window.close() }
        let pane = SplitTestPane()
        split.show(pane, overlay: true)
        XCTAssertEqual(main.slot.1, 358)
        XCTAssertEqual(pane.view.superview?.frame, NSRect(x: 742, y: 0, width: 358, height: 650))
        XCTAssertEqual(pane.view.superview?.layer?.cornerRadius, 20)
        XCTAssertFalse(pane.overlay)
        XCTAssertTrue(split.canShowTrailing(width: 358, minimumLeadingWidth: 380))
        split.resize(to: 500)
        XCTAssertTrue(pane.overlay)
        XCTAssertEqual(main.slot.1, 0)
        XCTAssertEqual(pane.view.superview?.frame, NSRect(x: 142, y: 0, width: 358, height: 650))
        XCTAssertNotNil(split.view.element(id: "backdrop"))
        XCTAssertNotNil(split.backdropFrame)
    }

    func testTheOverlayBackdropDimsExactlyItsPlanRectWhileTheWindowResizes() throws {
        let (split, main, window, _) = trailingSplit(width: 1100)
        defer { window.close() }
        defer { withExtendedLifetime(main) {} }
        let pane = SplitTestPane()
        split.show(pane, overlay: true)
        split.resize(to: 500)
        XCTAssertTrue(pane.overlay)
        let renders = split.view.renderer.renders
        for width in [500, 520, 560, 510] as [CGFloat] {
            split.setFrameSize(NSSize(width: width, height: 650))
            split.layoutSubtreeIfNeeded()
            let backdrop = try XCTUnwrap(split.backdropFrame)
            let element = try XCTUnwrap(split.view.element(id: "backdrop"))
            XCTAssertEqual(split.view.rect(of: element).intersection(split.bounds), backdrop)
            XCTAssertEqual(pane.view.superview?.frame, NSRect(x: width - 358, y: 0, width: 358, height: 650))
        }
        XCTAssertEqual(split.view.renderer.renders, renders)
    }

    func testRightToLeftPutsTheTrailingPaneOnTheLeftAndReservesItThere() {
        let (split, main, window, _) = trailingSplit(width: 1100)
        defer { window.close() }
        split.userInterfaceLayoutDirection = .rightToLeft
        let pane = SplitTestPane()
        split.show(pane, overlay: true)
        XCTAssertEqual(main.slot.0, 358, "the reserved width is on the left")
        XCTAssertEqual(main.slot.1, 0)
        XCTAssertEqual(pane.view.superview?.frame, NSRect(x: 0, y: 0, width: 358, height: 650))
        XCTAssertEqual(pane.view.superview?.autoresizingMask, [], "the split places a locally docked trailing pane itself")
        split.resize(to: 500)
        XCTAssertTrue(pane.overlay)
        XCTAssertEqual(main.slot.0, 0)
        XCTAssertEqual(main.slot.1, 0)
        XCTAssertEqual(pane.view.superview?.frame, NSRect(x: 0, y: 0, width: 358, height: 650))
        XCTAssertNotNil(split.view.element(id: "backdrop"))
        XCTAssertEqual(split.backdropFrame, NSRect(x: 0, y: 0, width: 500, height: 650))
        split.userInterfaceLayoutDirection = .leftToRight
        split.resize(to: 1100)
        XCTAssertEqual(main.slot.0, 0)
        XCTAssertEqual(main.slot.1, 358)
        XCTAssertEqual(pane.view.superview?.frame, NSRect(x: 742, y: 0, width: 358, height: 650))
    }

    func testRightToLeftTrailingPaneSlidesInFromTheLeftAndAReplacementEntersFromTheLeft() {
        let (split, main, window, advance) = trailingSplit(width: 1100)
        defer { window.close() }
        split.userInterfaceLayoutDirection = .rightToLeft
        let first = SplitTestPane()
        split.show(first, animated: true)
        advance(0.1)
        let container = first.view.superview
        XCTAssertGreaterThan(main.slot.0, 358 * 0.5)
        XCTAssertLessThan(main.slot.0, 358)
        XCTAssertEqual(container?.frame.maxX ?? 0, main.slot.0, accuracy: 0.001, "the pane's right edge follows the reveal from the left")
        advance(0.1)
        XCTAssertEqual(container?.frame, NSRect(x: 0, y: 0, width: 358, height: 650))
        let second = SplitTestPane()
        split.show(second, animated: true)
        XCTAssertEqual(second.view.frame.minX, -358, "a pushed pane enters from the left")
        XCTAssertEqual(first.view.frame.minX, 0)
    }

    func testRightToLeftTrailingPaneSitsBesideTheRailWhenTheSidebarMovesRight() throws {
        defer { LoomView.setInterfaceRightToLeft(false) }
        let fixture = try DragFixture(fixedLeadingWidth: 70, side: .leading)
        LoomView.setInterfaceRightToLeft(true)
        fixture.split.layout()
        let topics = SplitTestPane()
        fixture.split.setTrailing(pane: topics, width: 400, minimumLeadingWidth: 380, overlayWhenNarrow: true)
        fixture.split.layout()
        XCTAssertTrue(topics.overlay)
        XCTAssertEqual(topics.view.superview?.frame.minX, 70)
        XCTAssertLessThanOrEqual(topics.view.superview?.frame.maxX ?? .infinity, fixture.handle.midX)
    }

    func testTrailingShowHideFollowsEaseOutOverTwoTenths() {
        let (split, main, window, advance) = trailingSplit(width: 1100)
        defer { window.close() }
        let pane = SplitTestPane()
        split.show(pane, animated: true)
        XCTAssertEqual(main.slot.1, 0)
        advance(0.1)
        XCTAssertGreaterThan(main.slot.1, 358 * 0.5)
        XCTAssertLessThan(main.slot.1, 358)
        advance(0.1)
        XCTAssertEqual(main.slot.1, 358)
        split.show(nil, animated: true)
        XCTAssertNotNil(pane.view.superview)
        advance(0.3)
        XCTAssertNil(pane.view.superview)
        XCTAssertEqual(main.slot.1, 0)
        XCTAssertEqual(pane.events, ["willAppear", "didAppear", "willDisappear", "didDisappear"])
    }

    func testClockRunsTheShowAndStops() {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        let (split, main, window, _) = trailingSplit(width: 1100)
        defer { window.close() }
        split.clockNow = nil
        window.orderFront(nil)
        let pane = SplitTestPane()
        split.show(pane, animated: true)
        XCTAssertNotNil(split.clock)
        let end = Date().addingTimeInterval(5)
        while Date() < end, main.slot.1 < 358 {
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
            split.layoutSubtreeIfNeeded()
        }
        XCTAssertEqual(main.slot.1, 358)
        XCTAssertFalse(split.isAnimating)
        let clockEnd = Date().addingTimeInterval(5)
        while Date() < clockEnd, split.clock != nil {
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
        }
        XCTAssertNil(split.clock)
    }

    func testReplacementSlidesAndRunsQueuedRequests() {
        let (split, main, window, advance) = trailingSplit(width: 1100)
        defer { window.close(); withExtendedLifetime(main) {} }
        let first = SplitTestPane(), second = SplitTestPane(), third = SplitTestPane()
        split.show(first)
        split.show(second, animated: true)
        XCTAssertEqual(second.view.frame.minX, 358)
        XCTAssertEqual(first.view.frame.minX, 0)
        split.setTrailing(pane: third, width: 358, minimumLeadingWidth: 380, animated: false, replacementIsPop: true)
        advance(0.4)
        XCTAssertNil(first.view.superview)
        XCTAssertNil(second.view.superview)
        XCTAssertEqual(third.view.frame.minX, 0)
        XCTAssertNotNil(third.view.superview)
    }

    func testAnotherPaneReplacingASuspendedOneSendsEachLifecycleEventOnce() {
        let (split, main, window, _) = trailingSplit(width: 1100)
        defer { window.close(); withExtendedLifetime(main) {} }
        let owner = SplitTestOwner()
        split.view.addSubview(owner.host)
        let first = SplitTestPane(), second = SplitTestPane()
        split.show(first, owner: owner)
        owner.splitOwnerIsCovered = true
        split.show(nil)
        owner.splitOwnerIsCovered = false
        split.show(second, owner: owner)
        XCTAssertNil(first.view.superview)
        XCTAssertNotNil(second.view.superview)
        XCTAssertEqual(first.events, ["willAppear", "didAppear", "willDisappear", "didDisappear"])
        XCTAssertEqual(second.events, ["willAppear", "didAppear"])
    }

    func testPaneIsReleasedAfterItsViewIsRemoved() {
        for width: CGFloat in [500, 1100] {
            let (split, main, window, advance) = trailingSplit(width: width)
            defer { withExtendedLifetime(main) {} }
            var pane: SplitTestPane? = SplitTestPane()
            weak let retained = pane
            let paneView = pane!.view
            split.show(pane, overlay: true)
            pane = nil
            XCTAssertNotNil(retained)
            split.show(nil, animated: true)
            advance(1)
            XCTAssertNil(paneView.superview)
            XCTAssertNil(retained)
            window.close()
        }
    }
}

extension EngineLeakTests {
    func testSplitViewAndTrailingPaneAreFreedWhileAnimating() {
        weak var weakSplit: LoomSplit?
        weak var weakPane: SplitTestPane?
        autoreleasepool {
            let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 1100, height: 650))
            let split = LoomSplit(frame: window.contentView!.bounds)
            let main = SplitTestPane()
            split.add(pane: main, proportion: LoomSplitProportion(min: 1100, max: .greatestFiniteMagnitude))
            split.setProportion(LoomSplitProportion(min: 650, max: 1250), state: .dual)
            window.contentView = split.view
            let saved = LoomFrameClock.assumeVisible
            LoomFrameClock.assumeVisible = true
            defer { LoomFrameClock.assumeVisible = saved }
            let pane = SplitTestPane()
            split.show(pane, animated: true, overlay: true)
            weakSplit = split
            weakPane = pane
            window.contentView = nil
            window.close()
        }
        drain { weakSplit == nil && weakPane == nil }
        XCTAssertNil(weakSplit, "LoomSplit leaked")
        XCTAssertNil(weakPane, "trailing pane leaked")
    }
}
