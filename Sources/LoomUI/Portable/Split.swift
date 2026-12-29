import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomLayoutPlans
import LoomNavigation

private extension LoomSplitInsets {
    init(_ insets: NSEdgeInsets) {
        self.init(top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right, is_live: true)
    }
}

private extension CGRect {
    init(_ rect: LoomControlRect) { self.init(x: rect.x, y: rect.y, width: rect.width, height: rect.height) }
}

public final class LoomSplit {
    struct Entry {
        weak var pane: LoomSplitPane?
        let id: UInt64
        var slot: String { "pane:\(id)" }
    }

    private struct Docked {
        let pane: LoomSplitPane
        weak var owner: LoomSplitTrailingOwner?
    }

    public let view: LoomView
    public weak var delegate: LoomSplitDelegate?
    public var mustMinimisize = false
    public var canChangeState = true
    public var sidebarSide: LoomSplitSidebarSide = .leading { didSet { if oldValue != sidebarSide { needsLayout = true } } }
    public var collapseToSingle = false { didSet { if oldValue != collapseToSingle { needsLayout = true } } }

    public var wallpaper: LoomWallpaperMode? {
        get { view.theme.wallpaper }
        set {
            if view.theme.wallpaper != newValue { view.theme.wallpaper = newValue }
            render()
        }
    }

    public var wallpaperPhase = 0 { didSet { if oldValue != wallpaperPhase { render() } } }
    public var wallpaperInverted = false { didSet { if oldValue != wallpaperInverted { render() } } }

    public var frame: CGRect {
        get { view.frame }
        set { view.frame = newValue }
    }

    public var bounds: CGRect { view.bounds }

    public var needsLayout: Bool {
        get { view.needsLayout }
        set {
            if newValue { laidOutForFrame = false }
            view.needsLayout = newValue
        }
    }

    public var layoutTokens: [String: Int] = [:] {
        didSet {
            guard layoutTokens != oldValue else { return }
            split.use { id in
                loom_split_tokens(id)
                for (name, value) in layoutTokens { loom_split_token(id, Array(name.utf8), name.utf8.count, Double(value)) }
            }
            host.roundTrailing(plan.corner)
            needsLayout = true
        }
    }

    private let split: LoomBridgeObject
    private var laidOutForFrame = false
    private var isRendering = false
    private var shownWallpaper = Value.null
    private(set) var entries: [Entry] = []
    private var fixedPanes = LoomWeakSet<AnyObject>()
    private var docked: [UInt64: Docked] = [:]
    private weak var trailingOwner: LoomSplitTrailingOwner?
    private var trailingFocus: LoomFocusReturn?
    private(set) var clock: LoomFrameClock?
    let host = Host()
    var clockNow: (() -> TimeInterval)?

    public init(frame frameRect: CGRect) {
        guard let split = try? LoomBridgeObject(loom_split_new()) else { preconditionFailure("No room for a split") }
        self.split = split
        view = LoomView(document: LoomPlans.split, frame: frameRect, media: { [weak host] element, _ in host?.split?.slot(element.style.image) }, trust: .app)
        host.split = self
        configureHost(corner: plan.corner)
        view.onHostLayout = { [weak self] in
            guard let self, !self.isRendering else { return }
            if self.laidOutForFrame {
                self.laidOutForFrame = false
                return
            }
            self.layout()
        }
        view.onFrameSizeChange = { [weak self] _, _ in
            guard let self else { return }
            self.layout()
            self.laidOutForFrame = true
        }
        view.onEmit = { [weak self] name, arguments in self?.handle(name, arguments) }
        view.onWindowChange = { [weak self] change in
            guard case .attachment = change, self?.isAnimating == true else { return }
            self?.clock?.refresh()
        }
        LoomView.liveSplits.insert(self)
    }

    private func ask<Answer>(_ call: (UInt64) -> Answer) -> Answer {
        split.use { id in
            for index in entries.indices where entries[index].pane == nil { loom_split_lose(id, entries[index].id) }
            return call(id)
        }
    }

