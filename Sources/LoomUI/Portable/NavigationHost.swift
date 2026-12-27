import Foundation
import LoomCore
import LoomGeometry
import LoomNavigation

open class LoomNavigationHost: LoomScreenHost {
    let navigation: LoomNavigationController<LoomScreenHost>
    public var containerView: LoomNavigationStage { navigation.stage }
    public var stack: [LoomScreenHost] { navigation.screens }
    public var controller: LoomScreenHost { navigation.displayed }
    public var previousController: LoomScreenHost? { navigation.previous }
    public var hasPageMotion: Bool { stageGeometry.motion(base: ContainerLayout.metric("motion")).duration > 0 }
    public var isLocked: Bool { navigation.locked }
    public var isMainStack: Bool { isPrimary != nil }
    private let isPrimary: ((LoomScreenHost) -> Bool)?
    private var cancelPendingPush: (() -> Void)?
    public static let readinessGrace: TimeInterval = 0.15
    public var applyAppearOnLoad = true
    public var alwaysAnimate = false
    public var pushInterceptor: ((LoomScreenHost) -> Bool)?
    public var defaultEmpty: LoomScreenHost
    public var controllerDidChange: (() -> Void)? = nil
    public var hidesBarChrome = false
    public var hidesBarChromeAboveRoot = false

    public func hidesBarChrome(of page: LoomScreenHost?) -> Bool {
        guard let page else { return false }
        return hidesBarChrome || (hidesBarChromeAboveRoot && stack.first !== page)
    }

    public var empty: LoomScreenHost {
        didSet {
            empty.navigationController = self
            let prev = stack.last
            navigation.setRoot(empty)
            empty.loadViewIfNeeded(bounds)
            if prev === oldValue {
                show(empty, .none)
            } else if !stack.contains(where: { $0 === oldValue }) {
                discardContainer(for: oldValue)
            }
        }
    }

    open override var agentScreen: LoomScreenReport {
        controller === self ? super.agentScreen : controller.agentScreen
    }

    open override var backdorColor: LoomColor { .clear }
    public typealias HeaderSlot = NavigationHeaderSlot
    public var headerOwners: [HeaderSlot: AnyObject] = [:]
    private var headers = NavigationHeaders<LoomPlatformView>()

    public init(_ empty: LoomScreenHost, _ window: LoomPlatformWindow?, isPrimary: ((LoomScreenHost) -> Bool)? = nil) {
        self.empty = empty
        self.defaultEmpty = empty
        self.isPrimary = isPrimary
        navigation = LoomNavigationController(root: empty)
        super.init()
        storedWindow = window
        navigation.onDisplay = { [weak self] screen in
            guard let self else { return }
            screen.updateContainerContentInsets(self.containerContentInsets)
            self.controllerDidChange?()
            LoomController.onNavigationChange?(self)
        }
    }

    public convenience init(_ primaryType: AnyClass, _ empty: LoomScreenHost, _ window: LoomPlatformWindow) {
        self.init(empty, window) { type(of: $0) == primaryType }
    }

    deinit {
        cancelPendingPush?()
        for screen in stack where screen.navigationController == nil {
            screen.page = nil
            screen.pageContent = nil
            screen.removeFromSuperview()
        }
    }

    func existingContainerOf(_ screen: LoomScreenHost) -> LoomPage<LoomPlatformView>? {
        guard screen.navigationController === self, var page = screen.page, screen.pageContent?.superview === page.view else { return nil }
        page.metrics = LoomPageMetrics(keepLeft: screen.stake.keepLeft, insetLeft: screen.insets.left, fullSlide: screen.fullSlideAnimation, opaque: screen.isOpaque)
        return page
    }

