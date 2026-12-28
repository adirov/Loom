import Foundation
import LoomCore
import LoomGeometry
import LoomNavigation

public protocol TrailingOverlayAdaptable: AnyObject {
    func setTrailingOverlayMode(_ overlay: Bool)
    func dismissTrailingOverlay()
}

public enum ViewControllerLifecycleHooks {
    public static var willAppear: ((LoomController) -> Void)?
    public static var didAppear: ((LoomController) -> Void)?
    public static var didDisappear: ((LoomController) -> Void)?
    public static var didDeinit: ((ObjectIdentifier) -> Void)?
}

open class LoomController: NSObject {
    public static var makeSignalBox: (() -> AnyObject)?
    public static var onReady: ((LoomController) -> Void)?
    public static var onSizeChange: ((LoomController, CGSize) -> Void)?
    public static var onStageChange: ((LoomController, Bool) -> Void)?
    public static var onKeyWindowChange: ((LoomController, Bool) -> Void)?
    public static var onNavigationChange: ((LoomNavigationHost) -> Void)?
    public static var waitUntilReady: (LoomController, @escaping () -> Void) -> (() -> Void) = { controller, action in
        controller.readiness.wait(action)
    }

    public var analyticsScreenId: String?
    public var analyticsPeerType: String?
    public var storedWindow: LoomPlatformWindow?
    public var signalBox: AnyObject?
    private let attachments = LoomControllerAttachments()
    let observations = LoomHostObservations()
    private var _view: LoomPlatformView?
    private weak var appearanceWindow: LoomPlatformWindow?
    public var _frameRect: CGRect
    public private(set) var currentSize: CGSize = .zero
    public var onDeinit: (() -> Void)? = nil
    private let readiness = LoomScreenReadiness()
    public var didSetReady: Bool {
        get { readiness.isReady }
        set { readiness.isReady = newValue }
    }

    open var view: LoomPlatformView {
        if _view == nil { loadView() }
        return _view!
    }

    public subscript<Key: LoomControllerAttachmentKey>(attachment key: Key.Type) -> Key.Value? {
        get { attachments[key] }
        set { attachments[key] = newValue }
    }

    public override init() {
        _frameRect = CGRect.zero
        super.init()
        signalBox = Self.makeSignalBox?()
    }

    public init(frame frameRect: CGRect) {
        _frameRect = frameRect
        super.init()
        signalBox = Self.makeSignalBox?()
    }

    open func readyOnce() {
        readiness.finish { Self.onReady?(self) }
    }

    private func viewFrameChanged() {
        let size = frame.size
        if currentSize != size {
            viewDidResized(size)
        }
    }

    open func viewDidResized(_ size: CGSize) {
        currentSize = size
        Self.onSizeChange?(self, size)
    }

    open func invokeNavigationBack() -> Bool { true }

    public func loadViewIfNeeded(_ frame: CGRect = CGRect.zero) {
        guard _view != nil else {
            if !NSIsEmptyRect(frame) { _frameRect = frame }
            loadView()
            return
        }
    }

    open func viewDidLoad() {
        viewDidResized(view.frame.size)
    }

    open func viewWillAppear(_ animated: Bool) {
        ViewControllerLifecycleHooks.willAppear?(self)
        Self.onStageChange?(self, true)
    }

    deinit {
        let currentWindow = hostWindow
        if let currentWindow { LoomView.windowBridge.removeAllHandlers(currentWindow, self) }
        if let appearanceWindow, appearanceWindow !== currentWindow {
            LoomView.windowBridge.removeAllHandlers(appearanceWindow, self)
        }
        NotificationCenter.default.removeObserver(self)
        assert(Thread.isMainThread)
        onDeinit?()
        ViewControllerLifecycleHooks.didDeinit?(ObjectIdentifier(self))
    }

    open func viewWillDisappear(_ animated: Bool) {
        let window = hostWindow ?? appearanceWindow
        if canBecomeResponder, let window {
            LoomView.windowBridge.removeObserver(window, self)
        }
        if hasNextResponder, let window {
            LoomView.windowBridge.removeKeyHandler(window, self, 48)
        }
        observations.stop(LoomPlatformWindow.didBecomeKeyNotification)
        observations.stop(LoomPlatformWindow.didResignKeyNotification)
        Self.onKeyWindowChange?(self, false)
        Self.onStageChange?(self, false)
    }