    private var plan: LoomSplitPlan { split.use(loom_split_plan) }
    public var isAutoMinimisize: Bool { plan.is_automatic }
    public var isFolding: Bool { plan.is_folding }
    public var fixedPaneCount: Int { ask(loom_split_plan).fixed_count }
    public var fixedLeadingWidth: CGFloat { ask(loom_split_plan).fixed_width }
    var isAnimating: Bool { plan.is_animating }
    var isHandleActive: Bool { plan.has_handle }
    var handleFrame: CGRect { CGRect(plan.handle) }
    var trailingSlot: CGRect? { plan.has_slot ? CGRect(plan.slot) : nil }
    var backdropFrame: CGRect? { plan.has_backdrop ? CGRect(plan.backdrop) : nil }

    public var state: LoomSplitState {
        get { LoomSplitState(rawValue: Int(plan.mode)) ?? .none }
        set { tell { loom_split_mode($0, Int64(newValue.rawValue)) } }
    }

    public var panes: [LoomSplitPane] {
        let panes = entries.compactMap(\.pane)
        guard let docked = docked[plan.docked]?.pane, !panes.contains(where: { $0 === docked }) else { return panes }
        return panes + [docked]
    }

    private func tell(_ call: (UInt64) -> Void) {
        ask { id in
            loom_split_host(id, LoomSplitHost(
                width: frame.width, height: frame.height, now: clockNow?() ?? LoomHostClock.now, folds: mustMinimisize, changes: canChangeState,
                hides_list: collapseToSingle, list_trails: sidebarSide == .trailing, right_to_left: rightToLeft, resizes: view.inLiveResize,
                reduces_motion: Host.reducesMotion, has_window: window != nil, is_shown: animationsVisible, awaits_layout: needsLayout))
            call(id)
        }
        run()
    }

    private func run() {
        while case let step = split.use(loom_split_next), step.kind != LOOM_SPLIT_DONE {
            let pane = docked[step.pane]?.pane
            switch step.kind {
            case LOOM_SPLIT_NOTICE: delegate?.splitViewDidNeedSwapToLayout(state: state)
            case LOOM_SPLIT_LAYOUT: needsLayout = true
            case LOOM_SPLIT_MOVE: if needsLayout || !plan.has_content { needsLayout = true } else { place(entries.count - 1) }
            case LOOM_SPLIT_SHIFT: shift()
            case LOOM_SPLIT_RUN: runClock()
            case LOOM_SPLIT_REST: clock = nil
            case LOOM_SPLIT_BEGIN_RESIZE: host.beginHandleLiveResize(in: view)
            case LOOM_SPLIT_END_RESIZE: host.endHandleLiveResize(windowResizes: view.inLiveResize)
            case LOOM_SPLIT_OWN: own(docked[step.pane]?.owner)
            case LOOM_SPLIT_WILL_APPEAR: pane?.splitPaneWillAppear(step.animated)
            case LOOM_SPLIT_DID_APPEAR: pane?.splitPaneDidAppear(step.animated)
            case LOOM_SPLIT_WILL_DISAPPEAR: pane?.splitPaneWillDisappear(step.animated)
            case LOOM_SPLIT_DID_DISAPPEAR: pane?.splitPaneDidDisappear(step.animated)
            case LOOM_SPLIT_REMOVE: if let pane, inTrailing(pane) { undock(pane, step) }
            case LOOM_SPLIT_RAISE: if let pane { raise(pane) }
            case LOOM_SPLIT_RESUME: request(split.use(loom_split_queued))
            default: break
            }
        }
        for id in docked.keys where !split.use({ loom_split_holds($0, id) }) { docked[id] = nil }
    }

