#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public protocol LoomViewSurface: AnyObject {
    var session: LoomLayoutSession { get }
    var measuresText: Bool { get }
    var inputCaptureHint: String? { get set }
    var textFieldInset: CGFloat { get set }
    func wear(_ theme: LoomTheme)
    func report(to view: LoomRuntimeDelegate)
    func focusInput(_ element: Element) -> Bool
    func showInputCaptureHint()
    func releasePointerLock()
    func conceal(_ element: Element, _ hidden: Bool)
    func press(_ element: Element, _ pressed: Bool)
    func dragFiles(_ paths: [String]) -> Bool
    var measuresMedia: LoomNativeControlMeasure? { get set }
    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func shownShaderFrames(of element: Element) -> Int
    func snapshot(scale: CGFloat) -> LoomPixelImage?
    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage?
    func reveal(_ element: Element, animated: Bool) -> Bool
    func wantShake(_ id: String, silent: Bool)
    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func secretField(_ name: String) -> LoomSecretField
    var holdsSwipedRow: Bool { get }
    var isReordering: Bool { get }
    var allowsSwipe: ((CGFloat) -> Bool)? { get set }
    func closeSwipedRow()
    func finishMotion(of element: Element)
    func isGliding(_ element: Element) -> Bool
    func stopGlide(of element: Element)
    func skipNextAppearances()
    func textLink(at point: CGPoint) -> (element: Element, target: String)?
    func segmentFrames(of element: Element) -> [CGRect]
    func pinRows(of source: LoomViewSurface?)
    func holdRowPins()
    func releaseRowPins(duration: Double, timing: LoomTiming)
    func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool)
    func moveRow(_ row: Element, by offset: CGFloat, fades: Bool, from height: CGFloat?, duration: Double, curve: String)
    func ghost(of row: Element) -> AnyObject?
    func fade(_ ghost: AnyObject, as id: AnyHashable, in frame: CGRect, duration: Double)
    func removeGhosts(_ ids: Set<AnyHashable>)
    var textSelection: LoomSurfaceSelection? { get set }
    var textRules: LoomSurfaceTextRules { get set }
    func text(of element: Element) -> String?
    func text(at point: CGPoint) -> LoomSurfaceText?
    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)?
    func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage?
    var keepsFocus: ((CGPoint) -> Bool)? { get set }
    var pointerCursor: ((CGPoint) -> String?)? { get set }
    func isLifted(_ element: Element) -> Bool
}

public struct LoomSurfaceSelection {
    public let element: Element
    public let range: NSRange
    public init(_ element: Element, _ range: NSRange) { (self.element, self.range) = (element, range) }
}

public struct LoomSurfaceText {
    public let element: Element
    public let word: NSRange
    public let link: (target: String, frame: CGRect)?
    public let isConcealed: Bool
    public init(_ element: Element, word: NSRange, link: (target: String, frame: CGRect)?, isConcealed: Bool) {
        (self.element, self.word, self.link, self.isConcealed) = (element, word, link, isConcealed)
    }
}

public struct LoomSurfaceTextRules {
    public var permits: (() -> Bool)?
    public var color: ((Element) -> LoomColor?)?
    public var copies: ((String) -> Bool)?
    public init() {}
}

