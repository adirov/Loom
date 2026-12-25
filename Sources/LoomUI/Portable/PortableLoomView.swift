#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public protocol LoomViewSurface: AnyObject {
    var session: LoomLayoutSession { get }
    var measuresText: Bool { get }
    var inputCaptureHint: String? { get set }
    var textFieldInset: CGFloat { get set }
    var dragThreshold: CGFloat { get set }
    func wear(_ theme: LoomTheme)
    func report(to view: LoomRuntimeDelegate)
    func focusInput(_ element: Element) -> Bool
    func showInputCaptureHint()
    func releasePointerLock()
    func passEvent()
    func conceal(_ element: Element, _ hidden: Bool)
    func press(_ element: Element, _ pressed: Bool)
    func dragFiles(_ paths: [String]) -> Bool
    var measuresMedia: LoomNativeControlMeasure? { get set }
    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func shownShaderFrames(of element: Element) -> Int
    func snapshot(scale: CGFloat) -> LoomPixelImage?
    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage?
    func tokenRect(_ element: Element, token id: Int64) -> CGRect?
    func elementInspector(in bounds: CGRect, isInteractive: @escaping (Element) -> Bool) -> LoomElementInspector?
    func picture(of element: Element, in frame: CGRect, scale: CGFloat) -> LoomPixelImage?
    func wantShake(_ id: String, silent: Bool)
    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func secretField(_ name: String) -> LoomSecretField
    var secretTexts: [String: String] { get }
    func setSecretText(_ text: String?, for name: String)
    var holdsSwipedRow: Bool { get }
    var isReordering: Bool { get }
    var allowsSwipe: ((CGFloat) -> Bool)? { get set }
    func closeSwipedRow()
    var swipedRow: LoomSurfaceSwipe? { get }
    var onSwipedRowChange: ((String?) -> Void)? { get set }
    var makeSwipeIcon: LoomRevealIconFactory? { get set }
    func finishMotion(of element: Element)
    func isGliding(_ element: Element) -> Bool
    func stopGlide(of element: Element)
    func skipNextAppearances()
    func shownOpacity(of element: Element) -> Double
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
    func textStyles(of element: Element) -> [LoomSurfaceTextStyle]
    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)?
    func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage?
    var pointerCursor: ((CGPoint) -> String?)? { get set }
    func isLifted(_ element: Element) -> Bool
    func textMeasurer(_ theme: LoomTheme) -> TextMeasurer?
    func placedText(_ element: Element, revealed: Bool, by measurer: TextMeasurer) -> LoomShownText?
    func revealsText(of element: Element) -> Bool
    func highlight(_ highlights: [LoomTextHighlight])
    func pointerState(of element: Element) -> LoomPointerState?
    func setPointerRoll(_ roll: Double, reference: String)
    func hit(_ point: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)?
    func pulse(_ element: Element, since: TimeInterval)
}

public struct LoomSurfaceSwipe {
    public let id: String
    public let isOpen: Bool
    public let isTracked: Bool
    public init(_ id: String, isOpen: Bool, isTracked: Bool) { (self.id, self.isOpen, self.isTracked) = (id, isOpen, isTracked) }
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
    public let linkRange: NSRange?
    public let linkHeader: String?
    public let isConcealed: Bool
    public init(_ element: Element, word: NSRange, link: (target: String, frame: CGRect)?, linkRange: NSRange? = nil, linkHeader: String? = nil, isConcealed: Bool) {
        (self.element, self.word, self.link, self.linkRange, self.linkHeader, self.isConcealed) = (element, word, link, linkRange, linkHeader, isConcealed)
    }
}

public struct LoomSurfaceTextStyle {
    let range: NSRange
    let attributes: [NSAttributedString.Key: Any]

    public init(_ range: NSRange, font: LoomFont, underline: Bool, strikethrough: Bool) {
        self.range = range
        attributes = [.font: font].merging(underline ? [.underlineStyle: 1] : [:]) { $1 }.merging(strikethrough ? [.strikethroughStyle: 1] : [:]) { $1 }
    }

