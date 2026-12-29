import Foundation
import LoomCore
import LoomNavigation

extension LoomHostWindow {
    fileprivate var currentFocus: LoomFocusReturn { LoomFocusReturn(focusTarget, host: focusedHost) }
    public func focusRestorer() -> () -> Bool {
        let saved = currentFocus
        return { [weak self] in
            guard let self, let target = saved.target(in: self, allowing: { _ in true }) else { return false }
            return self.focus(target)
        }
    }
}

public protocol LoomMorphLiveLandingSource: AnyObject {
    var morphLandingLayer: LoomPlatformLayer? { get }
}

public protocol LoomMorphCornerProviding: AnyObject {
    var morphCornerRadius: CGFloat { get }
    var morphCorners: LoomPlatformCorners { get }
}

public protocol LoomDocumentModalContent: AnyObject {
    var view: LoomPlatformView { get }
    var modalFrame: CGRect { get set }
    var modalSize: CGSize { get }
    var modalTraits: LoomDocumentModal.Traits { get }
    var modalCornerRadius: CGFloat { get }
    var modalBackgroundColor: LoomColor? { get }
    func modalChrome(bounds: CGSize) -> LoomDocumentModal.Chrome
    func modalAttach(_ modal: LoomDocumentModal?, window: LoomHostWindow)
    func modalLoad()
    func modalWhenReady(_ ready: @escaping () -> Void) -> () -> Void
    func modalWillAppear()
    func modalDidAppear(_ animated: Bool)
    func modalWillDisappear()
    func modalDidDisappear()
    func modalMeasure(_ size: CGSize)
    func modalLayout(_ frame: CGRect, duration: Double?, curve: String)
    func modalDidResize(_ size: CGSize, animated: Bool)
    func modalPerform(_ action: String, _ arguments: [Value], in modal: LoomDocumentModal) -> LoomDocumentModal.KeyResult?
    func modalFirstResponder() -> LoomFocusTarget?
}

public extension LoomDocumentModalContent {
    func modalAttach(_ modal: LoomDocumentModal?, window: LoomHostWindow) {}
    func modalLoad() {}
    func modalWhenReady(_ ready: @escaping () -> Void) -> () -> Void { ready(); return {} }
    func modalWillAppear() {}
    func modalDidAppear(_ animated: Bool) {}
    func modalWillDisappear() {}
    func modalDidDisappear() {}
    func modalMeasure(_ size: CGSize) {}
    func modalDidResize(_ size: CGSize, animated: Bool) {}
}

extension LoomDocumentModal {
    public struct Chrome {
        public var document: Document
        public var state: [String: Value]
        public var context: LoomUIContext
        public var images: [String: LoomPixelImage]
        public var footerView: LoomPlatformView?

        public init(document: Document, state: [String: Value], context: LoomUIContext, images: [String: LoomPixelImage] = [:], footerView: LoomPlatformView? = nil) {
            self.document = document
            self.state = state
            self.context = context
            self.images = images
            self.footerView = footerView
        }
    }

    public struct Bindings: ModalInputHandlers {
        public var responder: (() -> LoomPlatformResponder?)?
        public var any: (() -> KeyResult)?
        public var escape: (() -> KeyResult)?
        public var enter: (() -> KeyResult)?
        public var pointer: (() -> KeyResult)?
        public var closingPress: (() -> Void)?
    }

    public struct Region {
        public let view: LoomPlatformView
        public let rect: CGRect
        public let cornerRadius: CGFloat
        public let onHold: ((Bool) -> Void)?
        public let landingLayer: (() -> LoomPlatformLayer?)?

        public init(view: LoomPlatformView, rect: CGRect, cornerRadius: CGFloat = 0, onHold: ((Bool) -> Void)? = nil, landingLayer: (() -> LoomPlatformLayer?)? = nil) {
            self.view = view
            self.rect = rect
            self.cornerRadius = cornerRadius
            self.onHold = onHold
            self.landingLayer = landingLayer
        }

