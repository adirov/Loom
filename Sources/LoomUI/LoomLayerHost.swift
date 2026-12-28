import Foundation
import LoomCore
import LoomCoreAnimationCA

extension LoomLayerHost: LoomHitWalkHost {
    static func localPose(_ e: Element) -> LoomTransform3D? { LoomView.localPose(e) }
    static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool { LoomView.inHitShape(e, p) }
}

public final class LoomLayerHost: LoomRuntimeDelegate {
    public let layer: LoomLayerHostRootLayer
    public let runtime: LoomRuntime
    public var textSystem: TextSystem { pipeline.textSystem }
    public var layoutEngine: LoomHostLayout { pipeline.layoutEngine }
    public var onEmit: ((String, [Value]) -> Void)?
    public var onUpdate: (() -> Void)?
    public var onIntrinsicSizeChange: ((CGSize) -> Void)?
    public var intrinsicSize: CGSize { cycle.intrinsicSize }
    public private(set) var renderPasses = 0
    public var structuralAnimation: Double = 0

    let pipeline: LoomPipeline
    let content = LoomPlaneLayer.make()
    #if LOOM_NO_SWIFT_ENGINE
    private lazy var page = LoomRustLayerPage(self)
    #endif
    weak var foregroundSlot: LoomLayerHostSlot?, contentSlot: LoomLayerHostSlot?
    var renderer: any LoomRaisedLayerHost { pipeline.renderer }
    private var appliedTheme: LoomTheme
    public var theme: LoomTheme { didSet { applyTheme() } }
    private var tokens: LoomDocumentTokenState
    private var cycle = LoomHostedDocumentCycle()
    private var committed: Bool { cycle.isCommitted }

