import Foundation
import LoomCore

public protocol LoomMorphHoldObserving: AnyObject {
    func morphHoldDidChange(_ isHeld: Bool)
}

public protocol LoomFloatingAboveModals: AnyObject {}

public protocol LoomDocumentModalMorphing: AnyObject {
    var isOpening: Bool { get }
    var presentedOpeningFrame: CGRect? { get }
    func retarget(to modal: CGRect, contentSize: CGSize)
    func cancel()
}

extension LoomModalView {
    public typealias Appear = LoomModalAppear

    public struct Options: OptionSet {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }

        public static let overlay = Options(rawValue: 1)
        public static let contentBelowBackground = Options(rawValue: 2)
        public static let redirectMouseAfterClosing = Options(rawValue: 4)
        public static let preserveFocus = Options(rawValue: 8)
    }

    public enum SheetEdge: String {
        case top, bottom, center
    }
}

protocol ModalAnchor: AnyObject {
    var transient: Bool { get }
}

extension LoomModalView {
    public struct Style {
        public var sheet: SheetEdge?
        var anchor: ModalAnchor?
        public var dim: LoomColor?
        public var background: LoomColor?
        public var border: LoomColor?
        public var cornerRadius: CGFloat
        public var inset: CGFloat
        public var fullScreen: Bool
        public var visualEffect: Bool
        public var closable: Bool
        public var shadow: Bool

        public init(dim: LoomColor? = .loomSRGB(red: 0, green: 0, blue: 0, alpha: 0.6), background: LoomColor? = nil, border: LoomColor? = nil, cornerRadius: CGFloat = LoomModalViewPlan.defaultCornerRadius,
                    inset: CGFloat = 0, fullScreen: Bool = false, visualEffect: Bool = false, closable: Bool = true, shadow: Bool = true, sheet: SheetEdge? = nil) {
            (self.sheet, self.dim, self.background, self.border) = (sheet, dim, background, border)
            (self.cornerRadius, self.inset, self.fullScreen) = (cornerRadius, inset, fullScreen)
            (self.visualEffect, self.closable, self.shadow) = (visualEffect, closable, shadow)
        }

        func traits(_ options: Options) -> ModalTraits {
            ModalTraits(options: options, fullScreen: fullScreen, visualEffect: visualEffect, bordered: border != nil, closable: closable,
                        dimAlpha: dim?.alpha, sheet: sheet, anchored: anchor != nil, transient: anchor?.transient != false)
        }
    }

    public enum Disappear: Equatable {
        case common
        case noneDelayed(TimeInterval)
        case noMorph
        case scaleToRect(CGRect, LoomPlatformView)

        var request: ModalClosing.Request {
            switch self {
            case .common: return .common
            case .noMorph: return .withoutMorph
            case let .noneDelayed(delay): return .after(delay)
            case let .scaleToRect(rect, _): return .flight(to: rect)
            }
        }

        var flyingView: LoomPlatformView? {
            guard case let .scaleToRect(_, view) = self else { return nil }
            return view
        }
    }

    public var options: Options { state.traits.options }
    public var key: String? { state.key }
    public var isClosing: Bool { state.isClosing }
    public var isPresented: Bool { isShown }
    public var containerFrame: CGRect { surfaces.container.frame }

    static var stack = ModalStack<LoomModalView>()
    public static var windowRedirect: ((LoomPlatformWindow) -> LoomPlatformWindow)?
    public static var parentViewRedirect: ((LoomPlatformWindow) -> LoomPlatformView?)?
    public static var installWindowEscapeHandler: ((LoomPlatformWindow, @escaping () -> Void) -> (() -> Void)?)?
    public static var isExternalOverlayRoot: ((LoomPlatformView) -> Bool)?
    public static var floatsAboveModals: (LoomPlatformView) -> Bool = { $0 is LoomFloatingAboveModals }

    static var allCorners: LoomPlatformCorners { LoomModalMorph.allCorners }
    static var reduceMorph: () -> Bool { LoomModalMorph.reduceMotion }
    static var currentSource: (() -> ModalViewSurface?)? { LoomModalMorphContext.current.map(ModalViewSurface.source) }
    static func takeOwner() -> ModalViewSurface? { LoomModalMorphContext.consumeOwner().map { ModalViewSurface.of($0) } }
    static func takeSnapshot() -> (image: LoomPixelImage, screenRect: CGRect)? { LoomModalMorphContext.consumeSnapshot().map { ($0.image, $0.screenRect) } }
    var isComposingText: Bool { window?.isComposing == true }
    var popover: LoomPopoverAnchor? { style.anchor as? LoomPopoverAnchor }
    func anchorFrame(for size: CGSize) -> CGRect? { popover?.frame(in: self, size: size) }