    public init(_ range: NSRange, link: String) { (self.range, attributes) = (range, [.link: link]) }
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
    func passEvent() {}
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
    var dragThreshold: CGFloat {
        get { LoomPressTravel.dragThreshold }
        set {}
    }
    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func shownShaderFrames(of element: Element) -> Int { 0 }
    func snapshot(scale: CGFloat) -> LoomPixelImage? { nil }
    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage? { nil }
    func tokenRect(_ element: Element, token id: Int64) -> CGRect? { nil }
    func elementInspector(in bounds: CGRect, isInteractive: @escaping (Element) -> Bool) -> LoomElementInspector? { nil }
    func picture(of element: Element, in frame: CGRect, scale: CGFloat) -> LoomPixelImage? { nil }
    func wantShake(_ id: String, silent: Bool) {}
    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool { event.eventKind == .scroll && scroll(event, at: point) }
    func secretField(_ name: String) -> LoomSecretField { LoomSecretField() }
    func textMeasurer(_ theme: LoomTheme) -> TextMeasurer? { nil }
    func placedText(_ element: Element, revealed: Bool, by measurer: TextMeasurer) -> LoomShownText? { nil }
    func revealsText(of element: Element) -> Bool { false }
    func highlight(_ highlights: [LoomTextHighlight]) {}
    var secretTexts: [String: String] { [:] }
    func setSecretText(_ text: String?, for name: String) {}
    func segmentFrames(of element: Element) -> [CGRect] { [] }
    func report(to view: LoomRuntimeDelegate) { session.runtime.delegate = view }
    var holdsSwipedRow: Bool { false }
    var isReordering: Bool { false }
    var allowsSwipe: ((CGFloat) -> Bool)? {
        get { nil }
        set {}
    }
    func closeSwipedRow() {}
    var swipedRow: LoomSurfaceSwipe? { nil }
    var onSwipedRowChange: ((String?) -> Void)? {
        get { nil }
        set {}
    }
    var makeSwipeIcon: LoomRevealIconFactory? {
        get { nil }
        set {}
    }
    func finishMotion(of element: Element) {}
    func isGliding(_ element: Element) -> Bool { false }
    func stopGlide(of element: Element) {}
    func skipNextAppearances() {}
    func shownOpacity(of element: Element) -> Double { element.style.opacity }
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
    func textStyles(of element: Element) -> [LoomSurfaceTextStyle] { [] }
    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)? { nil }
    func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? { nil }
    func pointerState(of element: Element) -> LoomPointerState? { nil }
    func setPointerRoll(_ roll: Double, reference: String) {}
    var pointerCursor: ((CGPoint) -> String?)? {
        get { nil }
        set {}
    }
    func isLifted(_ element: Element) -> Bool { false }
    func hit(_ point: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? { nil }
    func pulse(_ element: Element, since: TimeInterval) {}
}

public struct LoomViewSurfaceRequest {
    public let document: Document
    public let context: LoomUIContext
    public let state: [String: Value]
    public let trust: LoomTrust
    public let environment: LoomEnvironment
    public let gradientSpaces: LoomSurfaceGradientSpaces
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

    private var contextEnvironment: ContextEnvironment
    public private(set) var surface: LoomViewSurface
    let gradientSpaces: LoomSurfaceGradientSpaces
    public var trust: LoomTrust {
        didSet {
            runtime.trust = trust
            if trust != oldValue { needsLayout = true }
        }
    }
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
    public var childDocuments: [String: LoomChildDocument] = [:] { didSet { childDocumentsChanged(from: oldValue) } }
    var pendingChildViews = LoomPendingChildren<LoomChildDocumentControl>()
    public var backgroundToken = "background" { didSet { if backgroundToken != oldValue { LoomHostMotion.requestFrame() } } }
    public var acceptsFocus = true
    public var passesThroughUnpainted = false
    public var onEmit: ((String, [Value]) -> Void)?
    public var onFrameSizeChange: ((_ previous: CGSize, _ current: CGSize) -> Void)?
    public var onHostLayout: (() -> Void)?
    public var onWindowChange: ((LoomWindowChange) -> Void)?
    public var hostHitTest: ((CGPoint, () -> LoomHostView?) -> LoomHostView?)?
    public var hostedLayers: LoomHostedLayerFactory? { didSet { unmountHostedLayers(); mountMedia() } }
    public var hostedLayerFilter: LoomHostedLayerFilter? { didSet { if hostedLayers != nil { mountMedia() } } }
    public var playsHostedLayers = true { didSet { if playsHostedLayers != oldValue { syncHostedPlayback() } } }
    var mountedLayers: [LoomMountedLayer] = []
    weak var documentLayer: SimpleLayer?
    private(set) var slots: LoomNativeSlotRegistry?
    private var mountedHierarchy = (0, 0)
    private(set) var mounted: [Element] = []
    var presentationRoutes: [ObjectIdentifier: LoomPresentationRoute] = [:]
    var housed: Set<ObjectIdentifier> = []
    private var rounded: [ObjectIdentifier: Rounded] = [:]

    private struct Rounded {
        weak var view: LoomHostView?
        let masked: Bool
    }
    private var followedOpacity: [ObjectIdentifier: FollowedOpacity] = [:]