public extension LoomViewSurface {
    var measuresText: Bool { true }
    func focusInput(_ element: Element) -> Bool { false }
    func showInputCaptureHint() {}
    func releasePointerLock() {}
    func conceal(_ element: Element, _ hidden: Bool) {}
    func press(_ element: Element, _ pressed: Bool) {}
    func dragFiles(_ paths: [String]) -> Bool { false }
    var measuresMedia: LoomNativeControlMeasure? {
        get { nil }
        set {}
    }
    var textFieldInset: CGFloat {
        get { 8 }
        set {}
    }
    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func shownShaderFrames(of element: Element) -> Int { 0 }
    func snapshot(scale: CGFloat) -> LoomPixelImage? { nil }
    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage? { nil }
    func reveal(_ element: Element, animated: Bool) -> Bool { false }
    func wantShake(_ id: String, silent: Bool) {}
    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool { event.eventKind == .scroll && scroll(event, at: point) }
    func secretField(_ name: String) -> LoomSecretField { LoomSecretField() }
    func segmentFrames(of element: Element) -> [CGRect] { [] }
    func report(to view: LoomRuntimeDelegate) { session.runtime.delegate = view }
    var holdsSwipedRow: Bool { false }
    var isReordering: Bool { false }
    var allowsSwipe: ((CGFloat) -> Bool)? {
        get { nil }
        set {}
    }
    func closeSwipedRow() {}
    func finishMotion(of element: Element) {}
    func isGliding(_ element: Element) -> Bool { false }
    func stopGlide(of element: Element) {}
    func skipNextAppearances() {}
    func textLink(at point: CGPoint) -> (element: Element, target: String)? { nil }
    func pinRows(of source: LoomViewSurface?) {}
    func holdRowPins() {}
    func releaseRowPins(duration: Double, timing: LoomTiming) {}
    func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool) { (RenderedInspection.frame(row) { _ in nil }, false) }
    func moveRow(_ row: Element, by offset: CGFloat, fades: Bool, from height: CGFloat?, duration: Double, curve: String) {}
    func ghost(of row: Element) -> AnyObject? { nil }
    func fade(_ ghost: AnyObject, as id: AnyHashable, in frame: CGRect, duration: Double) {}
    func removeGhosts(_ ids: Set<AnyHashable>) {}
    var textSelection: LoomSurfaceSelection? {
        get { nil }
        set {}
    }
    var textRules: LoomSurfaceTextRules {
        get { LoomSurfaceTextRules() }
        set {}
    }
    func text(of element: Element) -> String? { nil }
    func text(at point: CGPoint) -> LoomSurfaceText? { nil }
    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)? { nil }
    func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? { nil }
    var keepsFocus: ((CGPoint) -> Bool)? {
        get { nil }
        set {}
    }
    var pointerCursor: ((CGPoint) -> String?)? {
        get { nil }
        set {}
    }
    func isLifted(_ element: Element) -> Bool { false }
}

public struct LoomViewSurfaceRequest {
    public let document: Document
    public let context: LoomUIContext
    public let state: [String: Value]
    public let trust: LoomTrust
    public let environment: LoomEnvironment
}

public enum LoomWindowChange {
    case attachment(LoomPlatformWindow?)
    case backingProperties(LoomPlatformWindow)
}

final class LoomPlainSurface: LoomViewSurface {
    let session: LoomLayoutSession
    var inputCaptureHint: String?
    #if !canImport(CoreText)
    private let measurer = LoomLabelMeasurer()

    var measuresMedia: LoomNativeControlMeasure? {
        get { measurer.measuresMedia }
        set { measurer.measuresMedia = newValue }
    }
    #else
    private let measurer = LoomEmptyMeasurer()
    #endif

    init(_ request: LoomViewSurfaceRequest) {
        session = LoomLayoutSession(document: request.document, state: request.state, measurer: measurer, environment: request.environment,
                                    libraries: request.context.libraries, trust: request.trust, maximumElements: request.context.maximumElements, visibleRowsOnly: request.context.virtualizesLists)
        wear(request.context.theme)
    }

    func wear(_ theme: LoomTheme) {
        #if !canImport(CoreText)
        measurer.theme = theme
        #endif
        session.runtime.root.invalidateSubtreeLayout()
    }
}

#if canImport(CoreText)
private final class LoomEmptyMeasurer: TextMeasurer {
    func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
    func imageSize(_ element: Element) -> CGSize { .zero }
}
#endif

public final class LoomHostTooltips {
    struct Held { weak var tips: LoomHostTooltips? }
    let rects: [CGRect]
    public let text: () -> String
    init(_ rects: [CGRect], _ text: @escaping () -> String) { (self.rects, self.text) = (rects, text) }
}

public final class LoomView: LoomHostView, LoomRuntimeDelegate, LoomDocumentHost, LoomHorizontalScrollConsumer {
    private struct Waiting { weak var view: LoomView? }

    public static var makeSurface: ((LoomViewSurfaceRequest) -> LoomViewSurface?)?
    public static var releasePointerLocks: () -> Void = {}
    private static var waiting: [Waiting] = []