        public init(host: LoomHost, rect: CGRect, cornerRadius: CGFloat = 0, onHold: ((Bool) -> Void)? = nil, landing: (() -> LoomHostLayer?)? = nil) {
            self.init(view: host.appKitView ?? LoomPlatformView(), rect: rect, cornerRadius: cornerRadius, onHold: onHold, landingLayer: landing.map { layer in { layer()?.appKitLayer } })
        }
    }

    public enum Dismissal: Equatable {
        case common
        case noMorph
        case noneDelayed(duration: CGFloat)
        case animateBackground
        case scaleToRect(CGRect, LoomPlatformView)
        case scaleLayerToRect(CGRect, LoomPlatformLayer, LoomPlatformView, CGRect)
    }

    public struct MorphRequest {
        public var opening: Bool
        public var host: LoomPlatformView
        public var liveContent: LoomPlatformView
        public var restore: (LoomPlatformView) -> Void
        public var image: LoomPixelImage?
        public var background: LoomColor?
        public var borderWidth: CGFloat
        public var borderColor: LoomColor?
        public var cornerRadius: CGFloat
        public var controlCornerRadius: CGFloat
        public var controlCorners: LoomPlatformCorners
        public var control: CGRect
        public var modal: CGRect
        public var liveControl: (layer: LoomPlatformLayer, host: LoomPlatformView)?
        public var startingFrame: CGRect?
        public var completion: () -> Void
    }

    struct PlatformHost {
        let morph: (MorphRequest) -> LoomDocumentModalMorphing?
        let hold: (LoomPlatformView) -> () -> Void
        let arrowCursor: () -> Void
        let prepare: ([LoomPlatformView], () -> Void) -> () -> Void
        let controlShape: (LoomPlatformView) -> (radius: CGFloat, corners: LoomPlatformCorners)
    }

    public struct Host {
        public var bind: (LoomPlatformWindow, NSObject, Bindings, LoomDocumentModalContent) -> Void
        public var unbind: (LoomPlatformWindow, NSObject) -> Void
        public var inset: (LoomPlatformWindow) -> CGFloat
        public var reduceMotion: () -> Bool
        public var morph: (MorphRequest) -> LoomDocumentModalMorphing?
        public var controlImage: (LoomPlatformView, CGRect?) -> LoomPixelImage?
        public var displayedBounds: (LoomPlatformView) -> CGRect
        public var controlShape: (LoomPlatformView) -> (radius: CGFloat, corners: LoomPlatformCorners)
        public var hold: (LoomPlatformView) -> () -> Void
        public var snapshot: () -> (image: LoomPixelImage, screenRect: CGRect)?
        public var overlayRoot: (LoomPlatformView) -> Bool
        public var floatsAbove: (LoomPlatformView) -> Bool
        public var arrowCursor: () -> Void
        public var prepare: ([LoomPlatformView], () -> Void) -> () -> Void

        public init() {
            bind = LoomDocumentModal.monitorKeys
            unbind = LoomDocumentModal.removeMonitor
            inset = { _ in 0 }
            let platform = LoomDocumentModal.platform
            reduceMotion = { LoomModalMorph.reduceMotion() }
            (morph, hold, arrowCursor, prepare, controlShape) = (platform.morph, platform.hold, platform.arrowCursor, platform.prepare, platform.controlShape)
            controlImage = { view, rect in rect.map { LoomModalMorph.controlImage(view, rect: $0) } ?? LoomModalMorph.controlImage(view) }
            displayedBounds = { LoomModalMorph.displayedBounds($0) }
            overlayRoot = LoomModalView.isOverlayRoot
            floatsAbove = { LoomModalView.floatsAboveModals($0) }
            snapshot = { LoomModalMorphContext.consumeSnapshot().map { ($0.image, $0.screenRect) } }
        }
    }

    public convenience init(content: LoomDocumentModalContent, window: LoomPlatformWindow, animated: Bool = true, isOverlay: Bool = false, appear: LoomModalView.Appear = .bottomToCenter, parentView: LoomPlatformView? = nil, morphSource: (() -> LoomPlatformView?)? = nil, morphSnapshot: (image: LoomPixelImage, screenRect: CGRect)? = nil, morphRegion: (() -> Region?)? = nil, hostState: AnyObject? = nil) {
        self.init(content: content, stage: LoomModalStage(window: window, parentView: parentView, source: morphSource, region: morphRegion),
                  animated: animated, isOverlay: isOverlay, appear: appear, morphSnapshot: morphSnapshot, hostState: hostState)
    }