    func detachAnchor() {
        popover?.detach()
        if let source = popover?.source, source.anchoredPopover === self { source.anchoredPopover = nil }
    }

    public static func hasModals(in window: LoomPlatformWindow) -> Bool { stack.blocksInput(in: window) }
    public static func closeAll(in window: LoomPlatformWindow? = nil) { for modal in stack.closable(in: window) { modal.dismiss() } }
    public static func isOverlayRoot(_ view: LoomPlatformView) -> Bool { isRootOfOverlay(.of(view)) }
    static func releasePointerLock() { LoomView.releaseActivePointerLock() }

    @discardableResult
    public static func present(_ content: LoomPlatformView, size: CGSize, in parent: LoomPlatformView, style: Style = Style(), appear: Appear = .bottomToCenter, animated: Bool = true, key: String? = nil, morphFrom source: (() -> LoomPlatformView?)? = nil, morphSnapshot: (image: LoomPixelImage, screenRect: CGRect)? = nil, options: Options = []) -> LoomModalView {
        present(content, size: size, in: parent, style: style, overlay: nil,
                ModalPresentation(traits: style.traits(options), appear: appear, animated: animated, key: key, source: source.map(ModalViewSurface.source), snapshot: morphSnapshot))
    }

    @discardableResult
    public static func present(_ content: LoomPlatformView, size: CGSize, for window: LoomPlatformWindow, style: Style = Style(), appear: Appear = .bottomToCenter, animated: Bool = true, key: String? = nil, morphFrom source: (() -> LoomPlatformView?)? = nil, morphSnapshot: (image: LoomPixelImage, screenRect: CGRect)? = nil, options: Options = []) -> LoomModalView? {
        guard let target = ModalWindowRoute(window, preserveFocus: options.contains(.preserveFocus), inset: style.inset,
            custom: customWindowTarget, redirect: { windowRedirect?($0) }, resolveOverlay: resolveOverlay,
            overlayWindow: overlayWindow, redirectParent: { parentViewRedirect?($0) }, content: \.contentView) else { return nil }
        var style = style
        style.inset = target.inset
        if target.activate { target.window.makeKeyAndOrderFront(nil) }
        return present(content, size: size, in: target.parent, style: style, overlay: target.overlay,
                       ModalPresentation(traits: style.traits(options), appear: appear, animated: animated, key: key, source: source.map(ModalViewSurface.source), snapshot: morphSnapshot))
    }

    private static func present(_ content: LoomPlatformView, size: CGSize, in parent: LoomPlatformView, style: Style, overlay: Overlay?, _ presentation: ModalPresentation<ModalViewSurface>) -> LoomModalView {
        present(presentation, in: .of(parent), overlay: overlay) { traits in
            var style = style
            style.visualEffect = traits.visualEffect
            return LoomModalView(content: content, size: size, parent: parent, style: style, traits: traits)
        }
    }

    func finishModalInit(style: Style, traits: ModalTraits, clip: LoomPlatformView) {
        view.showOverflow()
        view.autoresizesSubviews = false
        view.autoresizingMask = [.width, .height]
        configurePlatformModal(style: style, traits: traits)
        content.frame = CGRect(origin: .zero, size: traits.contentBelow || !style.fullScreen ? state.contentSize : clip.bounds.size)
        if traits.contentBelow {
            content.adoptLayer(true)
        } else {
            clip.addSubview(content)
        }
        view.addSubview(containerView)
        center()
    }

    public func isPresented(in window: LoomPlatformWindow) -> Bool {
        self.window === window || overlayPresentation?.contains(window) == true
    }

    public func setFooter(_ view: LoomView?, height: CGFloat = 0) {
        replaceFooter(with: view.map(ModalViewSurface.footer), height: height)
    }

    func observeClosing(of window: LoomPlatformWindow, _ action: @escaping () -> Void) -> () -> Void {
        let observer = NotificationCenter.default.observe(LoomPlatformWindow.closeNotification, of: window, action)
        return { NotificationCenter.default.removeObserver(observer) }
    }

    func bindEscape(in window: LoomPlatformWindow, _ action: @escaping () -> Void) -> (() -> Void)? {
        Self.installWindowEscapeHandler?(window, action)
    }

    func monitorInput(presses: Bool, _ consumes: @escaping (UInt16?) -> Bool) -> () -> Void {
        LoomView.input.monitor(presses ? [.keyDown, .primaryDown] : [.keyDown]) { [weak self] event in
            guard let window = self?.window, event.eventWindow === window else { return false }
            return consumes(event.eventKind == .primaryDown ? nil : event.keyCode)
        }.cancel
    }

    public func resize(_ size: CGSize, animated: Bool = true) { resizeContent(to: size, animated: animated) }