    private func containerOf(_ screen: LoomScreenHost) -> LoomPage<LoomPlatformView> {
        if let page = existingContainerOf(screen), let content = screen.pageContent {
            if screen.view.superview !== content {
                content.addSubview(screen.view, positioned: .below, relativeTo: screen.navigationBarSurface)
                screen.view.frame = content.bounds
            }
            return page
        }
        screen.navigationController = self
        let root = NavigationBarStyle.surface(frame: NavigationPageFrame.initial(in: bounds, left: screen.insets.left, top: screen.insets.top))
        let content = NavigationBarStyle.surface()
        screen.pageContent = content
        root.autoresizesSubviews = false
        root.showOverflow()
        content.autoresizesSubviews = false
        content.smoothCorners()
        let page = LoomPage<LoomPlatformView>(view: root, backdrop: NavigationBackdropHost.make?(.zero) ?? NavigationBarStyle.surface(), opaque: screen.isOpaque)
        screen.page = page
        (page.backdrop as? LoomView)?.passesThroughUnpainted = true
        page.backdrop.background = screen.backdorColor
        if let mode = screen.bgMode { (page.backdrop as? any NavigationBackdropSurface)?.backgroundMode = mode }
        if let custom = screen.hostedNavigationBackdrop { page.backdrop.addSubview(custom.view) }
        root.addSubview(page.backdrop)
        root.addSubview(content)
        content.addSubview(screen.view)
        root.hostHitTest = { [weak screen, weak root] point, fallback in
            guard let root, !root.isHidden, root.alphaValue > 0 else { return nil }
            return screen?.trailingPane?.hitTest(root.convert(point, from: root.superview)) ?? fallback()
        }
        content.orderPageAccessibility(of: screen)
        return existingContainerOf(screen) ?? page
    }

    private func pageFrame(for screen: LoomScreenHost, _ mode: NavigationPageMode, top: CGFloat = 0, fullSlide: Bool = false) -> NavigationPageFrame {
        let stage = NavigationStageMetrics(size: containerView.frame.size, hostWidth: frame.width, headerInset: barInset, headerOverflow: headerOverflow)
        return NavigationPageFrame(mode, stage: stage, page: screen.pageTraits, top: top, fullSlide: fullSlide)
    }

    @discardableResult private func place(_ screen: LoomScreenHost, _ plan: NavigationPageFrame, updating existing: LoomPage<LoomPlatformView>? = nil,
                                          curve: LoomCurve? = nil) -> LoomPage<LoomPlatformView> {
        let page = existing ?? containerOf(screen)
        let rect = plan.placed(over: existing?.view.frame) {
            LoomNavigationStage.pageX($0.minX, width: $0.width, in: containerView.frame.width)
        }
        #if LOOM_PORTABLE
        if screen.pageMotion.map({ $0.target.minY != rect.minY || $0.target.size != rect.size }) ?? true {
            screen.pageMotion = nil
            if let curve, curve.duration > 0, existing != nil, rect.height != page.view.frame.height {
                screen.pageMotion = LoomFrameMotion(page.view, from: page.view.frame, to: rect, curve: curve) { [weak self, weak screen, offset = screen.pageOffset] shown, along, ended in
                    guard let self, let screen, let page = screen.page else { return }
                    page.view.frame = CGRect(x: page.view.frame.minX, y: shown.minY.rounded(), width: page.view.frame.width, height: shown.maxY.rounded() - shown.minY.rounded())
                    screen.pageOffset = offset + (plan.offset - offset) * along
                    if ended { screen.pageMotion = nil }
                    self.place(screen, plan, updating: page)
                }
            } else {
                containerView.setPageFrame(rect, for: page.view, animated: curve != nil)
            }
        }
        let curve = screen.pageMotion == nil ? curve : nil
        if screen.pageMotion == nil { screen.pageOffset = plan.offset }
        #else
        containerView.setPageFrame(rect, for: page.view, animated: curve != nil)
        screen.pageOffset = plan.offset
        #endif
        let layout = NavigationPageLayout(page: page.view.frame, offset: screen.pageOffset, traits: screen.pageTraits, columns: columns(for: screen, body: true))
        LoomViewSlot(page.backdrop).move(to: layout.backdrop, curve: curve)
        (page.backdrop as? any NavigationBackdropSurface)?.updateLayout(size: layout.backdrop.size, curve: curve)
        if let custom = screen.hostedNavigationBackdrop { LoomViewSlot(custom.view).move(to: CGRect(origin: .zero, size: layout.backdrop.size), curve: curve) }
        if let trailing = screen.trailingPane { LoomViewSlot(trailing).move(to: layout.trailing, curve: curve) }
        if let content = screen.pageContent {
            LoomViewSlot(content).move(to: page.view.bounds, curve: curve)
            screen.applyPageCorners()
            let install = screen.navigationBarSurface == nil && layout.showsBar
            if install {
                let bar = NavigationBarStyle.make(owner: screen) { [weak screen] in screen?.mountedSlots }
                content.addSubview(bar)
                screen.navigationBarSurface = bar
            }
            if let bar = screen.navigationBarSurface {
                if bar.frame != layout.surface { LoomViewSlot(bar).move(to: layout.surface, curve: install ? nil : curve) }
                for (key, value) in layout.chrome { bar.runtime.set(key, value) }
                screen.syncNavigationBar()
                if install { bar.updateNow() }
            }
        }
        if existing == nil { screen.view.frame = layout.owner }
        else { screen.updateFrame(layout.owner, inset: page.view.frame.minY, curve: curve) }
        screen.hostedHeaderOffset?(screen.pageOffset, curve)
        return page
    }