    public var presentingWindow: LoomPlatformWindow { stage.window }
    public var parentView: LoomPlatformView? { stage.parentView }
    public var containerView: LoomPlatformView { rootView.containerHost }

    public var presents: ((LoomPlatformWindow) -> Bool)? {
        get { stage.presents }
        set { stage.presents = newValue }
    }

    public func isPresented(in window: LoomPlatformWindow) -> Bool {
        presentingWindow === window || presents?(window) == true
    }

    public static func isOverlayRoot(_ view: LoomPlatformView) -> Bool {
        LoomDocumentModalView.of(view)?.isOverlay == true
    }

    public static func accessibilityChildren(of view: LoomPlatformView) -> [LoomPlatformView]? {
        let subviews = view.subviews
        for modal in presented.reversed() where modal.parentView == nil && modal.presentingWindow.contentView === view {
            let root = modal.rootView
            if let visible = accessibilityChildren(in: subviews, root: root.view, passive: !modal.blocksContentInteraction,
                                                   hidden: root.view.isHidden, content: modal.content?.view) {
                return visible
            }
        }
        return nil
    }
}

public final class LoomDocumentModal: NSObject {
    public static var host = Host()
    public static let stackDidChange = Notification.Name("ModalStackDidChange")

    private static var stack = ModalStack<LoomDocumentModal>()

    public static var presented: [LoomDocumentModal] { stack.presented }

    public private(set) var content: LoomDocumentModalContent?
    public let rootView: LoomDocumentModalView
    let stage: LoomModalStage
    public let animated: Bool
    public let isOverlay: Bool
    public let blocksContentInteraction: Bool
    public private(set) var isClosing = false
    private var hasAppeared = false
    private var coversWindow = false { didSet { if coversWindow != oldValue { stage.root.map { Self.refreshPlayback(in: $0) } } } }
    private var previousFocus: LoomFocusReturn?
    private weak var previousOwner: AnyObject?
    public var attachment: AnyObject?
    public var hostState: AnyObject?

    private let appear: LoomModalView.Appear
    private let morphSnapshot: (image: LoomPixelImage, screenRect: CGRect)?
    private var morph: LoomDocumentModalMorphing?
    private var releaseHold: (() -> Void)?
    private var heldRegionLands = false
    private var morphOrigin = ModalMorphOrigin<LoomPixelImage, LoomPlatformCorners, ModalLiveControl>()
    private var contentSize: CGSize
    private var layerMotion: Double?
    private var awaitedLayout: (() -> Void)?
    private let readiness = DocumentModalReadiness()

    public var size: CGSize { contentSize }

    init(content: LoomDocumentModalContent, stage: LoomModalStage, animated: Bool, isOverlay: Bool, appear: LoomModalView.Appear, morphSnapshot: (image: LoomPixelImage, screenRect: CGRect)?, hostState: AnyObject?) {
        (self.stage, self.hostState, self.content) = (stage, hostState, content)
        (self.appear, self.morphSnapshot) = (appear, morphSnapshot)
        (self.animated, self.isOverlay) = (animated, isOverlay)
        let traits = content.modalTraits, bindings = Self.bindings(traits, overlay: isOverlay)
        blocksContentInteraction = bindings["blocks"] == .bool(true)
        let root = Self.root(stage.bounds ?? content.modalFrame, stage, content)
        content.modalFrame = root.frame("initial")
        let rootFrame = root.frame("rect")
        rootView = LoomDocumentModalView(frame: rootFrame, chrome: content.modalChrome(bounds: rootFrame.size))
        rootView.isPassivePreview = bindings["preview"] == .bool(true)
        contentSize = content.modalSize
        super.init()
        content.modalAttach(self, window: stage.window)
        rootView.isOverlay = isOverlay
        rootView.redirectsMouse = traits.redirectsMouse
        rootView.outline = root.dimension("corner")
        rootView.onUpdate = { [weak self] in self?.chromeUpdated() }
        rootView.onEvent = { [weak self] event, args in
            _ = self?.route(event, args)
        }
        if !traits.contentBelow {
            rootView.contentView.addHost(content.view)
            rootView.refreshContent()
        } else {
            content.modalLoad()
        }
        let bindingConfig = LoomDocumentModalBindingConfig(bindings)
        func handler(_ event: String) -> (() -> KeyResult)? {
            guard bindingConfig.enabled(event) else { return nil }
            return { [weak self] in self?.route(event) ?? bindingConfig.fallback(for: event) }
        }
        var keys = Bindings(any: handler("any"), escape: handler("escape"), enter: handler("enter"), pointer: handler("pointer"))
        if bindingConfig.responder {
            keys.responder = { [weak content] in content?.modalFirstResponder() as? LoomPlatformResponder }
        }
        Self.host.bind(stage.window, self, keys, content)
        Self.stack.push(self)
        NotificationCenter.default.post(name: Self.stackDidChange, object: stage.window)
    }