    public func isLoaded() -> Bool { _view != nil }

    open func viewDidAppear(_ animated: Bool) {
        ViewControllerLifecycleHooks.didAppear?(self)
        let observedWindow = hostWindow
        appearanceWindow = observedWindow
        if hasNextResponder, let observedWindow {
            LoomView.windowBridge.setKeyHandler(observedWindow, self, 48, responderPriority, nil) { [weak self] _ in
                guard let self else { return .rejected }
                _ = self.hostWindow?.makeFirstResponder(self.nextResponder())
                return .invoked
            }
        }
        if canBecomeResponder, let observedWindow {
            LoomView.windowBridge.setResponder(observedWindow, self, responderPriority) { [weak self] in
                self?.firstResponder() as? LoomPlatformResponder
            }
            if let become = becomeFirstResponder(), become {
                LoomView.windowBridge.applyResponderIfNeeded(observedWindow)
            } else {
                _ = observedWindow.makeFirstResponder(observedWindow.firstResponder)
            }
        }
        observations.watch(LoomPlatformWindow.didBecomeKeyNotification, of: observedWindow) { [weak self] in self?.windowDidBecomeKey() }
        observations.watch(LoomPlatformWindow.didResignKeyNotification, of: observedWindow) { [weak self] in self?.windowDidResignKey() }
        if let observedWindow {
            Self.onKeyWindowChange?(self, observedWindow.isKeyWindow)
        }
    }

    #if canImport(ObjectiveC)
    @objc
    #endif
    open func windowDidBecomeKey() {
        Self.onKeyWindowChange?(self, true)
    }

    #if canImport(ObjectiveC)
    @objc
    #endif
    open func windowDidResignKey() {
        Self.onKeyWindowChange?(self, false)
    }

    open var canBecomeResponder: Bool { true }
    open func escapeKeyAction() -> KeyHandlerResult { .rejected }
    open func returnKeyAction() -> KeyHandlerResult { .rejected }
    open func viewDidDisappear(_ animated: Bool) { ViewControllerLifecycleHooks.didDisappear?(self) }
    open func becomeFirstResponder() -> Bool? { false }
    open var hostWindow: LoomPlatformWindow? { storedWindow ?? _view?.window }
    open func firstResponder() -> LoomFocusTarget? { nil }
    open func nextResponder() -> LoomPlatformResponder? { nil }
    open var hasNextResponder: Bool { false }
    open var responderPriority: HandlerPriority { .low }

    public var frame: CGRect {
        get { isLoaded() ? view.frame : _frameRect }
        set { view.frame = newValue }
    }

    public func removeFromSuperview() {
        if isLoaded() { view.removeFromSuperview() }
    }

    open var bounds: CGRect {
        isLoaded() ? view.bounds : CGRect(origin: .zero, size: _frameRect.size)
    }

    open func loadView() {
        guard !isLoaded() else { return }
        installView(defaultInitializer(), autoresizingMask: [.width, .height])
        viewDidLoad()
    }

    open func defaultInitializer() -> LoomPlatformView {
        let viewType = viewClass() as! LoomPlatformView.Type
        return viewType.init(frame: _frameRect)
    }

    open func viewClass() -> AnyClass { LoomPlatformView.self }

    public final func installView(_ view: LoomPlatformView, wantsLayer: Bool? = nil, autoresizingMask: LoomPlatformView.AutoresizingMask? = nil) {
        _view = view
        if let wantsLayer { view.adoptLayer(wantsLayer) }
        if let autoresizingMask { view.autoresizingMask = autoresizingMask }
        observations.watch(LoomPlatformView.frameDidChangeNotification, of: view) { [weak self] in self?.viewFrameChanged() }
        currentSize = view.frame.size
        Self.onSizeChange?(self, currentSize)
    }

    open func dismiss() {}
    open func backKeyAction() -> KeyHandlerResult { .rejected }
    open func nextKeyAction() -> KeyHandlerResult { .invokeNext }
}

