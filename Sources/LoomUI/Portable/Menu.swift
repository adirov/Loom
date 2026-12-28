import CLoomBridge
#if !LOOM_PORTABLE
import class LoomCoreAnimationCA.LoomMenuWindow
#endif
import Foundation
import LoomCore
import LoomGeometry
@_exported import struct LoomCore.LoomMenuEntry
@_exported import struct LoomCore.LoomMenuMotion
@_exported import enum LoomCore.LoomMenuNavigation

public enum LoomMenuLayout {
    public static let minWidth: CGFloat = LoomMenuSubtree.minWidth
    public static let clickMaxHeight: CGFloat = LoomMenuSubtree.clickMaxHeight
    public static let hoverMaxHeight: CGFloat = LoomMenuSubtree.hoverMaxHeight

    public static func naturalSize(_ view: LoomView, maxWidth: CGFloat = .infinity) -> CGSize {
        view.updateNow()
        return view.measurePage(in: CGSize(width: maxWidth, height: CGFloat.infinity))
    }

    public static func measure(_ view: LoomView, maxHeight: CGFloat, screenHeight: CGFloat, screenWidth: CGFloat = .infinity, entries: [LoomMenuEntry] = []) -> CGSize {
        let free = naturalSize(view), limit = LoomMenuSizing.widthLimit(screenWidth: screenWidth, minWidth: minWidth) ?? .infinity
        let natural = free.width > limit ? naturalSize(view, maxWidth: limit) : free
        let sizing = LoomMenuSizing(natural: natural, minWidth: minWidth, maxHeight: maxHeight, screenHeight: screenHeight, screenWidth: screenWidth, entries: entries)
        if let scrolls = view.runtime.value(of: "scrolls"), scrolls.isTruthy != sizing.scrolls {
            view.runtime.set("scrolls", .bool(sizing.scrolls))
        }
        let size = sizing.size
        view.frame = CGRect(origin: .zero, size: size)
        view.updateNow()
        return size
    }
}

public final class LoomMenuPresenter {
    public enum AppearMode {
        case click, hover
        public var maxHeight: CGFloat { self == .click ? LoomMenuLayout.clickMaxHeight : LoomMenuLayout.hoverMaxHeight }
    }

    public struct Style {
        public var backdrop: LoomMenuPanel.Backdrop
        public var dark, rim, consumeOutsideClick, keyboardSubmenus: Bool
        public var fill: LoomColor, cornerRadius: CGFloat
        public init(backdrop: LoomMenuPanel.Backdrop, dark: Bool, fill: LoomColor, cornerRadius: CGFloat = LoomMenuPanel.cornerRadius, rim: Bool = true, consumeOutsideClick: Bool = false, keyboardSubmenus: Bool = false) {
            (self.backdrop, self.dark, self.fill, self.cornerRadius) = (backdrop, dark, fill, cornerRadius)
            (self.rim, self.consumeOutsideClick, self.keyboardSubmenus) = (rim, consumeOutsideClick, keyboardSubmenus)
        }
    }

    final class Level {
        var entries: [LoomMenuEntry]
        let window: LoomMenuWindow, surface: LoomMenuSurface, content: LoomView
        var parentRow: Int?, source: AnyObject?
        var loading: LoomMenuSubtree.SubmenuLoad?
        var selected: Int?, hovered: Int?, hoverArmed: Int?
        var submenuTimer: Timer?, hoverTimer: Timer?
        var way = LoomMenuWay()

        init(entries: [LoomMenuEntry], window: LoomMenuWindow, surface: LoomMenuSurface, content: LoomView, parentRow: Int?) {
            (self.entries, self.window, self.surface, self.content, self.parentRow) = (entries, window, surface, content, parentRow)
        }

        var frame: CGRect {
            get { window.convertToScreen(surface.frame) }
            set { surface.frame = window.convertFromScreen(newValue) }
        }

        func contains(_ screenPoint: CGPoint) -> Bool { surface.contains(screenPoint) }
    }

    public struct TopPanel {
        public let view: LoomHost
        public var size: CGSize, extra: CGFloat
        public var alignsToOuterFrame = false
        public var appear: ((CGPoint) -> Void)?, shown: ((CGFloat) -> Void)?

        public init(view: LoomHost, size: CGSize? = nil, extra: CGFloat = 0, appear: ((CGPoint) -> Void)? = nil, shown: ((CGFloat) -> Void)? = nil) {
            (self.view, self.size, self.extra, self.appear, self.shown) = (view, size ?? view.frame.size, extra, appear, shown)
        }
    }

    public static let topPanelOverlap = LoomMenuPlacement.topPanelOverlap, topPanelDrop = LoomMenuPlacement.topPanelDrop
    public static let submenuDelay: Double = LoomMenuSubtree.openDelay, submenuCancelDelay: Double = LoomMenuSubtree.closeDelay
    public static let searchReset: Double = LoomMenuKeyboard.searchReset, hoverDelay: Double = LoomMenuSubtree.hoverDelay