    public func close(_ disappear: Disappear = .common, completion: (() -> Void)? = nil) {
        dismiss(disappear.request, flying: disappear.flyingView.map { .of($0) }, completion: completion)
    }

    func insetContent(by footerHeight: CGFloat) { (content as? LoomView)?.footerInset = footerHeight }
}

extension ModalViewSurface {
    static func source(_ source: @escaping () -> LoomPlatformView?) -> () -> ModalViewSurface? {
        { source().map { of($0) } }
    }

    var window: LoomPlatformWindow? { view?.window }
    var parent: ModalViewSurface? { view?.superview.map { .of($0) } }
    var children: [ModalViewSurface] { view?.subviews.map { .of($0) } ?? [] }
    var floatsAboveModals: Bool { view.map { LoomModalView.floatsAboveModals($0) } == true }
    var landsLive: Bool { view is LoomMorphLiveLandingSource }
    var picture: LoomPixelImage? { view.flatMap { LoomModalMorph.controlImage($0) } }
    var isHiddenOrHasHiddenAncestor: Bool { view?.isHiddenOrHasHiddenAncestor != false }
    var isExternalOverlayRoot: Bool { view.map { LoomModalView.isExternalOverlayRoot?($0) == true } == true }

    var liveLanding: ModalLiveControl? {
        guard let layer = (view as? LoomMorphLiveLandingSource)?.morphLandingLayer, let host = view?.superview else { return nil }
        return ModalLiveControl(layer: layer, host: host)
    }

    var isHidden: Bool {
        get { view?.isHidden == true }
        set { view?.isHidden = newValue }
    }

    func holdDidChange(_ isHeld: Bool) { (view as? LoomMorphHoldObserving)?.morphHoldDidChange(isHeld) }
    func convert(_ rect: CGRect, from source: ModalViewSurface) -> CGRect { view?.convert(rect, from: source.view) ?? rect }

    func convert(screen rect: CGRect, in window: LoomPlatformWindow) -> CGRect {
        view?.convert(window.rect(fromScreen: rect), from: nil) ?? rect
    }

    func insert(_ child: ModalViewSurface, below sibling: ModalViewSurface?) {
        guard let child = child.view else { return }
        if let sibling = sibling?.view { view?.addSubview(child, positioned: .below, relativeTo: sibling) } else { view?.addSubview(child) }
    }

    func insert(_ child: ModalViewSurface, above sibling: ModalViewSurface) {
        guard let child = child.view else { return }
        if let sibling = sibling.view { view?.addSubview(child, positioned: .above, relativeTo: sibling) } else { view?.addSubview(child) }
    }
}

struct ModalTraits: Equatable {
    var options: LoomModalView.Options = []
    var fullScreen = false
    var visualEffect = false
    var bordered = false
    var closable = true
    var dimAlpha: CGFloat?
    var sheet: LoomModalView.SheetEdge?
    var anchored = false
    var transient = true

    var isOverlay: Bool { options.contains(.overlay) }
    var contentBelow: Bool { options.contains(.contentBelowBackground) }
    var redirectsMouse: Bool { options.contains(.redirectMouseAfterClosing) }
    var preservesFocus: Bool { options.contains(.preserveFocus) }
    var passive: Bool { ModalInteractionPolicy.passive(preserveFocus: preservesFocus) }
    var blocksScroll: Bool { ModalInteractionPolicy.blocksScroll(redirectsMouse: redirectsMouse) }

    mutating func normalize() -> Bool {
        let normalized = ModalInteractionPolicy.normalizedPresentation(visualEffect: visualEffect, contentBelow: contentBelow, redirectsMouse: redirectsMouse, preserveFocus: passive)
        visualEffect = normalized.visualEffect
        if !normalized.contentBelow { options.remove(.contentBelowBackground) }
        if !normalized.redirectsMouse { options.remove(.redirectMouseAfterClosing) }
        if LoomModalViewPlan.shouldStripBorder(fullScreen: fullScreen, contentBelowBackground: contentBelow) { bordered = false }
        return normalized.releasesPointerLock
    }

    func containerSize(for content: CGSize, in bounds: CGSize) -> CGSize {
        fullScreen ? bounds : ModalContainerLayout.containerSize(content, bordered: bordered)
    }
}

protocol ModalSurface: ModalHeldSource {
    associatedtype Window: AnyObject
    associatedtype Picture
    associatedtype Corners
    associatedtype Live

    var window: Window? { get }
    var parent: Self? { get }
    var children: [Self] { get }
    var frame: CGRect { get set }
    var bounds: CGRect { get }
    var displayedBounds: CGRect { get }
    var isHiddenOrHasHiddenAncestor: Bool { get }
    var isExternalOverlayRoot: Bool { get }
    var floatsAboveModals: Bool { get }
    var landsLive: Bool { get }
    var liveLanding: Live? { get }
    var picture: Picture? { get }
    var outline: (radius: CGFloat, corners: Corners) { get }