    deinit {
        releaseSource()
        readiness.cancel()
        if !isClosing { unregister(animated: false) }
    }

    public func route(_ event: String, _ args: [Value] = []) -> KeyResult {
        guard let content else { return .invokeNext }
        let mayCancel = !isClosing && ["escape", "background", "cancel"].contains(event)
        defer { if mayCancel, isClosing, previousFocus != nil { handBackKeyboard() } }
        return Self.route(event, traits: content.modalTraits, isClosing: isClosing, footer: rootView.value("footer")) {
            content.modalPerform($0, args, in: self)
        }
    }

    private static func root(_ bounds: CGRect, _ stage: LoomModalStage, _ content: LoomDocumentModalContent) -> LoomRecord {
        root(bounds, inset: host.inset(stage.window), fullScreen: content.modalTraits.fullScreen, initial: content.modalFrame)
    }

    private static func focusOwner(_ host: LoomFocusHost?) -> AnyObject? {
        (host as? LoomView)?.documentTextInput ?? host
    }

    package static func allowsKeys(_ view: LoomView) -> Bool {
        guard let window = view.window else { return true }
        return stack.last { $0.blocksContentInteraction && $0.isPresented(in: window) }?.contains(view) ?? true
    }

    private var activeModal: LoomDocumentModal? {
        Self.stack.last { $0.blocksContentInteraction && $0.isPresented(in: stage.window) }
    }

    private func contains(_ host: LoomFocusHost) -> Bool {
        host.isInside(rootView.view) || content.map { host.isInside($0.view) } == true
    }

    private var canReturnFocus: Bool {
        guard let target = stage.window.focusTarget, target !== stage.window else { return true }
        return stage.window.currentFocus.host.map(contains) == true
    }

    private func returnFocus() {
        guard let focus = previousFocus else { return }
        previousFocus = nil
        guard stage.window.isKeyWindow, canReturnFocus, let previousOwner, Self.focusOwner(focus.host) === previousOwner,
              let target = focus.target(in: stage.window, allowing: { activeModal?.contains($0) ?? true }) else { return }
        stage.focus(target)
    }

    public func handBackKeyboard() {
        guard isClosing else { return }
        Self.host.unbind(stage.window, self)
        bindClosing { .invoked }
        returnFocus()
    }

    private func bindClosing(enter: (() -> KeyResult)? = nil) {
        guard let content else { return }
        Self.host.bind(stage.window, self, Bindings(enter: enter, closingPress: { [weak self] in self?.finishClosing() }), content)
    }

    private func detach() {
        Self.host.unbind(stage.window, self)
        content?.view.removeFromSuperview()
        content?.modalDidDisappear()
        content?.modalAttach(nil, window: stage.window)
        returnFocus()
        content = nil
        stage.presents = nil
        attachment = nil
    }

    public func resize(to size: CGSize, animated: Bool = true, values extra: [String: Value] = [:]) {
        guard let content else { return }
        let resize = Resize(to: size, animated: animated, morphOpening: morph?.isOpening == true)
        contentSize = resize.size
        apply(Self.resizeValues(extra, size: contentSize), animate: resize.animates, resizing: true)
        content.modalDidResize(contentSize, animated: resize.animates)
    }

