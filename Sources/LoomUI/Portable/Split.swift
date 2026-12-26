import Foundation
import LoomCore
import LoomLayoutPlans

private final class LoomSplitSlotSource {
    weak var split: LoomSplit?
}

final class LoomSplitTicker {
    static let shared = LoomSplitTicker()
    private var splits: [Weak] = []
    private var clock: LoomFrameClock?
    private var stop: (() -> Void)?

    private struct Weak {
        weak var split: LoomSplit?
    }

    var isRunning: Bool { stop != nil }

    func add(_ split: LoomSplit) {
        if !split.tickerRegistered {
            split.tickerRegistered = true
            splits.append(Weak(split: split))
        }
        if stop == nil || clock?.view?.frameWindow == nil {
            attach(to: split)
        }
    }

    func finished(_ split: LoomSplit) {
        guard split.tickerRegistered else { return }
        split.tickerRegistered = false
        splits.removeAll { $0.split === split || $0.split == nil }
        if splits.isEmpty {
            detach()
        } else if clock?.view === split.view, let next = splits.first?.split {
            attach(to: next)
        }
    }

    func refresh() {
        clock?.refresh()
    }

    private func detach() {
        stop?()
        stop = nil
        clock = nil
    }

    private func attach(to split: LoomSplit) {
        detach()
        let clock = LoomFrameClock(view: split.view)
        self.clock = clock
        stop = clock.add(maxFps: 0) { [weak self] _ in
            self?.tick()
        }
    }

    private func tick() {
        let current = splits
        for entry in current {
            entry.split?.stepAnimations()
        }
        splits.removeAll { $0.split == nil }
        if splits.isEmpty {
            detach()
        } else if clock?.view == nil, let next = splits.first?.split {
            attach(to: next)
        }
    }
}

public final class LoomSplit {
    final class Entry {
        weak var pane: LoomSplitPane?
        var proportion: LoomSplitProportion
        let slot: String
        var rect: CGRect

        init(pane: LoomSplitPane, proportion: LoomSplitProportion, slot: String) {
            self.pane = pane
            self.proportion = proportion
            self.slot = slot
            rect = pane.splitPaneView.frame
        }
    }

    private struct WeakPane {
        weak var pane: LoomSplitPane?
    }

    private struct SidebarAccessory {
        weak var pane: LoomSplitPane?
        let side: LoomSplitSidebarSide
        let collapsedWidth: CGFloat
    }

    private struct TrailingRequest {
        let pane: LoomSplitPane?
        let width: CGFloat
        let minimumLeadingWidth: CGFloat
        let animated: Bool
        let overlayWhenNarrow: Bool
        let replacementIsPop: Bool
        weak var owner: LoomSplitTrailingOwner?
    }

    public let view: LoomView
    public weak var delegate: LoomSplitDelegate?
    public var mustMinimisize = false
    public private(set) var isAutoMinimisize = false
    public var canChangeState = true

    public var sidebarSide: LoomSplitSidebarSide = .leading {
        didSet {
            if oldValue != sidebarSide { needsLayout = true }
        }
    }

    var sidebarOnRightSide: Bool { sidebarSide.isRight(rightToLeft: rightToLeft) }

    public var collapseToSingle = false {
        didSet {
            if oldValue != collapseToSingle {
                needsLayout = true
            }
        }
    }

    public var wallpaper: LoomWallpaperMode? {
        get { view.theme.wallpaper }
        set {
            if view.theme.wallpaper != newValue { view.theme.wallpaper = newValue }
            render()
        }
    }

    public var wallpaperPhase = 0 {
        didSet { if oldValue != wallpaperPhase { render() } }
    }

    public var wallpaperInverted = false {
        didSet { if oldValue != wallpaperInverted { render() } }
    }

    public var state: LoomSplitState = .none {
        didSet {
            if state != oldValue {
                delegate?.splitViewDidNeedSwapToLayout(state: state)
            }
            let active = state == .dual || state == .minimisize
            if active != handleActive {
                handleActive = active
                render()
            }
        }
    }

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

    private var laidOutForFrame = false

    private var inLiveResize: Bool { view.inLiveResize }

    private(set) var entries: [Entry] = []
    private(set) var mounted: [Entry] = []
    private var slotCount = 0
    private var fixedPanes: [WeakPane] = []
    private var sidebarAccessory: SidebarAccessory?
    private var modes = LoomSplitModes()
    private var forceNotice = false
    private var handleActive = false
    private(set) var handleFrame: CGRect = .zero
    private var documentHandle: CGRect = .zero
    var isHandleActive: Bool { handleActive }
    private var handleDrag = LoomSplitHandleDrag()