    private struct FollowedOpacity {
        weak var view: LoomHostView?
        let levels: [Double]
    }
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
    private var margins: (create: CGFloat, keep: CGFloat) = (200, 520)
    public var renderMargins: (create: CGFloat, keep: CGFloat) {
        get { margins }
        set { margins = (newValue.create, max(newValue.create, newValue.keep)) }
    }
    public var prewarmsListText = true
    public var shapesOffMain = true
    public var coalescesListScrollUpdates = true
    var hostRules = LoomView.defaultHostRules { didSet { surface.session.hostRules = hostRules } }
    weak var scrollContentHost: LoomHostView?
    var viewportFollowers = LoomWeakSet<LoomHostView>()
    var viewportSlide: (end: Double, timing: LoomTiming)?
    public override var needsLayout: Bool { didSet { if needsLayout { enqueue() } } }
    var explicitLayoutDirection: LoomInterfaceDirection?
    public internal(set) weak var activeElement: Element?
    public var onKeyboardFocus: ((Bool) -> Void)?
    public var onRevealChange: ((String?) -> Void)? { didSet { adoptSwipeHooks() } }
    public var makeRevealIcon: LoomRevealIconFactory? { didSet { adoptSwipeHooks() } }
    public var onHostHide: (() -> Void)?
    public var onHostUnhide: (() -> Void)?
    public var onVisibleRectChange: ((CGRect) -> Void)? { didSet { observeVisibleRect() } }
    private var visibleRects = LoomVisibleRectObservation()
    public var onLiveResize: ((LoomLiveResizeEvent) -> Void)?
    public var accessibility = LoomHostAccessibility()
    public var accessibilityHitFallback: ((CGPoint) -> Any?)?
    public var usesAppKitAccessibility = false
    public var companions: [ObjectIdentifier: AnyObject] = [:]
    public let contentLayer = LoomContentLayer()
    private struct Released {
        weak var element: Element?
        weak var view: LoomHostView?
    }
    private var released: [ObjectIdentifier: Released] = [:]
    public var hostAccessibilityIsElement: (() -> Bool)?
    public var hostAccessibilityParent: ((() -> Any?) -> Any?)?
    public var hostAccessibilityHitTest: ((CGPoint, () -> Any?) -> Any?)?
    public var hostAccessibilityChildren: ((() -> [Any]?) -> [Any]?)?
    public var hostedAccessibilityList: LoomHostedAccessibilityList?
    public var usesAccessibilityRowProxy: ((Element) -> Bool)?
    public var accessibilityRowProxyPolicy: (() -> (id: String, includes: Bool, model: AnyObject?))?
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
    public var onHostAppearanceChange: (() -> Void)?
    private(set) var contextPaint: LoomContextPaintTiles?
    public var onHostMagnify: ((LoomInputEvent) -> Bool)?
    public weak var documentTextInput: LoomDocumentTextInput?
    public var firstMouse: ((LoomInputEvent?) -> Bool)?
    var interactionViews: [String: LoomHostView] = [:]
    var concealed: Set<String> = []
    var backingHides = LoomBackingHides()
    let scrolling = LoomViewScrolling()
    let paging = LoomViewPaging()
    let hostedPace = LoomHostedPace()
    var keyframeMirrors: [LoomKeyframeMirror] = []
    public var overlayEffects: LoomOverlayEffectFactory?
    public internal(set) var windowOverlays: [LoomWindowOverlay] = []
    var overlayState: LoomOverlayEffects?
    var plugins: [LoomViewPlugin] = []
    var pointerObservers: [Int: () -> Void] = [:]
    var nextPointerObserver = 0
    public static var buttonPointer = false
    public static var buttonFeedback = false
    public static var buttonHoverFallback = true
    public static var allowsPressScaling = true
    public var scrollElasticity = LoomScrollElasticity.automatic
    public var shouldScroll: ((LoomInputEvent) -> Bool)?
    public var onUnconsumedScrollWheel: ((LoomInputEvent) -> Bool)?
    public var onScroll: ((Element) -> Void)? { didSet { followScroll() } }
    private var scrollFollower: Int?
    private var scrollInsets: (top: CGFloat, bottom: CGFloat)?
    public var hostedViewsFollowScroll = true
    public var aboveNativesInScrolls = false
    public var mediaFollowsScroll = false
    public var liftsContentOverMedia = false
    public var copyText: LoomTextCopier? { didSet { surface.textRules.copies = copyText } }
    public var copyAttributedText: LoomAttributedTextCopier?
    public var textMenu: LoomTextMenuPresenter?
    public var selectionOnlyTextMenu: ((Element) -> Bool)?
    public var originalTextForCopy: ((Element) -> NSAttributedString?)?
    public var hostedTextSelection: LoomHostedTextSelection?
    public var preservesTextSelectionOnPress: ((_ selected: Element, _ pressed: Element) -> Bool)?
    public var activationEvent: LoomInputEvent? { handledEvent([.primaryDown, .primaryUp, .secondaryDown]) }
    private var openedMenuEvent: LoomInputEvent?
    public internal(set) var menuEvent: LoomInputEvent? {
        get { openedMenuEvent ?? handledEvent([.secondaryDown]) }
        set { openedMenuEvent = newValue }
    }
    private var tooltips: [LoomHostTooltips.Held] = []
    public var onWindowWillChange: ((LoomViewWindow?) -> Void)?
    public var horizontalScrollClaim: ((CGPoint) -> Bool)?
    public var pointerTrackingRects: [CGRect]?
    public var tracksPointerInActiveApp = false
    public var tracksPointerDuringDrag = false
    public var onHostPointerMove: ((CGPoint?) -> Void)? { didSet { LoomPointerTracking.follow(self) } }
    var isPointerInside = false
    public var preservesPointerFocus: ((CGPoint) -> Bool)?
    public var requiresTopmostPressTarget: ((Element) -> Bool)?
    public var usesWindowPointerForPressTarget: ((Element) -> Bool)?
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
    public var dragThreshold = LoomPressTravel.dragThreshold { didSet { surface.dragThreshold = dragThreshold } }
    public private(set) var playbackActive = true
    var renderedTextState: LoomRenderedTextState?
    var activeTextSearches = 0
    var textVisibilityGeneration: UInt64 = 0
    public var onRenderedTextInvalidated: (() -> Void)?
    var eventPassed = false
    var pendingReveal: LoomPendingReveal? {
        didSet {
            if pendingReveal !== oldValue { (surface.session.followsLists, surface.session.listsChanged) = (pendingReveal?.isMinimal == true, false) }
            oldValue?.leave(for: pendingReveal)
        }
    }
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