    public func trailingContentHost(for owner: LoomScreenHost, reservedWidth: CGFloat?) -> LoomView {
        let page = containerOf(owner)
        if owner.trailingInset != reservedWidth {
            owner.trailingInset = reservedWidth
            if owner === controller { updateActiveControllerLayout(curve: nil) }
        }
        if let trailing = owner.trailingPane { return trailing }
        var frame = page.backdrop.frame
        frame.size.height = max(0, frame.height)
        let trailing = NavigationBarStyle.surface(frame: frame)
        trailing.passesThroughUnpainted = true
        page.view.addSubview(trailing)
        owner.trailingPane = trailing
        return trailing
    }

    private func columns(for page: LoomScreenHost, body: Bool = false) -> NavigationColumns {
        NavigationColumns(width: containerView.bounds.width, leading: slotLeadingInset, trailing: slotTrailingInset, keepLeft: page.stake.keepLeft,
                          rightToLeft: LoomNavigationStage.rightToLeft, reserved: body ? page.trailingInset : nil,
                          hosted: stack.first(where: { $0.pageContent != nil && $0.trailingInset != nil })?.trailingInset)
    }

    var stageGeometry: LoomStageGeometry {
        LoomStageGeometry(width: frame.width, exitX: frame.maxX, slotLeading: slotLeadingInset, slotTrailing: slotTrailingInset)
    }

    private func updateActiveControllerLayout(curve: LoomCurve?) {
        layoutLoomHeaders(for: controller, curve: curve)
        let active = containerOf(controller)
        place(controller, pageFrame(for: controller, .update, top: controller.stake.keepTop()), updating: active, curve: curve)
        for owner in stack where owner !== controller {
            guard let page = existingContainerOf(owner), page.view.superview === containerView else { continue }
            place(owner, pageFrame(for: owner, .update, top: owner.stake.keepTop()), updating: page, curve: curve)
        }
    }

    private(set) var headerOverflow: CGFloat = 0

    private var loomHeaders: [LoomNavigationStage.Header<LoomPlatformView>] {
        headers.ordered.map { .init(view: $0.surface, height: $0.height, realHeight: $0.realHeight) }
    }

    public func hasHeader(_ slot: HeaderSlot) -> Bool { headers.contains(slot) }