public protocol NavigationBackdropSurface: LoomHostView {
    var backgroundMode: TableBackgroundMode { get set }
    func updateLayout(size: CGSize, curve: LoomCurve?)
}

public enum NavigationBackdropHost {
    public static var make: ((CGRect) -> any NavigationBackdropSurface)?
}

public extension ContainerLayout {
    static func install(tokens: [String: Int]) {
        adopt(tokens)
        LoomNavigationStage.installLayoutTokens(tokens)
        LoomDocumentModal.installLayoutTokens(tokens)
    }

    static func curve(_ field: String) -> LoomStageCurve {
        switch motionCurve(field) {
        case .easeOut: return .easeOut
        case .easeInOut: return .easeInEaseOut
        case .linear: return .linear
        case .spring: return .spring
        }
    }

    internal static func motion(_ field: String, duration: Double) -> LoomCurve {
        let curve = motionCurve(field)
        return LoomCurve(kind: curve == .spring ? .spring(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5) : .timing(curve.rawValue), duration: duration, delay: 0)
    }
}

public enum NavigationBarStyle {}

public struct NavigationBarSlots {
    public var center: LoomNativeControl?
    public var trailing: LoomNativeControl?
    public var updateCenter: ((Value) -> Void)?

    public init(center: LoomNativeControl? = nil, trailing: LoomNativeControl? = nil) {
        self.center = center
        self.trailing = trailing
    }
}

public extension NavigationBarStyle {
    static var makeContext: (() -> LoomUIContext)?
    static var skinned: ((Document, LoomScreenHost?) -> Document?)?
    static var loadBundled: (() -> Document)?
    static var blurEnabled: () -> Bool = { false }
    private struct Bar {
        weak var view: LoomView?
        weak var owner: LoomScreenHost?
    }

    private static var bars: [Bar] = []
    private static var cachedBundled: Document?
    private static var bundled: Document {
        if let cachedBundled { return cachedBundled }
        guard let document = loadBundled?() else { return ContainerLayout.document }
        cachedBundled = document
        return document
    }

    static func refresh() {
        let base = bundled
        for bar in bars {
            guard let view = bar.view else { continue }
            let document = skinned?(base, bar.owner) ?? base
            view.update(context: context(), document: document)
            view.updateNow()
        }
    }

    static func context() -> LoomUIContext {
        var context = makeContext?() ?? LoomUIContext(theme: .light, localize: { $0 })
        context.theme.colors["listBackground"] = LoomView.defaultListBackgroundColor()
        return context
    }

    internal static func surface(document: Document = ContainerLayout.document, frame: CGRect = .zero) -> LoomView {
        let view = LoomView(document: document, context: context(), frame: frame, trust: .app, rendersInitially: false)
        view.backgroundToken = "clear"
        view.acceptsFocus = false
        if document == ContainerLayout.document {
            view.exposeSubviewsToAccessibility()
        }
        return view
    }

    static func make(owner: LoomScreenHost? = nil, slots: @escaping () -> NavigationBarSlots?) -> LoomView {
        let base = bundled
        let view = surface(document: skinned?(base, owner) ?? base)
        bars.removeAll { $0.view == nil }
        bars.append(Bar(view: view, owner: owner))
        view.media = { element, _ in
            switch element.style.image {
            case "navigation:center": return slots()?.center
            case "navigation:trailing": return slots()?.trailing
            default: return nil
            }
        }
        view.onEmit = { [weak owner] name, args in
            if name == "navigationBack" { owner?.executeReturn() }
            if name == "navigationAction", let id = args.first?.asString { owner?.performNavigationBarAction(id) }
        }
        return view
    }
}

public extension LoomView {
    func setNavigationBar(_ bar: Value, slots: NavigationBarSlots, previous: NavigationBarSlots) {
        runtime.set("bar", bar)
        if slots.center !== previous.center || slots.trailing !== previous.trailing {
            let revisions = NavigationBarPlan.revisions(center: runtime.value(of: "center"), trailing: runtime.value(of: "trailing"),
                                                        hasCenter: slots.center != nil, hasTrailing: slots.trailing != nil)
            runtime.set("center", .int(revisions.center))
            runtime.set("trailing", .int(revisions.trailing))
        }
        runtime.set("trailingWidth", .double(Double(slots.trailing?.view.frame.width ?? 0)))
        if let update = slots.updateCenter {
            var state = LoomRecord()
            for slot in runtime.document.state { state[slot.name] = runtime.value(of: slot.name) }
            update(.record(state))
        }
    }