    private var trailingPane: LoomSplitPane?
    private var trailingHiding: LoomSplitPane?
    private(set) var trailingOutgoing: LoomSplitPane?
    private weak var trailingOwner: LoomSplitTrailingOwner?
    private var trailingWidth: CGFloat = 0
    private var trailingMinimumLeadingWidth: CGFloat = 0
    private var trailingOverlayWhenNarrow = false
    private var trailingAnimatesChange = false
    private var trailingSuspended = false
    private var trailingTarget: CGFloat = 0
    private var trailingShown: CGFloat = 0
    private(set) var trailingReplacementIsPop = false
    private var trailingReplacementProgress: CGFloat = 1
    private var trailingQueued: TrailingRequest?
    private var lastPaneAvailableWidth: CGFloat = 0
    private var lastPaneMaxX: CGFloat = 0
    private var lastTrailingOccupied: CGFloat = 0
    private weak var lastLayoutPane: LoomSplitPane?
    private var lastLayoutLeading: CGFloat = 0
    private var lastLayoutOverlay = false
    private var inLayout = false
    let host = Host()
    private(set) var trailingSlot: CGRect?
    private(set) var backdropFrame: CGRect?
    private(set) var backdropOpacity: CGFloat = 0
    private var showTween: LoomSplitTween?
    private(set) var replacementTween: LoomSplitTween?

    var clockNow: (() -> TimeInterval)?

    public init(frame frameRect: CGRect) {
        let source = LoomSplitSlotSource()
        view = LoomView(document: LoomPlans.split, frame: frameRect, media: { element, _ in source.split?.slot(element.style.image) }, trust: .app)
        source.split = self
        configureHost(corner: metrics.dimension("corner"))
        view.onHostLayout = { [weak self] in
            guard let self else { return }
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
            LoomSplitTicker.shared.refresh()
        }
        LoomView.liveSplits.insert(self)
    }

    public var panes: [LoomSplitPane] {
        var result = entries.compactMap { $0.pane }
        if let pane = trailingPane ?? trailingHiding, !result.contains(where: { $0 === pane }) { result.append(pane) }
        return result
    }

    private var rendersDeferred = false
    private typealias DocumentState = LoomSplitDocumentState<LoomWallpaperMode>

    private var renderedState: DocumentState?

    private func render() {
        guard !rendersDeferred else { return }
        if !handleDrag.isDown { documentHandle = handleFrame }
        let next = DocumentState(
            slots: mounted.compactMap { $0.pane == nil ? nil : $0.slot },
            handle: handleActive ? documentHandle : nil,
            backdrop: backdropFrame,
            backdropAlpha: metrics.dimension("scrim") * backdropOpacity,
            width: bounds.width,
            trailing: trailingSlot != nil,
            wallpaper: view.theme.wallpaper,
            wallpaperPhase: wallpaperPhase,
            wallpaperInverted: wallpaperInverted)
        if next != renderedState {
            renderedState = next
            view.runtime.set("view", next.value(panes: paneValues()))
            view.updateNow()
        }
        placeSlots()
    }

    private func paneValues() -> [Value] {
        var panes: [Value] = []
        panes.reserveCapacity(mounted.count)
        for (index, entry) in mounted.enumerated() where entry.pane != nil {
            panes.append(DocumentState.pane(entry.slot, at: index))
        }
        return panes
    }

    private func isFixed(_ pane: LoomSplitPane) -> Bool {
        fixedPanes.contains { $0.pane === pane }
    }

    private func nextSlot() -> String {
        slotCount += 1
        return "pane:\(slotCount)"
    }

    public func add(pane: LoomSplitPane, proportion: LoomSplitProportion) {
        pane.splitPanePrepare(frame: CGRect(x: 0, y: 0, width: proportion.min, height: frame.height))
        let entry = Entry(pane: pane, proportion: proportion, slot: nextSlot())
        mounted.append(entry)
        render()
        pane.splitPaneWillAppear(false)
        entries.append(entry)
        pane.splitPaneDidAppear(false)
    }