    public func showHeader(_ slot: HeaderSlot, view: LoomView, height: CGFloat, realHeight: CGFloat? = nil) {
        let actual = realHeight ?? height
        switch headers.show(view, in: slot, height: height, realHeight: actual) {
        case .unchanged: return
        case .resized: updateActiveControllerLayout(curve: nil)
        case let .entered(replacing: previous):
            let animated = !LoomView.input.reducesMotion
            if let previous { LoomNavigationStage.dismissHeader(previous.surface, height: previous.realHeight, animated: animated) }
            view.frame = columns(for: controller).enteringHeader(height: actual)
            navigationHeadersDidChange(animated: animated, raise: true)
        }
    }

    public func hideHeader(_ slot: HeaderSlot, animated: Bool = true) {
        headerOwners[slot] = nil
        guard let previous = headers.hide(slot) else { return }
        let animated = animated && !LoomView.input.reducesMotion
        LoomNavigationStage.dismissHeader(previous.surface, height: previous.realHeight, animated: animated)
        navigationHeadersDidChange(animated: animated, raise: false)
    }

    private func navigationHeadersDidChange(animated: Bool, raise: Bool) {
        updateActiveControllerLayout(curve: animated ? ContainerLayout.motion("headerCurve", duration: LoomNavigationStage.headerMotion.duration) : nil)
        if raise {
            navigation.stage.raiseHeaders(loomHeaders)
        }
    }

    private func layoutLoomHeaders(for controller: LoomScreenHost, curve: LoomCurve?) {
        let slot = columns(for: controller)
        headerOverflow = navigation.stage.layoutHeaders(
            loomHeaders, x: slot.headerX, width: slot.headerWidth,
            place: { if $0.frame != $1 { LoomViewSlot($0).move(to: $1, curve: curve) } }
        )
    }

    private static func release(_ container: LoomPage<LoomPlatformView>, of controller: LoomScreenHost) {
        container.view.removeFromSuperview()
        if controller.isLoaded(), controller.view.superview?.superview === container.view {
            controller.view.removeFromSuperview()
        }
    }

    func discardContainer(for controller: LoomScreenHost, afterCommit: Bool = false) {
        guard controller.navigationController === self, let container = controller.page else { return }
        controller.page = nil
        controller.pageContent = nil
        guard afterCommit else { return Self.release(container, of: controller) }
        container.view.isHidden = true
        LoomHostCommit.after { Self.release(container, of: controller) }
    }

    private func removeFromStack(_ screen: LoomScreenHost, replacingWith motion: ViewControllerStyle? = nil) {
        switch NavigationRelease(isShown: screen === controller, replacedWith: motion) {
        case .now: discardContainer(for: screen)
        case .afterCommit: discardContainer(for: screen, afterCommit: true)
        case .afterTransition: break
        }
        screen.didRemovedFromStack()
    }

    public override func defaultInitializer() -> LoomNavigationStage {
        barHeight = 0
        containerView.frame = _frameRect
        return containerView
    }

    public var navigationBarLeftPosition: CGFloat = 0 {
        didSet {
            guard controller.isLoaded() else { return }
            controller.syncNavigationBar()
        }
    }

    open override func viewDidLoad() {
        super.viewDidLoad()
        observations.watch(LoomNavigationStage.directionDidChange, of: nil) { [weak self] in self?.interfaceDirectionDidChange() }
        controller._frameRect = pageFrame(for: controller, .load).rect
        if applyAppearOnLoad {
            controller.viewWillAppear(false)
        }
        controller.navigationController = self
        containerView.addSubview(place(controller, pageFrame(for: controller, .load)).view)
        if applyAppearOnLoad {
            DispatchQueue.main.async {
                self.controller.viewDidAppear(false)
            }
        }
    }

    public var barInset: CGFloat { headers.inset }

    open override func viewDidResized(_ size: CGSize) {
        super.viewDidResized(size)
        let top = controller.stake.keepTop()
        layoutLoomHeaders(for: controller, curve: nil)
        guard controller.isLoaded() else { return }
        let active = place(controller, pageFrame(for: controller, .resize, top: top))
        if let tied = controller.tied {
            containerView.addSubview(containerOf(tied).view, positioned: .below, relativeTo: active.view)
            place(tied, pageFrame(for: tied, .tied))
        }
    }