    private func render() {
        let drawing = ask(loom_split_draw)
        let wallpaper = view.theme.wallpaper == nil ? Value.null : .record(["phase": .int(wallpaperPhase), "invert": .bool(wallpaperInverted)])
        if drawing.changed {
            let handle = [drawing.handle.x, drawing.handle.y, drawing.handle.width, drawing.handle.height]
            view.runtime.set("view", .record([
                "panes": .list(entries.enumerated().compactMap { $1.pane == nil ? nil : .record(["slot": .string($1.slot), "z": .int(-$0)]) }),
                "handle": drawing.has_handle ? .list(handle.map(Value.double)) : .null,
                "backdrop": drawing.has_backdrop ? .record(["x": .double(drawing.backdrop), "alpha": .double(drawing.dim)]) : .null,
                "trailing": .bool(drawing.docks)]))
        }
        if drawing.changed || wallpaper != shownWallpaper {
            shownWallpaper = wallpaper
            view.runtime.set("wallpaper", wallpaper)
            let waits = view.needsLayout
            isRendering = true
            view.updateNow()
            isRendering = false
            if waits { view.needsLayout = true }
        }
        for (index, entry) in entries.enumerated() {
            guard let pane = entry.pane, pane.splitPaneIsLoaded, pane.splitPaneView.superview === view else { continue }
            place(pane.splitPaneView, CGRect(split.use { loom_split_place($0, index) }.frame))
        }
        if let trailingSlot, host.trailingContainer.superview?.isDescendant(of: view) == true { place(host.trailingContainer, trailingSlot) }
    }

    public func add(pane: LoomSplitPane, proportion: LoomSplitProportion) {
        insert(pane: pane, proportion: proportion, at: entries.count)
    }

    public func insert(pane: LoomSplitPane, proportion: LoomSplitProportion, at index: Int) {
        let insets = pane.splitPaneInsets, index = Swift.max(0, Swift.min(index, entries.count))
        pane.splitPanePrepare(frame: CGRect(x: insets.left, y: insets.top, width: Swift.max(0, proportion.min - insets.left - insets.right), height: Swift.max(0, frame.height - insets.top - insets.bottom)))
        let id = split.use { loom_split_insert($0, index, proportion.min, proportion.max, LoomControlRect(pane.splitPaneView.frame)) }
        split.use { loom_split_fixed($0, id, fixedPanes.contains(pane)) }
        entries.insert(Entry(pane: pane, id: id), at: index)
        render()
        pane.splitPaneWillAppear(false)
        LoomView.windowBridge.keepingFront(index < entries.count - 1 ? view.window : nil) { pane.splitPaneDidAppear(false) }
        needsLayout = true
    }

    public func remove(pane: LoomSplitPane) {
        pane.splitPaneWillDisappear(false)
        if let index = entries.firstIndex(where: { $0.pane === pane }) {
            let id = entries.remove(at: index).id
            split.use { loom_split_remove($0, id) }
            render()
        }
        pane.splitPaneDidDisappear(false)
        needsLayout = true
    }

    public func contains(pane: LoomSplitPane) -> Bool { entries.contains { $0.pane === pane } }

    private func change(_ pane: LoomSplitPane, _ call: (UInt64, UInt64) -> Void) {
        if let entry = entries.first(where: { $0.pane === pane }) { split.use { call($0, entry.id) } }
        needsLayout = true
    }

    public func setFixed(pane: LoomSplitPane, fixed: Bool) {
        if fixed { fixedPanes.insert(pane) } else { fixedPanes.remove(pane) }
        change(pane) { loom_split_fixed($0, $1, fixed) }
    }

    public func setSidebarAccessory(pane: LoomSplitPane, side: LoomSplitSidebarSide, width: CGFloat, collapsedWidth: CGFloat) {
        change(pane) {
            fixedPanes.insert(pane)
            loom_split_accessory($0, $1, side == .trailing, width, collapsedWidth)
        }
    }

    public func updateStartSize(size: CGSize, pane: LoomSplitPane) { change(pane) { loom_split_proportion($0, $1, size.width, size.height) } }

    public func setProportion(_ proportion: LoomSplitProportion, state: LoomSplitState) {
        split.use { loom_split_range($0, Int64(state.rawValue), proportion.min, proportion.max) }
    }