    public private(set) var style: Style
    public let appearMode: AppearMode
    public var name: String?, maxHeight: CGFloat
    public var betterInside = false, bottomAnchor = false, staysAtTrigger = false
    public var anchorRect: CGRect?
    public var blocksParentInput = false, usesWindowKeyboardRouting = false
    public var onPick: (([Int]) -> Void)?
    public var onHover: (([Int], LoomMenuEntry) -> Void)?
    public var onClose: (() -> Void)?, onShow: (() -> Void)?
    public var onLevel: ((LoomView, AnyObject?) -> Void)?, onLoadMore: ((AnyObject?) -> Void)?
    public var onEvent: ((String, [Value]) -> Bool)?
    public var shouldPick: (([Int], LoomMenuEntry) -> Bool)?
    public var rootSource: AnyObject?, firstRow: Int?
    public var announceAccessibility: ((LoomView) -> Void)?
    public weak var morphOwner: LoomHost?
    public var topPanel: TopPanel?
    public var topPanelWindow: LoomMenuWindow? { topPanelShown ? host : nil }
    public weak var sidePanelWindow: LoomHostWindow?

    private let entries: [LoomMenuEntry]
    private let makeContent: (Value) -> LoomView
    private(set) var levels: [Level] = []
    private var host: LoomMenuWindow?
    private var topPanelShown = false
    private weak var parentWindow: LoomHostWindow?
    private weak var parentView: LoomHost?
    private var monitor: LoomEventMonitor?, openingPress: LoomOpeningPress?
    private var tick: Timer?
    private var interacted = false, keyboardRevision = 0
    private var keyboard: LoomMenuKeyboard
    private var queryTimer: Timer?, entriesRevision = 0, hoverCloseTimer: Timer?
    public private(set) var isClosed = false
    public private(set) var pickedRow: (entry: LoomMenuEntry, content: LoomView, rect: CGRect)?

    private static var shown = ModalStack<LoomMenuPresenter>()

    public init(entries: [LoomMenuEntry], style: Style, appearMode: AppearMode = .click, maxHeight: CGFloat? = nil, makeContent: @escaping (Value) -> LoomView) {
        (self.entries, self.style, keyboard) = (LoomMenuEntry.purify(entries), style, LoomMenuKeyboard(submenus: style.keyboardSubmenus))
        (self.appearMode, self.maxHeight, self.makeContent) = (appearMode, maxHeight ?? appearMode.maxHeight, makeContent)
    }

    deinit { teardown() }

    public static var isShown: Bool { isShown(excluding: []) }

    package static var front: AnyObject? { shown.last { $0.active != nil }?.active }

    public static func isShown(excluding names: [String]) -> Bool {
        LoomMenuVisibilityPolicy.isShown(shown.presented, excluding: names) { ($0.isClosed, $0.name) }
    }

    public static func closeAll() {
        for presenter in shown.presented { presenter.close() }
    }

    #if DEBUG
    public var liveDocument: AnyObject?

    public func reloadDocument(_ document: Document, context: LoomUIContext) {
        for (index, level) in levels.enumerated() {
            level.content.reload(context: context, document: document)
            guard let screen = level.window.menuScreen ?? parentWindow?.menuScreen else { continue }
            let size = LoomMenuLayout.measure(level.content, maxHeight: maxHeight, screenHeight: screen.menuHeight, screenWidth: screen.menuWidth, entries: level.entries)
            let frame = LoomMenuPlacement.resizedFrame(level.frame, content: size)
            level.frame = adjust(frame, parent: index == 0 ? nil : levels[index - 1])
            level.content.postLayoutChange()
        }
        if let topPanel, let frame = levels.first?.frame {
            layoutTopPanel(topPanel, menu: frame)
        }
        fitHost()
    }
    #endif

    public var menuFrame: CGRect? { levels.first?.frame }

    public var windows: [LoomMenuWindow] { host.map { [$0] } ?? [] }

    private static var keepOpen = LoomMenuKeepOpenToken<LoomMenuPresenter>()

    public static func keepOpenOnNextMouseUp(for view: LoomHost? = nil) {
        keepOpen.arm(from: shown.presented) { presenter in
            guard let view else { return true }
            return presenter.topPanel.map { view.isInside($0.view) } ?? false
        }
    }

    private func consumeKeepOpen() -> Bool { LoomMenuPresenter.keepOpen.consume(for: self) }
    public static func topPanelFrame(menu rect: CGRect, size: CGSize, extra: CGFloat, alignsToOuterFrame: Bool = false) -> CGRect {
        LoomMenuPlacement.topPanelFrame(menu: rect, size: size, extra: extra, alignsToOuterFrame: alignsToOuterFrame)
    }