    open override var canBecomeResponder: Bool { false }

    open override func updateContainerContentInsets(_ insets: NSEdgeInsets) {
        super.updateContainerContentInsets(insets)
        for screen in stack.reversed() { screen.updateContainerContentInsets(insets) }
    }

    public func stackInsert(_ controller: LoomScreenHost, at: Int) {
        controller.navigationController = self
        controller.loadViewIfNeeded(bounds)
        navigation.insert(controller, at: at)
    }

    public func push(_ controller: LoomScreenHost, _ animated: Bool = true, style: ViewControllerStyle? = nil, clearStack: Bool = false, while shouldPresent: @escaping () -> Bool = { true }) {
        assert(Thread.isMainThread)
        guard shouldPresent(), pushInterceptor?(controller) != true else { return }
        if controller.abolishWhenNavigationSame, controller.navigationIdentity == self.controller.navigationIdentity { return }
        controller.navigationController = self
        if isMainStack {
            controller.loadViewIfNeeded(headers.mainPage(in: bounds.size, leading: slotLeadingInset, trailing: slotTrailingInset))
        } else {
            controller.loadViewIfNeeded(bounds)
        }
        self.controller.readyToDetach()
        let present = { [weak self] (page: LoomScreenHost, allowed: Bool) in
            guard let self, allowed, shouldPresent() else { return }
            self.cancelPendingPush?()
            var waiting: (() -> Void)? = { [weak self] in
                guard let self, shouldPresent() else { return }
                let plan = NavigationPush(requested: style, animated: animated, depth: self.stack.count, clearsStack: clearStack,
                                          showsDefault: self.controller === self.defaultEmpty, immediate: self.controller.prefersImmediateStackReplacement,
                                          always: self.alwaysAnimate, opensPrimary: self.isPrimary?(page) == true, isMain: self.isMainStack)
                if plan.replacesStack {
                    for removed in self.navigation.replace(with: page, above: self.empty) {
                        self.removeFromStack(removed, replacingWith: plan.style)
                    }
                } else {
                    self.navigation.push(page)
                }
                self.show(page, plan.style)
            }
            let showOnce = { [weak self] in
                guard let show = waiting else { return }
                waiting = nil
                self?.cancelPendingPush = nil
                show()
            }
            let cancelWait = LoomController.waitUntilReady(page, showOnce)
            guard waiting != nil else { return }
            delay(LoomNavigationHost.readinessGrace, closure: showOnce)
            self.cancelPendingPush = { waiting = nil; cancelWait() }
        }
        if isMainStack { self.controller.ableToNextController(controller, present) }
        else { present(controller, true) }
    }