    func setFrameOrigin(_ origin: CGPoint)
    func setFrameSize(_ size: CGSize)
    func insert(_ child: Self, below sibling: Self?)
    func insert(_ child: Self, above sibling: Self)
    func removeFromSuperview()
    func convert(_ rect: CGRect, from source: Self) -> CGRect
    func convert(screen rect: CGRect, in window: Window) -> CGRect
    func play(_ animation: ModalLayerAnimation, holds: Bool, completion: (() -> Void)?)
    func change(to frame: CGRect, duration: Double?)
}

extension ModalSurface {
    var hasLayer: Bool { heldOpacity != nil }

    func offersMorph(in window: Window?, isHeld: Bool = false) -> Bool {
        ModalMorphSource.accepts(inWindow: self.window === window, held: isHeld, hidden: isHiddenOrHasHiddenAncestor, bounds: bounds)
    }

    func control(in target: Self, isHeld: Bool) -> ModalMorphOrigin<Picture, Corners, Live>.Control {
        .init(isHeld: isHeld, landsLive: landsLive, live: { self.liveLanding }, shape: {
            let outline = self.outline
            return .init(rect: target.convert(self.bounds, from: self), radius: outline.radius, corners: outline.corners)
        })
    }
}

struct ModalSurfaces<View: ModalSurface> {
    let view: View
    let effect: View?
    let container: View
    let clip: View
    let content: View

    var root: View { effect ?? view }
}

struct ModalMorphFlight<View: ModalSurface> {
    enum Direction {
        case opening
        case closing(startingFrame: CGRect?)
    }

    let direction: Direction
    let image: View.Picture?
    let control: ModalMorphOrigin<View.Picture, View.Corners, View.Live>.Shape
    let live: View.Live?
}

extension LoomDocumentModal.MorphRequest {
    init(_ flight: ModalMorphFlight<ModalViewSurface>, in host: LoomPlatformView, content: LoomPlatformView, border: (width: CGFloat, color: LoomColor?), style: LoomModalView.Style, modal: CGRect,
         restore: @escaping (LoomPlatformView) -> Void, completion: @escaping () -> Void) {
        var opening = true, startingFrame: CGRect?
        if case let .closing(frame) = flight.direction { (opening, startingFrame) = (false, frame) }
        self.init(opening: opening, host: host, liveContent: content, restore: restore, image: flight.image, background: style.background, borderWidth: border.width, borderColor: border.color,
                  cornerRadius: style.cornerRadius, controlCornerRadius: flight.control.radius, controlCorners: flight.control.corners, control: flight.control.rect, modal: modal,
                  liveControl: opening ? nil : flight.live.map { ($0.layer, $0.host) }, startingFrame: startingFrame, completion: completion)
    }
}

struct ModalPresentation<View: ModalSurface> {
    var traits: ModalTraits
    var appear: LoomModalAppear = .bottomToCenter
    var animated = true
    var key: String?
    var source: (() -> View?)?
    var snapshot: (image: View.Picture, screenRect: CGRect)?

    func growsFromSnapshot(reducesMotion: @autoclosure () -> Bool) -> Bool {
        ModalOpening.growsFromSnapshot(rises: appear == .bottomToCenter, animated: animated, fullScreen: traits.fullScreen,
                                       contentBelow: traits.contentBelow, reducesMotion: reducesMotion())
    }
}

struct ModalState<View: ModalSurface> {
    let traits: ModalTraits
    let hold = ModalSourceHold<View>()
    fileprivate(set) var isClosing = false
    fileprivate(set) var key: String?
    fileprivate(set) var contentSize: CGSize
    fileprivate(set) var footer: View?
    fileprivate(set) var footerHeight: CGFloat = 0
    fileprivate(set) var morph: LoomDocumentModalMorphing?
    fileprivate var outsidePress = ModalOutsidePress()
    fileprivate var origin = ModalMorphOrigin<View.Picture, View.Corners, View.Live>()
    fileprivate var source: (() -> View?)?
    fileprivate weak var preparedSource: View?
    fileprivate var preparedPicture: View.Picture?
    fileprivate var animated = false
    fileprivate var releaseInput: (() -> Void)?
    fileprivate var releaseWindow: (() -> Void)?

    init(traits: ModalTraits, size: CGSize) {
        self.traits = traits
        contentSize = ModalContainerLayout.contentSize(size)
    }
}

protocol ModalHost: ModalDismissing where Window == View.Window {
    associatedtype View: ModalSurface