    public func apply(_ values: [String: Value], animate: Bool = false, resizing: Bool = false) {
        guard content != nil else { return }
        let style = Self.metrics
        let duration = Double(style.dimension("resize"))
        let curveName = style.layoutName("resizeCurve")
        let curve = LoomCurve(kind: .timing(curveName), duration: duration, delay: 0)
        let before = rootView.pageFrame.size
        rootView.set(values, animation: animate ? (duration, curve) : nil)
        if rootView.loomView.isUpdating {
            awaitedLayout = { [weak self] in self?.layOut(from: before, resizing: resizing, duration: animate ? duration : nil, curveName) }
        } else {
            layOut(from: before, resizing: resizing, duration: animate ? duration : nil, curveName)
        }
    }

    static func covers(_ view: LoomPlatformView) -> Bool {
        stack.contains { $0.coversWindow && $0.rootView.view.lies(over: view) }
    }

    private static func refreshPlayback(in host: LoomHost) {
        for view in host.childHosts { refreshPlayback(in: view) }
        (host as? LoomView)?.refreshInlinePlayback()
    }

    private func updateCover() {
        let inset = Self.host.inset(stage.window)
        coversWindow = hasAppeared && !isClosing && stage.bounds.map { rootView.hides($0.insetBy(dx: inset, dy: inset)) } == true
    }

    private func chromeUpdated() {
        updateCover()
        guard let layOut = awaitedLayout else { return }
        if !rootView.loomView.hasPendingUpdate { awaitedLayout = nil }
        layOut()
    }

    private func layOut(from before: CGSize, resizing: Bool, duration: Double?, _ curveName: String) {
        guard let content, let relayout = Relayout(from: before, to: rootView.pageFrame.size, contentSize: content.view.frame.size, resizing: resizing,
                                                   duration: duration, morphOpening: morph?.isOpening == true) else { return }
        if relayout.retargetsMorph { morph?.retarget(to: rootView.containerFrame, contentSize: rootView.clipFrame.size) }
        content.modalLayout(relayout.frame, duration: relayout.duration, curve: curveName)
        rootView.refreshContent()
    }

    public func show() {
        guard let content else { return }
        readiness.start(content.modalWhenReady) { [weak self] in
            guard let self, let content = self.content else { return }
            if !self.rootView.isPassivePreview { Self.host.arrowCursor() }
            self.present(content)
        }
    }