    public private(set) var surface: LoomViewSurface
    public var trust: LoomTrust
    public private(set) var context: LoomUIContext
    public var runtime: LoomRuntime { surface.session.runtime }
    public var layoutEngine: LayoutEngine { surface.session.engine }
    public var images: LoomImageSource? {
        didSet {
            guard images !== oldValue else { return }
            imageSourceChanged = true
            needsLayout = true
        }
    }
    public var media: LoomNativeControlFactory? { didSet { rebuildSlots() } }
    public var backgroundToken = "background" { didSet { if backgroundToken != oldValue { LoomHostMotion.requestFrame() } } }
    public var acceptsFocus = true
    public var passesThroughUnpainted = false
    public var onEmit: ((String, [Value]) -> Void)?
    public var onFrameSizeChange: ((_ previous: CGSize, _ current: CGSize) -> Void)?
    public var onHostLayout: (() -> Void)?
    public var onWindowChange: ((LoomWindowChange) -> Void)?
    public var hostHitTest: ((CGPoint, () -> LoomHostView?) -> LoomHostView?)?
    public var hostedLayers: LoomHostedLayerFactory? { didSet { rebuildHostedLayers() } }
    public var hostedLayerFilter: LoomHostedLayerFilter?
    public var playsHostedLayers = true { didSet { if playsHostedLayers != oldValue { syncHostedPlayback() } } }
    var mountedLayers: [LoomMountedLayer] = []
    weak var documentLayer: SimpleLayer?
    private var slots: LoomNativeSlotRegistry?
    private var mounted: [Element] = []
    var controlTimelines: [ObjectIdentifier: LoomControlTimeline] = [:]
    var controlTimelineStop: (() -> Void)?
    public var allowsHitTest: ((CGPoint) -> Bool)?
    public var hitTestRegions: [CGRect]?
    public var claimsHitBeforeSubviews: ((CGPoint) -> Bool)?
    public var claimsUnhandledHit: ((CGPoint) -> Bool)?
    public var passesThroughNonInteractive = false
    public var onUpdate: ((LoomMetrics) -> Void)?
    public private(set) var metrics = LoomMetrics()
    public var onGlidePath: ((Element) -> Void)?
    public var nativeParagraphText: LoomCoreTextBackend.Label?
    public var renderMargins: (create: CGFloat, keep: CGFloat) = (0, 0)
    weak var scrollContentHost: LoomHostView?
    var viewportFollowers = LoomWeakSet<LoomHostView>()
    var viewportSlide: (end: Double, timing: LoomTiming)?
    public override var needsLayout: Bool { didSet { if needsLayout { enqueue() } } }
    var explicitLayoutDirection: LoomInterfaceDirection?
    public private(set) weak var activeElement: Element?
    public var onKeyboardFocus: ((Bool) -> Void)?
    public var onLiveResize: ((LoomLiveResizeEvent) -> Void)?
    public var accessibility = LoomHostAccessibility()
    public var accessibilityHitFallback: ((CGPoint) -> Any?)?
    public var usesAppKitAccessibility = false
    public var pacesHostedStartsWhileScrolling = false
    public var companions: [ObjectIdentifier: AnyObject] = [:]
    public let contentLayer = LoomContentLayer()
    private struct Released { weak var element: Element? }
    private var released: [ObjectIdentifier: Released] = [:]
    public var hostAccessibilityIsElement: (() -> Bool)?
    public var hostAccessibilityChildren: ((() -> [Any]?) -> [Any]?)?
    public var hostedAccessibilityList: LoomHostedAccessibilityList?
    public var scrollerInsets = NSEdgeInsets() { didSet { if !NSEdgeInsetsEqual(scrollerInsets, oldValue) { insetScrollers() } } }
    public var pausesWhenInactive = false { didSet { if pausesWhenInactive != oldValue { followsKeyWindow(); syncHostedPlayback() } } }
    public var inactivePauseRootId: String? { didSet { if inactivePauseRootId != oldValue { syncHostedPlayback() } } }
    let windowObservations = LoomHostObservations()
    var insetsScrollers = false
    public var routesKeys = true
    public var routesShortcutKeys = true
    public var isAccessibilityHidden = false
    public let models: LoomModelAssetSource?
    let hostTextRegistry: LoomHostText?
    public var sounds: LoomAudioAssetSource?
    public var effectBudget: LoomEffectBudget?
    public var onHostPrimaryPointer: ((LoomInputEvent, CGPoint) -> Bool)?
    public var onHostSecondaryPointer: ((LoomInputEvent, CGPoint) -> Bool)?
    public var onHostScrollWheel: ((LoomInputEvent) -> Bool)?
    public var onHostMagnify: ((LoomInputEvent) -> Bool)?
    public weak var documentTextInput: LoomDocumentTextInput?
    var interactionViews: [String: LoomHostView] = [:]
    var concealed: Set<String> = []
    var backingHides = LoomBackingHides()
    let scrolling = LoomViewScrolling()
    var keyframeMirrors: [LoomKeyframeMirror] = []
    var plugins: [LoomViewPlugin] = []
    public static var buttonPointer = false
    public static var buttonFeedback = false
    public static var buttonHoverFallback = true
    public static var allowsPressScaling = true
    public var scrollElasticity = LoomScrollElasticity.automatic
    public var shouldScroll: ((LoomInputEvent) -> Bool)?
    public var onScroll: ((Element) -> Void)? { didSet { followScroll() } }
    private var scrollFollower: Int?
    private var scrollInsets: (top: CGFloat, bottom: CGFloat)?
    public var hostedViewsFollowScroll = true
    public var aboveNativesInScrolls = false
    public var mediaFollowsScroll = false
    public var liftsContentOverMedia = false
    public var copyAttributedText: LoomAttributedTextCopier?
    public private(set) var activationEvent: LoomInputEvent?
    public internal(set) var menuEvent: LoomInputEvent?
    private var tooltips: [LoomHostTooltips.Held] = []
    public var onWindowWillChange: ((LoomViewWindow?) -> Void)?
    public var horizontalScrollClaim: ((CGPoint) -> Bool)?
    public var pointerTrackingRects: [CGRect]?
    public var tracksPointerInActiveApp = false
    public var nativesFollowPaintOrder = false
    public var structuralAnimation = 0.0 { didSet { adoptHostSettings() } }
    public var mediaMeasure: LoomNativeControlMeasure? {
        didSet {
            adoptHostSettings()
            invalidateMedia { _ in true }
        }
    }
    public var inputCaptureHint: String? { didSet { surface.inputCaptureHint = inputCaptureHint } }
    public var textFieldInset: CGFloat = 8 { didSet { surface.textFieldInset = textFieldInset } }
    public private(set) var playbackActive = true
    var eventPassed = false
    var pendingReveal: LoomPendingReveal? { didSet { oldValue?.leave(for: pendingReveal) } }
    var pendingRevealScheduled = false
    public internal(set) var isPlacingMinimalReveal = false
    public var keepsLayoutOnResize = false
    public var externalGlassPress: ((Element, LoomTransform3D?, LoomGlassPressMotion) -> Bool)?
    private var changesPresentation = false
    private var changedPresentation = false
    private(set) var committed = false
    public private(set) var isUpdating = false
    public private(set) var renderPasses = 0
    private var queued = false