    static var stack: ModalStack<Self> { get set }
    static var reduceMotion: () -> Bool { get }
    static var reduceMorph: () -> Bool { get }
    static var allCorners: View.Corners { get }
    static var currentSource: (() -> View?)? { get }
    static func takeOwner() -> View?
    static func takeSnapshot() -> (image: View.Picture, screenRect: CGRect)?
    static func releasePointerLock()
    static func commit()

    var state: ModalState<View> { get set }
    var overlayPresentation: Overlay? { get set }
    var surfaces: ModalSurfaces<View> { get }
    var isComposingText: Bool { get }
    var onBackgroundClick: (() -> Void)? { get }
    var onPopoverKey: ((UInt16) -> Bool)? { get }
    var onEscape: (() -> Bool)? { get }
    var onAppear: (() -> Void)? { get }
    var onDisappear: (() -> Void)? { get }
    var onParentResize: ((CGSize) -> Void)? { get }

    var anchorPending: Bool { get }
    func anchorFrame(for size: CGSize) -> CGRect?
    func detachAnchor()
    func changeBorder(to size: CGSize, duration: Double?)
    func insetContent(by footerHeight: CGFloat)
    func growContainer()
    func paintDim(visible: Bool, handover: ModalDimHandover?, duration: Double)
    func clearDim(duration: Double)
    func morph(_ flight: ModalMorphFlight<View>, completion: @escaping () -> Void) -> LoomDocumentModalMorphing?
    func observeClosing(of window: Window, _ action: @escaping () -> Void) -> () -> Void
    func bindEscape(in window: Window, _ action: @escaping () -> Void) -> (() -> Void)?
    func monitorInput(presses: Bool, _ consumes: @escaping (UInt16?) -> Bool) -> () -> Void
}

extension ModalHost {
    var anchorPending: Bool { false }
    var traits: ModalTraits { state.traits }
    var isClosable: Bool { traits.closable }
    var isAttached: Bool { surfaces.view.parent != nil }
    var isShown: Bool { LoomModalViewPlan.isPresented(hasSuperview: isAttached, isClosing: isClosing) }
    var blocksInput: Bool { ModalInteractionPolicy.blocksInput(isClosing: isClosing, preserveFocus: traits.preservesFocus) }
    var isTop: Bool { Self.stack.receivesInput(self) }

    var backdrop: Value {
        ["attached": .bool(isAttached), "full": .bool(traits.fullScreen), "blur": .bool(surfaces.effect != nil), "alpha": traits.dimAlpha.map { .double(Double($0)) } ?? .null]
    }

    static func isRootOfOverlay(_ view: View) -> Bool {
        stack.contains { $0.traits.isOverlay && $0.surfaces.root === view }
    }

    static func present(_ presentation: ModalPresentation<View>, in parent: View, overlay: Overlay?, make: (ModalTraits) -> Self) -> Self {
        var presentation = presentation
        if presentation.traits.normalize() { releasePointerLock() }
        for modal in stack.replaced(by: presentation.key, in: parent.window, overlay: overlay) { modal.dismiss() }
        let traits = presentation.traits
        let start = ModalMorphStart(
            source: presentation.source,
            snapshot: presentation.snapshot,
            searches: !traits.passive && !traits.anchored,
            current: currentSource,
            owner: takeOwner().map { owner in { [weak owner] in owner } },
            pending: presentation.growsFromSnapshot(reducesMotion: reduceMotion() || reduceMorph()) ? takeSnapshot() : nil
        )
        presentation.source = start.source
        presentation.snapshot = start.snapshot
        let prepared = traits.contentBelow ? nil : start.source.flatMap { preparePicture($0, for: presentation, in: parent.window) }
        let modal = make(traits)
        modal.state.key = presentation.key
        modal.overlayPresentation = overlay
        modal.state.source = start.source
        modal.state.preparedSource = prepared?.source
        modal.state.preparedPicture = prepared?.picture
        modal.state.animated = presentation.animated
        modal.show(presentation, in: parent)
        return modal
    }

    private static func preparePicture(_ source: () -> View?, for presentation: ModalPresentation<View>, in window: Window?) -> (source: View, picture: View.Picture)? {
        guard presentation.animated, !reduceMotion(), !reduceMorph(), !presentation.traits.fullScreen, let window else { return nil }
        guard let view = source(), view.offersMorph(in: window) else { return nil }
        commit()
        return view.picture.map { (view, $0) }
    }

