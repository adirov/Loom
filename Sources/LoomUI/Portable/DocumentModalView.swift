import Foundation
import LoomCore
import LoomNavigation

extension LoomDocumentModalImageStore where Image == LoomPixelImage {
    func context(_ context: LoomUIContext) -> LoomUIContext {
        var context = context
        base = context.theme.images
        context.theme.images = { [weak self] in self?.image(named: $0) }
        return context
    }
}

public final class LoomDocumentModalView: LoomDocumentModalBase {
    public final class HostedControl: LoomNativeControl {
        public let view: LoomPlatformView
        public var mountHost: LoomHost { view }

        public init(view: LoomPlatformView) {
            self.view = view
        }

        public func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    }

    typealias Carrier = LoomDocumentModalCarrier

    public let loomView: LoomView
    public let containerHost = LoomPresentationHost(frame: .zero)
    public let contentView: LoomPlatformView
    let contentControl: LoomViewSlot
    public var isOverlay = false
    public var redirectsMouse = false
    var isPassivePreview = false
    public var isMorphing = false
    public var onEvent: ((String, [Value]) -> Void)?
    var onUpdate: (() -> Void)?
    public var onParentResize: ((CGSize) -> Void)?
    public var footerView: LoomPlatformView?
    private let imageStore = LoomDocumentModalImageStore<LoomPixelImage>()
    var containerBinding = ModalContainerBinding()
    private var context: LoomUIContext

    public var images: [String: LoomPixelImage] {
        get { imageStore.images }
        set { imageStore.images = newValue }
    }

    public init(frame: CGRect, chrome: LoomDocumentModal.Chrome) {
        let contentView = Self.makeContentView()
        self.contentView = contentView
        contentControl = LoomViewSlot(contentView)
        imageStore.images = chrome.images
        footerView = chrome.footerView
        let chromeContext = imageStore.context(chrome.context)
        context = chromeContext
        loomView = LoomView(document: chrome.document, context: chromeContext, initialState: chrome.state, frame: CGRect(origin: .zero, size: frame.size), trust: .app, rendersInitially: false)
        super.init(frame: frame)
        view.autoresizingMask = [.width, .height]
        loomView.autoresizingMask = [.width, .height]
        loomView.nativesFollowPaintOrder = true
        loomView.usesWindowPointerForPressTarget = { $0.kind == .button }
        configureChrome()
        loomView.backgroundToken = "clear"
        loomView.acceptsFocus = false
        containerHost.followsElementFrame = true
        containerHost.blocksMisses = true
        loomView.media = { [weak self] element, _ in self?.makeMedia(element) }
        loomView.onEmit = { [weak self] event, args in self?.onEvent?(event, args) }
        loomView.onUpdate = { [weak self] _ in
            self?.syncContainer()
            self?.onUpdate?()
        }
        view.addSubview(loomView)
        Self.joinRunLoopCommit()
        syncContainer()
        if LoomDocumentModalViewPlan.shouldUpdateInitially(isPresented: containerBinding.isPresented, hasPendingUpdate: loomView.hasPendingUpdate) { loomView.updateNow() }
        containerHost.frame = containerFrame
    }

    #if LOOM_PORTABLE
    required convenience init(frame: CGRect) {
        self.init(frame: frame, chrome: .init(document: ContainerLayout.document, state: [:], context: LoomUIContext(theme: .light, localize: { $0 })))
    }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? { super.hitTest(point).flatMap { takes($0) ? $0 : nil } }