    public init(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
                models: LoomModelAssetSource? = nil, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted,
                startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil) {
        self.context = context
        self.trust = trust
        self.images = images
        self.models = models
        self.hostTextRegistry = hostTextRegistry
        self.media = media
        hostedLayers = layers
        surface = Self.surface(for: document, context: context, state: initialState, trust: trust)
        super.init(frame: frame)
        autoresizesSubviews = true
        attachPlugins()
        rebuildSlots()
        surface.report(to: self)
        measuredImageScale = imageScale
        if startsSources { runtime.activateSources() }
        if rendersInitially { updateNow() }
    }

    public convenience init(document: Document, theme: LoomTheme = .light, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
                            models: LoomModelAssetSource? = nil, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted,
                            startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil) {
        self.init(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: initialState, frame: frame, images: images, models: models,
                  media: media, layers: layers, trust: trust, startsSources: startsSources, rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry)
    }

    required public convenience init(frame: CGRect) {
        self.init(document: ContainerLayout.document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame)
    }

    deinit { runtime.stopSources() }

    private static func surface(for document: Document, context: LoomUIContext, state: [String: Value], trust: LoomTrust) -> LoomViewSurface {
        let request = LoomViewSurfaceRequest(document: document, context: context, state: state, trust: trust, environment: context.makeEnvironment())
        return makeSurface.flatMap { $0(request) } ?? LoomPlainSurface(request)
    }