    public func show(event: LoomInputEvent, from view: LoomHost) {
        LoomView.releaseActivePointerLock()
        let plan = loomRustControls ? loom_menu_opening(entries.count, event.eventKind.rawValue, loom_menu_numbered(event.eventKind.rawValue) && event.eventNumber != 0, appearMode == .hover, staysAtTrigger, LoomMenuPanel.motion?.show != nil) : nil
        guard plan?.show ?? !entries.isEmpty, let window = event.eventWindow ?? view.owningWindow, let screen = window.menuScreen ?? .main else { return }
        LoomMenuWindow.finishDismissals(over: window)
        if plan?.press ?? (appearMode == .click), let press = LoomOpeningPress.current(in: window, event: event) {
            openingPress = press
            press.onRelease = { [weak self, weak window] point, dragged in
                self?.releaseOpeningPress(at: window.map { $0.menuPoint($0.convertPoint(fromScreen: point)) } ?? point, dragged: dragged)
            }
            press.protect()
        }
        LoomMenuPresenter.shown.push(self)
        parentWindow = window
        parentView = view
        if let morphOwner { LoomModalMorphContext.registerOwner(morphOwner) }
        let level = makeLevel(entries, screen: screen, parentRow: nil, source: rootSource)
        let size = level.surface.frame.size, trigger = window.menuPoint(event.locationInWindow)
        let cursor: CGPoint
        if let plan { cursor = plan.pointer ? LoomMenuScreen.pointer : trigger }
        else {
            switch event.eventKind {
            case .primaryDown, .primaryUp, .secondaryDown, .secondaryUp, .otherDown, .otherUp: cursor = event.eventNumber == 0 ? trigger : LoomMenuScreen.pointer
            default: cursor = trigger
            }
        }
        let buttonFrame = (plan?.button ?? (appearMode == .hover)) ? view.screenFrame : nil
        let proposed = LoomMenuPlacement.rootFrame(trigger: trigger, button: buttonFrame, size: size,
                                                   bottomAnchor: bottomAnchor, rtl: LoomView.interfaceRightToLeft)
        let rect = (plan?.keep ?? staysAtTrigger) ? keepInside(proposed) : adjust(proposed, parent: nil)
        levels.append(level); level.frame = rect; fitHost()
        level.window.show(asMain: level.surface.panel.backdrop == .glass)
        let anchor = LoomMenuPlacement.anchor(rect: rect, cursor: cursor, button: anchorRect ?? buttonFrame)
        if plan?.animate ?? (appearMode == .click || LoomMenuPanel.motion?.show != nil) { level.surface.panel.animateShow(anchor: anchor) }
        else { level.surface.fadeIn() }
        if let announceAccessibility { announceAccessibility(level.content) }
        else { level.content.postLayoutChange() }
        if let topPanel { presentTopPanel(topPanel, menu: rect, over: level, cursor: cursor) }
        if let firstRow { select(level, firstRow, animated: false) }
        install()
        onShow?()
    }

    private func presentTopPanel(_ panel: TopPanel, menu rect: CGRect, over level: Level, cursor: CGPoint) {
        let frame = placedTopPanelFrame(menu: rect, panel: panel), window = level.window
        window.addTopPanel(panel.view, frame: frame, inset: panel.extra, below: level.surface); topPanelShown = true; fitHost()
        panel.shown?(level.surface.panel.bounds.height)
        if let appear = panel.appear { appear(panel.view.point(fromScreen: cursor)) } else { window.showTopPanel(menu: rect, frame: frame, cursor: cursor) }
    }

    private func layoutTopPanel(_ panel: TopPanel, menu: CGRect) {
        if topPanelShown { host?.moveTopPanel(to: placedTopPanelFrame(menu: menu, panel: panel)) }
    }
    private func fitHost() { host?.fit() }
    private func makeHost() -> LoomMenuWindow { let w = LoomMenuWindow(over: parentWindow, dark: style.dark); host = w; return w }

    private func makeLevel(_ entries: [LoomMenuEntry], screen: LoomMenuScreen, parentRow: Int?, source: AnyObject?) -> Level {
        let content = makeContent(.list(entries.map { $0.data }))
        content.backgroundToken = "clear"
        content.preservesPointerFocus = { _ in true }
        let size = LoomMenuLayout.measure(content, maxHeight: maxHeight, screenHeight: screen.menuHeight, screenWidth: screen.menuWidth, entries: entries)
        let surface = LoomMenuSurface(content: content, style: (style.backdrop, style.dark, style.fill, style.cornerRadius, style.rim), size: size, scale: screen.scale)
        let panel = surface.panel
        let window = host ?? makeHost()
        window.add(surface)
        let level = Level(entries: entries, window: window, surface: surface, content: content, parentRow: parentRow)
        level.source = source
        panel.moved = { [weak self, weak level] event in
            guard let self, let level, self.levels.last(where: { $0.contains(LoomMenuScreen.pointer) }) === level else { return }
            level.content.mouseMoved(with: event)
            self.pointerMoved(in: level)
        }
        panel.exited = { [weak self, weak level] event in
            guard let self, let level else { return }
            level.content.mouseExited(with: event)
            self.pointerExited(level)
        }
        content.onEmit = { [weak self, weak level] name, args in
            guard let self, let level else { return }
            if name == "menuLoadMore" { self.onLoadMore?(level.source); return }
            if name != "menuPick", name != "menuOpen" { if self.onEvent?(name, args) == true { self.closeAll() }; return }
            if let index = args.first?.asInt { self.activate(level, row: index, byMouse: name == "menuPick") }
        }
        onLevel?(content, source)
        return level
    }