    public func insert(pane: LoomSplitPane, proportion: LoomSplitProportion, at index: Int) {
        let insets = pane.splitPaneInsets
        pane.splitPanePrepare(frame: CGRect(x: insets.left, y: insets.top, width: Swift.max(0, proportion.min - insets.left - insets.right), height: Swift.max(0, frame.height - insets.top - insets.bottom)))
        let clamped = Swift.max(0, Swift.min(index, entries.count))
        let entry = Entry(pane: pane, proportion: proportion, slot: nextSlot())
        if clamped < entries.count, let at = mounted.firstIndex(where: { $0 === entries[clamped] }) {
            mounted.insert(entry, at: at)
        } else {
            mounted.append(entry)
        }
        render()
        pane.splitPaneWillAppear(false)
        entries.insert(entry, at: clamped)
        pane.splitPaneDidAppear(false)
        needsLayout = true
    }

    public func remove(pane: LoomSplitPane) {
        if sidebarAccessory?.pane === pane {
            sidebarAccessory = nil
        }
        pane.splitPaneWillDisappear(false)
        if let index = entries.firstIndex(where: { $0.pane === pane }) {
            let entry = entries[index]
            mounted.removeAll { $0 === entry }
            render()
            entries.remove(at: index)
        }
        pane.splitPaneDidDisappear(false)
        needsLayout = true
    }

    public func contains(pane: LoomSplitPane) -> Bool {
        entries.contains { $0.pane === pane }
    }

    public func setFixed(pane: LoomSplitPane, fixed: Bool) {
        fixedPanes.removeAll { $0.pane == nil || $0.pane === pane }
        if fixed {
            fixedPanes.append(WeakPane(pane: pane))
        }
        needsLayout = true
    }

    public var fixedLeadingWidth: CGFloat {
        fixedWidth(collapsed: state == .minimisize)
    }

    public func setSidebarAccessory(pane: LoomSplitPane, side: LoomSplitSidebarSide, width: CGFloat, collapsedWidth: CGFloat) {
        guard let entry = entries.first(where: { $0.pane === pane }) else { return }
        if !isFixed(pane) {
            setFixed(pane: pane, fixed: true)
        }
        entry.proportion = LoomSplitProportion(min: width, max: width)
        sidebarAccessory = SidebarAccessory(pane: pane, side: side, collapsedWidth: collapsedWidth)
        needsLayout = true
    }

    private var panePlan: LoomSplitPanes {
        LoomSplitPanes(panes: entries.map { entry in
            guard let pane = entry.pane else { return nil }
            return LoomSplitPaneSize(proportion: entry.proportion, isFixed: isFixed(pane), collapsedWidth: sidebarAccessory.flatMap { $0.pane === pane ? $0.collapsedWidth : nil })
        })
    }

    private func fixedWidth(collapsed: Bool) -> CGFloat { panePlan.fixedWidth(collapsed: collapsed) }

    private func accessoryWidth(collapsed: Bool) -> CGFloat { panePlan.accessoryWidth(collapsed: collapsed) }

    public var fixedPaneCount: Int { panePlan.fixedCount }

    public func setProportion(_ proportion: LoomSplitProportion, state: LoomSplitState) {
        modes.set(proportion, for: state)
    }

    public func updateStartSize(size: CGSize, pane: LoomSplitPane) {
        if let entry = entries.first(where: { $0.pane === pane }) {
            entry.proportion = LoomSplitProportion(min: size.width, max: size.height)
        }
        needsLayout = true
    }