    public init(document: Document, theme: LoomTheme = .light, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:],
                size: CGSize = .zero, libraries: LoomLibraries = .standard, images: LoomImageSource? = nil, layers: LoomHostedLayerFactory? = nil,
                trust: LoomTrust = .untrusted, scale: CGFloat? = nil, startsSources: Bool = true, rendersInitially: Bool = true,
                hostTextRegistry: LoomHostText? = nil) {
        layer = LoomLayerHostRootLayer()
        self.theme = theme
        tokens = LoomDocumentTokenState(document: document, initialState: initialState)
        let theme = theme.applyingDocumentTokens(document.meta, state: tokens.value)
        appliedTheme = theme
        let pipeline = LoomPipeline(document: document, theme: theme, renderer: .init(theme: theme, root: content), trust: trust, images: images, hostedLayers: layers,
                                    hostTextRegistry: hostTextRegistry, fractionalFrames: false, scale: scale ?? LoomMainScreen.scale ?? 2,
                                    pagers: false)
        self.pipeline = pipeline
        runtime = LoomRuntime(document: document, environment: environment, initialState: LoomAccessibilityDisplay.seeded(initialState, for: document), lazy: false, libraries: libraries, trust: trust,
                              imageSizes: { [weak textSystem = pipeline.textSystem] name in textSystem?.naturalImageSize(name) },
                              openSession: { LoomSwiftTrial.rustOnly ? LoomRustSession($0, text: pipeline.textSystem) : nil })
        let renderer = pipeline.renderer
        renderer.pagers = runtime.hasPagers
        LoomAccessibilityDisplay.adopt(runtime)
        if let environment = environment as? ContextEnvironment { (environment.theme, environment.textSystem) = (theme, pipeline.textSystem) }
        _ = LoomView.installScrollLibrary
        layer.host = self
        layer.anchorPoint = .zero
        layer.bounds = CGRect(origin: .zero, size: size)
        content.prepareLoomContent()
        setScale(pipeline.scale)
        layer.addSublayer(content)
        renderer.onInlineMedia = { [weak self] in self?.syncPlayback() }
        renderer.onMediaPlaybackEvent = { [weak self] element, event in
            if let self { LoomHostedLayersPlan.dispatchPlaybackEvent(event, on: element, in: self.runtime) }
        }
        runtime.delegate = self
        renderer.loadShaders(of: document) { [weak self] in self?.rebuild() }
        if startsSources { runtime.activateSources() }
        if rendersInitially { update(force: true) }
    }

    public convenience init(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], size: CGSize = .zero,
                            images: LoomImageSource? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil,
                            startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil) {
        self.init(document: document, theme: context.theme, environment: ContextEnvironment(context), initialState: initialState, size: size,
                  libraries: context.libraries, images: images, layers: layers, trust: trust, scale: scale, startsSources: startsSources,
                  rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry)
    }

    deinit {
        let teardown = { [runtime, content] in
            runtime.delegate = nil
            runtime.stopSources()
            runtime.cancelScheduledActions()
            content.removeFromSuperlayer()
        }
        if Thread.isMainThread { teardown() } else { DispatchQueue.main.async(execute: teardown) }
    }

    public var size: CGSize {
        get { layer.bounds.size }
        set { if layer.bounds.size != newValue { setBounds(newValue); refresh() } }
    }

    private func setBounds(_ size: CGSize) { LoomLayerTransaction.still { layer.bounds = CGRect(origin: .zero, size: size) } }
    public var sizesToFit = false { didSet { if sizesToFit != oldValue { refresh() } } }
    public var fittingWidth: CGFloat? { didSet { if fittingWidth != oldValue { refresh() } } }
    private func setScale(_ scale: CGFloat) { layer.contentsScale = scale; content.contentsScale = scale }
    public var scale: CGFloat {
        get { pipeline.scale }
        set {
            guard newValue > 0, pipeline.setScale(newValue, root: runtime.root) else { return }
            setScale(newValue)
            refreshImageSizes()
            if committed { update(force: true) }
        }
    }

    public var backgroundToken: String? { didSet { applyBackground() } }
    private func applyBackground() { content.backgroundColor = backgroundToken.flatMap { appliedTheme.colorOrNil(.token($0)) } }
    public var images: LoomImageSource? {
        get { textSystem.images }
        set {
            guard newValue !== images else { return }
            pipeline.renderer.images = newValue
            textSystem.images = newValue
            refreshImageSizes()
            rebuild()
        }
    }

    public var hostedLayers: LoomHostedLayerFactory? { get { pipeline.renderer.hostedLayers } set { pipeline.renderer.hostedLayers = newValue; rebuild() } }

    public weak var mediaVisibilityView: LoomHost? {
        didSet {
            guard mediaVisibilityView !== oldValue else { return }
            pipeline.renderer.mediaVisibilityView = mediaVisibilityView
            pipeline.renderer.rehostMedia(under: content)
        }
    }

    public var playsMedia = false { didSet { if playsMedia != oldValue { syncPlayback() } } }
    public var hasPendingUpdate: Bool { cycle.isScheduled || runtime.hasPendingChanges }
    public func updateNow() { update(force: !committed) }
    public func fittingSize(for proposal: CGSize = CGSize(width: CGFloat.infinity, height: .infinity)) -> CGSize {
        if !Thread.isMainThread { return LoomHostedDocumentCycle.fitted(layoutEngine.measureOffscreen(runtime, proposal)) }
        if runtime.hasPendingChanges { updateNow() }
        return measure(proposal)
    }

    private var hosted: LoomHostedDocument<LoomLayerHost> { LoomHostedDocument(runtime: runtime, host: self) }
    public func element(id: String) -> Element? { hosted.element(id: id) }
    public func frame(of element: Element) -> CGRect { element.layoutFrameInRoot }
    public func element(at point: CGPoint, where match: (Element) -> Bool = { _ in true }) -> Element? { hosted.hit(point, where: match)?.element }
    public func takesClick(at point: CGPoint) -> Bool { hosted.takesClick(at: point) }

    @discardableResult
    public func click(at point: CGPoint) -> Bool { hosted.click(at: point) }
    public func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) { onEmit?(name, args) }
    public func loomRuntimeWillScheduleActions(_ runtime: LoomRuntime) {}

    public func loomRuntimeNeedsFlush(_ runtime: LoomRuntime) { if cycle.schedule() { updateLater() } }
    private func updateLater(force: Bool = false) {
        DispatchQueue.main.async { [weak self] in
            guard let self, self.cycle.isScheduled else { return }
            self.update(force: force)
        }
    }

    func rootLayerDidLayout() { if cycle.needsUpdate(for: layer.bounds.size, sizesToFit: sizesToFit) { update(force: false) } }
    private func refresh() { if committed { update(force: false) } }
    private func refreshImageSizes() { if runtime.readsImageSizes { runtime.refreshEnvironment() } }
    func rebuild() {
        guard committed else { return }
        #if LOOM_NO_SWIFT_ENGINE
        page.reset()
        #else
        pipeline.renderer.detach(runtime.root)
        #endif
        LoomPipeline.touchSubtree(runtime.root)
        runtime.invalidateAllLayout()
        update(force: true)
    }

    private func applyTheme() {
        tokens.read(from: runtime)
        let next = theme.applyingDocumentTokens(runtime.document.meta, state: tokens.value)
        let old = appliedTheme
        if let environment = runtime.environment as? ContextEnvironment {
            environment.theme = next
            if !next.sameFonts(old) { runtime.refreshEnvironment() }
        }
        appliedTheme = next
        defer { refreshImageSizes() }
        applyBackground()
        #if LOOM_NO_SWIFT_ENGINE
        textSystem.theme = next; textSystem.reset(); pipeline.renderer.theme = next
        if committed { page.reset(); update(force: true) }
        #else
        guard committed else { return pipeline.retheme(next, runtime: runtime, keepsLayout: false) }
        switch LoomThemeChange(from: old, to: next).step(sameIdentity: next.identity == old.identity) {
        case .recolor, .redraw:
            LoomLayerTransaction.begin(animated: false)
            let result = pipeline.recolor(next, root: runtime.root)
            LoomLayerTransaction.commit()
            if result.reshaped > 0 { update(force: true) }
        case let .rebuild(keepsLayout):
            pipeline.retheme(next, runtime: runtime, keepsLayout: keepsLayout)
            update(force: true)
        }
        #endif
    }

    private func syncPlayback() {
        let renderer = pipeline.renderer
        renderer.layerHostShown = playsMedia
        renderer.updateHostedVisibility()
        guard renderer.hasPlayableMedia else { return }
        renderer.hostedStartDwell = 0
        renderer.updateInlinePlayback(visible: playsMedia ? content.bounds : nil)
    }

    func update(force requestedForce: Bool) {
        guard Thread.isMainThread else { _ = cycle.schedule(); return updateLater(force: requestedForce) }
        guard !cycle.isUpdating else { return }
        if tokens.isStale(in: runtime) { applyTheme() }
        let force = cycle.begin(force: requestedForce)
        defer { cycle.end() }
        let result = runtime.flush()
        let measured = cycle.measures(width: fittingWidth, changed: force || result.needsLayout) ? measure() : intrinsicSize
        let size = sizesToFit ? measured : layer.bounds.size
        if size != layer.bounds.size { setBounds(size) }
        let pass = cycle.pass(force: force, needsLayout: result.needsLayout, removes: !result.removed.isEmpty, size: size, contentFrame: content.frame,
                              animation: result.animation, structuralAnimation: structuralAnimation)
        #if LOOM_NO_SWIFT_ENGINE
        guard page.present(size, layout: pass.laysOut) else { return }
        if pass.laysOut { runtime.endInsertions() }
        if pass.renders || !result.changed.isEmpty { renderPasses += 1 }
        #else
        let renderer = pipeline.renderer
        if pass.laysOut {
            guard layoutEngine.placePage(runtime, in: size) else { return }
            runtime.endInsertions()
        }
        if pass.renders || !renderer.renderMotion(result.changed, root: runtime.root, moved: nil) {
            renderer.render(runtime.root, removed: result.removed, animation: pass.animation, explicit: pass.isExplicit,
                            flushCurve: force ? nil : result.animationCurve, rootFrame: pass.resized ? CGRect(origin: .zero, size: size) : nil)
            renderPasses += 1
        }
        if !renderer.raised.isEmpty { renderer.syncRaised(animation: pass.animation) }
        #endif
        foregroundSlot?.align()
        if pipeline.renderer.hasPlayableMedia { syncPlayback() }
        let changedIntrinsic = cycle.commit(measured: measured)
        if cycle.isScheduled { updateLater() }
        if changedIntrinsic { onIntrinsicSizeChange?(measured) }
        contentSlot?.onScrollPathsChange?()
        onUpdate?()
    }
}