    let themeListeners = LoomThemeListeners()
    var observedThemeScale: CGFloat = 1
    var themeScale: CGFloat { documentLayer?.contentsScale ?? backingScaleFactor }
    private var themeScaleChanged: Bool { !themeListeners.isEmpty && observedThemeScale != themeScale }

    public var theme: LoomTheme {
        get { context.theme }
        set {
            let previous = context.theme
            context.theme = newValue
            applyTheme(previous: previous)
        }
    }

    private func applyTheme(previous: LoomTheme) {
        surface.wear(theme)
        syncThemeSources(themeChanged: previous.identity != theme.identity || previous.isDark != theme.isDark)
        LoomHostMotion.requestFrame()
        if committed { updateNow() }
    }

    private func syncThemeSources(themeChanged: Bool = false) {
        guard !themeListeners.isEmpty, themeChanged || observedThemeScale != themeScale else { return }
        observedThemeScale = themeScale
        notifyThemeListeners()
    }

    public func setPlaybackActive(_ active: Bool) {
        guard playbackActive != active else { return }
        playbackActive = active
        syncHostedPlayback()
        if active {
            runtime.activateSources()
        } else {
            surface.releasePointerLock()
            runtime.suspendSources()
        }
    }

    public override func scrollWheel(with event: LoomInputEvent) {
        if !takesHostEvent(event) { super.scrollWheel(with: event) }
    }

    public override func magnify(with event: LoomInputEvent) {
        if !surface.magnify(event, at: convert(event.locationInWindow, from: nil)), onHostMagnify?(event) != true { super.magnify(with: event) }
    }

    public func performPresentationUpdate(_ changes: () -> Void) {
        guard !changesPresentation else { return changes() }
        changesPresentation = true
        changes()
        changesPresentation = false
        guard changedPresentation else { return }
        changedPresentation = false
        updateNow()
    }

    public override var shownColor: LoomColor { backgroundColor.alpha > 0 ? backgroundColor : theme.color(ColorRef(string: backgroundToken), default: "clear") }
    public var paintsDocument: Bool { runtime.root.hasChildren || !runtime.root.kind.isTransparent }
    private var imageSourceChanged = false
    private var measuredImageScale: CGFloat?
    private var imageScale: CGFloat? { images == nil ? nil : theme.imageScale ?? window?.backingScaleFactor }
    public var hasPendingUpdate: Bool { runtime.hasPendingChanges || !committed || needsLayout || measuredImageScale != imageScale || themeScaleChanged }

    public func updateNow() {
        guard !changesPresentation else { return changedPresentation = true }
        guard !isUpdating, surface.measuresText else { return }
        isUpdating = true
        needsLayout = false
        syncThemeSources()
        if imageSourceChanged || measuredImageScale != imageScale {
            imageSourceChanged = false
            measuredImageScale = imageScale
            runtime.invalidateAllLayout()
            if runtime.readsImageSizes { runtime.refreshEnvironment() }
        }
        applyScrollInsets()
        rebaseHeldRows()
        let started = LoomHostClock.now, measured = layoutEngine.measureCount
        _ = surface.session.layout(in: frame.size)
        if placeHeldRows() { _ = surface.session.layout(in: frame.size) }
        scrolling.held.removeAll(where: \.once)
        insetScrollers()
        metrics.lastLayout = (LoomHostClock.now - started) * 1000
        metrics.measures = layoutEngine.measureCount - measured
        committed = true
        mountSlots()
        mountHostedLayers()
        for id in concealed { element(id: id).map { surface.conceal($0, true) } }
        syncKeyframeMirrors()
        isUpdating = false
        renderPasses += 1
        LoomHostMotion.requestFrame()
        onHostLayout?()
        plugins.forEach { $0.didRender(self) }
        onUpdate?(metrics)
        recheckPendingMinimalReveal()
        schedulePendingReveal()
        if runtime.hasPendingChanges { enqueue() }
    }

    public func updateNow(quietAppears: Bool) {
        if quietAppears { surface.skipNextAppearances() }
        updateNow()
    }