    public func dismiss(_ dismissal: Dismissal = .common, before: (() -> Void)? = nil) {
        let dismissKind: LoomDocumentModalDismissKind
        switch dismissal {
        case .common: dismissKind = .common
        case .noMorph: dismissKind = .noMorph
        case let .noneDelayed(duration): dismissKind = .noneDelayed(duration)
        case .animateBackground: dismissKind = .animateBackground
        case .scaleToRect: dismissKind = .scaleToRect
        case .scaleLayerToRect: dismissKind = .scaleLayerToRect
        }
        guard let closing = Closing(dismissKind, isClosing: &isClosing) else { return }
        if activeModal !== self || !canReturnFocus { previousFocus = nil }
        closing.begin(readiness: readiness, unbind: { Self.host.unbind(stage.window, self) },
                      passive: rootView.isPassivePreview, bindClosingPress: { bindClosing() },
                      willDisappear: { content?.modalWillDisappear() }, unregister: unregister, before: before)
        let background = rootView
        let plan = closing.landing(traits: content?.modalTraits, animated: animated, reduced: Self.host.reduceMotion(),
                                   layerMotion: layerMotion, hasSource: stage.hasSource, hasRegion: stage.hasRegion)
        if plan["stored"] == .bool(true), let landing = morphOrigin.landing(on: landingControl(plan), container: rootView.containerHost.frame) {
            let liveControl = landing.live
            if liveControl == nil {
                rootView.play("dismiss", [.string("morph"), .null])
            }
            let border = morphBorder
            let startingFrame = liveControl != nil ? morph?.presentedOpeningFrame : nil
            morph?.cancel()
            rootView.isMorphing = true
            rootView.set(["morphing": .bool(true)])
            let request = MorphRequest(opening: false, host: rootView.loomView, liveContent: rootView.containerHost, restore: { [weak self] view in self?.restoreContainer(view) },
                image: landing.image, background: content?.modalBackgroundColor, borderWidth: border.width, borderColor: border.color,
                cornerRadius: content?.modalCornerRadius ?? Self.metrics.dimension("morphCorner"), controlCornerRadius: landing.shape.radius, controlCorners: landing.shape.corners,
                control: landing.shape.rect, modal: rootView.containerFrame, liveControl: liveControl.map { ($0.layer, $0.host) }, startingFrame: startingFrame, completion: { [weak self, weak background] in
                    guard let self else {
                        background?.view.removeFromSuperview()
                        return
                    }
                    self.morph = nil
                    if liveControl != nil {
                        self.finishClosing()
                        return
                    }
                    self.releaseSource()
                    background?.play("dismiss", [.string("morphEnd"), .null], moving: [.chrome], holdsLastFrame: true) { [weak background] in
                        background?.view.removeFromSuperview()
                    }
                    self.detach()
                })
            morph = Self.host.morph(request)
            if morph == nil {
                rootView.isMorphing = false
            }
            return
        }
        let action = LoomDocumentModalDismissAction.decide(isLiveLandingSource: stage.held is LoomMorphLiveLandingSource, heldRegionLands: heldRegionLands, dismissal: closing.kind, layerMotion: layerMotion)
        let (backgroundAction, flight) = switch action {
        case let .cancelLiveMorph(background, flight), let .animate(background, flight): (background, flight)
        }
        if case .cancelLiveMorph = action {
            morph?.cancel()
            morph = nil
        }
        releaseSource()
        let leave = { [weak self, weak background] in
            background?.view.removeFromSuperview()
            self?.detach()
        }
        switch backgroundAction {
        case let .delayed(duration):
            DispatchQueue.main.asyncAfter(deadline: .now() + Double(duration), execute: leave)
        case let .common(motion):
            background.play("dismiss", [.string("common"), motion.map(Value.double) ?? .null], moving: [.chrome, .box], holdsLastFrame: true, completion: leave)
        }
        switch flight {
        case .none: break
        case .scaleView:
            guard case let .scaleToRect(rect, contentView) = dismissal else { break }
            background.fly(contentView, to: rect)
        case .scaleLayer:
            guard case let .scaleLayerToRect(destination, layer, source, sourceRect) = dismissal else { break }
            background.fly(layer, from: sourceRect, of: source, to: destination)
        }
    }

    private var morphBorder: (width: CGFloat, color: LoomColor?) {
        guard let style = rootView.loomView.visualStyle(ofElement: "modal.container"), let ref = style.borderColor else { return (0, nil) }
        let color = rootView.loomView.theme.color(ref, default: "clear")
        guard let width = Self.morphBorder(borderWidth: style.borderWidth, alpha: color.alpha) else { return (0, nil) }
        return (width, color)
    }

    private func restoreContainer(_ view: LoomHost) {
        rootView.isMorphing = false
        rootView.reattachContainer(view)
        rootView.set(["morphing": .bool(false)])
    }

    private func finishClosing() {
        morph?.cancel()
        morph = nil
        releaseSource()
        rootView.view.removeFromSuperview()
        detach()
    }

    private func releaseSource() {
        let release = releaseHold
        releaseHold = nil
        heldRegionLands = false
        stage.letGo()
        release?()
    }

    private func unregister(animated: Bool) {
        coversWindow = false
        Self.syncBackdrops(among: Self.presented, in: stage.window, changing: self, closing: true, animated: animated)
        Self.stack.remove(self)
        if isClosing, activeModal != nil { returnFocus() }
        NotificationCenter.default.post(name: Self.stackDidChange, object: stage.window)
    }

    private func landingControl(_ plan: LoomRecord) -> ModalMorphOrigin<LoomPixelImage, LoomPlatformCorners, ModalLiveControl>.Control? {
        morphOrigin.control(usesSource: plan["source"] == .bool(true), usesRegion: plan["region"] == .bool(true)) {
            stage.morphCandidate().map { .init(view: $0, isHeld: $0 === stage.held, in: rootView.loomView, shape: Self.host.controlShape) }
        } region: {
            stage.morphRegionCandidate().map { .init(region: $0, isHeld: heldRegionLands, in: rootView.loomView) }
        }
    }

