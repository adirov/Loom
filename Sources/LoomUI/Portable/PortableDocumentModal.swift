#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public typealias LoomPlatformLayer = SimpleLayer

extension SimpleLayer: Equatable {
    public static func == (a: SimpleLayer, b: SimpleLayer) -> Bool { a === b }
}

public typealias LoomPlatformCorners = CACornerMask

public extension LoomDocumentModal.Region {
    init(host: LoomHost, rect: CGRect, cornerRadius: CGFloat = 0, onHold: ((Bool) -> Void)? = nil, landing: (() -> LoomHostLayer?)? = nil) {
        self.init(view: host.hostView ?? LoomPlatformView(), rect: rect, cornerRadius: cornerRadius, onHold: onHold, landingLayer: landing.map { layer in { layer() as? LoomPlatformLayer } })
    }
}

public enum LoomModalMorph {
    public static let allCorners = LoomPlatformCorners.all
    public static var reduceMotion: () -> Bool = { LoomPortableInput.shared.reducesMotion }
    public static var beep: () -> Void = {}
}

struct ModalLiveControl {
    let layer: SimpleLayer
    let host: LoomHostView
}

extension LoomDocumentModal {
    static let platform = PlatformHost(reduceMotion: { LoomModalMorph.reduceMotion() }, morph: { _ in nil }, hold: { _ in {} }, arrowCursor: {}, prepare: { _, attach in attach(); return {} },
                                       controlImage: { _, _ in nil }, displayedBounds: { $0.bounds }, controlShape: { ($0.cornerRadius, $0.maskedCorners) }, overlayRoot: { _ in false },
                                       floatsAbove: { $0 is LoomFloatingAboveModals })
}

final class LoomModalStage {
    let window: LoomViewWindow
    let parentView: LoomHostView?
    var presents: ((LoomViewWindow) -> Bool)?
    let held: LoomHostView? = nil
    let hasSource = false
    let hasRegion = false

    init(window: LoomViewWindow, parentView: LoomHostView?, source: (() -> LoomHostView?)?, region: (() -> LoomDocumentModal.Region?)?) {
        (self.window, self.parentView) = (window, parentView)
    }

    var root: LoomHost? { parentView ?? window.contentView }
    var bounds: CGRect? { root?.bounds }
    func morphCandidate() -> LoomHostView? { nil }
    func morphRegionCandidate() -> LoomDocumentModal.Region? { nil }
    func hold(_ view: LoomHostView) -> () -> Void { {} }
    func letGo() {}
    func focus(_ target: LoomFocusTarget?) { window.makeFirstResponder(target) }

    func insertionAnchor(in root: LoomHost, isOverlay: Bool) -> LoomHost? {
        modalInsertionAnchor(isOverlay: isOverlay, subviews: { root.hostView?.subviews ?? [] }, isOverlayRoot: LoomDocumentModal.isOverlayRoot,
                             isExternalOverlayRoot: { LoomDocumentModal.host.overlayRoot($0) }, floatsAbove: LoomDocumentModal.host.floatsAbove)
    }

    func rect(fromScreen rect: CGRect, in view: LoomHostView) -> CGRect { view.convert(CGRect(origin: window.convertPoint(fromScreen: rect.origin), size: rect.size), from: nil) }
}

extension LoomHost {
    func addHost(_ child: LoomHost, below sibling: LoomHost? = nil) {
        guard let parent = hostView, let child = child.hostView else { return }
        parent.addSubview(child, positioned: sibling == nil ? .above : .below, relativeTo: sibling?.hostView)
    }

    func place(at origin: CGPoint) { frame.origin = origin }
}

extension LoomHostWindow {
    var isComposing: Bool { false }
}

extension ModalMorphOrigin.Control where Image == LoomPixelImage, Corners == LoomPlatformCorners, Live == ModalLiveControl {
    init(view: LoomHostView, isHeld: Bool, in target: LoomHostView, shape: @escaping (LoomHostView) -> (radius: CGFloat, corners: LoomPlatformCorners)) {
        self.init(isHeld: isHeld, landsLive: false, live: { nil }, shape: { .init(rect: target.convert(view.bounds, from: view), radius: shape(view).radius, corners: shape(view).corners) })
    }

    init(region: LoomDocumentModal.Region, isHeld: Bool, in target: LoomHostView) {
        self.init(isHeld: isHeld, landsLive: false, live: { nil }, shape: { .init(rect: target.convert(region.rect, from: region.view), radius: region.cornerRadius, corners: .all) })
    }
}

public final class LoomDocumentModalView: LoomHostView {
    public final class HostedControl: LoomNativeControl {
        public let view: LoomHostView
        public var mountHost: LoomHost { view }
        public init(view: LoomHostView) { self.view = view }
        public func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    }

    typealias Carrier = LoomDocumentModalCarrier

    public let loomView: LoomView
    public let containerHost = LoomPresentationHost(frame: .zero)
    public let contentView = LoomHostView(frame: .zero)
    public var isOverlay = false
    public var redirectsMouse = false
    public var isMorphing = false
    public var onEvent: ((String, [Value]) -> Void)?
    public var onParentResize: ((CGSize) -> Void)?
    public var footerView: LoomHostView?
    var isPassivePreview = false
    private let imageStore = LoomDocumentModalImageStore<LoomPixelImage>()
    private var context: LoomUIContext