    #if LOOM_PORTABLE
    public func wear(_ style: Style) {
        self.style = style
        for level in levels { level.surface.panel.wear(dark: style.dark, fill: style.fill, scale: level.window.backingScaleFactor) }
    }
    #endif

    public func update(source: AnyObject, entries: [LoomMenuEntry]) {
        guard !isClosed else { return }
        let entries = LoomMenuEntry.purify(entries)
        for (index, level) in levels.enumerated() where level.source === source {
            let plan = LoomMenuSubtree.update(entries: entries, previous: level.entries, index: index,
                childRow: levels.dropFirst(index + 1).first?.parentRow, selected: level.selected, hovered: level.hovered)
            if let start = plan.dismissFrom {
                dismiss(from: start)
                if start == index { return }
            }
            entriesRevision &+= 1
            for affected in levels.dropFirst(index) where affected.hoverTimer != nil { arm(affected, nil) }
            level.entries = entries
            if index + 1 < levels.count { levels[index + 1].parentRow = plan.child }
            select(level, plan.clearSelection || level.selected == nil ? nil : plan.selected, reveals: false)
            if plan.clearHover { hover(level, nil) }
            level.content.runtime.set("items", .list(entries.map { $0.data }))
            resize(level, at: index)
            if let row = plan.gainedSelected, level.selected == row {
                presentSubmenu(from: level, row: row)
            } else if let row = plan.gainedHovered, level.submenuTimer == nil {
                scheduleSubmenu(in: level, row: row)
            }
        }
    }

    @discardableResult
    public func updateSubmenu(source: AnyObject, entries: [LoomMenuEntry]) -> Bool {
        guard !isClosed else { return false }
        let entries = LoomMenuEntry.purify(entries); guard !entries.isEmpty else { return false }
        var found = false
        for level in levels where LoomMenuSubtree.replaceSubmenu(&level.entries, source: source, with: entries) { found = true }
        return found
    }

    private func resize(_ level: Level, at index: Int) {
        guard let screen = level.window.menuScreen ?? parentWindow?.menuScreen else { return }
        let size = LoomMenuLayout.measure(level.content, maxHeight: maxHeight, screenHeight: screen.menuHeight, screenWidth: screen.menuWidth, entries: level.entries)
        let old = level.frame
        var frame = LoomMenuPlacement.resizedFrame(old, content: size)
        frame = index == 0 ? keepInside(frame) : adjust(frame, parent: levels[index - 1])
        guard frame != old else { return }
        level.frame = frame
        if index == 0, let topPanel, topPanelShown { layoutTopPanel(topPanel, menu: frame) }
        fitHost()
        if index == 0 { topPanel?.shown?(level.surface.panel.bounds.height) }
    }

    private var visibleBounds: CGRect? {
        guard let owner = parentWindow, let screen = owner.menuScreen else { return nil }
        return LoomMenuVisibilityPolicy.visibleBounds(betterInside: betterInside, isFullScreen: owner.fillsScreen,
                                                      ownerFrame: owner.menuFrame, screenVisibleFrame: screen.visibleFrame)
    }

    private func keepInside(_ rect: CGRect) -> CGRect {
        if loomRustControls { return adjust(rect, parent: nil, keep: true) }
        guard let visible = visibleBounds else { return rect }
        let shade = staysAtTrigger ? LoomMenuPlacement.margin - LoomMenuPlacement.inset : 0
        return LoomMenuPlacement.constrained(rect, to: visible.insetBy(dx: shade, dy: shade), topPanel: false)
    }

    private func placedTopPanelFrame(menu rect: CGRect, panel: TopPanel) -> CGRect {
        let frame = LoomMenuPresenter.topPanelFrame(menu: rect, size: panel.size, extra: panel.extra, alignsToOuterFrame: panel.alignsToOuterFrame)
        guard let visible = visibleBounds else { return frame }
        return LoomMenuPlacement.constrained(frame, to: visible, topPanel: true)
    }

    private func install() {
        guard monitor == nil else { return }
        monitor = LoomMenuMonitor(over: parentWindow, crossings: blocksParentInput, owns: { [weak self] window in
            self?.windows.contains { $0 === window } == true
        }, handle: { [weak self] event in
            guard let self, !self.isClosed else { return event }
            return self.handle(event)
        }, closeAll: { [weak self] in self?.closeAll() }, close: { [weak self] in self?.close() })
        let tick = Timer(timeInterval: 0.05, repeats: true) { [weak self] _ in
            guard let self else { return }
            if self.parentView?.owningWindow == nil { self.close() }
        }
        RunLoop.main.add(tick, forMode: .common)
        self.tick = tick
    }