    private func startMorph(from rect: CGRect, image: LoomPixelImage?, cornerRadius: CGFloat, corners: LoomPlatformCorners) {
        guard let content else { return }
        let border = morphBorder
        rootView.isMorphing = true
        rootView.set(["morphing": .bool(true)])
        let request = MorphRequest(opening: true, host: rootView.loomView, liveContent: rootView.containerHost, restore: { [weak self] view in self?.restoreContainer(view) },
            image: image, background: content.modalBackgroundColor, borderWidth: border.width, borderColor: border.color,
            cornerRadius: content.modalCornerRadius, controlCornerRadius: cornerRadius, controlCorners: corners,
            control: rect, modal: rootView.containerFrame, liveControl: nil, startingFrame: nil, completion: { [weak self] in
                self?.morph = nil
            })
        morph = Self.host.morph(request)
        if LoomDocumentModalCandidatePolicy.shouldRestoreLiveContainer(morphStarted: morph != nil) {
            restoreContainer(rootView.containerHost)
        }
    }

    private func applySize(_ mode: String, _ size: CGSize) {
        switch LoomDocumentModalSizeMode(mode) {
        case .measure: content?.modalMeasure(size)
        case .window: resize(to: size, animated: false)
        case .clip: resize(to: rootView.clipFrame.size, animated: false)
        case .none: break
        }
    }

    public static var layerDuration: Double?