    func frame(ofElement id: String) -> CGRect? { frame(ofElement: id, layoutOnly: false) }

    internal func frame(ofElement id: String, layoutOnly: Bool) -> CGRect? {
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, let page = rustPage, page.isLive, !id.isEmpty {
            if let frame = page.frame(of: id) { return viewRect(fromProjection: frame) }
            guard runtime.hasPendingChanges else { return nil }
            updateNow()
            return page.rowFrame(of: id).map(viewRect(fromProjection:))
        }
        #endif
        return element(id: id).map { layoutOnly ? $0.layoutFrameInRoot : rect(of: $0) }
    }

    var actionsLeadingEdge: CGFloat? {
        NavigationBarPlan.actionsLeadingEdge(runtime.value(of: "bar")) { pageRect(id: $0) }
    }
}

open class LoomScreenHost: LoomController {
    public internal(set) var page: LoomPage<LoomPlatformView>?
    weak var pageContent: LoomView? {
        didSet {
            navigationBarSurface = nil
            trailingPane = nil
            trailingInset = nil
            mountedSlots = NavigationBarSlots()
        }
    }

    func applyPageCorners() {
        let radius = containerCornerRadius
        pageContent?.clipCorners(to: radius)
    }

    weak var trailingPane: LoomView?
    var trailingInset: CGFloat?
    public internal(set) weak var navigationBarSurface: LoomView?
    var mountedSlots = NavigationBarSlots()
    #if LOOM_PORTABLE
    var pageMotion: LoomFrameMotion? { didSet { oldValue.map(LoomHostMotion.stop); pageMotion.map(LoomHostMotion.play) } }
    #endif
    var pageOffset: CGFloat = 0
    var splitSlot: LoomSplitSlot?
    var slotInsets: (leading: CGFloat, trailing: CGFloat) = (0, 0)
    weak var tied: LoomScreenHost?
    public var barTitle: String? { didSet { if oldValue != barTitle { navigationBarContentDidChange() } } }
    public var barStatus: String? { didSet { if oldValue != barStatus { navigationBarContentDidChange() } } }
    public var barSlots = NavigationBarSlots() {
        didSet {
            if oldValue.center !== barSlots.center || oldValue.trailing !== barSlots.trailing { navigationBarContentDidChange() }
        }
    }
    public var hostedTransitionLock: ((Bool) -> Void)?
    public var hostedNavigation: ((LoomNavigationHost?) -> Void)?
    public var hostedHeaderOffset: ((CGFloat, LoomCurve?) -> Void)?
    public var hostedSwipe: ((LoomSwipeTracker, LoomScreenHost, Bool) -> Void)?
    public var hostedTransition: ((LoomScreenHost, ViewControllerStyle, Bool) -> Void)?
    public var hostedNavigationBackdrop: LoomNativeControl?
    public var ableToNextController: (LoomScreenHost, @escaping (LoomScreenHost, Bool) -> Void) -> Void = { $1($0, true) }
    public var dismissPopover: (() -> Void)?
    public var modal: LoomDocumentModal?
    public var insets = NSEdgeInsets()
    public private(set) var containerContentInsets = NSEdgeInsets()
    public private(set) var bgMode: TableBackgroundMode?
    public var barHeight = ContainerLayout.metric("bar")
    public var onNavigationBarContentChange: (() -> Void)?

    public weak var navigationController: LoomNavigationHost? {
        didSet {
            guard oldValue !== navigationController else { return }
            page?.view.removeFromSuperview()
            page = nil
            pageContent = nil
            hostedNavigation?(navigationController)
        }
    }

    open override func viewClass() -> AnyClass { LoomHostView.self }

    open override func loadView() {
        guard !isLoaded() else { return }
        if barTitle == nil { barTitle = defaultBarTitle }
        barSlots = loadBarSlots()
        super.loadView()
    }