    func handle(_ event: LoomInputEvent) -> LoomInputEvent? {
        if openingPress?.consume(event) == true { return nil }
        let routedEvent = host.map { $0.route(event) } ?? event
        let eventWindow = routedEvent?.eventWindow
        let inMenu = routedEvent.map { host?.takes($0) == true } == true
        let isSidePanel = sidePanelWindow != nil && eventWindow === sidePanelWindow
        let isParentEvent = !inMenu && parentWindow != nil && eventWindow === parentWindow
        let expandedWindow = topPanelWindow != nil ? topPanel?.view.owningWindow : nil
        let hasExpandedTopPanel = expandedWindow != nil && expandedWindow !== topPanelWindow
        let kind = LoomMenuEventPolicy.EventKind(routedEvent ?? event)
        let context = LoomMenuEventPolicy.Context(
            appearMode: appearMode == .click ? .click : .hover,
            consumeOutsideClick: style.consumeOutsideClick,
            blocksParentInput: blocksParentInput,
            usesWindowKeyboardRouting: usesWindowKeyboardRouting,
            inMenu: inMenu,
            isSidePanel: isSidePanel,
            isParentEvent: isParentEvent,
            hasRoutedEvent: routedEvent != nil,
            hasExpandedTopPanel: hasExpandedTopPanel,
            inExpandedTopPanel: hasExpandedTopPanel && eventWindow === expandedWindow,
            isTopPanel: kind == .leftMouseUp && routedEvent.map { host?.isTopPanel($0, view: topPanel?.view) == true } == true
        )
        switch LoomMenuEventPolicy.route(kind, context: context, interacted: &interacted, consumeKeepOpen: consumeKeepOpen) {
        case .passThrough: return routedEvent
        case .swallow: return nil
        case let .handleKeyDown(swallowIfUnhandled): return handleKeyDown(event) || swallowIfUnhandled ? nil : event
        case .consumeOutsideDrag:
            LoomMenuMonitor.followPress(event) {
                let d = LoomMenuEventPolicy.outsideClickMonitor(sameButton: $0, isDrag: $1, isUp: $2); return (d.swallows, d.removesMonitor)
            }
            closeAll(); return nil
        case let .closeAll(swallow): closeAll(); return swallow ? nil : routedEvent
        case .closeAllAsync: DispatchQueue.main.async { [weak self] in self?.closeAll() }; return routedEvent
        case let .closeUnanimated(swallow): close(animated: false); return swallow ? nil : routedEvent
        case let .checkHover(swallow): checkHover(); return swallow ? nil : routedEvent
        }
    }

    private var active: Level? { levels.last }

    private func releaseOpeningPress(at point: CGPoint, dragged: Bool) {
        openingPress = nil
        guard !isClosed else { return }
        interacted = true
        guard let (level, row) = LoomMenuPointer.openingPressTarget(dragged: dragged, levels: levels, contains: {
            $0.content.bounds.contains($0.content.point(fromScreen: point))
        }, row: { self.row(in: $0, at: point) }) else { return }
        activate(level, row: row, byMouse: true)
    }

    @discardableResult
    public func handleKeyDown(_ event: LoomInputEvent) -> Bool {
        guard let level = active else { return false }
        if style.keyboardSubmenus {
            keyboardRevision &+= 1
            for open in levels {
                open.submenuTimer?.invalidate()
                arm(open, nil)
            }
        }
        switch keyboard.press(LoomMenuKeyPress(event), entries: level.entries, selected: level.selected, hovered: level.hovered,
                              parentRow: levels.count > 1 ? level.parentRow : nil, rtl: LoomView.interfaceRightToLeft) {
        case .pass: return false
        case .consume: break
        case .close: closeAll()
        case let .back(row):
            dismiss(from: levels.count - 1)
            if let parent = active, parent.entries.indices.contains(row) { select(parent, row) }
        case let .activate(row): select(level, row); activate(level, row: row, byMouse: false)
        case let .shortcut(key): invokeKeyEquivalent(key)
        case let .search(row):
            queryTimer?.invalidate()
            queryTimer = Timer.scheduledTimer(withTimeInterval: loomRustControls ? loom_menu_delay(4) : LoomMenuPresenter.searchReset, repeats: false) { [weak self] _ in self?.keyboard.endSearch() }
            if let row { select(level, row) }
        case let .select(row): select(level, row)
        }
        return true
    }

    public func invokeKeyEquivalent(_ key: String) {
        guard let level = active, let row = LoomMenuNavigation.keyEquivalent(level.entries, key: key) else { return }
        let revision = entriesRevision
        select(level, row)
        DispatchQueue.main.asyncAfter(deadline: .now() + (loomRustControls ? loom_menu_delay(3) : 0.02)) { [weak self, weak level] in
            guard let self, let level, loomRustControls ? loom_menu_shortcut(self.isClosed, self.active === level, revision, self.entriesRevision)
                : (self.active === level && self.entriesRevision == revision) else { return }
            self.activate(level, row: row, byMouse: false)
        }
    }

    func select(_ level: Level, _ row: Int?, reveals: Bool = true, animated: Bool = true) {
        let plan = loomRustControls ? loom_menu_selection(level.selected ?? -1, row ?? -1, reveals) : nil
        guard plan?.change ?? (level.selected != row) else { return }
        level.selected = row
        level.content.runtime.set("selected", .int(row ?? -1))
        if plan?.reveal ?? reveals, let row { level.content.reveal(id: "menu.\(row)", animated: animated, flash: false) }
        speak()
    }