    func show(_ controller: LoomScreenHost, _ requestedStyle: ViewControllerStyle) {
        navigation.locked = true
        let window = hostWindow
        let transition = NavigationTransition(requestedStyle, attached: window != nil, swiping: window.map { LoomView.windowBridge.inLiveSwiping($0) } == true,
                                              leavesStack: self.controller.removeAfterDisapper, keepLeft: self.controller.stake.keepLeft)
        let animated = transition.animated
        let style = transition.style
        if let window, transition.abortsSwipe {
            LoomView.windowBridge.abortSwiping(window)
            navigation.locked = true
        }
        let top = controller.stake.keepTop()
        let previous: LoomScreenHost = self.controller
        controller.navigationController = self
        if let window, previous !== controller, stack.contains(where: { $0 === previous }) {
            navigation.rememberFocus(for: previous, in: containerOf(previous).view, window: window)
        }
        previous.hostedTransition?(controller, style, true)
        controller.hostedTransition?(previous, style, false)
        if previous === controller {
            previous.viewWillDisappear(false)
            previous.viewDidDisappear(false)
            controller.viewWillAppear(false)
            controller.viewDidAppear(false)
            _ = controller.becomeFirstResponder()
            navigation.locked = false
            return
        }
        layoutLoomHeaders(for: controller, curve: nil)
        let plan = pageFrame(for: controller, .show, top: top)
        let keepLeft = plan.keep
        controller.tied = keepLeft > 0 ? previous : nil
        previous.tied = nil
        let popInteractiveInset = navigation.interactiveX
        let incoming = place(controller, plan)
        let outgoing = animated ? containerOf(previous) : existingContainerOf(previous)
        let lock = animated ? controller.hostedTransitionLock : nil
        lock?(true)
        if !animated { LoomLayerTransaction.begin() }
        previous.viewWillDisappear(animated)
        if !animated { outgoing?.view.removeFromSuperview() }
        if transition.removesPrevious { navigation.remove(previous) }
        if animated { controller.viewWillAppear(true) }
        navigation.display(controller, page: incoming, replacing: animated ? outgoing : nil,
            push: style == .push, geometry: stageGeometry, duration: ContainerLayout.metric("motion"), interactiveX: popInteractiveInset,
            updateHeaders: { [weak self] in
                guard let self else { return }
                self.containerView.raiseHeaders(self.loomHeaders)
            }, departed: { [weak self, weak outgoing = outgoing?.view] in
                guard let self else { return }
                if !animated { controller.viewWillAppear(false) }
                switch NavigationDeparture(isInStack: self.stack.contains(where: { $0 === previous }), animated: animated, keepLeft: keepLeft,
                                           previousKeepLeft: previous.stake.keepLeft) {
                case .release: self.discardContainer(for: previous)
                case .detach:
                    outgoing?.stageOpacity = 1
                    outgoing?.removeFromSuperview()
                case .stay: return
                }
                previous.viewDidDisappear(animated)
            }, arrived: { [weak self, weak incoming = incoming.view] in
                guard let self else { return }
                controller.viewDidAppear(animated)
                guard let incoming, let window = self.hostWindow, !self.navigationIsCovered(in: window) else { return }
                _ = controller.becomeFirstResponder()
                self.navigation.restoreFocus(for: controller, in: incoming, window: window, over: controller.firstResponder())
            }, cleanup: { lock?(false) })
        if !animated { LoomLayerTransaction.commit() }
    }

    private func interfaceDirectionDidChange() {
        guard isLoaded() else { return }
        for owner in stack where owner.isLoaded() {
            owner.navigationBarContentDidChange()
        }
        viewDidResized(view.frame.size)
    }

    open override func applyAppearance(_ theme: AnyObject) {
        super.applyAppearance(theme)
        (headerOwners[.call] as? LoomAppearanceView)?.applyAppearance(theme)
        for owner in stack {
            guard let page = existingContainerOf(owner) else { continue }
            (page.backdrop as? LoomAppearanceView)?.applyAppearance(theme)
            page.backdrop.background = owner.backdorColor
            owner.applyPageCorners()
            owner.navigationBarSurface?.update(context: NavigationBarStyle.context())
            owner.syncNavigationBar()
        }
    }

    public func dropWaitingPage() -> Bool {
        defer { cancelPendingPush = nil }
        cancelPendingPush?()
        return cancelPendingPush != nil
    }

    public func back(animated: Bool = true, forceAnimated: Bool = false, animationStyle: ViewControllerStyle = .pop, checkHandler: Bool = true) {
        guard !navigation.holdsBack, let last = stack.last, !checkHandler || last.invokeNavigationBack() else { return }
        guard let target = navigation.previous else {
            doSomethingOnEmptyBack?()
            return
        }
        let style = ContainerLayout.back(animationStyle, animated: animated, empty: isMainStack && target === defaultEmpty, always: alwaysAnimate, forced: forceAnimated)
        navigation.pop()?.didRemovedFromStack()
        show(target, style)
    }

    public var doSomethingOnEmptyBack: (() -> Void)? = nil

    private func destination(_ action: NavigationTarget.Action, _ index: Int? = nil) -> NavigationTarget {
        NavigationTarget(action, index: index, depth: stack.count, locked: isLocked, showsRoot: controller == empty)
    }