    public func needFullsize() { fold(false) }

    public func needMinimisize() { fold(true) }

    private func fold(_ folds: Bool) {
        mustMinimisize = folds
        tell(loom_split_fold)
    }

    public func applySidebarSide(_ side: LoomSplitSidebarSide, animated: Bool) {
        guard side != sidebarSide else { return }
        updateSidebarLayout(animated: animated) { sidebarSide = side }
    }

    public func updateSidebarLayout(animated: Bool, _ update: () -> Void) { slide(animated: animated, folds: isFolding, update) }

    private func slide(animated: Bool, folds: Bool, _ update: () -> Void) {
        tell { loom_split_slide($0, animated, folds) }
        update()
        needsLayout = true
        layoutSubtreeIfNeeded()
        tell(loom_split_begin_slide)
    }

    public func layout() {
        tell(loom_split_follow_width)
        tell(loom_split_follow_panes)
        let insets = entries.map { $0.pane.map { LoomSplitInsets($0.splitPaneInsets) } ?? LoomSplitInsets() }
        split.use { loom_split_arrange($0, insets, insets.count) }
        place(0)
        run()
    }

    private func place(_ first: Int) {
        let plan = plan
        var navigation: LoomView?
        if plan.has_content, !plan.is_suspended, let trailingOwner {
            navigation = trailingOwner.splitTrailingHost(reservedWidth: plan.reserves ? plan.reserved : nil)
            if plan.reserves, plan.pane != 0, navigation == nil { _ = trailingOwner.splitTrailingHost(reservedWidth: nil) }
        }
        for index in first..<entries.count {
            let place = split.use { loom_split_place($0, index) }
            guard place.has_slot, let pane = entries[index].pane else { continue }
            pane.splitPaneSetSlot(leading: place.leading, trailing: place.trailing, relayout: pane.splitPaneView.frame.size == CGRect(place.frame).size)
        }
        if let pane = docked[plan.pane]?.pane { dock(pane, plan.overlays, in: plan.reserves ? navigation : nil) } else { render() }
    }

    private func dock(_ pane: LoomSplitPane, _ overlays: Bool, in navigation: LoomView?) {
        if navigation != nil { render() }
        pane.splitPaneSetOverlayMode(overlays)
        let container = host.trailingContainer, size = (navigation ?? view).bounds.size, top = trailingOwner?.splitOwnerNavigationMinY ?? 0
        let frame = CGRect(split.use { loom_split_dock($0, size.width, size.height, top, LoomSplitInsets(pane.splitPaneInsets), navigation == nil) })
        container.autoresizingMask = navigation == nil ? [] : rightToLeft ? [.maxXMargin, .height] : [.minXMargin, .height]
        render()
        if let navigation {
            place(container, frame)
            if container.superview !== navigation {
                container.removeFromSuperview()
                navigation.addSubview(container)
            }
        }
        if !pane.splitPaneIsLoaded { pane.splitPanePrepare(frame: frame) }
        if !inTrailing(pane) {
            pane.splitPaneView.frame = container.bounds
            pane.splitPaneWillAppear(false)
            container.addSubview(pane.splitPaneView)
            pane.splitPaneDidAppear(false)
            returnFocus(to: pane.splitPaneView)
        }
        shift()
        split.use(loom_split_replace)
    }

    private func returnFocus(to paneView: LoomPlatformView) {
        let focus = trailingFocus
        trailingFocus = nil
        guard let window, window.focusTarget == nil || window.focusTarget === window,
              let target = focus?.target(in: window, allowing: { $0.isInside(paneView) }) else { return }
        window.makeFirstResponder(target)
    }

    private func undock(_ pane: LoomSplitPane, _ step: LoomSplitStep) {
        if step.pane == plan.current, let window {
            let focus = LoomFocusReturn(window.focusTarget, host: window.focusedHost)
            trailingFocus = focus.isField(of: host.trailingContainer) ? focus : nil
        }
        if step.leaves { pane.splitPaneWillDisappear(false) }
        pane.splitPaneView.removeFromSuperview()
        if !step.silent { pane.splitPaneDidDisappear(step.animated) }
        guard host.trailingContainer.subviews.isEmpty else { return }
        if split.use(loom_split_undock) { render() } else { host.trailingContainer.removeFromSuperview() }
    }