    private func show(_ presentation: ModalPresentation<View>, in parent: View) {
        let window = parent.window
        let animated = presentation.animated
        Self.stack.push(self)
        let root = surfaces.root
        root.heldOpacity = 0
        attach(to: parent)
        if traits.anchored || traits.sheet != nil {
            center()
            guard !isClosing else { return }
        }
        Self.commit()
        let source = morphCandidate()
        if let source {
            openMorph(from: source)
        } else if let snapshot = presentation.snapshot, presentation.growsFromSnapshot(reducesMotion: Self.reduceMotion() || Self.reduceMorph()), let window {
            fly(.init(direction: .opening, image: snapshot.image,
                      control: .init(rect: surfaces.view.convert(screen: snapshot.screenRect, in: window), radius: 0, corners: Self.allCorners), live: nil))
        } else if animated, !Self.reduceMotion() {
            let entrance = ModalEntrance(presentation.appear, to: surfaces.container.frame, fullScreen: traits.fullScreen)
            for animation in entrance.container { surfaces.container.play(animation, holds: false, completion: nil) }
            if let animation = entrance.effect { surfaces.effect?.play(animation, holds: false, completion: nil) }
            if entrance.grows { growContainer() }
        }
        handOverDim(in: window, closing: false, animated: animated)
        if animated, surfaces.view.hasLayer {
            surfaces.view.play(ModalEntrance.backdrop, holds: false) { [weak self] in self?.onAppear?() }
        } else {
            onAppear?()
        }
        if traits.contentBelow {
            if animated, !Self.reduceMotion() { surfaces.content.play(ModalEntrance.contentBelow, holds: false, completion: nil) }
            surfaces.content.heldOpacity = 1
        }
        root.heldOpacity = 1
        if state.morph != nil, let source { state.hold.hold(source) }
        installEventHandlers()
    }

    private func attach(to parent: View) {
        let below = modalInsertionAnchor(
            isOverlay: traits.isOverlay, subviews: { parent.children },
            isOverlayRoot: Self.isRootOfOverlay, isExternalOverlayRoot: \.isExternalOverlayRoot,
            floatsAbove: \.floatsAboveModals
        )
        let root = surfaces.root, content = surfaces.content
        guard traits.contentBelow else { return parent.insert(root, below: below) }
        content.heldOpacity = 0
        if traits.isOverlay {
            parent.insert(root, below: nil)
            parent.insert(content, below: nil)
        } else {
            parent.insert(content, below: below)
            parent.insert(root, above: content)
        }
        centerContentBelow()
    }

    private func centerContentBelow() {
        let content = surfaces.content
        guard traits.contentBelow, let parent = content.parent else { return }
        content.setFrameOrigin(ModalContainerLayout.centered(content.frame.size, in: parent.bounds.size).origin)
    }

    func center() {
        let view = surfaces.view, container = surfaces.container
        centerContentBelow()
        switch ModalInteractionPolicy.centerBranch(fullScreen: traits.fullScreen, contentBelow: traits.contentBelow, hasSheet: traits.sheet != nil, hasAnchor: traits.anchored) {
        case .anchored:
            if isAttached { resizeContent(to: state.contentSize, animated: false) }
        case .fullScreen:
            container.frame = view.bounds
            surfaces.clip.frame = ModalContainerLayout.clip(in: view.bounds.size, bordered: traits.bordered)
            surfaces.content.frame = surfaces.clip.bounds
            placeFooter()
        case .centered:
            container.setFrameOrigin(ModalContainerLayout.centered(container.frame.size, in: view.bounds.size).origin)
        }
    }

    func parentDidResize(from previous: CGSize) {
        if ModalInteractionPolicy.resizeBranch(hasAnchor: traits.anchored) { refreshAnchor(settled: false) } else { center() }
        let size = surfaces.view.bounds.size
        if size != previous { onParentResize?(size) }
    }

    func refreshAnchor(settled: Bool = true) {
        guard isShown, traits.anchored else { return }
        if settled || anchorFrame(for: ModalContainerLayout.containerSize(state.contentSize, bordered: traits.bordered)) != nil {
            resizeContent(to: state.contentSize, animated: false)
        } else {
            DispatchQueue.main.async { [weak self] in self?.refreshAnchor() }
        }
    }

    func resizeContent(to size: CGSize, animated: Bool) {
        guard !traits.fullScreen else { return }
        state.contentSize = ModalContainerLayout.contentSize(size)
        if traits.contentBelow {
            surfaces.content.setFrameSize(state.contentSize)
            centerContentBelow()
            return
        }
        let morphing = state.morph?.isOpening == true
        let resize = ModalResize(content: state.contentSize, bordered: traits.bordered, footerHeight: state.footerHeight,
                                 place: traits.anchored ? .anchored : traits.sheet.map { .sheet(edge: $0.rawValue) } ?? .centered)
        switch resize.outcome(from: surfaces.container.frame, in: surfaces.view.bounds.size, animated: animated, morphing: morphing, anchor: anchorFrame) {
        case .dismiss:
            if !anchorPending { dismiss(.after(0)) }
        case .keep:
            break
        case let .move(layout, duration):
            surfaces.container.change(to: layout.container, duration: duration)
            surfaces.clip.change(to: layout.clip, duration: duration)
            if traits.bordered { changeBorder(to: layout.container.size, duration: duration) }
            surfaces.content.change(to: layout.content, duration: duration)
            place(footer: layout.footer, duration: duration)
            if morphing { state.morph?.retarget(to: layout.container, contentSize: layout.clip.size) }
        }
    }