    public init(document: Document, context: LoomUIContext, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
                models: LoomModelAssetSource? = nil, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted,
                startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil, usesContextInk: Bool = false) {
        self.context = context
        self.trust = trust
        self.images = images
        self.models = models
        self.hostTextRegistry = hostTextRegistry
        self.media = media
        hostedLayers = layers
        let spaces = LoomSurfaceGradientSpaces()
        gradientSpaces = spaces
        contextEnvironment = (environment as? ContextEnvironment) ?? ContextEnvironment(context)
        contextEnvironment.theme = context.theme
        surface = Self.surface(environment: environment ?? contextEnvironment, for: document, context: context, state: initialState, trust: trust, gradientSpaces: spaces)
        super.init(frame: frame)
        autoresizesSubviews = true
        adoptContextTextActions()
        _ = Self.installEffectsLibrary
        attachPlugins()
        rebuildSlots()
        surface.report(to: self)
        measuredImageScale = imageScale
        if usesContextInk, trust == .app { contextPaint = LoomContextPaintTiles() }
        if startsSources { runtime.activateSources() }
        if rendersInitially { updateNow() }
    }

    public convenience init(document: Document, theme: LoomTheme = .light, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
                            models: LoomModelAssetSource? = nil, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted,
                            startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil, usesContextInk: Bool = false) {
        self.init(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), environment: environment, initialState: initialState, frame: frame, images: images, models: models,
                  media: media, layers: layers, trust: trust, startsSources: startsSources, rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry,
                  usesContextInk: usesContextInk)
    }

    required public convenience init(frame: CGRect) {
        self.init(document: ContainerLayout.document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame)
    }

    deinit {
        runtime.stopSources()
        visibleRects.removeObservers()
        pendingReveal?.finishPlacement()
    }

    private func adoptSwipeHooks() { (surface.onSwipedRowChange, surface.makeSwipeIcon) = (onRevealChange, makeRevealIcon) }

    private func observeVisibleRect() {
        guard visibleRects.restart(attached: window != nil, hasCallback: onVisibleRectChange != nil) else { return }
        for view in sequence(first: self as LoomHostView, next: \.superview) {
            visibleRects.observers.append(NotificationCenter.default.addObserver(forName: Self.frameDidChangeNotification, object: view, queue: nil) { [weak self] _ in self?.reportVisibleRect() })
        }
        reportVisibleRect()
    }

    private func reportVisibleRect() {
        guard let onVisibleRectChange, window != nil else { return }
        let rect = visibleRect
        if visibleRects.update(rect) { onVisibleRectChange(rect) }
    }

    public override func viewDidHide() { onHostHide?() }
    public override func viewDidUnhide() { onHostUnhide?() }

    private static func surface(environment: LoomEnvironment, for document: Document, context: LoomUIContext, state: [String: Value], trust: LoomTrust,
                                gradientSpaces: LoomSurfaceGradientSpaces) -> LoomViewSurface {
        let request = LoomViewSurfaceRequest(document: document, context: context, state: state, trust: trust, environment: environment,
                                             gradientSpaces: gradientSpaces)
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
        dropRenderedText()
        syncThemeSources(themeChanged: previous.identity != theme.identity || previous.isDark != theme.isDark)
        LoomHostMotion.requestFrame()
        if committed { updateNow() }
        if previous.isDark != theme.isDark { onHostAppearanceChange?() }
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

    public override func mouseDragged(with event: LoomInputEvent) {
        if onHostPrimaryPointer?(event, convert(event.locationInWindow, from: nil)) != true { super.mouseDragged(with: event) }
    }

    public override func mouseUp(with event: LoomInputEvent) {
        if onHostPrimaryPointer?(event, convert(event.locationInWindow, from: nil)) != true { super.mouseUp(with: event) }
    }

    public override func scrollWheel(with event: LoomInputEvent) {
        if !takesHostEvent(event), !takesUnconsumedWheel(event) { super.scrollWheel(with: event) }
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
        surface.session.hostRules = hostRules
        _ = surface.session.layout(in: frame.size)
        let flushed = surface.session.lastUpdate, motion = surface.session.askedMotion
        if placeHeldRows() { _ = surface.session.layout(in: frame.size) }
        settleLayout()
        scrolling.held.removeAll(where: \.once)
        insetScrollers()
        let laidOut = LoomHostClock.now
        metrics.lastFlush = (flushed - started) * 1000
        metrics.lastLayout = (laidOut - flushed) * 1000
        metrics.elements = runtime.liveElements
        metrics.measures = layoutEngine.measureCount - measured
        committed = true
        syncPresentationHostFrames(animation: motion.duration, curve: motion.curve)
        mountMedia()
        for id in concealed { element(id: id).map { surface.conceal($0, true) } }
        syncKeyframeMirrors()
        metrics.lastRender = (LoomHostClock.now - laidOut) * 1000
        metrics.liveLayers = mountedLayers.count
        dropRenderedText()
        isUpdating = false
        renderPasses += 1
        LoomHostMotion.requestFrame()
        layOutHost()
        plugins.forEach { $0.didRender(self) }
        onUpdate?(metrics)
        if surface.session.listsChanged {
            surface.session.listsChanged = false
            recheckPendingMinimalReveal()
        }
        schedulePendingReveal()
        if runtime.hasPendingChanges { enqueue() }
    }

    private func layOut() {
        _ = surface.session.layout(in: frame.size)
        if placeHeldRows() { _ = surface.session.layout(in: frame.size) }
    }

    private func settleLayout() {
        for _ in 0 ..< LoomLazyAppearanceCoordinator.maximumFlushPasses {
            guard runtime.publishGeometry(feedback: .heldUntilSettled) || surface.session.runAppearanceHandlers() else { return }
            layOut()
        }
    }

    private var laysOutHost = false

    private func layOutHost() {
        guard !laysOutHost else { return }
        laysOutHost = true
        onHostLayout?()
        laysOutHost = false
    }

    public func updateNow(quietAppears: Bool) {
        if quietAppears { surface.skipNextAppearances() }
        updateNow()
    }

    public func updateNow(movingRows duration: Double) {
        if committed, duration > 0 { surface.session.nextCurve = LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0) }
        updateNow(quietAppears: committed && duration > 0)
    }

    public func updateNow(preservingScrollOffsetOf scroll: Element) {
        scrolling.held.removeAll { $0.scroll === scroll }
        surface.session.freeScroll = scroll
        updateNow()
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
        adoptContextTextActions()
        guard next != runtime.document else {
            contextEnvironment.refresh(context)
            runtime.refreshEnvironment()
            runtime.invalidateAllLayout()
            applyTheme(previous: previous)
            return
        }
        let margin = surface.session.lazyMargin
        pendingReveal = nil
        let retired = runtime, secrets = retired.secretSlotNames
        var state: [String: Value] = [:]
        for slot in retired.document.state where !secrets.contains(slot.name) { state[slot.name] = retired.value(of: slot.name) }
        let swipe = surface.allowsSwipe, secretTexts = surface.secretTexts, textRules = surface.textRules, cursor = surface.pointerCursor
        retired.stopSources()
        retired.cancelPendingAwaits()
        retired.delegate = nil
        #if os(Linux) || os(Windows)
        (surface as? LoomDesktopGlassPressSurface)?.cancelExternalGlassPresses()
        #endif
        contextEnvironment = ContextEnvironment(context)
        surface = Self.surface(environment: contextEnvironment, for: next, context: context, state: state, trust: trust, gradientSpaces: gradientSpaces)
        surface.report(to: self)
        for (name, text) in secretTexts { surface.setSecretText(text, for: name) }
        retired.replacement = runtime
        dropRenderedText()
        if surface.session.lazyMargin == nil { surface.session.lazyMargin = margin }
        dropScrolling()
        endPaging()
        adoptHostSettings()
        surface.pointerCursor = cursor
        surface.inputCaptureHint = inputCaptureHint
        surface.textFieldInset = textFieldInset
        surface.allowsSwipe = swipe
        surface.dragThreshold = dragThreshold
        adoptSwipeHooks()
        surface.textRules = textRules
        attachPlugins()
        rebuildSlots()
        unmountHostedLayers()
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
        let previous = scrollFollower
        scrollFollower = onScroll == nil ? nil : addScrollObserver { [weak self] in self?.onScroll?($0) }
        previous.map(removeScrollObserver)
    }

    public var lazyMargin: CGFloat {
        get { surface.session.lazyMargin ?? LoomLayoutSession.standardLazyMargin }
        set { surface.session.lazyMargin = newValue }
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

    private func handledEvent(_ kinds: Set<LoomEventKind>) -> LoomInputEvent? {
        LoomPortableInput.shared.currentEvent.flatMap { kinds.contains($0.eventKind) ? $0 : nil }
    }

    public var pressTapEvent: LoomInputEvent? { nil }

    public func secretField(_ name: String) -> LoomSecretField { surface.secretField(name) }

    public func setSecretText(_ text: String?, for name: String) {
        guard !name.isEmpty, surface.secretTexts[name] != text else { return }
        surface.setSecretText(text, for: name)
        needsLayout = true
        enqueue()
    }

    public func element(withId id: String) -> Element? { element(id: id) }

    public func rect(of element: Element) -> CGRect {
        let place = place(of: element)
        return presentation(of: element)?.host.map { convert(place, from: $0) } ?? place
    }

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
        makeSlots()
        mountMedia()
    }

    private func makeSlots() {
        for element in mounted { slots?.host(of: element)?.hostView.map { round($0, 0); resetOpacity(of: $0) } }
        slots = nil
        mounted = []
        guard media != nil || !childDocuments.isEmpty else { return }
        slots = LoomNativeSlotRegistry(host: self, factory: { [weak self] element, changed in
            self?.makeChildDocumentControl(element) ?? self?.media?(element, changed)
        }, attach: { parent, child in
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
    }

    func syncNativePlayback() {
        lazy var viewport = visibleRect
        slots?.syncPlayback { element, host, player in
            guard playbackActive, !host.isHidden else { return false }
            if let view = host.hostView, showsPresented(view) { return player.playsInBackgroundWindow || !isInactiveForPause(element) }
            guard window?.isVisible == true, host.hostView?.superview === self,
                  player.playsInBackgroundWindow || !isInactiveForPause(element),
                  !viewport.isEmpty, !host.frame.isEmpty else { return false }
            guard player.clipsToScrollViewport else { return host.frame.intersects(viewport) }
            return LoomImageVisibility.isVisible(host.frame, of: element, in: viewport) { rect(of: $0) }
        }
    }

    private func childDocumentsChanged(from old: [String: LoomChildDocument]) {
        adoptHostSettings()
        if slots == nil || (media == nil && childDocuments.isEmpty) { makeSlots() }
        let changes = LoomChildDocumentChanges.compare(old, childDocuments)
        var affected = false
        runtime.root.forEachDescendant { element in
            guard element.kind == .media, let change = changes[element.style.image] else { return }
            pendingChildViews.take(for: element)
            if change == .replaced { slots?.unmount(element) }
            element.invalidateLayout()
            affected = true
        }
        if affected, committed { updateNow() }
    }

    func childDocumentControl(of element: Element) -> LoomChildDocumentControl? { slots?.control(of: element) as? LoomChildDocumentControl }

    public func nativeView(for element: Element) -> LoomHostView? { slots?.host(of: element)?.hostView }
    func element(mounting view: LoomHostView) -> Element? {
        slots?.element(of: view) ?? (view as? LoomLayerView)?.hosted.hostedMount?.element ?? released.values.first { $0.view === view }?.element
    }

    public func hostsContent(of element: Element) -> Bool {
        nativeView(for: element) != nil || mountedLayers.contains { $0.element === element && $0.isCurrent }
    }

    @discardableResult
    public func releaseNative(for element: Element) -> LoomHostView? {
        guard let host = slots?.release(element) else { return nil }
        released = released.filter { $0.value.element != nil }
        released[ObjectIdentifier(element)] = Released(element: element, view: host.hostView)
        mounted.removeAll { $0 === element }
        host.hostView?.viewport = nil
        return host.hostView
    }

    public func textInputResponder(id: String) -> LoomFocusTarget? {
        updateIfPending()
        guard let element = element(id: id) else { return nil }
        if let target = slots?.focusTarget(of: element) { return target }
        return LoomInputLookup.input(at: element).map(focusTarget)
    }

    func regain(_ element: Element) { released[ObjectIdentifier(element)] = nil }

    private func mountMedia() {
        guard committed, slots != nil || hostedLayers != nil else { return }
        mountedHierarchy = hierarchy
        let hasLayers = hostedLayers != nil, filter = hostedLayerFilter, hasSlots = slots != nil
        var live = mounted
        var count = 0
        var layers: [Element] = [], layered: Set<ObjectIdentifier>?
        layers.reserveCapacity(mountedLayers.count)
        func takesLayer(_ element: Element) -> Bool { layered?.contains(ObjectIdentifier(element)) ?? (hasLayers && filter?(element) ?? true) }
        func visit(_ element: Element) {
            guard !element.style.hidden else { return }
            if element.kind == .media {
                if takesLayer(element) { layers.append(element) }
                else if hasSlots, released[ObjectIdentifier(element)]?.element !== element {
                    if count == live.count { live.append(element) }
                    else if live[count] !== element { live[count] = element }
                    count += 1
                }
            }
            for child in element.children where element.hostsChosenAlternative(child) { visit(child) }
        }
        visit(runtime.root)
        if let hostedLayers {
            mountHostedLayers(layers, factory: hostedLayers)
            if hasSlots, mountedLayers.count != layers.count {
                layered = Set(mountedLayers.lazy.map { ObjectIdentifier($0.element) })
                count = 0
                visit(runtime.root)
            }
        }
        if count < live.count { live.removeLast(live.count - count) }
        if let slots { mountSlots(live, in: slots) }
        stackHostedViews()
        if hasLayers { syncHostedPlayback() } else { syncNativePlayback() }
    }

    private func mountSlots(_ live: [Element], in slots: LoomNativeSlotRegistry) {
        if !mounted.isEmpty, !mounted.elementsEqual(live, by: ===) {
            let kept = Set(live.lazy.map(ObjectIdentifier.init))
            for element in mounted where !kept.contains(ObjectIdentifier(element)) {
                slots.host(of: element)?.hostView.map { round($0, 0); resetOpacity(of: $0) }
                slots.unmount(element)
                controlTimelines[ObjectIdentifier(element)] = nil
                housed.remove(ObjectIdentifier(element))
            }
        }
        mounted = live
        for element in live {
            let control = slots.mount(element, frame: place(of: element), theme: theme)
            slots.host(of: element)?.hostView.map { _ = house($0, of: element) }
            clipSlot(element)
            slots.host(of: element)?.hostView.map { view in
                round(view, hostedRadius(of: element))
                if control?.followsAncestorOpacity == true { followOpacity(view, of: element) }
            }
            guard element.style.keyframes != nil || !controlTimelines.isEmpty,
                  let animated = control as? LoomNativeAnimatedControl else { continue }
            syncControlTimeline(animated, element, id: ObjectIdentifier(element))
        }
    }

    func stackHostedViews() {
        if nativesFollowPaintOrder { stackHostedViews(of: runtime.root, in: self) }
        for route in presentationRoutes.values {
            if let element = route.element, let host = route.host { stackHostedViews(of: element, in: host) }
        }
    }

    private func stackHostedViews(of root: Element, in parent: LoomHostView) {
        let ranks = HostedPaintOrder(from: root, hosts: { $0.kind == .media }, isDrawn: { _ in false }).ranks
        let placed = mounted.map { ($0, slots?.host(of: $0)?.hostView) } + mountedLayers.map { ($0.element, $0.view) }
        let hosted = placed.compactMap { element, view -> (rank: Int, view: LoomHostView)? in
            guard let view, view.superview === parent else { return nil }
            return ranks[ObjectIdentifier(element)].map { ($0, view) }
        }
        HostedPaintOrder.restacked(parent.subviews, hosted: hosted)?.forEach(parent.addSubview)
    }

    private func hostedRadius(of element: Element) -> CGFloat {
        let frame = place(of: element)
        return hostedPath(of: element).reduce(0) { radius, clip in
            let corners = LoomCornerGeometry(clip.style.corners, fallback: clip.style.cornerRadius), own = corners?.topLeading ?? clip.style.cornerRadius
            guard own > 0, clip === element || HostedClipPlan.clip(of: clip, viewports: false) != nil, corners.map({ $0 == .init(topLeading: own, topTrailing: own, bottomLeading: own, bottomTrailing: own) }) != false else { return radius }
            var plan = HostedClipPlan(frame: frame, flipsY: false, overflows: false)
            let bounds = place(of: clip)
            _ = plan.addBounds(bounds, radius: HostedClipPlan.radius(own, in: bounds.size, unlimited: false), uniform: true, continuous: false)
            return max(radius, plan.frameRadius ?? 0)
        }
    }

    func followOpacity(_ view: LoomHostView, of element: Element) {
        guard runtime.hasOpacity else { return }
        let id = ObjectIdentifier(view), known = followedOpacity[id].flatMap { $0.view === view ? $0.levels : nil }
        let path = hostedPath(of: element), levels = path.map { Double(min(1, max(0, $0.style.opacity))) }
        guard levels != known else { return }
        followedOpacity[id] = FollowedOpacity(view: view, levels: levels)
        let level = levels.reduce(1, *), previous = known?.reduce(1, *)
        guard level != previous ?? 1 else { return }
        guard let known, known.count == levels.count,
              let style = zip(path, zip(known, levels)).first(where: { $1.0 != $1.1 })?.0.style, style.animation > 0 else {
            view.alphaValue = CGFloat(level)
            return
        }
        view.fade(from: view.shownOpacity, to: level, style.animationCurve ?? LoomCurve(kind: .timing("default"), duration: style.animation, delay: 0), completion: nil)
    }

    func resetOpacity(of view: LoomHostView) {
        guard followedOpacity.removeValue(forKey: ObjectIdentifier(view))?.view === view else { return }
        view.alphaValue = 1
    }

    private func round(_ view: LoomHostView, _ radius: CGFloat) {
        let id = ObjectIdentifier(view), known = rounded[id].flatMap { $0.view === view ? $0 : nil }
        guard known != nil || radius > 0 && view.cornerRadius == 0 else { return }
        let masked = known?.masked ?? view.masksToBounds
        rounded[id] = radius > 0 ? Rounded(view: view, masked: masked) : nil
        (view.cornerRadius, view.masksToBounds) = (radius, masked || radius > 0)
    }

    public override func layoutSubtreeIfNeeded() {
        updateIfPending()
        for view in subviews { view.layoutSubtreeIfNeeded() }
    }

    public var slotsLag: Bool {
        guard committed, slots != nil || hostedLayers != nil else { return false }
        return mountedHierarchy != hierarchy || mounted.contains { slots?.isPlaced($0, at: place(of: $0)) == false }
            || mountedLayers.contains { $0.isCurrent && $0.place != place(of: $0.element) }
    }

    func followScrolling() {
        guard committed, !isUpdating, !hasPendingUpdate else { return }
        if runtime.publishGeometry(feedback: .heldUntilSettled) { return updateNow() }
        syncPresentationHostFrames(animation: 0, curve: nil)
        guard slotsLag else { return }
        if mountedHierarchy != hierarchy {
            mountMedia()
            return
        }
        for element in mounted {
            slots?.move(element, to: place(of: element))
            clipSlot(element)
        }
        moveHostedLayers()
        if hostedLayers != nil { syncHostedPlayback() } else { syncNativePlayback() }
    }

    private var hierarchy: (Int, Int) { (runtime.hierarchyGeneration, layoutEngine.alternativeSwitchCount) }

    private func clipSlot(_ element: Element) {
        guard let host = slots?.host(of: element)?.hostView else { return }
        host.viewport = viewport(of: element, inStrips: slots?.clipsToScrollViewport(element) == true)
    }

    func viewport(of element: Element, inStrips: Bool) -> CGRect? {
        hostedPath(of: element).dropFirst().reduce(nil) { shown, ancestor in
            guard ancestor.kind == .scroll || HostedClipPlan.clip(of: ancestor, viewports: inStrips) != nil else { return shown }
            let frame = place(of: ancestor)
            return shown.map { $0.intersection(frame) } ?? frame
        }
    }

    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        runtime.publishViewSize(frame.size)
        if committed, !keepsLayoutOnResize { updateNow() }
        onFrameSizeChange?(previous, frame.size)
    }

    private static var defaultHostRules: LoomHostRules {
        var rules = LoomHostRules()
        rules.rowKeep = 4
        return rules
    }

    private func adoptHostSettings() {
        if structuralAnimation > 0 { surface.session.structuralAnimation = structuralAnimation }
        surface.measuresMedia = childDocuments.isEmpty ? mediaMeasure : { [weak self] element, maxWidth in
            self?.measureChildDocument(element, maxWidth: maxWidth) ?? self?.mediaMeasure?(element, maxWidth)
        }
        if let explicitLayoutDirection { _ = turnLayout(rightToLeft: explicitLayoutDirection == .rightToLeft) }
    }

    public override func accessibilityParent() -> Any? {
        if let hostAccessibilityParent { return hostAccessibilityParent(defaultAccessibilityParent) }
        return defaultAccessibilityParent()
    }

    private func defaultAccessibilityParent() -> Any? {
        if trust == .app, let hostedAccessibilityList, !hostedAccessibilityList.isEnabled() { return nil }
        return accessibility.parent ?? superview
    }

    public override func accessibilityHitTest(_ point: CGPoint) -> Any? {
        if let hostAccessibilityHitTest { return hostAccessibilityHitTest(point) { defaultAccessibilityHitTest(point) } }
        return defaultAccessibilityHitTest(point)
    }

    private func defaultAccessibilityHitTest(_ point: CGPoint) -> Any? {
        let hit = super.accessibilityHitTest(point)
        return hit as? LoomHostView === self ? accessibilityHitFallback?(point) ?? self : hit
    }

    public func setInteractionHidden(_ hidden: Bool, id: String) {
        if hidden { concealed.insert(id) } else { concealed.remove(id) }
        element(id: id).map { surface.conceal($0, hidden) }
        dropRenderedText()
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
        isPointerInside = false
        onWindowWillChange?(window)
    }

    public override func liveResizeChanged(_ resizing: Bool) {
        onLiveResize?(resizing ? .began : .ended)
        super.liveResizeChanged(resizing)
    }

    public override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        rescaleHostedLayers()
        window.map { onWindowChange?(.backingProperties($0)) }
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncThemeSources()
        if window != nil { updateIfPending() } else {
            endPaging()
            closeWindowOverlays()
        }
        syncHostedLayers()
        followsKeyWindow()
        observeVisibleRect()
        plugins.forEach { $0.windowChanged(self) }
        onWindowChange?(.attachment(window))
    }

    public override func rightMouseDown(with event: LoomInputEvent) {
        if !takesSecondaryPress(event) { super.rightMouseDown(with: event) }
    }

    public override func deliver(_ event: LoomInputEvent) {
        if [.secondaryDown, .scroll, .magnify].contains(event.eventKind) || !takesHostEvent(event) { super.deliver(event) }
    }

    private weak var declinedEvent: LoomInputEvent?

    func takesOffered(_ event: LoomInputEvent) -> Bool {
        let isTaken = takesPointer(event)
        declinedEvent = isTaken ? nil : event
        return isTaken
    }

    private func takesHostEvent(_ event: LoomInputEvent) -> Bool {
        let isDeclined = declinedEvent === event
        declinedEvent = nil
        return (!isDeclined && takesPointer(event)) || surfaceTakes(event)
    }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? {
        guard let hostHitTest else { return routedHit(point) }
        return hostHitTest(point) { routedHit(point) }
    }

    private func routedHit(_ point: CGPoint) -> LoomHostView? {
        let local = straightened(point)
        return routeHit(at: local, overflowing: { nil }, native: {
            let hit = super.hitTest(point) { acceptsNativeHit($0, $1, in: self) }
            return hit.map { liesUnderAnElement($0, at: local) ? self : $0 }
        })
    }

    private func liesUnderAnElement(_ hit: LoomHostView, at local: CGPoint) -> Bool {
        guard hit !== self, !isPresented(hit), runtime.document.uses(.aboveNatives), LoomStillPoses.foregroundHit(runtime.root, local) else { return false }
        guard let slot = mounted.first(where: { nativeView(for: $0).map(hit.isDescendant) == true }) else { return true }
        return !sequence(first: slot, next: \.parent).contains { $0.style.aboveNatives }
    }

    func acceptsNativeHit(_ child: LoomHostView, _ hit: LoomHostView, in root: LoomHostView) -> Bool {
        guard let slots else { return true }
        let policy = slots.hitPolicy(for: child)
        if policy.passes(isHitItself: child === hit, isClipped: false) { return false }
        if child === hit { return true }
        var target = hit
        while target !== root, let parent = target.superview, parent !== root {
            if parent === child { return true }
            target = parent
        }
        return policy == .view && !slots.hitPolicy(for: target).passes(isHitItself: target === hit, isClipped: false)
    }

    public func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) { onEmit?(name, args) }
    public func loomRuntimeNeedsFlush(_ runtime: LoomRuntime) { enqueue() }
}

final class LoomStillPoses: LoomPaintedHitHost {
    static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool { !e.style.roundHit || inHitCircle(e.frame.size, p) }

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