    public override var bounds: CGRect {
        isLoaded() ? view.bounds : ContainerLayout.controller(CGRect(origin: .zero, size: _frameRect.size), bar: barHeight)
    }

    open override func dismiss() {
        if navigationController?.controller === self { navigationController?.back() }
    }

    open func updateContainerContentInsets(_ insets: NSEdgeInsets) { containerContentInsets = insets }

    open func updateFrame(_ frame: CGRect, inset: CGFloat, curve: LoomCurve?) { updateFrame(frame, curve: curve) }

    open func applyAppearance(_ theme: AnyObject) {
        (view as? LoomAppearanceView)?.applyAppearance(theme)
    }

    open func updateBackgroundColor(_ mode: TableBackgroundMode) {
        bgMode = mode
        switch mode {
        case .background, .gradient: backgroundColor = .clear
        case let .color(color): backgroundColor = color
        default: backgroundColor = LoomView.defaultBackgroundColor()
        }
        (navigationController?.existingContainerOf(self)?.backdrop as? any NavigationBackdropSurface)?.backgroundMode = mode
    }

    open var agentScreen: LoomScreenReport {
        let title = defaultBarTitle
        return LoomScreenReport(kind: LoomScreenReport.kind(of: self), title: title == localizedString(className) ? nil : title, visibleText: isLoaded() ? LoomScreenReport.visibleTexts(in: view) : [])
    }

    open var containerCornerRadius: CGFloat { ContainerLayout.metric("corner") }
    open var backdorColor: LoomColor { LoomView.defaultListBackgroundColor() }
    open var isOpaque: Bool { true }
    open var barIsReal: Bool { false }
    open var defaultBarTitle: String { localizedString(className) }
    open var enableBack: Bool { false }
    open var showsNavigationBack: Bool { enableBack }
    open var navigationBackKind: String { "back" }
    open var navigationBarActions: [Value]? { barSlots.trailing == nil ? [] : nil }
    open var navigationIdentity: String { className }
    open var stake: (keepLeft: CGFloat, keepTop: () -> CGFloat) { (0, { 0 }) }
    open var supportSwipes: Bool { true }
    open var commandBackKeyPassThrough: Bool { false }
    open var swipeBackUsesDistanceThreshold: Bool { false }
    open var committedSwipeBackBypassesBackHandler: Bool { false }
    open var extendsBehindNavigationHeaders: Bool { false }
    open var absorbsNavigationHeaderOverflow: Bool { false }
    open var prefersImmediateStackReplacement: Bool { false }
    open var abolishWhenNavigationSame: Bool { false }
    open var fullSlideAnimation: Bool { false }
    open var removeAfterDisapper: Bool { false }
    open var isAutoclosePopover: Bool { true }
    open var popoverBackgroundColor: LoomColor { LoomView.defaultBackgroundColor() }
    open func loadBarSlots() -> NavigationBarSlots { NavigationBarSlots() }
    open func performNavigationBarAction(_ id: String) {}
    open var navigationBackTitle: String? { nil }
    open func executeReturn() { navigationController?.back() }
    open func readyToDetach() {}
    open func didRemovedFromStack() {}
    open func scrollup(force: Bool = false) {}
    open func focusSearch(animated: Bool, text: String? = nil) {}
}

public extension LoomScreenHost {
    var slotLeadingInset: CGFloat {
        get { slotInsets.leading }
        set { setSlotInsets(leading: newValue, trailing: slotTrailingInset) }
    }

    internal var slotTrailingInset: CGFloat { slotInsets.trailing }

    private func setSlotInsets(leading: CGFloat, trailing: CGFloat, relayout: Bool = true) {
        guard leading != slotLeadingInset || trailing != slotTrailingInset else { return }
        slotInsets = (leading, trailing)
        if relayout, isLoaded() { viewDidResized(view.frame.size) }
    }

    func updateFrame(_ frame: CGRect, curve: LoomCurve?) {
        if isLoaded() { LoomViewSlot(view).move(to: frame, curve: curve) }
    }

    var backgroundColor: LoomColor {
        get { view.background }
        set { view.background = newValue }
    }