    private func present(_ content: LoomDocumentModalContent) {
        guard let view = stage.root else { return }
        let window = stage.window
        let presentation = Presentation(appear, traits: content.modalTraits, animated: animated, reduced: Self.host.reduceMotion(),
                                        overlay: isOverlay, layerDuration: Self.layerDuration, hasSource: stage.hasSource, hasRegion: stage.hasRegion)
        let plan = presentation.plan
        let contentView = content.view
        func revealStandaloneContent() {
            let revealContent = Self.host.prepare([contentView]) {
                view.addHost(contentView)
                let placement = Self.evaluate("modalStandalone", [Self.rectValue(view.frame), Self.rectValue(contentView.frame)])
                contentView.place(at: placement.frame("rect").origin)
            }
            revealContent()
            if animated {
                rootView.play("reveal", [], moving: [.content], content: contentView)
            }
        }
        presentation.prepare(standalone: revealStandaloneContent, root: Self.root(view.bounds, stage, content),
                             willAppear: content.modalWillAppear) { root in
            rootView.frame = root.frame("rect")
            rootView.outline = root.dimension("corner")
        } measure: {
            content.modalMeasure(rootView.bounds.size)
        }
        if rootView.loomView.hasPendingUpdate {
            LoomDocumentModalView.joinRunLoopCommit()
            rootView.loomView.updateNow()
        }
        rootView.containerHost.frame = rootView.containerFrame
        applySize(plan.layoutName("initial"), rootView.bounds.size)
        layerMotion = plan["layer"]?.asDouble
        let morphSourceView = plan["source"] == .bool(true) ? stage.morphCandidate() : nil
        let sourceRegion = LoomDocumentModalCandidatePolicy.shouldSelectRegion(hasSourceView: morphSourceView != nil, regionPlanEnabled: plan["region"] == .bool(true)) ? stage.morphRegionCandidate() : nil
        let morphStaticSource = plan["snapshot"] == .bool(true) ? morphSnapshot ?? Self.host.snapshot() : nil
        rootView.onParentResize = { [weak self] size in self?.applySize(plan.layoutName("resize"), size) }

        let belowView = stage.insertionAnchor(in: view, isOverlay: isOverlay)

        let background = rootView
        let presentedContainer = containerView
        let revealBackground = Self.host.prepare([background.view]) {
            view.addHost(background.view, below: belowView)
            Self.syncBackdrops(among: Self.presented, in: window, changing: self, closing: false, animated: animated)
        }
        if let morphSourceView {
            let sourceRect = rootView.loomView.convert(morphSourceView.bounds, from: morphSourceView)
            let displayedRect = rootView.loomView.convert(Self.host.displayedBounds(morphSourceView), from: morphSourceView)
            let sourceImage = Self.host.controlImage(morphSourceView, nil)
            let shape = Self.host.controlShape(morphSourceView)
            morphOrigin.opened(from: .init(rect: sourceRect, radius: shape.radius, corners: shape.corners), image: sourceImage, landsLive: morphSourceView is LoomMorphLiveLandingSource)
            startMorph(from: displayedRect, image: sourceImage, cornerRadius: shape.radius, corners: shape.corners)
        } else if let sourceRegion {
            let sourceRect = rootView.loomView.convert(sourceRegion.rect, from: sourceRegion.view)
            let sourceImage = Self.host.controlImage(sourceRegion.view, sourceRegion.rect)
            morphOrigin.opened(from: .init(rect: sourceRect, radius: sourceRegion.cornerRadius, corners: LoomModalMorph.allCorners), image: sourceImage, landsLive: sourceRegion.landingLayer != nil)
            startMorph(from: sourceRect, image: sourceImage, cornerRadius: sourceRegion.cornerRadius, corners: LoomModalMorph.allCorners)
        } else if let morphStaticSource {
            let sourceRect = stage.rect(fromScreen: morphStaticSource.screenRect, in: rootView.loomView)
            startMorph(from: sourceRect, image: morphStaticSource.image, cornerRadius: 0, corners: LoomModalMorph.allCorners)
        }
        presentation.reveal(standalone: revealStandaloneContent, passive: rootView.isPassivePreview, focusController: { controller in
            previousFocus = stage.window.currentFocus
            previousOwner = Self.focusOwner(previousFocus?.host)
            stage.focus(controller ? content.modalFirstResponder() : nil)
        }, didAppear: content.modalDidAppear, background: revealBackground,
            morphs: morph != nil,
            frame: presentedContainer.frame) { body in
            background.play("present", [body, layerMotion.map(Value.double) ?? .null], moving: [.chrome, .box]) { [weak self] in
                guard let self, LoomDocumentModalCandidatePolicy.shouldDeliverDidAppear(isClosing: self.isClosing) else { return }
                self.content?.modalDidAppear(true)
                self.hasAppeared = true
                self.updateCover()
            }
        }
        if !animated {
            hasAppeared = true
            updateCover()
        }
        switch LoomDocumentModalCandidatePolicy.postMorphHold(morphStarted: morph != nil, hasSourceView: morphSourceView != nil, hasRegionHold: sourceRegion?.onHold != nil) {
        case .sourceView:
            if let morphSourceView { releaseHold = stage.hold(morphSourceView) }
        case .region:
            if let onHold = sourceRegion?.onHold {
                releaseHold = { onHold(false) }
                heldRegionLands = sourceRegion?.landingLayer != nil
                onHold(true)
            }
        case .none:
            break
        }
    }

    private static var monitors = ModalInputMonitors()

    static func monitorKeys(_ window: LoomHostWindow, _ owner: NSObject, _ bindings: Bindings, _ content: LoomDocumentModalContent) {
        monitors.replace(for: owner) {
            LoomView.input.monitor([.keyDown, .primaryDown, .secondaryDown]) { [weak window, weak owner] event in
                guard let window, let owner = owner as? LoomDocumentModal, let input = Input(event, in: window),
                      stack.receives(input, owner, in: window) else { return false }
                return bindings.consumes(input, composing: window.isComposing)
            }
        }
    }

    static func removeMonitor(_ window: LoomHostWindow, _ owner: NSObject) {
        monitors.remove(for: owner)
    }
}

extension LoomDocumentModal: DocumentModalMember {
    var hostWindow: LoomHostWindow { stage.window }
    var isPassive: Bool { rootView.isPassivePreview }
    var isAttached: Bool { rootView.view.isPlaced }
    func state(_ key: String) -> Value? { rootView.value(key) }
    func showBlur(_ shown: Value) { rootView.set(["blurShown": shown]) }
    func handOver(_ arguments: [Value]) { rootView.play("handOver", arguments) }
}