    func replaceFooter(with footer: View?, height: CGFloat) {
        let current = state.footer
        guard let height = ModalInteractionPolicy.footerHeight(contentBelow: traits.contentBelow, isClosing: isClosing, height: Double(height), sameAsContent: footer === surfaces.content, isSameOrDetached: footer === current || footer?.parent == nil) else { return }
        if current !== footer {
            current?.removeFromSuperview()
            state.footer = footer
            if let footer { surfaces.clip.insert(footer, above: surfaces.content) }
        }
        state.footerHeight = footer == nil ? 0 : CGFloat(height)
        placeFooter()
    }

    private func placeFooter() {
        place(footer: ModalContainerLayout.footer(state.footerHeight, in: surfaces.clip.bounds.size), duration: nil)
    }

    private func place(footer frame: CGRect, duration: Double?) {
        if let footer = state.footer { footer.change(to: frame, duration: duration) }
        insetContent(by: frame.size.height)
    }

    private func handOverDim(in window: Window?, closing: Bool, animated: Bool) {
        let modals = Self.stack.presented.filter { $0.window === window && (!$0.isClosing || $0 === self) }
        LoomDocumentModal.syncBackdrops(modals.map(\.backdrop), changing: modals.firstIndex { $0 === self }, closing: closing, animated: animated, blur: { _, _ in }) { index, handover in
            guard let upper = handover.dropFirst().first?.asDouble, let duration = handover.last?.asDouble else { return }
            modals[index].setDim(visible: closing, against: CGFloat(upper), duration: duration)
        }
    }

    private func setDim(visible: Bool, against upper: CGFloat, duration: Double) {
        guard let alpha = traits.dimAlpha, surfaces.view.hasLayer else { return }
        paintDim(visible: visible, handover: duration > 0 ? ModalDimHandover(of: alpha, against: upper, showing: visible) : nil, duration: duration)
    }

    private func morphCandidate() -> View? {
        guard state.animated, let source = state.source, !traits.contentBelow, !Self.reduceMotion(), !Self.reduceMorph(), !traits.fullScreen else { return nil }
        guard let view = source(), view.offersMorph(in: window, isHeld: view === state.hold.source) else { return nil }
        return view
    }

    private func openMorph(from source: View) {
        let rect = surfaces.view.convert(source.bounds, from: source)
        let displayed = surfaces.view.convert(source.displayedBounds, from: source)
        let picture = source === state.preparedSource ? state.preparedPicture : source.picture
        state.preparedSource = nil
        state.preparedPicture = nil
        let outline = source.outline
        state.origin.opened(from: .init(rect: rect, radius: outline.radius, corners: outline.corners), image: picture, landsLive: source.landsLive)
        fly(.init(direction: .opening, image: picture, control: .init(rect: displayed, radius: outline.radius, corners: outline.corners), live: nil))
    }

    private func fly(_ flight: ModalMorphFlight<View>) {
        state.morph = morph(flight) { [weak self] in self?.state.morph = nil }
    }

    func reattachClip() {
        surfaces.clip.frame = ModalContainerLayout.clip(in: surfaces.container.bounds.size, bordered: traits.bordered)
        surfaces.container.insert(surfaces.clip, below: nil)
    }

    private func closeMorph(finish: @escaping () -> Void) -> Bool {
        let control = morphCandidate().map { $0.control(in: surfaces.view, isHeld: $0 === state.hold.source) }
        guard let landing = state.origin.landing(on: control, container: surfaces.clip.frame), surfaces.view.hasLayer else { return false }
        let closing = ModalMorphClosing(landsLive: landing.live != nil)
        if let duration = closing.dimDuration { clearDim(duration: duration) }
        let starting = closing.startsWhereOpeningIs ? state.morph?.presentedOpeningFrame : nil
        state.morph?.cancel()
        let root = surfaces.root
        state.morph = morph(.init(direction: .closing(startingFrame: starting), image: landing.image, control: landing.shape, live: landing.live)) { [weak self, weak root] in
            guard let duration = closing.fadeDuration else {
                self?.state.morph?.cancel()
                self?.state.morph = nil
                finish()
                return
            }
            self?.state.morph = nil
            self?.state.hold.release()
            guard let root, root.hasLayer else { return finish() }
            root.play(.fade(from: 1, to: 0, duration: duration), holds: true, completion: finish)
        }
        return true
    }