    public func to(index: Int? = nil) {
        switch destination(.index, index) {
        case .root: popLoomToRoot(false)
        case .stay: return
        case let .screen(index):
            let target = stack[index]
            for screen in navigation.truncate(to: index + 1) { removeFromStack(screen) }
            show(target, .none)
        }
    }

    public func gotoEmpty(_ animated: Bool = true) {
        if destination(.empty) == .root { popLoomToRoot(animated) }
    }

    public func close(animated: Bool = true) {
        if destination(.close) == .root { popLoomToRoot(animated) }
    }

    private func popLoomToRoot(_ animated: Bool) {
        if stack.first !== empty { navigation.insert(empty, at: 0) }
        for removed in navigation.popToRoot().reversed() { removeFromStack(removed, replacingWith: .pop) }
        show(empty, ContainerLayout.back(.pop, animated: animated))
    }

    public func removeImmediately(_ controller: LoomScreenHost, upNext: Bool = true) {
        switch NavigationRemoval(index: stack.firstIndex(where: { $0 === controller }), depth: stack.count, isRoot: controller === empty, opensNext: upNext) {
        case .ignore: return
        case .returnToRoot: popLoomToRoot(false)
        case let .remove(showsPrevious):
            if showsPrevious, let previousController { show(previousController, .none) }
            navigation.remove(controller)
            removeFromStack(controller)
        }
    }

    public func removeUntil(_ controllerType: LoomScreenHost.Type) {
        let name = loomClassName(controllerType)
        removeUntil { $0.className == name }
    }

    public func removeUntil(_ matches: (LoomScreenHost) -> Bool) {
        for page in navigation.truncate(to: NavigationRemoval.kept(through: stack.firstIndex(where: matches))).reversed() { removeFromStack(page) }
        if let top = stack.last, top !== controller { show(top, .none) }
    }

    public func removeAll() {
        for page in navigation.truncate(to: 0) { discardContainer(for: page) }
    }

    func navigationIsCovered(in window: LoomPlatformWindow) -> Bool {
        if window.isCoveredBySheetOrMenu || LoomView.windowBridge.blocksNavigationSwipe(window) { return true }
        return modalsCoverNavigation(LoomDocumentModal.presented, inside: modal, showsContent: { $0.presentingWindow === window && $0.content != nil }, covers: { $0.isPresented(in: window) })
    }