    public var view: LoomHostView { self }
    var outline: CGFloat { get { cornerRadius } set { cornerRadius = newValue } }

    public var images: [String: LoomPixelImage] {
        get { imageStore.images }
        set { imageStore.images = newValue }
    }

    public init(frame: CGRect, chrome: LoomDocumentModal.Chrome) {
        imageStore.images = chrome.images
        footerView = chrome.footerView
        context = Self.context(chrome.context, imageStore)
        loomView = LoomView(document: chrome.document, context: context, initialState: chrome.state, frame: CGRect(origin: .zero, size: frame.size), trust: .app, rendersInitially: false)
        super.init(frame: frame)
        (autoresizingMask, contentView.isEventLess) = ([.width, .height], true)
        (loomView.backgroundToken, loomView.acceptsFocus) = ("clear", false)
        (containerHost.followsElementFrame, containerHost.masksToBounds) = (true, true)
        loomView.media = { [weak self] element, _ in self?.makeMedia(element) }
        loomView.onEmit = { [weak self] event, args in self?.onEvent?(event, args) }
        loomView.onUpdate = { [weak self] _ in self?.placeContainer() }
        addSubview(loomView)
        loomView.updateNow()
    }

    required convenience init(frame: CGRect) {
        self.init(frame: frame, chrome: .init(document: ContainerLayout.document, state: [:], context: LoomUIContext(theme: .light, localize: { $0 })))
    }

    static func of(_ view: LoomHostView) -> LoomDocumentModalView? { view as? LoomDocumentModalView }

    private static func context(_ context: LoomUIContext, _ store: LoomDocumentModalImageStore<LoomPixelImage>) -> LoomUIContext {
        var context = context
        store.base = context.theme.images
        context.theme.images = { [weak store] in store?.image(named: $0) }
        return context
    }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? {
        guard !isPassivePreview else { return nil }
        let hit = super.hitTest(point)
        return LoomDocumentModalViewPolicy.passesThrough(redirectsMouse: redirectsMouse, hitsChrome: hit === self || hit === loomView) ? nil : hit
    }

    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        for (name, value) in LoomDocumentModalViewPolicy.resizeStateValues(size: bounds.size) { loomView.runtime.set(name, value) }
        loomView.frame = bounds
        loomView.updateNow()
        onParentResize?(bounds.size)
    }

    public var containerElement: Element? { loomView.element(id: LoomDocumentModalViewPlan.containerElementID) }
    public var containerFrame: CGRect { LoomDocumentModalViewPlan.resolvedFrame(elementFrame: containerElement.map { loomView.rect(of: $0) }) }

    private func frame(_ id: String, missing: CGRect) -> CGRect {
        LoomDocumentModal.relativeFrame(loomView.element(id: id).map { loomView.rect(of: $0) }, container: containerFrame, missing: missing)
    }

    public var pageFrame: CGRect { frame(LoomDocumentModalViewPlan.pageElementID, missing: clipFrame) }
    public var clipFrame: CGRect { frame(LoomDocumentModalViewPlan.contentElementID, missing: containerHost.bounds) }

    private func placeContainer() { if containerElement != nil { containerHost.frame = containerFrame } }

    func reattachContainer(_ view: LoomHost) { placeContainer() }
    func fly(_ content: LoomHostView, to rect: CGRect) {}
    func fly(_ layer: SimpleLayer, from rect: CGRect, of source: LoomHostView, to destination: CGRect) {}

    public func set(_ values: [String: Value], animation: (duration: Double, curve: LoomCurve?)? = nil) {
        guard LoomDocumentModal.apply(values, to: loomView.runtime) else { return }
        if let animation { loomView.runtime.animateNextFlush(animation.duration, curve: animation.curve) }
        loomView.updateNow()
    }

    public func value(_ key: String) -> Value? { loomView.runtime.value(of: key) }
    public func refreshContent() { loomView.updateNow() }

    public func update(context: LoomUIContext) {
        self.context = Self.context(context, imageStore)
        loomView.update(context: self.context)
    }

    public func reload(_ document: Document) { loomView.reload(context: context, document: document) }
    public static func joinRunLoopCommit() {}

    func play(_ event: String, _ arguments: [Value], moving carriers: [Carrier] = [], content: LoomHostView? = nil, holdsLastFrame: Bool = false, completion: (() -> Void)? = nil) {
        _ = loomView.handle(event, arguments)
        LoomDocumentModalMotionPlan.run(carriers: carriers, movesValue: value("moves"), completion: completion) { carrier, _, end in
            guard case let .record(moves)? = value("moves"), case let .record(motion)? = moves[carrier.rawValue], let opacity = motion["opacity"]?.asList?.compactMap(\.asDouble),
                  let first = opacity.first, let last = opacity.last, let duration = motion["duration"]?.asDouble, let host = carrier == .content ? content : self else { return false }
            host.fade(from: first, to: last, .named("easeOut", duration)) { _ in end?() }
            return true
        }
    }

    public func play(_ event: String, _ arguments: [Value], onto elements: [String: [String]]) { _ = loomView.handle(event, arguments) }

    private func makeMedia(_ element: Element) -> LoomNativeControl? {
        switch LoomDocumentModal.MediaSlot(element.style.image) {
        case .content: return HostedControl(view: contentView)
        case .footer: return footerView.map { HostedControl(view: $0) }
        case nil: return nil
        }
    }
}
#endif