    public func update(_ forceNotice: Bool = false) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.forceNotice = forceNotice
            self.needsLayout = true
        }
    }

    public var layoutTokens: [String: Int] = [:] {
        didSet {
            guard layoutTokens != oldValue else { return }
            planner = LoomSplitPanes.planner(tokens: layoutTokens)
            metrics = planner.evaluate("style", [])
            host.roundTrailing(metrics.dimension("corner"))
            needsLayout = true
        }
    }

    private var planner = LoomSplitPanes.planner()
    private lazy var metrics = planner.evaluate("style", [])
    private var trailingLayoutWidth: CGFloat = 0

    private var mode: (state: LoomSplitState, collapsedByWidth: Bool?) {
        modes.next(width: frame.width - fixedWidth(collapsed: false), state: state, canChange: canChangeState, collapses: mustMinimisize, single: collapseToSingle, planner: planner)
    }

    public var nextLayout: LoomSplitState { mode.state }

    public func needFullsize() { changeSize(minimize: false) }

    public func needMinimisize() { changeSize(minimize: true) }

    private func changeSize(minimize: Bool) {
        mustMinimisize = minimize
        isAutoMinimisize = false
        let next = minimize ? .minimisize : nextLayout
        if !minimize { forceNotice = state == next }
        state = next
        if minimize { forceNotice = true }
        needsLayout = true
    }

    public func applySidebarSide(_ side: LoomSplitSidebarSide, animated: Bool) {
        guard side != sidebarSide else { return }
        updateSidebarLayout(animated: animated) { sidebarSide = side }
    }

    public func updateSidebarLayout(animated: Bool, _ update: () -> Void) {
        let paneViews = sidebarViews
        let positions = paneViews.map { Host.movingPosition($0) ?? Host.position($0) }
        let singlePane = state == .single ? lastLayoutPane?.splitPaneView : nil
        let singlePosition = singlePane.flatMap(Host.movingPosition)
        let singleOrigin = singlePane.flatMap(Host.position)
        let oldLeading = lastLayoutLeading
        update()
        layoutSubtreeIfNeeded()
        guard animated, window?.isVisible == true, !inLiveResize, !Host.reducesMotion else { return }
        for (paneView, previous) in zip(paneViews, positions) {
            if let previous, paneView.superview === view { host.slide(paneView, from: previous, metrics) }
        }
        if let singlePane, state == .single, oldLeading != lastLayoutLeading, let singleOrigin, var previous = Host.position(singlePane) {
            previous.x += oldLeading - lastLayoutLeading + (singlePosition ?? singleOrigin).x - singleOrigin.x
            host.slide(singlePane, from: previous, metrics)
        }
    }

    public func layout() {
        let next = mode
        if let collapsed = next.collapsedByWidth { isAutoMinimisize = collapsed }
        if state != next.state { state = next.state }
        if forceNotice {
            forceNotice = false
            delegate?.splitViewDidNeedSwapToLayout(state: state)
        }

        let accessory = sidebarAccessory?.pane
        let panes = entries.map { $0.pane }
        let insets = panes.map { pane -> Insets in
            guard let inset = pane?.splitPaneInsets else { return Insets() }
            return Insets(top: inset.top, leading: inset.left, bottom: inset.bottom, trailing: inset.right)
        }
        guard let layout = LoomSplitColumns(panePlan, insets: insets, size: frame.size, collapsed: state == .minimisize, resizes: handleActive,
            sidebarOnRight: sidebarOnRightSide, accessoryOnRight: sidebarAccessory?.side.isRight(rightToLeft: rightToLeft) == true, planner: planner) else { return }
        inLayout = true
        lastLayoutPane = nil
        defer { inLayout = false }
        var reserved: CGFloat = 0
        var overlay = false
        for (index, pane) in panes.enumerated() {
            guard let pane, pane !== accessory else { continue }
            let paneView = pane.splitPaneView
            let rect = layout.frames[index]
            if index == panes.count - 1 {
                lastPaneAvailableWidth = layout.available
                let trailing = planner.evaluate("trailing", [.double(lastPaneAvailableWidth), .double(trailingWidth),
                    .double(trailingMinimumLeadingWidth), .bool(trailingOverlayWhenNarrow), .bool(!trailingSuspended && trailingPane != nil),
                    .bool(!trailingSuspended && trailingHiding != nil)])
                overlay = trailing["overlay"]?.isTruthy == true
                trailingLayoutWidth = trailing.dimension("width")
                updateTrailingShown(target: trailing.dimension("target"))
                reserved = trailingShown
                lastTrailingOccupied = layout.occupied
                lastLayoutPane = pane
                lastLayoutLeading = layout.leading
                lastLayoutOverlay = overlay
                lastPaneMaxX = layout.end
                applySlots(pane, reserved: reserved, overlay: overlay, relayout: paneView.frame.size == rect.size)
            } else {
                pane.splitPaneSetSlot(leading: 0, trailing: 0, relayout: paneView.frame.size == rect.size)
            }
            entries[index].rect = rect
        }
        if let accessory, let index = panes.firstIndex(where: { $0 === accessory }) { entries[index].rect = layout.frames[index] }
        layoutBackdrop(overlay: overlay, shown: reserved)
        handleFrame = layout.handle
        let fused = reserved > 0 && trailingOwner == nil && trailingSlot != nil && host.trailingContainer.superview?.isDescendant(of: view) == true
            && trailingOutgoing == nil && replacementTween == nil && !trailingSuspended
        rendersDeferred = fused
        render()
        layoutTrailing(reserved: reserved, overlay: overlay)
        if fused {
            rendersDeferred = false
            render()
        }
    }

    func inHandle(_ point: CGPoint) -> Bool {
        handleActive && handleFrame.contains(point)
    }

    func sidebarResizePoint(_ point: CGPoint) -> CGPoint {
        guard sidebarOnRightSide else { return point }
        return CGPoint(x: bounds.maxX - point.x + fixedLeadingWidth - accessoryWidth(collapsed: state == .minimisize), y: point.y)
    }

    private func handle(_ name: String, _ arguments: [Value]) {
        switch name {
        case "dismiss":
            trailingPane?.splitPaneDismissOverlay()
        case "release":
            handleUp()
        case "drag":
            guard arguments.count >= 6 else { return }
            if arguments[0].isTruthy {
                handleUp()
                return
            }
            let grab = CGPoint(x: arguments[2].asFiniteDouble ?? 0, y: arguments[3].asFiniteDouble ?? 0)
            if arguments[1].isTruthy {
                host.endHandleLiveResize()
                handleDrag.begin(at: CGPoint(x: handleFrame.minX + grab.x, y: handleFrame.minY + grab.y))
            }
            handleDragged(to: handleDrag.point(movedBy: CGPoint(x: arguments[4].asFiniteDouble ?? 0, y: arguments[5].asFiniteDouble ?? 0)))
        default:
            break
        }
    }

    private func handleDragged(to current: CGPoint) {
        guard handleDrag.isDown, delegate?.splitViewIsCanMinimisize() == true else { return }
        showResizeCursor()
        guard handleDrag.accepts(current, threshold: handleFrame.width / 2) else { return }
        host.beginHandleLiveResize(in: view)
        let point = sidebarResizePoint(current)
        delegate?.splitViewShouldResize(at: point)
        let collapse = LoomSplitCollapse(threshold: metrics.dimension("threshold"), side: sidebarSide, rightToLeft: rightToLeft,
                                         accessorySide: sidebarAccessory?.side, expandedAccessoryWidth: accessoryWidth(collapsed: false),
                                         collapsedAccessoryWidth: accessoryWidth(collapsed: true))
        switch collapse.change(at: point.x, state: state) {
        case .minimize: needMinimisize()
        case .restore: needFullsize()
        case nil: break
        }
    }

    private func handleUp() {
        guard handleDrag.end() else { return }
        delegate?.splitViewDidEndResize()
        host.endHandleLiveResize()
        render()
    }

    public func setTrailing(pane: LoomSplitPane?, width: CGFloat, minimumLeadingWidth: CGFloat, animated: Bool = false, overlayWhenNarrow: Bool = false, replacementIsPop: Bool = false, owner: LoomSplitTrailingOwner? = nil) {
        let request: LoomSplitTrailingPanes.Request = pane == nil ? .close : pane === trailingPane ? .current : pane === trailingHiding ? .hiding : .other
        let panes = LoomSplitTrailingPanes(hasCurrent: trailingPane != nil, hasHiding: trailingHiding != nil, hasOutgoing: trailingOutgoing != nil,
                                           isShown: trailingTarget != 0 || trailingShown != 0, isSuspended: trailingSuspended)
        switch panes.step(request, isCovered: { trailingOwner?.splitOwnerIsCovered == true && host.trailingContainer.superview != nil && trailingSlot == nil }) {
        case .ignore:
            return
        case .queue:
            trailingQueued = TrailingRequest(pane: pane, width: width, minimumLeadingWidth: minimumLeadingWidth, animated: animated, overlayWhenNarrow: overlayWhenNarrow, replacementIsPop: replacementIsPop, owner: owner)
            return
        case let .suspend(notifies):
            if notifies {
                trailingPane?.splitPaneWillDisappear(animated)
                trailingPane?.splitPaneDidDisappear(animated)
            }
            trailingSuspended = true
            showTween = nil
            trailingShown = 0
            trailingTarget = 0
            needsLayout = true
            return
        case .change:
            break
        }
        if trailingSuspended, let current = trailingPane, current !== pane {
            if inTrailing(current) {
                current.splitPaneView.removeFromSuperview()
                removeEmptyTrailingContainer()
            }
            trailingPane = nil
        }
        trailingSuspended = false
        if pane != nil, trailingOwner !== owner {
            _ = trailingOwner?.splitTrailingHost(reservedWidth: nil)
            trailingOwner = owner
        }
        let change = LoomSplitTrailingChange(request, panes: panes, isDocked: { trailingPane.map(inTrailing) == true }, slides: {
            guard animated, window != nil, !inLiveResize, !Host.reducesMotion, let current = trailingPane else { return false }
            return inTrailing(current) && !current.splitPaneView.visibleRect.isEmpty
        })
        if let current = trailingPane {
            switch change.leaving {
            case .stay:
                break
            case .replace:
                trailingOutgoing = current
                trailingReplacementIsPop = replacementIsPop
                trailingReplacementProgress = 0
                current.splitPaneWillDisappear(true)
            case .hide:
                if let hiding = trailingHiding, hiding !== current {
                    removeTrailing(hiding)
                }
                trailingHiding = current
                current.splitPaneWillDisappear(true)
            case .remove:
                removeTrailing(current)
            }
        }
        if change.returnsHiding, let pane {
            trailingHiding = nil
            pane.splitPaneWillAppear(true)
            pane.splitPaneDidAppear(true)
        } else if change.removesHiding, let hiding = trailingHiding {
            removeTrailing(hiding)
        }
        trailingPane = pane
        if change.resumes, let pane {
            trailingShown = width
            trailingTarget = width
            if inTrailing(pane) {
                pane.splitPaneWillAppear(false)
                pane.splitPaneDidAppear(false)
            }
        }
        if pane != nil {
            trailingWidth = width
            trailingMinimumLeadingWidth = minimumLeadingWidth
            trailingOverlayWhenNarrow = overlayWhenNarrow
        }
        trailingAnimatesChange = animated && !change.resumes && window != nil && !inLiveResize
        needsLayout = true
    }

    public func additionalWidthForTrailing(width: CGFloat, minimumLeadingWidth: CGFloat) -> CGFloat {
        Swift.max(0, width + minimumLeadingWidth - lastPaneAvailableWidth)
    }

    public func canShowTrailing(width: CGFloat, minimumLeadingWidth: CGFloat) -> Bool {
        lastPaneAvailableWidth - width >= minimumLeadingWidth
    }

    private var now: TimeInterval { clockNow?() ?? LoomHostClock.now }

    var isAnimating: Bool { showTween != nil || replacementTween != nil }
    var tickerRegistered = false

    private func runClock() {
        LoomSplitTicker.shared.add(self)
    }

    func stepAnimations() {
        let time = now
        if let tween = showTween {
            tween.step(time)
        }
        if let tween = replacementTween {
            tween.step(time)
        }
        if !isAnimating {
            LoomSplitTicker.shared.finished(self)
        }
    }

    private func updateTrailingShown(target: CGFloat) {
        let animate = trailingAnimatesChange && !inLiveResize
        trailingAnimatesChange = false
        guard target != trailingTarget else { return }
        trailingTarget = target
        if animate, animationsVisible {
            showTween = LoomSplitTween(duration: metrics.dimension("slide"), from: trailingShown, to: target, curve: LoomSplitBezier(metrics, "slideCurve"), start: now, update: { [weak self] value in
                guard let self else { return }
                self.trailingShown = value
                self.applyTrailingShown()
            }, completion: { [weak self] in
                guard let self else { return }
                self.showTween = nil
                self.needsLayout = true
            })
            runClock()
        } else {
            showTween = nil
            trailingShown = target
        }
    }

    private func applyTrailingShown() {
        guard !inLayout else { return }
        guard !needsLayout, let pane = lastLayoutPane else {
            needsLayout = true
            return
        }
        let reserved = trailingShown
        let overlay = lastLayoutOverlay
        applySlots(pane, reserved: reserved, overlay: overlay, relayout: true)
        layoutBackdrop(overlay: overlay, shown: reserved)
        render()
        layoutTrailing(reserved: reserved, overlay: overlay)
    }

    private func applySlots(_ pane: LoomSplitPane, reserved: CGFloat, overlay: Bool, relayout: Bool) {
        let slots = planner.evaluate("slots", [.double(lastLayoutLeading), .double(lastTrailingOccupied),
            .double(reserved), .bool(overlay), .bool(rightToLeft)])
        if !trailingSuspended {
            _ = trailingOwner?.splitTrailingHost(reservedWidth: slots["host"]?.asFiniteDouble.map { CGFloat($0) })
        }
        pane.splitPaneSetSlot(leading: slots.dimension("leading"), trailing: slots.dimension("trailing"), relayout: relayout)
    }

    private func layoutBackdrop(overlay: Bool, shown: CGFloat) {
        guard overlay, shown > 0 else {
            backdropFrame = nil
            return
        }
        let layout = planner.evaluate("backdrop", [.bool(rightToLeft), .double(lastLayoutLeading), .double(lastPaneMaxX),
            .double(bounds.width), .double(bounds.height), .double(shown), .double(trailingLayoutWidth)])
        backdropFrame = layout.frame("rect")
        backdropOpacity = layout.dimension("opacity")
    }

    func dockTrailing(_ rect: CGRect?) {
        guard trailingSlot != rect else { return }
        trailingSlot = rect
        render()
    }

    private func layoutTrailing(reserved: CGFloat, overlay: Bool) {
        guard !trailingSuspended, let pane = trailingPane ?? trailingHiding else { return }
        guard reserved > 0 else {
            replacementTween = nil
            if let outgoing = trailingOutgoing {
                removeTrailing(outgoing)
            }
            removeTrailing(pane)
            finishTrailingReplacement()
            return
        }
        pane.splitPaneSetOverlayMode(overlay)
        let insets = pane.splitPaneInsets
        let navigation: LoomView?
        if !overlay, let owner = trailingOwner, let navigationHost = owner.splitTrailingHost(reservedWidth: reserved + lastTrailingOccupied) {
            navigation = navigationHost
        } else {
            _ = trailingOwner?.splitTrailingHost(reservedWidth: nil)
            navigation = nil
        }
        let hostBounds = navigation?.bounds ?? bounds
        let rect = planner.evaluate("trailingFrame", [.double(lastLayoutLeading), .double(lastPaneMaxX), .double(lastTrailingOccupied),
            .double(reserved), .double(trailingLayoutWidth), .bool(rightToLeft), .bool(navigation == nil), .double(hostBounds.width),
            .double(hostBounds.height), .double(Double(trailingOwner?.splitOwnerNavigationMinY ?? 0)), .double(insets.left), .double(insets.top),
            .double(insets.right), .double(insets.bottom)]).frame("rect")
        if mountTrailing(pane, in: navigation, frame: rect) {
            if animationsVisible {
                replacementTween = LoomSplitTween(duration: metrics.dimension("replace"), from: 0, to: 1, curve: LoomSplitBezier(metrics, "replaceCurve"), start: now, update: { [weak self] progress in
                    guard let self else { return }
                    self.trailingReplacementProgress = progress
                    self.layoutTrailingReplacement()
                }, completion: { [weak self] in
                    self?.finishTrailingReplacement()
                })
                runClock()
            } else {
                finishTrailingReplacement()
            }
        }
    }

    func layoutTrailingReplacement() {
        guard let pane = trailingPane ?? trailingHiding else { return }
        let container = host.trailingContainer
        let bounds = container.bounds
        let width = rightToLeft ? -container.bounds.width : container.bounds.width
        let positions = planner.evaluate("replacement", [.double(trailingReplacementProgress), .double(width),
            .bool(trailingReplacementIsPop), .bool(trailingOutgoing != nil)])
        if inTrailing(pane) {
            place(pane.splitPaneView, bounds.offsetBy(dx: positions.dimension("incoming"), dy: 0))
        }
        if let outgoing = trailingOutgoing, inTrailing(outgoing) {
            place(outgoing.splitPaneView, bounds.offsetBy(dx: positions.dimension("outgoing"), dy: 0))
        }
    }

    private func finishTrailingReplacement() {
        replacementTween = nil
        trailingReplacementProgress = 1
        if let outgoing = trailingOutgoing {
            removeTrailing(outgoing)
        }
        layoutTrailingReplacement()
        if let request = trailingQueued {
            trailingQueued = nil
            setTrailing(pane: request.pane, width: request.width, minimumLeadingWidth: request.minimumLeadingWidth, animated: request.animated, overlayWhenNarrow: request.overlayWhenNarrow, replacementIsPop: request.replacementIsPop, owner: request.owner)
        }
    }

    private func removeTrailing(_ pane: LoomSplitPane) {
        let wasHiding = trailingHiding === pane
        let wasOutgoing = trailingOutgoing === pane
        if wasOutgoing { trailingOutgoing = nil }
        if wasHiding { trailingHiding = nil }
        guard inTrailing(pane) else { return }
        if !wasHiding && !wasOutgoing {
            pane.splitPaneWillDisappear(false)
        }
        pane.splitPaneView.removeFromSuperview()
        pane.splitPaneDidDisappear(wasHiding || wasOutgoing)
        removeEmptyTrailingContainer()
    }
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

    func slot(_ name: String) -> LoomNativeControl? {
        if name == "trailing" { return LoomSplitSlot(host.trailingContainer) }
        guard let entry = mounted.first(where: { $0.slot == name }), let pane = entry.pane else { return nil }
        return pane.splitPaneSlot
    }

    func placeSlots() {
        for entry in mounted {
            guard let pane = entry.pane, pane.splitPaneIsLoaded else { continue }
            let paneView = pane.splitPaneView
            if paneView.superview === view { place(paneView, entry.rect) }
        }
        if let trailingSlot, host.trailingContainer.superview?.isDescendant(of: view) == true { place(host.trailingContainer, trailingSlot) }
    }

    func inTrailing(_ pane: LoomSplitPane) -> Bool {
        guard pane.splitPaneIsLoaded else { return false }
        return pane.splitPaneView.superview === host.trailingContainer
    }

    var sidebarViews: [LoomPlatformView] {
        entries.dropLast().compactMap { entry -> LoomPlatformView? in
            guard let pane = entry.pane, pane.splitPaneIsLoaded else { return nil }
            return pane.splitPaneView
        }
    }

    var resizeCursor: LoomSplitCursor {
        let point = sidebarResizePoint(CGPoint(x: handleFrame.midX, y: handleFrame.midY))
        return delegate?.splitResizeCursor(at: point) ?? ((state == .minimisize) == sidebarOnRightSide ? Host.leftCursor : Host.rightCursor)
    }

    func mountTrailing(_ pane: LoomSplitPane, in navigation: LoomView?, frame rect: CGRect) -> Bool {
        let container = host.trailingContainer
        container.autoresizingMask = navigation == nil ? [] : rightToLeft ? [.maxXMargin, .height] : [.minXMargin, .height]
        if let navigation {
            dockTrailing(nil)
            place(container, rect)
            if container.superview !== navigation {
                container.removeFromSuperview()
                navigation.addSubview(container)
            }
        } else {
            dockTrailing(rect)
        }
        if !pane.splitPaneIsLoaded {
            pane.splitPanePrepare(frame: rect)
        }
        let paneView = pane.splitPaneView
        if paneView.superview !== container {
            paneView.frame = container.bounds
            pane.splitPaneWillAppear(false)
            container.addSubview(paneView)
            pane.splitPaneDidAppear(false)
        }
        layoutTrailingReplacement()
        guard let outgoing = trailingOutgoing, replacementTween == nil else { return false }
        container.addSubview(trailingReplacementIsPop ? outgoing.splitPaneView : paneView, positioned: .above, relativeTo: nil)
        Host.layout(paneView)
        return true
    }

    func place(_ paneView: LoomPlatformView, _ rect: CGRect) {
        let current = paneView.frame
        if current.size == rect.size {
            if current.origin != rect.origin {
                paneView.setFrameOrigin(rect.origin)
            }
        } else {
            paneView.frame = rect
        }
    }

    func removeEmptyTrailingContainer() {
        guard host.trailingContainer.subviews.isEmpty else { return }
        if trailingSlot != nil {
            dockTrailing(nil)
        } else {
            host.trailingContainer.removeFromSuperview()
        }
    }

    final class Host {
        let trailingContainer = LoomPlatformView(frame: .zero)
        var explicitRightToLeft: Bool?
        var endResize: (() -> Void)?

        func endHandleLiveResize() {
            let end = endResize
            endResize = nil
            end?()
        }

        static func layout(_ view: LoomPlatformView) { view.layoutSubtreeIfNeeded() }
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

    func configureHost(corner: CGFloat) {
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
        guard inHandle(point), delegate?.splitViewIsCanMinimisize() == true else { return nil }
        return resizeCursor
    }

    public var userInterfaceLayoutDirection: LoomSplitDirection {
        get { rightToLeft ? .rightToLeft : .leftToRight }
        set {
            host.explicitRightToLeft = newValue == .rightToLeft
            needsLayout = true
        }
    }

    var animationsVisible: Bool {
        if clockNow != nil { return true }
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