    private func speak() {
        #if LOOM_PORTABLE
        for level in levels { level.content.surface.speak(level !== active ? nil : level.selected.flatMap { level.content.element(id: "menu.\($0)") }) }
        #endif
    }

    func activate(_ level: Level, row: Int, byMouse: Bool) {
        guard loomRustControls ? loom_menu_ready(isClosed, true, row, row, level.entries.count) : (!isClosed && row >= 0 && row < level.entries.count) else { return }
        let entry = level.entries[row]
        switch LoomMenuSubtree.activation(entry, byMouse: byMouse) {
        case .ignore: return
        case let .submenu(focus):
            presentSubmenu(from: level, row: row, focus: focus)
            return
        case .pick: break
        }
        let path = self.path(level, row: row)
        if let shouldPick, !shouldPick(path, entry) { return }
        arm(level, nil); registerMorphSnapshot(level, row: row)
        pickedRow = (entry, level.content, level.content.frame(ofElement: "menu.\(row)") ?? .zero)
        onPick?(path)
        pickedRow = nil; closeAll()
    }

    private func path(_ level: Level, row: Int) -> [Int] {
        guard let index = levels.firstIndex(where: { $0 === level }) else { return [row] }
        return LoomMenuSubtree.path(levels: levels[...index].lazy.map(\.parentRow), row: row)
    }

    func arm(_ level: Level, _ row: Int?) {
        guard let action = LoomMenuSubtree.arm(row, current: level.hoverArmed, entries: level.entries, handlesHover: onHover != nil) else { return }
        level.hoverArmed = row
        level.hoverTimer?.invalidate(); level.hoverTimer = nil
        guard case let .schedule(row) = action else { return }
        level.hoverTimer = Timer.scheduledTimer(withTimeInterval: loomRustControls ? loom_menu_delay(0) : LoomMenuPresenter.hoverDelay, repeats: false) { [weak self, weak level] _ in
            guard let self, let level, self.levels.contains(where: { $0 === level }),
                  loomRustControls ? loom_menu_ready(self.isClosed, true, row, level.hoverArmed ?? -1, level.entries.count) : (!self.isClosed && level.hoverArmed == row) else { return }
            level.hoverTimer = nil
            self.onHover?(self.path(level, row: row), level.entries[row])
        }
    }

    private func registerMorphSnapshot(_ level: Level, row: Int) {
        guard let rect = level.content.frame(ofElement: "menu.\(row)") else { return }
        guard rect.width >= 1, rect.height >= 1, let image = LoomModalMorphContext.picture(of: level.content, rect) else { return }
        LoomModalMorphContext.register(image: image, screenRect: level.content.windowScreenRect(rect))
    }

    static func pointerRows(in content: LoomView, entries: [LoomMenuEntry], at point: CGPoint, includingHighlight: Bool) -> (hovered: Int?, highlighted: Int?) {
        #if os(macOS) && !LOOM_PORTABLE
        if loomRustControls, let page = content.rustPage, page.isLive { return page.menuRows(entries, at: point, highlight: includingHighlight) }
        #endif
        return LoomMenuPointer.rows(in: content.runtime.root, entries: entries, at: point, includingHighlight: includingHighlight, rect: { content.rect(of: $0) })
    }

    private func pointerRows(in level: Level, at screenPoint: CGPoint, includingHighlight: Bool) -> (hovered: Int?, highlighted: Int?) {
        Self.pointerRows(in: level.content, entries: level.entries, at: level.content.point(fromScreen: screenPoint), includingHighlight: includingHighlight)
    }

    private func row(in level: Level, at screenPoint: CGPoint) -> Int? { pointerRows(in: level, at: screenPoint, includingHighlight: false).hovered }

    func pointerMoved(in level: Level, at mouse: CGPoint = LoomMenuScreen.pointer) {
        hoverCloseTimer?.invalidate(); hoverCloseTimer = nil
        guard let index = levels.firstIndex(where: { $0 === level }) else { return }
        level.way = LoomMenuWay()
        let child = levels.dropFirst(index + 1).first
        if let child, keepsWay(from: level, to: child, at: mouse) { return }
        let move = LoomMenuSubtree.pointerMove(over: pointerRows(in: level, at: mouse, includingHighlight: true), entries: level.entries,
                                               selected: level.selected, childRow: child?.parentRow)
        hover(level, move.highlighted); arm(level, move.highlighted)
        if move.clearsSelection { select(level, nil) }
        if let child {
            if move.leavesSubmenu { scheduleCancel(child) } else { child.way = LoomMenuWay(from: mouse) }
        }
        level.submenuTimer?.invalidate(); level.submenuTimer = nil
        guard let hovered = move.opening else { return }
        scheduleSubmenu(in: level, row: hovered)
    }