    public func updateNow(movingRows duration: Double) {
        if committed, duration > 0 { surface.session.nextCurve = LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0) }
        updateNow(quietAppears: committed && duration > 0)
    }

    public func updateIfPending() {
        if hasPendingUpdate { updateNow() }
    }

    public static func updateWaiting() {
        let views = waiting
        waiting.removeAll()
        for entry in views {
            guard let view = entry.view else { continue }
            view.queued = false
            view.updateIfPending()
        }
    }

    private func enqueue() {
        guard committed, !queued else { return }
        queued = true
        Self.waiting.append(Waiting(view: self))
        LoomHostMotion.requestFrame()
        if Self.waiting.count == 1 { DispatchQueue.main.async { Self.updateWaiting() } }
    }

    public func handle(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        let handled = runtime.handle(name, arguments, directInput: directInput)
        if handled { updateNow() }
        return handled
    }

    public func publish(_ name: String, _ value: Value) {
        if Thread.isMainThread { runtime.set(name, value) } else { runtime.publish(name, value) }
    }

    public func install(libraries: LoomLibraries) {
        runtime.libraries = libraries
        updateNow()
    }

    public func update(context: LoomUIContext, document: Document? = nil) {
        let next = document ?? runtime.document
        let previous = theme
        self.context = context
        guard next != runtime.document else {
            (runtime.environment as? ContextEnvironment)?.theme = context.theme
            applyTheme(previous: previous)
            return
        }
        let retired = runtime, secrets = retired.secretSlotNames
        var state: [String: Value] = [:]
        for slot in retired.document.state where !secrets.contains(slot.name) { state[slot.name] = retired.value(of: slot.name) }
        let swipe = surface.allowsSwipe
        retired.stopSources()
        retired.cancelPendingAwaits()
        retired.delegate = nil
        #if os(Linux) || os(Windows)
        (surface as? LoomDesktopGlassPressSurface)?.cancelExternalGlassPresses()
        #endif
        surface = Self.surface(for: next, context: context, state: state, trust: trust)
        surface.report(to: self)
        retired.replacement = runtime
        dropScrolling()
        adoptHostSettings()
        surface.inputCaptureHint = inputCaptureHint
        surface.textFieldInset = textFieldInset
        surface.allowsSwipe = swipe
        attachPlugins()
        rebuildSlots()
        rebuildHostedLayers()
        if playbackActive { runtime.activateSources() }
        if committed { updateNow() }
    }

    public func element(id: String) -> Element? { element(id: id, within: runtime.root) }
    public func textLink(at point: CGPoint) -> (element: Element, target: String)? { surface.textLink(at: point) }

    public func element(id: String, within root: Element) -> Element? {
        func visit(_ element: Element) -> Element? {
            if element.style.id == id { return element }
            for child in element.children where element.hostsChosenAlternative(child) {
                if let found = visit(child) { return found }
            }
            return nil
        }
        return visit(root)
    }

    public func hostTooltips(_ rects: [CGRect], _ text: @escaping () -> String) -> AnyObject {
        let tips = LoomHostTooltips(rects, text)
        tooltips.removeAll { $0.tips == nil }
        tooltips.append(.init(tips: tips))
        return tips
    }

    public func hostTooltip(at point: CGPoint) -> String? {
        hostTooltips(at: point).map { $0.text() }.flatMap { $0.isEmpty ? nil : $0 }
    }

    public func hostTooltips(at point: CGPoint) -> LoomHostTooltips? { tooltips.lazy.compactMap(\.tips).first { $0.rects.contains { $0.contains(point) } } }

    private func followScroll() {
        scrollFollower.map(removeScrollObserver)
        scrollFollower = onScroll == nil ? nil : addScrollObserver { [weak self] in self?.onScroll?($0) }
    }

    public func setScrollInsets(top: CGFloat, bottom: CGFloat) {
        scrollInsets = (top, bottom)
        if committed, applyScrollInsets() { updateNow() }
    }

    @discardableResult
    private func applyScrollInsets() -> Bool {
        func first(_ element: Element) -> Element? { element.kind == .scroll ? element : element.children.lazy.filter { element.hostsChosenAlternative($0) }.compactMap(first).first }
        guard let scrollInsets, let scroll = first(runtime.root), !scroll.hasStyleContentInsets,
              scroll.contentInsetTop != scrollInsets.top || scroll.contentInsetBottom != scrollInsets.bottom else { return false }
        (scroll.contentInsetTop, scroll.contentInsetBottom) = scrollInsets
        scroll.invalidateLayout()
        scroll.forEachDescendant { $0.touched = true }
        return true
    }

    func noteActivation(_ event: LoomInputEvent) { (activationEvent, menuEvent) = (event, event.eventKind == .secondaryDown ? event : nil) }
    public var pressTapEvent: LoomInputEvent? { nil }

    public func secretField(_ name: String) -> LoomSecretField { surface.secretField(name) }

    public func element(withId id: String) -> Element? { element(id: id) }

    public func rect(of element: Element) -> CGRect { hosted.posedFrame(of: element) }

    public func takesClick(at point: CGPoint) -> Bool { hosted.takesClick(at: point) }

    @discardableResult public func click(at point: CGPoint) -> Bool {
        activeElement = hosted.clickTarget(at: point)
        guard hosted.click(at: point) else { return false }
        updateIfPending()
        return true
    }

    public func consumesHorizontalScroll(atWindowPoint point: CGPoint) -> Bool {
        if horizontalScrollClaim?(point) == true { return true }
        let local = convert(point, from: nil)
        return hosted.hit(local) { $0.kind == .hscroll && $0.contentSize.width > $0.frame.width } != nil
    }

    var hosted: LoomHostedDocument<LoomStillPoses> {
        LoomHostedDocument(runtime: runtime) { element, _ in !element.style.hidden }
    }

    private func rebuildSlots() {
        slots = nil
        mounted = []
        guard let media else { return }
        slots = LoomNativeSlotRegistry(host: self, factory: media, attach: { parent, child in
            guard let parent = parent.hostView, let child = child.hostView else { return }
            parent.addSubview(child)
        }, onChange: { [weak self] element, value in
            guard let self else { return }
            if let change = element.style.onChange { self.runtime.perform(action: change, on: element, arguments: [value], directInput: true) }
        })
        slots?.onPlaybackEvent = { [weak self] element, event in
            guard let self, let action = element.style.onChange else { return }
            self.runtime.perform(action: action, on: element, arguments: [event])
        }
        if committed {
            mountSlots()
            syncNativePlayback()
        }
    }

    func syncNativePlayback() {
        lazy var viewport = visibleRect
        slots?.syncPlayback { element, host, player in
            guard playbackActive, window?.isVisible == true, host.hostView?.superview === self, !host.isHidden,
                  player.playsInBackgroundWindow || !isInactiveForPause(element),
                  !viewport.isEmpty, !host.frame.isEmpty else { return false }
            guard player.clipsToScrollViewport else { return host.frame.intersects(viewport) }
            return LoomImageVisibility.isVisible(host.frame, of: element, in: viewport) { rect(of: $0) }
        }
    }

    public func nativeView(for element: Element) -> LoomHostView? { slots?.host(of: element)?.hostView }

    @discardableResult
    public func releaseNative(for element: Element) -> LoomHostView? {
        guard let host = slots?.release(element) else { return nil }
        released = released.filter { $0.value.element != nil }
        released[ObjectIdentifier(element)] = Released(element: element)
        mounted.removeAll { $0 === element }
        return host.hostView
    }

    public func textInputResponder(id: String) -> LoomFocusTarget? {
        updateIfPending()
        guard let element = element(id: id) else { return nil }
        if let target = slots?.focusTarget(of: element) { return target }
        return LoomInputLookup.input(at: element).map(focusTarget)
    }

    private func mountSlots() {
        guard let slots else { return }
        var live: [Element] = []
        func visit(_ element: Element) {
            guard !element.style.hidden else { return }
            if element.kind == .media, !offersHostedLayer(element), released[ObjectIdentifier(element)]?.element !== element { live.append(element) }
            for child in element.children where element.hostsChosenAlternative(child) { visit(child) }
        }
        visit(runtime.root)
        for element in mounted where !live.contains(where: { $0 === element }) {
            slots.unmount(element)
            controlTimelines[ObjectIdentifier(element)] = nil
        }
        mounted = live
        for element in live {
            guard let control = slots.mount(element, frame: rect(of: element), theme: theme) as? LoomNativeAnimatedControl else { continue }
            syncControlTimeline(control, element, id: ObjectIdentifier(element))
        }
    }

    public override func layoutSubtreeIfNeeded() {
        updateIfPending()
        for view in subviews { view.layoutSubtreeIfNeeded() }
    }

    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        runtime.publishViewSize(frame.size)
        if committed, !keepsLayoutOnResize { updateNow() }
        onFrameSizeChange?(previous, frame.size)
    }

    private func adoptHostSettings() {
        if structuralAnimation > 0 { surface.session.structuralAnimation = structuralAnimation }
        surface.measuresMedia = mediaMeasure
        if let explicitLayoutDirection { _ = turnLayout(rightToLeft: explicitLayoutDirection == .rightToLeft) }
    }

    public func setInteractionHidden(_ hidden: Bool, id: String) {
        if hidden { concealed.insert(id) } else { concealed.remove(id) }
        element(id: id).map { surface.conceal($0, hidden) }
        LoomHostMotion.requestFrame()
    }

    public func invalidateMedia(_ matching: (String) -> Bool) {
        var found = false
        runtime.root.forEachDescendant { element in
            guard element.kind == .media, matching(element.style.image) else { return }
            element.invalidateLayout()
            found = true
        }
        if found, committed { updateNow() }
    }

    public override func viewWillMove(toWindow window: LoomViewWindow?) {
        super.viewWillMove(toWindow: window)
        #if os(Linux) || os(Windows)
        if self.window != nil, self.window !== window { (surface as? LoomDesktopGlassPressSurface)?.cancelExternalGlassPresses() }
        #endif
        onWindowWillChange?(window)
    }

    public override func liveResizeChanged(_ resizing: Bool) {
        onLiveResize?(resizing ? .began : .ended)
        super.liveResizeChanged(resizing)
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncThemeSources()
        if window != nil { updateIfPending() }
        syncHostedLayers()
        followsKeyWindow()
        plugins.forEach { $0.windowChanged(self) }
        onWindowChange?(.attachment(window))
    }

    public override func rightMouseDown(with event: LoomInputEvent) {
        if !takesSecondaryPress(event) { super.rightMouseDown(with: event) }
    }

    public override func deliver(_ event: LoomInputEvent) {
        if [.secondaryDown, .scroll, .magnify].contains(event.eventKind) || !takesHostEvent(event) { super.deliver(event) }
    }

    private func takesHostEvent(_ event: LoomInputEvent) -> Bool { takesPointer(event) || surfaceTakes(event) }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? {
        guard let hostHitTest else { return routedHit(point) }
        return hostHitTest(point) { routedHit(point) }
    }

    private func routedHit(_ point: CGPoint) -> LoomHostView? {
        let local = CGPoint(x: point.x - frame.minX, y: point.y - frame.minY)
        return routeHit(at: local, overflowing: { nil }, native: { super.hitTest(point, accepting: acceptsNativeHit) })
    }

    private func acceptsNativeHit(_ child: LoomHostView, _ hit: LoomHostView) -> Bool {
        guard let slots else { return true }
        let policy = slots.hitPolicy(for: child)
        if policy.passes(isHitItself: child === hit, isClipped: false) { return false }
        if child === hit { return true }
        var target = hit
        while target !== self, let parent = target.superview, parent !== self {
            if parent === child { return true }
            target = parent
        }
        return policy == .view && !slots.hitPolicy(for: target).passes(isHitItself: target === hit, isClipped: false)
    }

    public func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) { onEmit?(name, args) }
    public func loomRuntimeNeedsFlush(_ runtime: LoomRuntime) { enqueue() }
}

final class LoomStillPoses: LoomHitPoseHost {
    static func isPosed(_ e: Element) -> Bool {
        let s = e.style
        return s.offsetX != 0 || s.offsetY != 0 || s.rotation != 0 || s.scale != 1 || s.scaleX != 1 || s.scaleY != 1
    }

    static func escapesFrame(_ e: Element) -> Bool { !e.kind.isScroll && !e.style.clip }

    static func localPose(_ e: Element) -> LoomTransform3D? {
        let s = e.style, angle = s.rotation * .pi / 180, x = s.scale * s.scaleX, y = s.scale * s.scaleY
        var pose = LoomTransform3D.identity
        (pose.m11, pose.m12, pose.m21, pose.m22) = (x * cos(angle), y * sin(angle), -x * sin(angle), y * cos(angle))
        (pose.m41, pose.m42) = (s.offsetX, s.offsetY)
        return pose
    }
}
#endif