    func dismiss(_ request: ModalClosing.Request = .common, flying: View? = nil, completion: (() -> Void)? = nil) {
        guard ModalInteractionPolicy.canStartClose(isClosing: isClosing) else { return }
        let window = self.window
        state.isClosing = true
        if traits.anchored { detachAnchor() }
        removeEventHandlers()
        handOverDim(in: window, closing: true, animated: !request.skipsMotion)
        Self.stack.remove(self)
        let root = surfaces.root
        let below = traits.contentBelow ? surfaces.content : nil
        let finish: () -> Void = { [weak self, weak root, weak below] in
            defer { completion?() }
            guard let self else { return }
            root?.removeFromSuperview()
            below?.removeFromSuperview()
            self.finishClosing()
        }
        if ModalInteractionPolicy.shouldTryCloseMorph(isCommon: request == .common), closeMorph(finish: finish) { return }
        if let held = state.hold.source, held.landsLive {
            state.morph?.cancel()
            state.morph = nil
        }
        state.hold.release()
        switch ModalClosing(request, hasLayer: root.hasLayer) {
        case .now:
            finish()
        case let .later(delay):
            DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: finish)
        case let .fade(flight):
            below?.play(ModalExit.fade, holds: true, completion: nil)
            root.play(ModalExit.fade, holds: true, completion: finish)
            guard let flight, let flying else { return }
            let start = root.convert(flying.bounds, from: flying)
            root.insert(flying, below: nil)
            for animation in ModalExit.flight(from: start, to: flight) { flying.play(animation, holds: true, completion: nil) }
        }
    }

    private func finishClosing() {
        state.morph?.cancel()
        state.morph = nil
        state.hold.release()
        if ModalClosing.dropsContent(anchored: traits.anchored, preservesFocus: traits.preservesFocus, isInside: surfaces.content.parent === surfaces.clip) {
            surfaces.content.removeFromSuperview()
        }
        if let footer = state.footer {
            footer.removeFromSuperview()
            state.footer = nil
            insetContent(by: 0)
        }
        overlayPresentation = nil
        onDisappear?()
    }

    private func installEventHandlers() {
        let window = self.window
        let plan = ModalInteractionPolicy.eventBindingPlan(inputBound: state.releaseInput != nil, hasOverlayPresentation: overlayPresentation != nil, hasWindow: window != nil, passive: traits.passive, redirectsMouse: traits.redirectsMouse, anchored: traits.anchored)
        if plan.installWindowCloseObserver, let window {
            state.releaseWindow = observeClosing(of: window) { [weak self] in self?.dismiss(.after(0)) }
        }
        guard let mask = plan.localMonitorMask else { return }
        if plan.tryWindowEscapeHandler, let window, let release = bindEscape(in: window, { [weak self] in self?.handleEscape() }) {
            state.releaseInput = release
            return
        }
        state.releaseInput = monitorInput(presses: mask == .keyDownAndLeftMouseDown) { [weak self] key in self?.consumes(key) == true }
    }

    func removeEventHandlers() {
        let releases = [state.releaseInput, state.releaseWindow]
        state.releaseInput = nil
        state.releaseWindow = nil
        for release in releases { release?() }
    }

    private func consumes(_ key: UInt16?) -> Bool {
        guard let key else {
            dismiss()
            return false
        }
        return routeKey(key)
    }

    func routeKey(_ code: UInt16) -> Bool {
        let response = ModalKeyResponse(code, receives: isTop, dismissesOnAnyKey: traits.redirectsMouse,
                                        composing: isComposingText, handledByPopover: traits.anchored && onPopoverKey?(code) == true)
        switch response {
        case .dismiss: dismiss()
        case .escape: handleEscape()
        case .pass, .handled: break
        }
        return response.consumesKey
    }

    private func handleEscape() {
        guard onEscape?() != true, traits.closable else { return }
        dismiss()
    }

    func accepts(_ hit: View) -> Bool {
        LoomModalViewPlan.shouldPassThroughHit(blocksScroll: traits.blocksScroll, hitIsChrome: hit === surfaces.view || hit === surfaces.container || hit === surfaces.clip)
    }

    func pointerExited(tracked: Bool) {
        if tracked, isTop { dismiss() }
    }

    func pressBegan(at point: CGPoint) {
        state.outsidePress.begin(!isClosing && traits.transient, at: point, bounds: surfaces.view.bounds, container: surfaces.container.frame)
    }

    func pressEnded(at point: CGPoint) {
        guard state.outsidePress.end(at: point, bounds: surfaces.view.bounds, container: surfaces.container.frame) else { return }
        if let onBackgroundClick {
            onBackgroundClick()
        } else if traits.closable {
            dismiss()
        }
    }
}