    open override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        let bridge = LoomView.windowBridge
        if let window = hostWindow {
            let main = isMainStack
            bridge.setKeyHandler(window, self, NavigationKey.commandBack.rawValue, responderPriority, [.command]) { [weak self] _ in
                guard let self, self.acceptsNavigationKey else { return .rejected }
                #if LOOM_PORTABLE
                if self.hostWindow?.system?.isWriting == true { return .rejected }
                #endif
                if self.controller.commandBackKeyPassThrough { return .invokeNext }
                return self.isMainStack ? self.backKeyAction() : self.invokeEmbeddedBack(self.controller.backKeyAction())
            }
            for key in NavigationKey.plain(inMainStack: main) {
                bridge.setKeyHandler(window, self, key.rawValue, key.priority(inMainStack: main, own: responderPriority), nil) { [weak self] _ in
                    guard let self else { return .rejected }
                    if main { return self.perform(key) }
                    guard self.acceptsNavigationKey else { return .rejected }
                    return self.invokeEmbeddedBack(self.dropWaitingPage() ? .invoked : key == .pointerBack ? .rejected : self.controller.escapeKeyAction())
                }
            }
        }
        containerView.onHorizontalSwipe(in: hostWindow) { [weak self] state, animated in
            guard let self, let window = self.hostWindow else { return false }
            return state.navigate(SwipeStage(host: self, window: window), animated: animated)
        }
    }

    private struct SwipeStage: NavigationSwipeStage {
        let host: LoomNavigationHost
        let window: LoomPlatformWindow

        var pageIsMoving: Bool { host.containerOf(host.controller).view.isInMotion }
        var isCovered: Bool { host.navigationIsCovered(in: window) }
        var pointerIsClaimed: Bool {
            let point = window.mouseLocationOutsideOfEventStream
            let hit = window.contentView.flatMap { $0.hitTest($0.convert(point, from: nil)) }
            return LoomSwipeTracker.isConsumed(at: point, startingAt: hit, parent: \.superview)
        }
        var canGoBack: Bool { host.previousController != nil && host.controller.supportSwipes && !host.isLocked }
        var hasOpenSwipe: Bool { host.navigation.interactiveX != nil }

        func announce(_ swipe: LoomSwipeTracker) {
            host.controller.hostedSwipe?(swipe, host.controller, false)
            host.previousController?.hostedSwipe?(swipe, host.controller, true)
        }

        func begin() {
            guard let previous = host.previousController else { return }
            let destination = host.place(previous, host.pageFrame(for: previous, .swipe, fullSlide: host.controller.fullSlideAnimation))
            host.navigation.beginSwipe(active: host.containerOf(host.controller), previous: destination,
                                       distanceThreshold: host.controller.swipeBackUsesDistanceThreshold)
        }

        func track(_ distance: CGFloat) -> CGFloat { host.navigation.trackSwipe(distance, geometry: host.stageGeometry) }
        func unlock() { host.navigation.locked = false }
        func goBack() { host.back(forceAnimated: true, checkHandler: !host.controller.committedSwipeBackBypassesBackHandler) }
        func abort() { LoomView.windowBridge.abortSwiping(window) }

        func settle(animated: Bool) {
            let curve = ContainerLayout.curve("navigationCurve")
            host.navigation.cancelSwipe(geometry: host.stageGeometry, duration: ContainerLayout.metric("motion"), curve: curve == .spring ? nil : curve, animated: animated)
        }
    }

    private func perform(_ key: NavigationKey) -> KeyHandlerResult {
        switch key {
        case .escape: return escapeKeyAction()
        case .submit: return returnKeyAction()
        case .back, .commandBack: return backKeyAction()
        case .next: return nextKeyAction()
        case .pointerBack: return keyRoute.back({ dropWaitingPage() ? .invoked : .rejected }, goBack: { back() })
        }
    }

    private var acceptsNavigationKey: Bool {
        guard let window = hostWindow, view.window === window else { return false }
        return !view.isHiddenOrHasHiddenAncestor && !navigationIsCovered(in: window)
    }

    private func invokeEmbeddedBack(_ result: KeyHandlerResult) -> KeyHandlerResult {
        NavigationKeyRoute.embedded(result, depth: stack.count) { back() }
    }

    open override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        if let window = hostWindow {
            LoomView.windowBridge.removeAllHandlers(window, self)
            LoomView.windowBridge.removeAllHandlers(window, containerView)
        }
    }

    private var keyRoute: NavigationKeyRoute {
        NavigationKeyRoute(locked: navigation.holdsBack, covered: hostWindow.map { navigationIsCovered(in: $0) } ?? false, depth: stack.count)
    }

    open override func backKeyAction() -> KeyHandlerResult {
        isMainStack ? keyRoute.back({ controller.backKeyAction() }, goBack: { back() }) : super.backKeyAction()
    }

    open override func escapeKeyAction() -> KeyHandlerResult {
        isMainStack ? keyRoute.back({ dropWaitingPage() ? .invoked : controller.escapeKeyAction() }, goBack: { back() }) : super.escapeKeyAction()
    }

    open override func nextKeyAction() -> KeyHandlerResult {
        isMainStack ? isLocked ? .invoked : keyRoute.next { controller.nextKeyAction() } : super.nextKeyAction()
    }

    open override func returnKeyAction() -> KeyHandlerResult {
        isMainStack ? controller.returnKeyAction() : super.returnKeyAction()
    }
}