    func takes(_ hit: LoomHostView) -> Bool { !isPassivePreview && !passesThrough(hit: hit) }

    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        parentDidResize()
    }
    #else
    public override var retainWhilePresented: Bool { true }
    public override var passive: Bool { isPassivePreview }
    public override var blocksScroll: Bool { LoomDocumentModalViewPolicy.blocksScroll(redirectsMouse: redirectsMouse) }

    public override func resize(from previous: CGSize) {
        parentDidResize()
    }
    #endif

    func hides(_ area: CGRect) -> Bool {
        guard !view.isHidden, view.frame.contains(area) else { return false }
        return LoomWindowCover.hides(loomView.bounds, by: loomView.runtime.root, frame: { loomView.rect(of: $0) }, alpha: { loomView.theme.color($0, default: "clear").alpha })
    }

    func passesThrough(hit: LoomPlatformView?) -> Bool { redirectsMouse && (hit === view || hit === loomView) }

    private func parentDidResize() {
        let newSize = bounds.size
        Self.joinRunLoopCommit()
        for (name, value) in LoomDocumentModalViewPolicy.resizeStateValues(size: newSize) {
            loomView.runtime.set(name, value)
        }
        loomView.frame = bounds
        loomView.updateNow()
        onParentResize?(newSize)
    }

    func reattachContainer(_ view: LoomHost) {
        guard view === containerHost else { return }
        attachContainerHost()
        containerHost.frame = containerFrame
    }

    public func set(_ values: [String: Value], animation: (duration: Double, curve: LoomCurve?)? = nil) {
        guard LoomDocumentModal.apply(values, to: loomView.runtime) else { return }
        Self.joinRunLoopCommit()
        if let animation { loomView.runtime.animateNextFlush(animation.duration, curve: animation.curve) }
        loomView.updateNow()
    }

    public func value(_ key: String) -> Value? { loomView.runtime.value(of: key) }

    public func refreshContent() {
        prepareContentRefresh()
        if let element = loomView.element(id: LoomDocumentModalViewPlan.contentElementID) { contentControl.applySlot(element) }
    }

    public func update(context: LoomUIContext) {
        Self.joinRunLoopCommit()
        let chromeContext = imageStore.context(context)
        self.context = chromeContext
        loomView.update(context: chromeContext)
        refreshContent()
    }

    public func reload(_ document: Document) {
        Self.joinRunLoopCommit()
        loomView.reload(context: context, document: document)
        refreshContent()
    }

    func play(_ event: String, _ arguments: [Value], moving carriers: [Carrier] = [], content: LoomPlatformView? = nil, flight: LoomPlatformLayer? = nil, holdsLastFrame: Bool = false, completion: (() -> Void)? = nil) {
        Self.joinRunLoopCommit()
        _ = loomView.handle(event, arguments)
        LoomDocumentModalMotionPlan.run(carriers: carriers, movesValue: value("moves"), completion: completion) { carrier, id, end in
            switch carrier {
            case .chrome:
                return loomView.mirrorKeyframes(of: id, onto: view, holdsLastFrame: holdsLastFrame, completesWhenCut: true, completion: end)
            case .box:
                return loomView.mirrorKeyframes(of: id, onto: containerHost, holdsLastFrame: holdsLastFrame, completesWhenCut: true, completion: end)
            case .content:
                return content.map { loomView.mirrorKeyframes(of: id, onto: $0, holdsLastFrame: holdsLastFrame, completesWhenCut: true, completion: end) } ?? false
            case .flight:
                return flight.map { loomView.mirrorKeyframes(of: id, onto: $0, holdsLastFrame: holdsLastFrame, completesWhenCut: true, completion: end) } ?? false
            }
        }
        loomView.forgetKeyframeMirrors()
    }

    public func play(_ event: String, _ arguments: [Value], onto elements: [String: [String]]) {
        Self.joinRunLoopCommit()
        _ = loomView.handle(event, arguments)
        for (carrier, ids) in elements {
            for layer in ids.compactMap({ loomView.element(id: $0)?.appKitLayer }) {
                _ = loomView.mirrorKeyframes(of: LoomDocumentModalViewPlan.motionKey(for: carrier), onto: layer)
            }
        }
        loomView.forgetKeyframeMirrors()
    }

    func takeOver(_ content: LoomPlatformView) -> CGRect {
        let frame = content.convert(content.bounds, to: view)
        view.addSubview(content)
        content.frame = frame
        return frame
    }

    func fly(_ content: LoomPlatformView, to rect: CGRect) {
        let frame = takeOver(content)
        play("fly", LoomDocumentModal.flight(layerRect(frame), layerRect(rect)), moving: [.flight], flight: content.layer, holdsLastFrame: true)
    }

    func fly(_ flying: LoomPlatformLayer, from rect: CGRect, of source: LoomPlatformView, to destination: CGRect) {
        guard let layer else { return }
        let start = layerRect(source.convert(rect, to: view)), end = layerRect(destination)
        guard LoomDocumentModalDismissAction.shouldFlyLayer(oldRect: start) else { return }
        LoomLayerTransaction.begin(animated: false)
        flying.removeFromSuperlayer()
        flying.anchorPoint = .zero
        flying.frame = start
        layer.addSublayer(flying)
        play("fly", LoomDocumentModal.flight(start, end), moving: [.flight], flight: flying, holdsLastFrame: true)
        LoomLayerTransaction.commit()
    }

    private func makeMedia(_ element: Element) -> LoomNativeControl? {
        switch LoomDocumentModal.MediaSlot(element.style.image) {
        case .content: return contentControl
        case .footer: return footerView.map { HostedControl(view: $0) }
        case nil: return nil
        }
    }
}

extension LoomPlatformView {
    func lies(over view: LoomPlatformView) -> Bool {
        guard let siblings = superview?.subviews, let own = siblings.firstIndex(where: { $0 === self }) else { return false }
        return siblings[..<own].contains { view === $0 || view.isDescendant(of: $0) }
    }
}