    private func own(_ owner: LoomSplitTrailingOwner?) {
        guard trailingOwner !== owner else { return }
        _ = trailingOwner?.splitTrailingHost(reservedWidth: nil)
        trailingOwner = owner
    }

    private func raise(_ pane: LoomSplitPane) {
        host.trailingContainer.addSubview(pane.splitPaneView, positioned: .above, relativeTo: nil)
        if let current = docked[plan.current]?.pane { current.splitPaneView.layoutSubtreeIfNeeded() }
    }

    private func shift() {
        let bounds = host.trailingContainer.bounds
        for (id, docked) in docked where inTrailing(docked.pane) {
            place(docked.pane.splitPaneView, bounds.offsetBy(dx: split.use { loom_split_shift($0, id, bounds.width) }, dy: 0))
        }
    }

    func inHandle(_ point: CGPoint) -> Bool { isHandleActive && handleFrame.contains(point) }

    private func handle(_ name: String, _ arguments: [Value]) {
        switch name {
        case "dismiss": docked[plan.current]?.pane.splitPaneDismissOverlay()
        case "release": release()
        case "drag" where arguments.count >= 6:
            if arguments[0].isTruthy { release() } else { drag(arguments[1].isTruthy, arguments[2...5].map { $0.asFiniteDouble ?? 0 }) }
        default: break
        }
    }

    private func drag(_ begins: Bool, _ numbers: [Double]) {
        let allowed = delegate?.splitViewIsCanMinimisize() == true
        var dragged = LoomSplitDragged()
        tell { dragged = loom_split_drag($0, begins, numbers[0], numbers[1], numbers[2], numbers[3], allowed) }
        if dragged.is_held { showResizeCursor() }
        guard dragged.resizes else { return }
        delegate?.splitViewShouldResize(at: CGPoint(x: dragged.x, y: dragged.y))
        switch ask({ loom_split_folds_at($0, dragged.x) }) {
        case 1: slide(animated: true, folds: true, needMinimisize)
        case -1: slide(animated: true, folds: true, needFullsize)
        default: break
        }
    }

    private func release() {
        guard split.use(loom_split_release) else { return }
        delegate?.splitViewDidEndResize()
        run()
        render()
    }

    public func setTrailing(pane: LoomSplitPane?, width: CGFloat, minimumLeadingWidth: CGFloat, animated: Bool = false, overlayWhenNarrow: Bool = false, replacementIsPop: Bool = false, owner: LoomSplitTrailingOwner? = nil) {
        if pane !== docked[plan.current]?.pane || owner !== trailingOwner { trailingFocus = nil }
        let id = pane.map { pane in docked.first { $0.value.pane === pane }?.key ?? split.use(loom_split_name) } ?? 0
        docked[id] = pane.map { Docked(pane: $0, owner: owner) }
        request(LoomSplitRequest(pane: id, width: width, content_minimum: minimumLeadingWidth, animated: animated, floats: overlayWhenNarrow, is_pop: replacementIsPop))
    }

    private func request(_ request: LoomSplitRequest) {
        let current = docked[plan.current]?.pane, isDocked = current.map(inTrailing) == true
        let facts = LoomSplitDocked(
            is_covered: trailingOwner?.splitOwnerIsCovered == true && host.trailingContainer.superview != nil, has_current: isDocked,
            sees_current: isDocked && current?.splitPaneView.visibleRect.isEmpty == false, has_requested: (docked[request.pane]?.pane).map(inTrailing) == true)
        tell { loom_split_request($0, request, facts) }
    }

    public func canShowTrailing(width: CGFloat, minimumLeadingWidth: CGFloat) -> Bool {
        split.use { loom_split_can_show($0, width, minimumLeadingWidth) }
    }