    var isOnScreen: Bool { navigationController?.controller === self && LoomDocumentModal.presented.isEmpty }
    func closePopover() { dismissPopover?() }
    func navigationBarContentDidChange() {
        onNavigationBarContentChange?()
        syncNavigationBar()
    }

    internal func syncNavigationBar() {
        guard let bar = navigationBarSurface else { return }
        bar.isHidden = barHeight <= 0 || navigationController?.hidesBarChrome(of: self) == true
        let previous = mountedSlots
        mountedSlots = bar.isHidden ? NavigationBarSlots() : barSlots
        bar.runtime.set("blurEnabled", .bool(NavigationBarStyle.blurEnabled()))
        bar.runtime.set("barLeading", .double(Double(navigationController?.navigationBarLeftPosition ?? 0)))
        let content: Value = bar.isHidden ? .null : NavigationBarPlan.content(
            back: showsNavigationBack, kind: navigationBackKind, label: showsNavigationBack ? navigationBackLabel : "",
            hostsCenter: barSlots.center != nil, title: barTitle, status: barStatus, actions: navigationBarActions)
        bar.setNavigationBar(content, slots: mountedSlots, previous: previous)
    }

    internal var pageTraits: NavigationPageTraits {
        NavigationPageTraits(left: insets.left, top: insets.top, right: insets.right, bottom: insets.bottom, keepLeft: stake.keepLeft,
                             barHeight: barHeight, barIsReal: barIsReal, extendsBehindHeaders: extendsBehindNavigationHeaders,
                             absorbsHeaderOverflow: absorbsNavigationHeaderOverflow)
    }

    var navigationBackLabel: String { navigationBackTitle ?? backLabel(localizedString) }

    internal func backLabel(_ text: (String) -> String) -> String {
        guard let stack = navigationController?.stack, let index = stack.firstIndex(of: self), let previous = stack[..<index].last,
              let title = NavigationBarPlan.backTitle((previous.isLoaded() ? previous.barTitle : nil) ?? previous.defaultBarTitle, identity: previous.className),
              let label = LoomText.fill(text("VoiceOver.Common.BackTo"), [title]) else { return text("VoiceOver.Common.Back") }
        return label
    }
}

extension LoomScreenHost: LoomSplitPane {
    public var splitPaneSlot: LoomSplitSlot {
        if let slot = splitSlot, slot.view === view { return slot }
        let slot = LoomSplitSlot(view)
        splitSlot = slot
        return slot
    }
    public var splitPaneIsLoaded: Bool { isLoaded() }
    public var splitPaneInsets: NSEdgeInsets { insets }
    public func splitPanePrepare(frame: CGRect) { _frameRect = frame }
    public func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat) {
        setSlotInsets(leading: leading, trailing: trailing, relayout: true)
    }
    public func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool) {
        setSlotInsets(leading: leading, trailing: trailing, relayout: relayout)
    }
    public func splitPaneWillAppear(_ animated: Bool) { viewWillAppear(animated) }
    public func splitPaneDidAppear(_ animated: Bool) { viewDidAppear(animated) }
    public func splitPaneWillDisappear(_ animated: Bool) { viewWillDisappear(animated) }
    public func splitPaneDidDisappear(_ animated: Bool) { viewDidDisappear(animated) }
    public func splitPaneSetOverlayMode(_ overlay: Bool) { (self as? TrailingOverlayAdaptable)?.setTrailingOverlayMode(overlay) }
    public func splitPaneDismissOverlay() { (self as? TrailingOverlayAdaptable)?.dismissTrailingOverlay() }
}

extension LoomScreenHost: LoomSplitTrailingOwner {
    public var splitOwnerIsCovered: Bool {
        guard let navigation = navigationController, navigation.stack.firstIndex(of: self) != nil else { return false }
        return navigation.controller !== self
    }
    public var splitOwnerNavigationMinY: CGFloat { navigationController?.view.frame.minY ?? 0 }
    public func splitTrailingHost(reservedWidth: CGFloat?) -> LoomView? {
        guard let navigation = navigationController, navigation.stack.firstIndex(of: self) != nil else { return nil }
        return navigation.trailingContentHost(for: self, reservedWidth: reservedWidth)
    }
}