    private func keepsWay(from level: Level, to child: Level, at mouse: CGPoint) -> Bool {
        let step = child.way.step(to: mouse, menu: child.frame.insetBy(dx: LoomMenuPlacement.inset, dy: LoomMenuPlacement.inset))
        guard step != .off else { return false }
        hover(level, child.parentRow)
        arm(level, child.parentRow)
        select(level, child.parentRow, reveals: false)
        guard step == .ahead || level.submenuTimer?.isValid != true else { return true }
        level.submenuTimer?.invalidate()
        level.submenuTimer = Timer.scheduledTimer(withTimeInterval: LoomMenuWay.rest, repeats: false) { [weak self, weak level, weak child] _ in
            level?.submenuTimer = nil
            child?.way = LoomMenuWay()
            if let self, let level { self.pointerMoved(in: level) }
        }
        return true
    }

    private func scheduleSubmenu(in level: Level, row: Int) {
        level.submenuTimer = Timer.scheduledTimer(withTimeInterval: loomRustControls ? loom_menu_delay(1) : LoomMenuPresenter.submenuDelay, repeats: false) { [weak self, weak level] _ in
            level?.submenuTimer = nil
            guard let self, let level else { return }
            let hit = self.row(in: level, at: LoomMenuScreen.pointer)
            guard loomRustControls ? loom_menu_ready(self.isClosed, true, row, hit ?? -1, level.entries.count) : (!self.isClosed && hit == row) else { return }
            self.presentSubmenu(from: level, row: row)
        }
    }

    func hover(_ level: Level, _ row: Int?) {
        guard loomRustControls ? loom_menu_selection(level.hovered ?? -1, row ?? -1, false).change : level.hovered != row else { return }
        level.hovered = row
        level.content.runtime.set("hovered", .int(row ?? -1))
    }

    private func pointerExited(_ level: Level) {
        hover(level, nil); arm(level, nil)
        level.submenuTimer?.invalidate(); level.submenuTimer = nil
        if appearMode == .hover { checkHover() }
    }

    private func scheduleCancel(_ child: Level) {
        let revision = keyboardRevision
        DispatchQueue.main.asyncAfter(deadline: .now() + (loomRustControls ? loom_menu_delay(2) : LoomMenuPresenter.submenuCancelDelay)) { [weak self, weak child] in
            guard let self, let child, !child.way.isOn, let at = self.levels.firstIndex(where: { $0 === child }), at > 0 else { return }
            let mouse = LoomMenuScreen.pointer, inside = child.contains(mouse)
            let hit = inside ? nil : self.row(in: self.levels[at - 1], at: mouse)
            guard loomRustControls ? loom_menu_cancel(revision, self.keyboardRevision, at, inside, child.parentRow ?? -1, hit ?? -1)
                : (self.keyboardRevision == revision && !inside && (child.parentRow == nil || child.parentRow != hit)) else { return }
            self.dismiss(from: at)
        }
    }

    private func dismiss(from index: Int) {
        guard let clearSelection = LoomMenuSubtree.dismiss(from: index, count: levels.count,
            parentSelection: levels[index - 1].selected, parentRow: levels[index].parentRow) else { return }
        let removed = levels[index...]
        levels.removeSubrange(index...)
        if clearSelection, let parent = levels.last { select(parent, nil) }
        speak()
        for level in removed {
            release(level)
            level.surface.dismiss { [weak self] in self?.fitHost() }
        }
    }

    private func release(_ level: Level) {
        level.submenuTimer?.invalidate(); level.hoverTimer?.invalidate(); level.hoverTimer = nil
        level.content.onEmit = nil
    }

    private func presentSubmenu(from level: Level, row: Int, focus: LoomMenuSubtree.SubmenuFocus) {
        presentSubmenu(from: level, row: row)
        if loomRustControls, let child = levels.last {
            let first = loom_menu_child_focus(focus == .keyboard, row, child.parentRow ?? -1, child.entries.map(\.menuFlags), child.entries.count, style.keyboardSubmenus)
            if first != -2 { select(child, first < 0 ? nil : first) }
        } else if focus == .keyboard, let child = levels.last, child.parentRow == row {
            select(child, LoomMenuNavigation.step(child.entries, from: nil, forward: true, wrap: style.keyboardSubmenus))
        }
    }