    private func runClock() {
        guard clock == nil else { return }
        clock = LoomFrameClock(view: view)
        _ = clock?.add(maxFps: 0) { [weak self] _ in self?.stepAnimations() }
    }

    func stepAnimations() { tell(loom_split_step) }
}

extension LoomSplit {
    public func setFrameSize(_ newSize: CGSize) {
        view.setFrameSize(CGSize(width: Swift.max(0, newSize.width), height: Swift.max(0, newSize.height)))
    }

    public static func owning(_ pane: LoomSplitPane) -> LoomSplit? {
        guard pane.splitPaneIsLoaded, let host = pane.splitPaneView.superview, let split = hosting(host), split.contains(pane: pane) else { return nil }
        return split
    }

    public static func hosting(_ view: LoomPlatformView) -> LoomSplit? {
        LoomView.liveSplits.live.first { $0.view === view }
    }

    private func slot(_ name: String) -> LoomNativeControl? {
        name == "trailing" ? LoomSplitSlot(host.trailingContainer) : entries.first { $0.slot == name }?.pane?.splitPaneSlot
    }

    private func inTrailing(_ pane: LoomSplitPane) -> Bool {
        pane.splitPaneIsLoaded && pane.splitPaneView.superview === host.trailingContainer
    }

    private func place(_ paneView: LoomPlatformView, _ rect: CGRect) {
        let current = paneView.frame
        if current.size == rect.size {
            if current.origin != rect.origin {
                paneView.setFrameOrigin(rect.origin)
            }
        } else {
            paneView.frame = rect
        }
    }

    var resizeCursor: LoomSplitCursor {
        let plan = ask(loom_split_plan), handle = handleFrame, point = split.use { loom_split_resize_point($0, handle.midX, handle.midY) }
        return delegate?.splitResizeCursor(at: CGPoint(x: point.x, y: point.y)) ?? ((state == .minimisize) == plan.list_on_right ? Host.leftCursor : Host.rightCursor)
    }

    final class Host {
        weak var split: LoomSplit?
        let trailingContainer = LoomPlatformView(frame: .zero)
        var explicitRightToLeft: Bool?
        var endResize: (() -> Void)?

        func endHandleLiveResize(windowResizes: Bool) {
            let end = endResize
            endResize = nil
            if !windowResizes { end?() }
        }
    }

    var rightToLeft: Bool { host.explicitRightToLeft ?? LoomView.interfaceRightToLeft }

    public var isHidden: Bool {
        get { view.isHidden }
        set { view.isHidden = newValue }
    }

    public func layoutSubtreeIfNeeded() {
        view.layoutSubtreeIfNeeded()
    }

    var window: LoomPlatformWindow? { view.window }

    private func configureHost(corner: CGFloat) {
        view.adoptLayer(true)
        view.backgroundToken = "clear"
        view.showOverflow()
        view.autoresizesSubviews = false
        view.autoresizingMask = [.width, .height]
        view.acceptsFocus = false
        view.nativesFollowPaintOrder = true
        host.trailingContainer.adoptLayer(true)
        host.roundTrailing(corner)
        host.trailingContainer.smoothCorners()
        host.trailingContainer.autoresizingMask = [.minXMargin, .height]
        configurePlatformHost()
    }

    func hoverCursor(at point: CGPoint) -> LoomSplitCursor? {
        inHandle(point) && delegate?.splitViewIsCanMinimisize() == true ? resizeCursor : nil
    }

    var animationsVisible: Bool {
        guard clockNow == nil else { return true }
        guard let window else { return false }
        return LoomFrameClock.assumeVisible || (Host.isShowing(window) && !window.isMiniaturized && !view.isHiddenOrHasHiddenAncestor && !bounds.isEmpty)
    }
}

#if DEBUG
extension LoomSplitSidebarSide {
    public init(document: Document?) {
        self = document?.meta["layout"]?.asString.flatMap(Self.init(rawValue:)) ?? .leading
    }
}
#endif