    func presentSubmenu(from level: Level, row: Int) {
        guard let index = levels.firstIndex(where: { $0 === level }) else { return }
        let current = levels.dropFirst(index + 1).first?.parentRow, plan = loomRustControls ? loom_menu_child(isClosed, index, levels.count, current ?? -1, row, level.entries.count) : nil
        guard plan.map({ $0 != 0 }) ?? (!isClosed && current != row) else { return }
        if plan.map({ $0 == 2 }) ?? (index + 1 < levels.count) { dismiss(from: index + 1) }
        guard let screen = level.window.menuScreen ?? .main, let target = submenuFrame(in: level.content, row: row) else { return }
        let entry = level.entries[row]
        let source = loomRustControls ? loom_menu_child_source(entry.submenu.isEmpty, entry.loadSubmenu != nil, level.loading?.row ?? -1, row) : nil
        if source.map({ $0 != 1 }) ?? entry.submenu.isEmpty {
            guard let load = entry.loadSubmenu, source.map({ $0 == 2 }) ?? (level.loading?.row != row) else { return }
            let pending = LoomMenuSubtree.SubmenuLoad(row: row, entry: entry, keyboardRevision: keyboardRevision)
            level.loading = pending
            load { [weak self, weak level] entries in
                let entries = LoomMenuEntry.purify(entries)
                guard let self, let level, !self.isClosed, self.levels.contains(where: { $0 === level }),
                      pending.accept(entries, in: level.entries, loading: &level.loading) else { return }
                level.entries[row].submenu = entries; level.entries[row].loadSubmenu = nil
                guard let focus = pending.focus(keyboardRevision: self.keyboardRevision,
                                                hovered: self.row(in: level, at: LoomMenuScreen.pointer), selected: level.selected) else { return }
                self.presentSubmenu(from: level, row: row, focus: focus)
            }
            return
        }
        let child = makeLevel(entry.submenu, screen: screen, parentRow: row, source: entry.source)
        child.way = LoomMenuWay(from: LoomMenuScreen.pointer)
        select(level, row)
        guard let itemRect = target() else { return }
        let itemScreen = level.content.screenRect(itemRect), itemSize = itemRect.size
        let proposed = LoomMenuPlacement.submenuFrame(item: itemScreen, itemSize: itemSize,
                                                      size: child.surface.frame.size, rtl: LoomView.interfaceRightToLeft)
        let rect = adjust(proposed, parent: level)
        levels.append(child); speak(); child.frame = rect; fitHost()
        let anchor = LoomMenuPlacement.submenuAnchor(rect: rect, item: itemScreen, panel: child.surface.panel.frame)
        child.surface.panel.animateShow(anchor: anchor, fromScale: LoomMenuPanel.submenuAppearScale)
        child.content.postLayoutChange()
    }

    private func submenuFrame(in content: LoomView, row: Int) -> (() -> CGRect?)? {
        #if os(macOS) && !LOOM_PORTABLE
        if loomRustControls, let page = content.rustPage, page.isLive { return { page.menuFrame(row) } }
        #endif
        guard let e = content.element(id: "menu.\(row)") else { return nil }
        return {
            let scroll = LoomRevealFlashGeometry.scrollAncestor(e)
            return content.rect(of: e).offsetBy(dx: 0, dy: scroll.map { loomRustControls ? CGFloat(loom_menu_child_delta($0.scrollPosition, content.restingScrollOffset(of: $0))) : $0.scrollOffset.y - content.restingScrollOffset(of: $0) } ?? 0)
        }
    }

    private func adjust(_ rect: CGRect, parent: Level?, keep: Bool = false) -> CGRect {
        guard let owner = parentWindow, let screen = owner.menuScreen else { return rect }
        let fullScreen = owner.fillsScreen
        if loomRustControls {
            let r = loom_menu_panel_bounds(.init(rect), .init(owner.menuFrame), .init(screen.visibleFrame), parent.map { .init($0.frame) } ?? .init(x: 0, y: 0, width: .nan, height: 0), betterInside, fullScreen, LoomView.interfaceRightToLeft, keep, staysAtTrigger)
            return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
        }
        let visible = (parent != nil || !betterInside) && !fullScreen ? screen.visibleFrame : owner.menuFrame
        let placed = LoomMenuPlacement.adjusted(rect, visible: visible, fullScreen: fullScreen, parent: parent?.frame, rtl: LoomView.interfaceRightToLeft)
        let reach = visible.insetBy(dx: -LoomMenuPlacement.inset, dy: -LoomMenuPlacement.inset)
        return fullScreen ? placed : LoomMenuPlacement.constrained(placed, to: reach, topPanel: false)
    }

    private func checkHover() {
        guard appearMode == .hover, let frame = parentView?.screenFrame else { return }
        let mouse = LoomMenuScreen.pointer
        let inside = frame.contains(mouse) || levels.contains { $0.contains(mouse) }
        let plan = loomRustControls ? loom_menu_exit(inside, hoverCloseTimer != nil) : nil
        if plan.map({ $0 == 1 }) ?? inside {
            hoverCloseTimer?.invalidate(); hoverCloseTimer = nil
        } else if plan.map({ $0 == 2 }) ?? (hoverCloseTimer == nil) {
            hoverCloseTimer = Timer.scheduledTimer(withTimeInterval: loomRustControls ? loom_menu_delay(2) : 0.1, repeats: false) { [weak self] _ in self?.closeAll() }
        }
    }

    public func closeAll() { LoomMenuPresenter.closeAll(); close() }
    public func close() { close(animated: true) }
    private func close(animated: Bool) {
        guard !isClosed else { return }
        isClosed = true
        LoomMenuPresenter.shown.remove(self)
        let closing = levels
        levels.removeAll()
        teardown()
        for level in closing { release(level) }
        host?.dismiss(over: parentWindow, animated: animated)
        host = nil; topPanelShown = false; onClose?()
        if let owner = morphOwner { DispatchQueue.main.async { [weak owner] in if let owner { LoomModalMorphContext.clearOwner(owner) } } }
    }

    private func teardown() {
        openingPress = nil; monitor?.cancel(); monitor = nil
        tick?.invalidate(); tick = nil
        queryTimer?.invalidate(); queryTimer = nil
        hoverCloseTimer?.invalidate(); hoverCloseTimer = nil
    }
}
