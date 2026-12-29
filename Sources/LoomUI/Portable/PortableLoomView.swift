#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public protocol LoomSurfaceControls: AnyObject {
    func pinShift(_ element: Element) -> CGFloat
    func openMenu(of element: Element, at local: CGPoint?) -> Bool
    func focus(on element: Element)
    func press(_ key: String) -> Bool
    func type(_ text: String, intoSecretField element: Element) -> Bool
    func select(_ index: Int, in element: Element) -> Bool
    func move(_ element: Element, to index: Int) -> String?
}

public protocol LoomViewSurface: AnyObject {
    var session: LoomLayoutSession { get }
    var measuresText: Bool { get }
    var inputCaptureHint: String? { get set }
    var textFieldInset: CGFloat { get set }
    var alignsTextFieldsByWritingDirection: Bool { get set }
    var hostsTextFields: Bool { get set }
    var dragThreshold: CGFloat { get set }
    func wear(_ theme: LoomTheme)
    func report(to view: LoomRuntimeDelegate)
    func completed(_ libraries: LoomLibraries) -> LoomLibraries
    func focusInput(_ element: Element, selectAll: Bool) -> Bool
    func leaveInput(_ element: Element)
    func showInputCaptureHint()
    func releasePointerLock()
    var holdsPointer: Bool { get }
    var showsInputCaptureHint: Bool { get }
    func hideInputCaptureHint()
    func takesGameKey(_ name: String, down: Bool, isRepeat: Bool) -> Bool
    func capturesGesture(_ kind: LoomEventKind, at point: CGPoint) -> Bool
    func deliverGesture(_ event: LoomInputEvent, at point: CGPoint)
    func passEvent()
    var isComposingText: Bool { get }
    func conceal(_ element: Element, _ hidden: Bool)
    func press(_ element: Element, _ pressed: Bool)
    func openingPressDidPresent()
    func openingPressDidFinish(at point: CGPoint?)
    func dragFiles(_ paths: [String], picture: (image: LoomPixelImage, frame: CGRect)?) -> Bool
    var measuresMedia: LoomNativeControlMeasure? { get set }
    var measuresControls: LoomNativeControlMeasure? { get set }
    var nativeControls: Set<NodeKind> { get set }
    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func rotate(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func shownShaderFrames(of element: Element) -> Int
    func snapshot(scale: CGFloat) -> LoomPixelImage?
    func snapshot(scale: CGFloat, pixels: CGRect) -> LoomPixelImage?
    func nextPicture(scale: CGFloat) -> LoomPixelImage?
    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage?
    func tokenRect(_ element: Element, token id: Int64) -> CGRect?
    var controls: LoomSurfaceControls? { get }
    func elementInspector(in bounds: CGRect, isInteractive: @escaping (Element) -> Bool) -> LoomElementInspector?
    func picture(of element: Element, in frame: CGRect, scale: CGFloat) -> LoomPixelImage?
    func wantShake(_ id: String, whole: Bool, silent: Bool)
    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool
    func opensMenu(at point: CGPoint) -> Bool?
    func speak(_ element: Element?)
    func bindSecretField(_ name: String, _ field: LoomSecretField)
    func search(in element: Element) -> LoomSurfaceSearch?
    func setSearchText(_ text: String, in element: Element)
    func closeSearch(in element: Element)
    var secretTexts: [String: String] { get }
    func setSecretText(_ text: String?, for name: String)
    var holdsSwipedRow: Bool { get }
    var isReordering: Bool { get }
    var allowsSwipe: ((CGFloat) -> Bool)? { get set }
    var swipeRules: LoomSwipeWheelRules { get set }
    func closeSwipedRow()
    var swipedRow: LoomSurfaceSwipe? { get }
    var onSwipedRowChange: ((String?) -> Void)? { get set }
    var makeSwipeIcon: LoomRevealIconFactory? { get set }
    func finishMotion(of element: Element)
    func isGliding(_ element: Element) -> Bool
    func glideOffset(of element: Element) -> CGFloat?
    func scrollOffsets(of element: Element) -> (shown: CGPoint, goal: CGFloat?)?
    func isScrollTouched(_ element: Element) -> Bool
    func revealRow(_ id: String, scale: CGFloat, animated: Bool, flash: Bool) -> Bool
    func wakeForReading()
    func stopGlide(of element: Element)
    func skipNextAppearances()
    func shownOpacity(of element: Element) -> Double
    func textLink(at point: CGPoint) -> (element: Element, target: String)?
    func segmentFrames(of element: Element) -> [CGRect]
    func scrollsTitles(_ element: Element) -> Bool
    func pinRows(of source: LoomViewSurface?)
    func holdRowPins()
    func releaseRowPins(duration: Double, timing: LoomTiming)
    func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool)
    func rowShift(of element: Element) -> CGPoint
    func drawsLayer(of element: Element) -> Bool
    func movesItself(_ element: Element) -> Bool
    func movingParts(_ parts: [Element]) -> Set<ObjectIdentifier>
    func moveRow(_ row: Element, by offset: CGPoint?, fades: Bool, from height: CGFloat?, duration: Double, curve: String)
    func ghost(of row: Element) -> AnyObject?
    func fade(_ ghost: AnyObject, as id: AnyHashable, in frame: CGRect, duration: Double)
    func removeGhosts(_ ids: Set<AnyHashable>)
    var textSelection: LoomSurfaceSelection? { get set }
    var fieldSelection: Range<Int>? { get set }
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
    var freezesPointerTransforms: Bool { get set }
    var suspendsPointerTransforms: Bool { get set }
    func resetPointerTransforms()
    func hit(_ point: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)?
    func pulse(_ element: Element, since: TimeInterval)
    func lightUp(_ light: LoomRevealLight)
    var focused: Element? { get }
}

public struct LoomSwipeWheelRules {
    public var needsHorizontalStart: Bool
    public var isInverted: () -> Bool
    public var claimed: ((LoomInputEvent) -> Void)?

    public init(needsHorizontalStart: Bool = false, isInverted: @escaping () -> Bool = { LoomSwipeInput.isInverted }, claimed: ((LoomInputEvent) -> Void)? = nil) {
        (self.needsHorizontalStart, self.isInverted, self.claimed) = (needsHorizontalStart, isInverted, claimed)
    }
}

public struct LoomSurfaceSwipe {
    public let id: String
    public let element: Element?
    public let isOpen: Bool
    public let isTracked: Bool
    public init(_ id: String, element: Element? = nil, isOpen: Bool, isTracked: Bool) {
        (self.id, self.element, self.isOpen, self.isTracked) = (id, element, isOpen, isTracked)
    }
}

public struct LoomSurfaceSearch {
    public let text: String
    public let isOpen: Bool
    public let isResponder: Bool
    public init(_ text: String, isOpen: Bool, isResponder: Bool) { (self.text, self.isOpen, self.isResponder) = (text, isOpen, isResponder) }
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
    var focused: Element? { nil }
    var fieldSelection: Range<Int>? { get { nil } set {} }
    var measuresText: Bool { true }
    func opensMenu(at point: CGPoint) -> Bool? { nil }
    func speak(_ element: Element?) {}
    func focusInput(_ element: Element, selectAll: Bool) -> Bool { false }
    func leaveInput(_ element: Element) {}
    func showInputCaptureHint() {}
    func releasePointerLock() {}
    var holdsPointer: Bool { false }
    var showsInputCaptureHint: Bool { false }
    func hideInputCaptureHint() {}
    func takesGameKey(_ name: String, down: Bool, isRepeat: Bool) -> Bool { false }
    func capturesGesture(_ kind: LoomEventKind, at point: CGPoint) -> Bool { false }
    func deliverGesture(_ event: LoomInputEvent, at point: CGPoint) {}
    func passEvent() {}
    var isComposingText: Bool { false }
    func conceal(_ element: Element, _ hidden: Bool) {}
    func press(_ element: Element, _ pressed: Bool) {}
    func openingPressDidPresent() {}
    func openingPressDidFinish(at point: CGPoint?) {}
    func dragFiles(_ paths: [String], picture: (image: LoomPixelImage, frame: CGRect)?) -> Bool { false }
    var measuresMedia: LoomNativeControlMeasure? { get { nil } set {} }
    var measuresControls: LoomNativeControlMeasure? { get { nil } set {} }
    var nativeControls: Set<NodeKind> { get { [] } set {} }
    var textFieldInset: CGFloat { get { 8 } set {} }
    var alignsTextFieldsByWritingDirection: Bool { get { false } set {} }
    var hostsTextFields: Bool { get { false } set {} }
    var dragThreshold: CGFloat { get { LoomPressTravel.dragThreshold } set {} }
    func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func rotate(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
    func shownShaderFrames(of element: Element) -> Int { 0 }
    func snapshot(scale: CGFloat) -> LoomPixelImage? { nil }
    func snapshot(scale: CGFloat, pixels: CGRect) -> LoomPixelImage? { snapshot(scale: scale)?.cropping(to: pixels) }
    func nextPicture(scale: CGFloat) -> LoomPixelImage? { snapshot(scale: scale) }
    func picture(of element: Element, scale: CGFloat) -> LoomPixelImage? { nil }
    func tokenRect(_ element: Element, token id: Int64) -> CGRect? { nil }
    var controls: LoomSurfaceControls? { nil }
    func elementInspector(in bounds: CGRect, isInteractive: @escaping (Element) -> Bool) -> LoomElementInspector? { nil }
    func picture(of element: Element, in frame: CGRect, scale: CGFloat) -> LoomPixelImage? { nil }
    func wantShake(_ id: String, whole: Bool, silent: Bool) {}
    func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool { event.eventKind == .scroll && scroll(event, at: point) }
    func bindSecretField(_ name: String, _ field: LoomSecretField) {}
    func search(in element: Element) -> LoomSurfaceSearch? { nil }
    func setSearchText(_ text: String, in element: Element) {}
    func closeSearch(in element: Element) {}
    func textMeasurer(_ theme: LoomTheme) -> TextMeasurer? { nil }
    func placedText(_ element: Element, revealed: Bool, by measurer: TextMeasurer) -> LoomShownText? { nil }
    func revealsText(of element: Element) -> Bool { false }
    func highlight(_ highlights: [LoomTextHighlight]) {}
    var secretTexts: [String: String] { [:] }
    func setSecretText(_ text: String?, for name: String) {}
    func segmentFrames(of element: Element) -> [CGRect] { [] }
    func scrollsTitles(_ element: Element) -> Bool { false }
    func report(to view: LoomRuntimeDelegate) { session.runtime.delegate = view }
    func completed(_ libraries: LoomLibraries) -> LoomLibraries { libraries }
    var holdsSwipedRow: Bool { false }
    var isReordering: Bool { false }
    var allowsSwipe: ((CGFloat) -> Bool)? { get { nil } set {} }
    var swipeRules: LoomSwipeWheelRules { get { LoomSwipeWheelRules() } set {} }
    func closeSwipedRow() {}
    var swipedRow: LoomSurfaceSwipe? { nil }
    var onSwipedRowChange: ((String?) -> Void)? { get { nil } set {} }
    var makeSwipeIcon: LoomRevealIconFactory? { get { nil } set {} }
    func finishMotion(of element: Element) {}
    func isGliding(_ element: Element) -> Bool { false }
    func glideOffset(of element: Element) -> CGFloat? { isGliding(element) ? element.scrollOffset.y : nil }
    func scrollOffsets(of element: Element) -> (shown: CGPoint, goal: CGFloat?)? { nil }
    func isScrollTouched(_ element: Element) -> Bool { false }
    func revealRow(_ id: String, scale: CGFloat, animated: Bool, flash: Bool) -> Bool { false }
    func wakeForReading() {}
    func stopGlide(of element: Element) {}
    func skipNextAppearances() {}
    func shownOpacity(of element: Element) -> Double { element.style.opacity }
    func textLink(at point: CGPoint) -> (element: Element, target: String)? { nil }
    func pinRows(of source: LoomViewSurface?) {}
    func holdRowPins() {}
    func releaseRowPins(duration: Double, timing: LoomTiming) {}
    func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool) { (RenderedInspection.frame(row) { _ in nil }, false) }
    func rowShift(of element: Element) -> CGPoint { .zero }
    func drawsLayer(of element: Element) -> Bool { false }
    func movesItself(_ element: Element) -> Bool { false }
    func movingParts(_ parts: [Element]) -> Set<ObjectIdentifier> { Set(parts.filter(movesItself).map(ObjectIdentifier.init)) }
    func moveRow(_ row: Element, by offset: CGPoint?, fades: Bool, from height: CGFloat?, duration: Double, curve: String) {}
    func ghost(of row: Element) -> AnyObject? { nil }
    func fade(_ ghost: AnyObject, as id: AnyHashable, in frame: CGRect, duration: Double) {}
    func removeGhosts(_ ids: Set<AnyHashable>) {}
    var textSelection: LoomSurfaceSelection? { get { nil } set {} }
    var textRules: LoomSurfaceTextRules { get { LoomSurfaceTextRules() } set {} }
    func text(of element: Element) -> String? { nil }
    func text(at point: CGPoint) -> LoomSurfaceText? { nil }
    func textStyles(of element: Element) -> [LoomSurfaceTextStyle] { [] }
    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)? { nil }
    func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? { nil }
    func pointerState(of element: Element) -> LoomPointerState? { nil }
    func setPointerRoll(_ roll: Double, reference: String) {}
    var freezesPointerTransforms: Bool { get { false } set {} }
    var suspendsPointerTransforms: Bool { get { false } set {} }
    func resetPointerTransforms() {}
    var pointerCursor: ((CGPoint) -> String?)? { get { nil } set {} }
    func isLifted(_ element: Element) -> Bool { false }
    func hit(_ point: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        LoomStillPoses(surface: self).walkPosingHit(session.runtime.root, point, true) { e, _ in match(e) }
    }
    func pulse(_ element: Element, since: TimeInterval) {}
    func lightUp(_ light: LoomRevealLight) {}
}

public struct LoomViewSurfaceRequest {
    public let document: Document
    public let context: LoomUIContext
    public let state: [String: Value]
    public let trust: LoomTrust
    public let environment: LoomEnvironment
    public let gradientSpaces: LoomSurfaceGradientSpaces
}

final class LoomPlainSurface: LoomViewSurface {
    let session: LoomLayoutSession
    var inputCaptureHint: String?
    var nativeControls: Set<NodeKind> = []
    private let measurer = LoomLabelMeasurer()

    var measuresControls: LoomNativeControlMeasure? { get { measurer.measuresControls } set { measurer.measuresControls = newValue } }

    var measuresMedia: LoomNativeControlMeasure? { get { measurer.measuresMedia } set { measurer.measuresMedia = newValue } }

    init(_ request: LoomViewSurfaceRequest) {
        session = LoomLayoutSession(document: request.document, state: request.state, measurer: measurer, environment: request.environment,
                                    libraries: request.context.libraries, trust: request.trust, maximumElements: request.context.maximumElements, visibleRowsOnly: request.context.virtualizesLists)
        wear(request.context.theme)
    }

    func wear(_ theme: LoomTheme) {
        measurer.theme = theme
        session.runtime.root.invalidateSubtreeLayout()
    }
}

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
    package let gradientSpaces: LoomSurfaceGradientSpaces
    public var trust: LoomTrust {
        didSet {
            runtime.trust = trust
            if trust != oldValue { needsLayout = true }
        }
    }
    public private(set) var context: LoomUIContext
    public var runtime: LoomRustSession { surface.session.runtime }
    public var layoutEngine: LoomHostLayout { surface.session.engine }
    public var images: LoomImageSource? {
        didSet {
            guard images !== oldValue else { return }
            mountedEmoji = [:]
            imageSourceChanged = true
            needsLayout = true
        }
    }
    public var media: LoomNativeControlFactory? { didSet { rebuildSlots() } }
    public var childDocuments: [String: LoomChildDocument] = [:] { didSet { childDocumentsChanged(from: oldValue) } }
    var pendingChildViews = LoomPendingChildren<LoomChildDocumentControl>()
    public var backgroundToken = "background" { didSet { if backgroundToken != oldValue { LoomHostMotion.requestFrame(in: window) } } }
    public var acceptsFocus = true
    public var passesThroughUnpainted = false
    public var onEmit: ((String, [Value]) -> Void)?
    public var suspendsPointerTransforms = false { didSet { if suspendsPointerTransforms != oldValue { surface.suspendsPointerTransforms = suspendsPointerTransforms } } }
    public var freezesPointerTransforms = false { didSet { if freezesPointerTransforms != oldValue { surface.freezesPointerTransforms = freezesPointerTransforms } } }
    public var onFrameSizeChange: ((_ previous: CGSize, _ current: CGSize) -> Void)?
    public var onHostLayout: (() -> Void)?
    public var onWindowChange: ((LoomWindowChange) -> Void)?
    var windowAttachment: UInt64 = 0
    weak var anchoredPopover: LoomModalView?
    private var lastLayoutSize = CGSize.zero
    public var hostHitTest: ((CGPoint, () -> LoomHostView?) -> LoomHostView?)?
    public var hostedLayers: LoomHostedLayerFactory? { didSet { unmountHostedLayers(); mountMedia(); observeVisibleRect() } }
    public var hostedLayerFilter: LoomHostedLayerFilter? { didSet { if hostedLayers != nil { mountMedia() } } }
    public var playsHostedLayers = true { didSet { if playsHostedLayers != oldValue { refreshInlinePlayback() } } }
    var mountedLayers: [LoomMountedLayer] = [] { didSet { hostedLayerLookup = nil } }
    private var hostedLayerLookup: [ObjectIdentifier: LoomMountedLayer]?
    private(set) var pageSlots = LoomPageSlots()
    package func media(on page: UInt64, _ visit: (UInt64, Element) -> Void) { pageSlots.media(on: page, visit) }
    var mountedEmoji: [ObjectIdentifier: LoomMountedEmoji] = [:]
    var emojiTurn = 0
    weak var documentLayer: SimpleLayer?
    private(set) var slots: LoomNativeSlotRegistry?
    private var mountedHierarchy = (0, 0)
    private(set) var mounted: [Element] = []
    var presentationRoutes: [ObjectIdentifier: LoomPresentationRoute] = [:] { didSet { pageSlots.invalidate() } }
    var housed: Set<ObjectIdentifier> = []
    private var rounded: [ObjectIdentifier: Rounded] = [:]

    private struct Rounded {
        weak var view: LoomHostView?
        let masked: Bool
    }
    private var followedOpacity: [ObjectIdentifier: FollowedOpacity] = [:]
    private var followedPageOffset: CGFloat?

    private struct FollowedOpacity {
        weak var view: LoomHostView?
        let levels: [Double]
    }
    var cubeProgress: [UInt64: CGFloat] = [:]
    var cubeFollowers: [ObjectIdentifier: CubeFollower] = [:]
    var controlTimelines: [ObjectIdentifier: LoomControlTimeline] = [:]
    var controlTimelineStop: (() -> Void)?
    public var allowsHitTest: ((CGPoint) -> Bool)?
    public var hitTestRegions: [CGRect]?
    public var claimsHitBeforeSubviews: ((CGPoint) -> Bool)?
    public var claimsUnhandledHit: ((CGPoint) -> Bool)?
    public var passesThroughNonInteractive = false
    public var drawsBelow: CGFloat = 0
    public var bypassesLoomParentResponder = false
    public var onUpdate: ((LoomMetrics) -> Void)?
    public private(set) var metrics = LoomMetrics()
    public var onGlidePath: ((Element) -> Void)?
    public var nativeParagraphText: LoomCoreTextBackend.Label?
    private var margins: (create: CGFloat, keep: CGFloat) = (200, 520)
    public var renderMargins: (create: CGFloat, keep: CGFloat) { get { margins } set { margins = (newValue.create, max(newValue.create, newValue.keep)) } }
    public var prewarmsListText = true
    public var shapesOffMain = true
    public var coalescesListScrollUpdates = true
    var hostRules = LoomView.defaultHostRules { didSet { surface.session.hostRules = hostRules } }
    weak var scrollContentHost: LoomHostView?
    var viewportFollowers = LoomWeakSet<LoomHostView>()
    weak var rowPinSource: LoomView?
    var rowPinFollowers = LoomWeakSet<LoomView>()
    var viewportSlide: (end: Double, timing: LoomTiming)?
    public override var needsLayout: Bool { didSet { if needsLayout { enqueue() } } }
    var explicitLayoutDirection: LoomInterfaceDirection?
    public internal(set) weak var activeElement: Element?
    public var onKeyboardFocus: ((Bool) -> Void)?
    public var requiresHorizontalRevealStart = false { didSet { adoptSwipeHooks() } }
    public var onClaimedRevealScroll: ((LoomInputEvent) -> Void)? { didSet { adoptSwipeHooks() } }
    public var revealScrollInverted: (() -> Bool)? { didSet { adoptSwipeHooks() } }
    public var onRevealChange: ((String?) -> Void)? { didSet { adoptSwipeHooks() } }
    public var makeRevealIcon: LoomRevealIconFactory? { didSet { adoptSwipeHooks() } }
    public var onHostHide: (() -> Void)?
    public var onHostUnhide: (() -> Void)?
    public var onVisibleRectChange: ((CGRect) -> Void)? { didSet { observeVisibleRect() } }
    var visibleRects = LoomVisibleRectObservation()
    public var onLiveResize: ((LoomLiveResizeEvent) -> Void)?
    public var accessibility = LoomHostAccessibility()
    public static var readHostAccessibility: (Any) -> LoomHostAccessibility? = { _ in nil }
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
    public var pausesWhenInactive = false { didSet { if pausesWhenInactive != oldValue { inactivePauseChanged() } } }
    public var inactivePauseRootId: String? { didSet { if inactivePauseRootId != oldValue { inactivePauseChanged() } } }
    let windowObservations = LoomHostObservations()
    var insetsScrollers = false
    var insetScrollersTop: CGFloat?
    var insetScrollersBottom: CGFloat?
    var insetScrollersChildGeneration = -1
    var insetScrollersHierarchyGeneration = -1
    weak var insetScrollersRuntime: LoomRustSession?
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
    @_spi(LoomDesktop) public var onHostFieldCommand: ((LoomFieldCommand) -> Bool)?
    public var onHostAppearanceChange: (() -> Void)?
    private(set) var contextPaint: LoomContextPaintTiles?
    public var onHostMagnify: ((LoomInputEvent) -> Bool)?
    public weak var documentTextInput: LoomDocumentTextInput?
    public var opensKeyboard: Bool? { didSet { if opensKeyboard == true { LoomHostMotion.requestFrame(in: window) } } }
    public var firstMouse: ((LoomInputEvent?) -> Bool)?
    var interactionProxies: [String: LoomInteractionView] = [:]
    var interactionHidden: Set<String> = []
    var backingHides = LoomBackingHides()
    let scrolling = LoomViewScrolling()
    var scrollObservers = LoomScrollObserverRegistry()
    var heldRows = LoomHeldRows()
    var scrollIndex = LoomScrollIndex()
    let paging = LoomViewPaging()
    let hostedPace = LoomHostedPace()
    var keyframeMirrors: [LoomKeyframeMirror] = []
    public var overlayEffects: LoomOverlayEffectFactory?
    public internal(set) var windowOverlays: [LoomWindowOverlay] = []
    private var documentSearches: [DocumentSearchField] = []
    private(set) var secretFields: [String: LoomSecretField] = [:]
    var overlayState: LoomOverlayEffects?
    var plugins: [LoomViewPlugin] = []
    var pluginScrolls: Int?
    var pointerObservers: [Int: () -> Void] = [:]
    var nextPointerObserver = 0
    public var scrollElasticity = LoomScrollElasticity.automatic
    public var shouldScroll: ((LoomInputEvent) -> Bool)?
    public var onUnconsumedScrollWheel: ((LoomInputEvent) -> Bool)?
    public var onScroll: ((Element) -> Void)? { didSet { followScroll() } }
    private var scrollFollower: Int?
    var scrollInsets: (top: CGFloat, bottom: CGFloat)?
    var footerInset: CGFloat = 0 { didSet { footerInsetDidChange(from: oldValue) } }
    public var hostedViewsFollowScroll = true
    public var aboveNativesInScrolls = false { didSet { if aboveNativesInScrolls != oldValue { raisesAgain() } } }
    public var mediaFollowsScroll = false { didSet { if mediaFollowsScroll != oldValue { raisesAgain() } } }
    public var liftsContentOverMedia = false { didSet { if liftsContentOverMedia != oldValue { raisesAgain() } } }
    var overMedia = LoomOverMediaMarks()
    @_spi(LoomDesktop) public internal(set) var scrollRaises: [LoomScrollRaise] = []
    @_spi(LoomDesktop) public internal(set) var viewsInRaisedParts: [(part: Element, view: LoomHostView)] = []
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
    public var scalesHostLayerOnPress = false
    public var nativesFollowPaintOrder = false
    public var structuralAnimation = 0.0 { didSet { if structuralAnimation != oldValue { surface.session.structuralAnimation = structuralAnimation } } }
    public var mediaMeasure: LoomNativeControlMeasure? {
        didSet {
            adoptHostSettings()
            invalidateMedia { _ in true }
        }
    }
    public var inputCaptureHint: String? { didSet { surface.inputCaptureHint = inputCaptureHint } }
    public var textFieldInset: CGFloat = 8 { didSet { surface.textFieldInset = textFieldInset } }
    var alignsTextFieldsByWritingDirection = false { didSet { surface.alignsTextFieldsByWritingDirection = alignsTextFieldsByWritingDirection } }
    public var dragThreshold = LoomPressTravel.dragThreshold { didSet { surface.dragThreshold = dragThreshold } }
    public internal(set) var playbackActive = true
    var renderedTextState: LoomRenderedTextState?
    var textFindRows: LoomLazyTextFindRows?
    var activeTextSearches = 0
    var textVisibilityGeneration: UInt64 = 0
    public var onRenderedTextInvalidated: (() -> Void)? { didSet { if onRenderedTextInvalidated == nil { textFindRows = nil } } }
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
    var outsideGlassTouch: LoomGlassPull?
    var presentationUpdate: LoomPresentationUpdate<LoomTheme>?
    private(set) var committed = false
    public private(set) var isUpdating = false
    @_spi(LoomDiagnostics) public var hostedPageRevision: Int? { nil }
    public private(set) var renderPasses = 0
    private var queued = false
    package var hostIsBehind = false { didSet { if hostIsBehind { enqueue() } } }

    public init(document: Document, context: LoomUIContext, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
                models: LoomModelAssetSource? = nil, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted,
                startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil, usesContextInk: Bool = false, layoutDirection: LoomInterfaceDirection? = nil) {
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
        if let layoutDirection { userInterfaceLayoutDirection = layoutDirection } else { registerLiveView() }
        attachPlugins(for: document)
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
        controlFocus.map(NotificationCenter.default.removeObserver)
        visibleRects.removeObservers()
        pendingReveal?.finishPlacement()
        if let popover = anchoredPopover {
            if Thread.isMainThread { popover.close(.noneDelayed(0)) } else { DispatchQueue.main.async { popover.close(.noneDelayed(0)) } }
        }
        guard runtime.hasLazyRowResources else { return }
        let runtime = runtime
        let teardown = {
            runtime.delegate = nil
            _ = runtime.endLazyRowResources { _ in }
        }
        if Thread.isMainThread { teardown() } else { DispatchQueue.main.async(execute: teardown) }
    }

    let rowRetirement = LoomLazyRowRetirement<(context: LoomUIContext, document: Document?, binder: ((LoomView) -> Void)?)>()
    private(set) var retiringRuntime = false
    var isRetiringRuntime: Bool { retiringRuntime }

    private func retireRemovedRows() -> Bool {
        let runtime = runtime
        guard runtime.hasPendingLazyRowRemovals else { return true }
        var removed: [Element] = []
        runtime.mergeLazyRowRemovals(into: &removed)
        rowRetirement.retire(removed, from: runtime)
        resumeRetiredRowUpdate()
        return self.runtime === runtime
    }

    private func retireRows(of retired: LoomRustSession) {
        retiringRuntime = true
        _ = retired.endLazyRowResources { _ in }
        retiringRuntime = false
    }

    private func adoptSwipeHooks() {
        (surface.onSwipedRowChange, surface.makeSwipeIcon) = (onRevealChange, makeRevealIcon)
        surface.swipeRules = LoomSwipeWheelRules(needsHorizontalStart: requiresHorizontalRevealStart, isInverted: revealScrollInverted ?? { LoomView.isScrollInverted }, claimed: onClaimedRevealScroll)
    }

    var observesVisibleRect: Bool { onVisibleRectChange != nil || hostedLayers != nil }
    func observeVisibleRectAncestor(_ view: LoomHostView, report: @escaping () -> Void) {}
    func visibleRectDidChange() { if hostedLayers != nil { refreshInlinePlayback() } }

    public override func viewDidHide() {
        anchoredPopover?.close(.noneDelayed(0))
        onHostHide?()
        surface.resetPointerTransforms()
        refreshInlinePlayback()
        (documentTextInput as? LoomTextEditor)?.visibilityChanged()
    }

    public override func viewDidUnhide() {
        onHostUnhide?()
        refreshInlinePlayback()
        (documentTextInput as? LoomTextEditor)?.visibilityChanged()
    }

    private static func surface(environment: LoomEnvironment, for document: Document, context: LoomUIContext, state: [String: Value], trust: LoomTrust,
                                gradientSpaces: LoomSurfaceGradientSpaces) -> LoomViewSurface {
        let request = LoomViewSurfaceRequest(document: document, context: context, state: state, trust: trust, environment: environment,
                                             gradientSpaces: gradientSpaces)
        let surface = makeSurface.flatMap { $0(request) } ?? LoomPlainSurface(request)
        surface.session.engine.presentsPlacement = true
        return surface
    }

    let themeListeners = LoomThemeListeners()
    var observedThemeScale: CGFloat = 1
    var themeScale: CGFloat { documentLayer?.contentsScale ?? backingScaleFactor }
    func willObserveTheme() { if themeListeners.isEmpty { observedThemeScale = themeScale } }
    private var themeScaleChanged: Bool { !themeListeners.isEmpty && observedThemeScale != themeScale }

    public var theme: LoomTheme {
        get { presentationUpdate?.request?.theme ?? context.theme }
        set {
            if presentationUpdate != nil {
                presentationUpdate?.add(newValue, rebuilds: false)
                return
            }
            let previous = context.theme
            context.theme = newValue
            applyTheme(previous: previous)
        }
    }

    var documentTheme: LoomTheme {
        let meta = runtime.document.meta
        return theme.applyingDocumentTokens(meta, state: meta["tokensState"]?.asString.flatMap { runtime.value(of: $0) })
    }

    private func applyTheme(previous: LoomTheme) {
        if previous.identity != theme.identity { mountedEmoji = [:] }
        surface.wear(theme)
        dropRenderedText()
        if !theme.sameFonts(previous) { contextEnvironment.theme = theme; runtime.refreshEnvironment() }
        syncThemeSources(themeChanged: previous.identity != theme.identity || previous.isDark != theme.isDark)
        LoomHostMotion.requestFrame(in: window)
        if committed { updateNow() }
        if previous.isDark != theme.isDark { onHostAppearanceChange?() }
    }

    private func syncThemeSources(themeChanged: Bool = false) {
        guard !themeListeners.isEmpty, themeChanged || observedThemeScale != themeScale else { return }
        observedThemeScale = themeScale
        notifyThemeListeners()
    }

    func applyPlaybackActive(_ active: Bool) { refreshInlinePlayback() }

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

    public override func rotate(with event: LoomInputEvent) {
        if !surface.rotate(event, at: convert(event.locationInWindow, from: nil)) { super.rotate(with: event) }
    }

    func finishPresentationUpdate(_ pending: LoomPresentationUpdate<LoomTheme>) {
        let before = renderPasses
        if let request = pending.request { theme = request.theme }
        if pending.renders, renderPasses == before { updateNow() }
    }

    public override var shownColor: LoomColor {
        let own = (backing as? LoomViewLayer)?.shownBackground ?? backgroundColor
        return own.alpha > 0 ? own : documentColor
    }
    private var documentColor: LoomColor { theme.color(ColorRef(string: backgroundToken), default: "clear") }
    var paintsBackground: Bool { documentColor.alpha > 0 }
    public var paintsDocument: Bool { runtime.root.hasChildren || !runtime.root.kind.isTransparent }
    private var imageSourceChanged = false
    private var measuredImageScale: CGFloat?
    private var imageScale: CGFloat? { images == nil ? nil : theme.imageScale ?? window?.backingScaleFactor }
    private var awaitsLayout: Bool { runtime.hasPendingChanges || !committed || needsLayout || measuredImageScale != imageScale || themeScaleChanged }
    public var hasPendingUpdate: Bool { awaitsLayout || runtime.hasPendingLazyRowRemovals }

    public func updateNow() {
        if presentationUpdate != nil {
            presentationUpdate?.render(force: false)
            return
        }
        guard !isUpdating, surface.measuresText else { return }
        isUpdating = true
        needsLayout = false
        let contentResized = committed && frame.size != lastLayoutSize
        lastLayoutSize = frame.size
        syncThemeSources()
        if imageSourceChanged || measuredImageScale != imageScale {
            imageSourceChanged = false
            measuredImageScale = imageScale
            runtime.invalidateAllLayout()
            if runtime.readsImageSizes { runtime.refreshEnvironment() }
        }
        if heldRows.first != nil || !heldRows.lists.isEmpty { surface.wakeForReading() }
        applyScrollInsets()
        let paused = scrolling.pause()
        rebaseHeldRows()
        let started = LoomHostClock.now, measured = layoutEngine.measureCount
        surface.session.hostRules = hostRules
        surface.session.moveCurve = nil
        _ = surface.session.layout(in: frame.size)
        let flushed = surface.session.lastUpdate, motion = surface.session.askedMotion
        if applyScrollInsets() { _ = surface.session.layout(in: frame.size) }
        if placeHeldRows() { _ = surface.session.layout(in: frame.size) }
        settleLayout()
        heldRows.finishUpdate()
        insetScrollers()
        scrolling.resume(paused, now: LoomHostMotion.now())
        let laidOut = LoomHostClock.now
        metrics.lastFlush = (flushed - started) * 1000
        metrics.lastLayout = (laidOut - flushed) * 1000
        metrics.elements = runtime.liveElements
        metrics.measures = layoutEngine.measureCount - measured
        committed = true
        if !scrollObservers.entries.isEmpty { watchScrolls() }
        syncPresentationHostFrames(animation: motion.duration, curve: motion.curve)
        mountMedia()
        applyInteractionHidden()
        syncKeyframeMirrors()
        metrics.lastRender = (LoomHostClock.now - laidOut) * 1000
        metrics.liveLayers = mountedLayers.count
        dropRenderedText()
        isUpdating = false
        renderPasses += 1
        LoomHostMotion.requestFrame(in: window)
        layOutHost()
        plugins.forEach { $0.didRender(self) }
        guard retireRemovedRows() else { return }
        anchoredPopover?.refreshAnchor(settled: !contentResized)
        hostIsBehind = false
        onUpdate?(metrics)
        if surface.session.listsChanged {
            surface.session.listsChanged = false
            recheckPendingMinimalReveal()
        }
        schedulePendingReveal()
        if runtime.hasPendingChanges { enqueue() }
    }

    func layOutScrolled() {
        guard !isUpdating, presentationUpdate == nil, surface.measuresText else { return }
        layOut()
    }

    private func layOut() {
        _ = surface.session.layout(in: frame.size)
        if applyScrollInsets() { _ = surface.session.layout(in: frame.size) }
        if placeHeldRows() { _ = surface.session.layout(in: frame.size) }
    }

    private func settleLayout() {
        for _ in 0 ..< LoomLazyAppearanceCoordinator.maximumFlushPasses {
            guard runtime.publishGeometry(feedback: .heldUntilSettled) || surface.session.runAppearanceHandlers() else { return }
            layOut()
        }
    }

    var controlFocus: NSObjectProtocol?
    var publishedFocusedField = ""
    private var laysOutHost = false

    private func layOutHost() {
        guard !laysOutHost else { return }
        laysOutHost = true
        onHostLayout?()
        laysOutHost = false
    }

    func forceUpdate() { updateNow() }

    func performQuietAppears(_ body: () -> Void) {
        surface.skipNextAppearances()
        quietSlots = true
        body()
    }

    public func updateNow(movingRows duration: Double) {
        if committed, duration > 0 { surface.session.nextCurve = LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0) }
        updateNow(quietAppears: committed && duration > 0)
    }

    func setAnchoredOffset(_ scroll: Element, _ y: CGFloat) { scroll.settleScroll(at: y) }

    func preparePreservedScrollOffset(_ scroll: Element) {
        releaseHeldPositionForNavigation(scroll)
        surface.session.freeScroll = scroll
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
            if view.hostIsBehind || view.hasPendingUpdate { view.updateNow() }
        }
    }

    private func enqueue() {
        guard committed, !queued else { return }
        queued = true
        Self.waiting.append(Waiting(view: self))
        LoomHostMotion.requestFrame(in: window)
        if Self.waiting.count == 1 { DispatchQueue.main.async { Self.updateWaiting() } }
    }

    func performHandling<R>(_ body: () -> R) -> R { body() }
    func publishTargetRuntime() -> LoomRustSession { runtime }
    func completedLibraries(_ libraries: LoomLibraries) -> LoomLibraries { surface.completed(libraries) }
    func didBindLazyRowResources() {}

    private func adoptContext(_ next: LoomUIContext) {
        context = next
        if presentationUpdate?.request != nil { presentationUpdate?.add(next.theme, rebuilds: false) }
        adoptContextTextActions()
    }

    func refreshContext(_ context: LoomUIContext, documentWasExplicit: Bool) {
        let previous = theme
        adoptContext(context)
        if documentWasExplicit { runtime.endTimers() }
        let focused = focusedControl
        contextEnvironment.refresh(context)
        runtime.adopt(libraries: surface.completed(context.libraries))
        recycleControls()
        runtime.refreshEnvironment()
        runtime.invalidateAllLayout()
        applyTheme(previous: previous)
        if let focused { focusHostedControl(focused) }
    }

    func replaceDocument(_ next: Document, context: LoomUIContext, bindLazyRowResources: ((LoomView) -> Void)?) {
        adoptContext(context)
        let margin = surface.session.lazyMargin
        pendingReveal = nil
        let retired = runtime, state = LoomReloadState.slots(of: retired)
        let old = surface, swipe = old.allowsSwipe, secretTexts = old.secretTexts, textRules = old.textRules, cursor = old.pointerCursor
        retired.stopSources()
        retired.cancelPendingAwaits()
        retired.delegate = nil
        (surface as? LoomDesktopGlassPressSurface)?.cancelExternalGlassPresses()
        contextEnvironment = ContextEnvironment(context)
        surface = Self.surface(environment: contextEnvironment, for: next, context: context, state: state, trust: trust, gradientSpaces: gradientSpaces)
        surface.report(to: self)
        ([self] + rowPinFollowers.live).forEach { $0.surface.pinRows(of: $0.rowPinSource?.surface) }
        for (name, text) in secretTexts {
            old.setSecretText(nil, for: name)
            surface.setSecretText(text, for: name)
        }
        for (name, field) in secretFields { surface.bindSecretField(name, field) }
        retired.replacement = runtime
        dropRenderedText()
        if surface.session.lazyMargin == nil { surface.session.lazyMargin = margin }
        dropScrolling()
        endPaging()
        adoptHostSettings()
        surface.pointerCursor = cursor
        surface.inputCaptureHint = inputCaptureHint
        surface.textFieldInset = textFieldInset
        surface.alignsTextFieldsByWritingDirection = alignsTextFieldsByWritingDirection
        surface.allowsSwipe = swipe
        surface.dragThreshold = dragThreshold
        surface.freezesPointerTransforms = freezesPointerTransforms
        surface.suspendsPointerTransforms = suspendsPointerTransforms
        adoptSwipeHooks()
        surface.textRules = textRules
        attachPlugins(for: next)
        rebuildSlots()
        unmountHostedLayers()
        mountedEmoji = [:]
        retireRows(of: retired)
        if trust == .app { bindLazyRowResources?(self) }
        if playbackActive { runtime.activateSources() }
        if committed { updateNow() }
    }

    public func textLink(at point: CGPoint) -> (element: Element, target: String)? { surface.textLink(at: point) }

    public func hostTooltips(_ rects: [CGRect], _ text: @escaping () -> String) -> AnyObject {
        let tips = LoomHostTooltips(rects, text)
        tooltips.removeAll { $0.tips == nil }
        tooltips.append(.init(tips: tips))
        return tips
    }

    public func hostTooltip(at point: CGPoint) -> String? { hostTooltips(at: point).map { $0.text() }.flatMap { $0.isEmpty ? nil : $0 } }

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

    private func handledEvent(_ kinds: Set<LoomEventKind>) -> LoomInputEvent? {
        LoomPortableInput.shared.currentEvent.flatMap { kinds.contains($0.eventKind) ? $0 : nil }
    }

    public func bindSecretField(_ name: String, _ field: LoomSecretField) {
        guard !name.isEmpty else { return }
        secretFields[name] = field
        surface.bindSecretField(name, field)
    }

    public func searchField(for element: Element) -> LoomSearchField? {
        guard surface.search(in: element) != nil else { return nil }
        documentSearches.removeAll { $0.element == nil }
        if let field = documentSearches.first(where: { $0.element === element }) { return field }
        let field = DocumentSearchField(element, in: self)
        documentSearches.append(field)
        return field
    }

    public func setSecretText(_ text: String?, for name: String) {
        guard !name.isEmpty, surface.secretTexts[name] != text else { return }
        surface.setSecretText(text, for: name)
        needsLayout = true
        enqueue()
    }

    public func rect(of element: Element) -> CGRect {
        let place = place(of: element)
        return presentation(of: element)?.host.map { convert(place, from: $0) } ?? place
    }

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

    var hosted: LoomHostedDocument<LoomStillPoses> { LoomHostedDocument(runtime: runtime, host: LoomStillPoses(surface: surface), pageOffset: pageOffset) }

    private func rebuildSlots() {
        makeSlots()
        mountMedia()
    }

    private func makeSlots() {
        let former = slots
        defer { withExtendedLifetime(former) {} }
        for element in mounted { slots?.host(of: element)?.hostView.map { round($0, 0); resetOpacity(of: $0) } }
        endCubeFollows()
        if hasControls { slots?.retireAll() } else { slots = nil }
        mounted = []
        (quietSlots, nativeExits) = (true, [:])
        adoptControls()
        guard hasControls, slots == nil else { return }
        slots = LoomNativeSlotRegistry(host: self, factory: { [weak self] element, changed in self?.makeControl(element, changed) }, attach: { parent, child in
            guard let parent = parent.hostView, let child = child.hostView else { return }
            LoomNativeMotion.stay(child)
            parent.addSubview(child)
        }, onChange: { [weak self] element, value in
            guard let self else { return }
            guard element.kind == .media else { return self.nativeChanged(element, value) }
            if let change = element.style.onChange { self.runtime.perform(action: change, on: element, arguments: [value], directInput: true) }
        })
        slots?.onPlaybackEvent = { [weak self] element, event in
            guard let self, let action = element.style.onChange else { return }
            self.runtime.perform(action: action, on: element, arguments: [event])
        }
        slots?.onPlace = { [weak self] element, control, frame, created in self?.moveSlot(control, of: element, to: frame, created: created) }
    }

    private var hasControls: Bool { media != nil || !childDocuments.isEmpty || context.makeNativeControl != nil }
    var childSlots: [Element] { mounted.filter { $0.kind == .media } }
    var mountedControls: [Element] { mounted.filter { $0.kind != .media } }

    private func adoptControls() {
        surface.nativeControls = context.nativeControls
        surface.hostsTextFields = nativeKinds.contains(.textField)
        let measure = context.makeNativeControl == nil ? nil : context.measureNativeControl
        surface.measuresControls = measure.map { measure in
            { [weak self] element, maxWidth in self.map { LoomNativeControlChange.isMeasuredByHost(element, theme: $0.theme) } == true ? measure(element, maxWidth) : nil }
        }
        observeControlFocus()
    }

    private func recycleControls() {
        guard (slots != nil) == hasControls else { return makeSlots() }
        adoptControls()
        mountedControls.forEach { unmount($0) }
        mounted.removeAll { $0.kind != .media }
        slots?.forgetUpdates()
    }

    private func unmount(_ element: Element, later: Bool = false) {
        let host = slots?.host(of: element)?.hostView
        host.map { round($0, 0); resetOpacity(of: $0) }
        endCubeFollow(for: element, view: host)
        slots?.unmount(element, later: later)
        controlTimelines[ObjectIdentifier(element)] = nil
        housed.remove(ObjectIdentifier(element))
    }

    func syncNativePlayback() {
        guard slots != nil else { return }
        let viewport = visibleRect
        var starts = hostedPace.starts(in: viewport, at: LoomHostMotion.now())
        if syncNativePlayback(in: viewport, isCovered: LoomDocumentModal.covers(self), &starts) { retryHostedStarts() }
    }

    func syncNativePlayback(in viewport: CGRect, isCovered: Bool, _ starts: inout LoomHostedStarts) -> Bool {
        slots?.syncPlayback { element, host, player in
            guard playbackActive, !host.isHidden, player.playsInBackgroundWindow || !isCovered && window?.isForeground == true else { return false }
            if let view = host.hostView, showsPresented(view) { return true }
            guard showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible), host.hostView?.superview === self,
                  !viewport.isEmpty, !host.frame.isEmpty else { return false }
            guard player.clipsToScrollViewport else { return host.frame.intersects(viewport) }
            return LoomImageVisibility.isVisible(host.frame, of: element, in: viewport) { rect(of: $0) }
        } admits: { host, since in
            admits(host.frame, since: &since, &starts, in: viewport)
        } ?? false
    }

    func syncChildDocumentHooks() {
        adoptHostSettings()
        if (slots != nil) != hasControls { makeSlots() }
    }

    func replaceChildDocument(for element: Element) { slots?.unmount(element) }
    func redrawAll() { updateNow() }

    func childDocumentControl(of element: Element) -> LoomChildDocumentControl? { slots?.control(of: element) as? LoomChildDocumentControl }

    public func nativeView(for element: Element) -> LoomHostView? {
        guard let slots, element.kind == .media || nativeKinds.contains(element.kind) else { return nil }
        return (slots.host(of: element) ?? pageSlot(element).flatMap(slots.host(of:)))?.hostView
    }
    func rowHost(_ item: Element) -> LoomHostView? {
        if !mountedLayers.isEmpty, let layer = mountedLayer(item) ?? pageSlot(item).flatMap(mountedLayer), layer.isCurrent, !surface.drawsLayer(of: layer.element) { return layer.view }
        return nativeView(for: item)
    }
    package func element(mounting view: LoomHostView) -> Element? {
        slots?.element(of: view) ?? (view as? LoomLayerView)?.hosted.hostedMount?.element ?? released.values.first { $0.view === view }?.element
    }

    func pageSlot(_ element: Element) -> Element? {
        var path: [ObjectIdentifier: [Value]] = [:]
        guard !pageSlots.mounts.isEmpty, let way = runtime.pagePath(to: element, &path), var reply = presentedPage?.observe([.string("rowHandles"), .list([.list(way)])]), let id = reply.integer(8) else { return nil }
        return pageSlots.mounts[id]?.element
    }
    public func hostsContent(of element: Element) -> Bool {
        func mounted(_ e: Element) -> Bool { slots?.host(of: e)?.hostView != nil || mountedLayer(e)?.isCurrent == true }
        return mounted(element) || pageSlot(element).map(mounted) == true
    }
    private func mountedLayer(_ element: Element) -> LoomMountedLayer? {
        if mountedLayers.count <= 32 { return mountedLayers.first { $0.element === element } }
        if hostedLayerLookup == nil { hostedLayerLookup = Dictionary(uniqueKeysWithValues: mountedLayers.map { (ObjectIdentifier($0.element), $0) }) }
        return hostedLayerLookup?[ObjectIdentifier(element)]
    }
    @_spi(LoomDesktop) public func inHitShape(_ element: Element, _ point: CGPoint) -> Bool {
        guard element.kind == .media, !mountedLayers.isEmpty else { return element.inHitShape(point) }
        let shape = (mountedLayer(element) ?? pageSlot(element).flatMap(mountedLayer)).flatMap { $0.isCurrent ? $0.hosted as? LoomHostedHitShape : nil }
        return element.inHitShape(point, hosted: shape?.takesPointer(at: point))
    }

    package func missedLayers(at point: CGPoint) -> [Value] {
        guard !mountedLayers.isEmpty else { return [] }
        return pageSlots.mounts.compactMap { id, slot in
            guard let layer = mountedLayer(slot.element), layer.isCurrent, let shape = layer.hosted as? LoomHostedHitShape,
                  !shape.takesPointer(at: layer.view.convert(point, from: self)) else { return nil }
            return .int(Int(truncatingIfNeeded: id))
        }
    }

    @discardableResult public func releaseNative(for element: Element) -> LoomHostView? {
        guard let host = slots?.release(element) else { return nil }
        released = released.filter { $0.value.element != nil }
        released[ObjectIdentifier(element)] = Released(element: element, view: host.hostView)
        mounted.removeAll { $0 === element }
        host.hostView?.viewport = nil
        host.hostView?.stopFollowing()
        endCubeFollow(for: element, view: host.hostView)
        return host.hostView
    }

    var focused: Element? { surface.focused }
    var focusHandle: Value? { .null }
    var skipsTextInputLookup: Bool { false }
    func flushForTextInputLookup() { updateIfPending() }
    func directTextInputResponder(for element: Element) -> LoomFocusTarget? { slots?.focusTarget(of: element) }
    func fallbackTextInputResponder(for element: Element) -> LoomFocusTarget? { inputTarget(of: element) }

    func regain(_ element: Element) { released[ObjectIdentifier(element)] = nil }

    package func mountMedia() {
        guard committed, surface.session.lastUpdate > 0, slots != nil || hostedLayers != nil, let page = presentedPage else { return }
        mountedHierarchy = hierarchy
        let requested = nativeKinds.union([.media]).map { Value.int(Int($0.rawValue)) }
        let presented = presentationRoutes.values.compactMap { $0.host?.presentedElement }
        let change = pageSlots.update(page, requested, runtime.document, childDocuments, controls: true, presented: presented, follows: { [slots] in slots?.control(of: $0)?.followsAncestorOpacity == true }, remove: { _ in })
        pendingChildViews.bind(pageSlots)
        var live = change == nil ? [] : pageSlots.elements
        if let hostedLayers {
            mountHostedLayers(live.filter { $0.kind == .media && (hostedLayerFilter?($0) ?? true) }, factory: hostedLayers)
            if !mountedLayers.isEmpty { live.removeAll { mountedLayer($0) != nil } }
        }
        if let slots {
            if !released.isEmpty { live.removeAll { released[ObjectIdentifier($0)]?.element === $0 } }
            playSlots(live, in: slots)
            for slot in pageSlots.mounts.values {
                guard let host = slots.host(of: slot.element)?.hostView, let control = slots.control(of: slot.element) else { continue }
                host.comingSlide = slot.slide
                if control.followsAncestorOpacity || runtime.document.hasScrollPaths {
                    followOpacity(host, of: slot.element, pathOnly: control.followsAncestorOpacity ? nil : slot.pathOpacity ?? 1)
                }
                guard control.followsAncestorTransforms || control.followsAncestorMotion, let layer = host.layer as? LoomViewLayer else { continue }
                layer.slotPose = host.superview === self && !onDetachedPage(slot.element) ? slot.pose : nil
            }
        }
        stackHostedViews()
        syncRaisedContent(over: mounted.lazy.filter { $0.kind == .media }, hosted: hostedViews(in: self))
        if hostedLayers != nil { refreshInlinePlayback() } else { syncNativePlayback() }
    }

    private var quietSlots = true
    private var nativeExits: [ObjectIdentifier: LoomNativeMotion] = [:]

    private func playSlots(_ live: [Element], in slots: LoomNativeSlotRegistry) {
        let entrance = LoomHostedEntrance(isCommitted: isUpdating, isSuppressed: false, isQuiet: quietSlots, holdsStill: holdsSlots)
        (quietSlots, slots.animates) = (false, isUpdating && !holdsSlots)
        guard runtime.hasTransitions else { return mountSlots(live, in: slots) }
        let changes = !mounted.elementsEqual(live, by: ===)
        let entered = changes ? elements(of: live, missingIn: mounted) : []
        let shared = Set(entered.isEmpty ? [] : mounted.compactMap { slots.host(of: $0).map { ObjectIdentifier($0) } })
        let leaving = (changes ? elements(of: mounted, missingIn: live) : []).filter {
            nativeExits[ObjectIdentifier($0)] != nil && entrance.leaves(isShown: isShown && nativeView(for: $0)?.superview === self)
        }
        if !leaving.isEmpty { mounted = elements(of: mounted, missingIn: leaving) }
        mountSlots(live, in: slots)
        for element in leaving {
            controlTimelines[ObjectIdentifier(element)] = nil
            guard let view = slots.retire(element)?.hostView else { continue }
            nativeExits[ObjectIdentifier(element)]?.leave(view) { [weak self, weak view] in
                if let view { self?.dismiss(view) }
            }
        }
        for element in entered {
            guard let control = slots.control(of: element), let view = nativeView(for: element), let motion = nativeMotion(of: element, control),
                  entrance.plays(created: true, wasAdopted: slots.wasAdopted(element), isShown: isShown, wasLive: false, isShared: shared.contains(ObjectIdentifier(view))) else { continue }
            motion.appear(control)
        }
        nativeExits = live.reduce(into: [:]) { exits, element in
            guard let control = slots.control(of: element), let motion = nativeMotion(of: element, control), motion.exit != nil else { return }
            exits[ObjectIdentifier(element)] = motion
        }
    }

    private func elements(of list: [Element], missingIn other: [Element]) -> [Element] {
        let known = Set(other.lazy.map(ObjectIdentifier.init))
        return list.filter { !known.contains(ObjectIdentifier($0)) }
    }

    private var holdsSlots: Bool { isLiveResizing || Self.isReplacingAppearance }

    func isScrolled(_ element: Element) -> Bool {
        LoomMediaScrollPolicy.container(for: element, mediaFollowsScroll: mediaFollowsScroll, hostedViewsFollowScroll: hostedViewsFollowScroll) { _ in ((), false, true) } != nil
    }

    private func nativeMotion(of element: Element, _ control: LoomNativeControl) -> LoomNativeMotion? {
        guard !(control is LoomHostFramedControl), let motion = LoomNativeMotion.owner(element, longest: LoomLimits.of(trust).duration), !isScrolled(element) else { return nil }
        return motion
    }

    private func moveSlot(_ control: LoomNativeControl, of element: Element, to frame: CGRect, created: Bool) {
        let parent: LoomHostView = presentation(of: element)?.host ?? self, isStill = !isUpdating || !isShown || holdsSlots || control.view.superview !== parent
        let curve = isStill ? nil : surface.session.moveCurve?.bounded(LoomLimits.of(trust).duration)
        let motion = isStill || !runtime.hasTransitions ? nil : nativeMotion(of: element, control)
        let move = LoomHostedMove.next(moved: true, created: created, takesCurve: control is LoomNativeMotionControl && !isScrolled(element), holdsStill: isStill,
                                       animation: curve?.duration ?? 0, flushCurve: curve, transitionCurve: motion?.curve, transitionDuration: motion?.duration)
        control.view.glide(move.followPause != nil) {
            switch move {
            case .stay, .place: control.mountHost.frame = frame
            case let .follow(curve): LoomNativeMotion.move(control, to: frame, curve: curve)
            case let .transition(duration): LoomNativeMotion.move(control.view, to: frame, curve: motion.map { .timed($0.timing, duration: duration, delay: 0) })
            case let .ease(duration): LoomNativeMotion.move(control.view, to: frame, curve: LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0))
            }
            if control.view.travel != nil { clipSlot(element) }
        }
    }

    private func dismiss(_ view: LoomHostView) {
        round(view, 0)
        resetOpacity(of: view)
        view.stopFollowing()
        if view.superview === self, slots?.element(of: view) == nil { view.removeFromSuperview() }
    }

    private func mountSlots(_ live: [Element], in slots: LoomNativeSlotRegistry) {
        if !mounted.elementsEqual(live, by: ===) {
            let kept = mounted.isEmpty ? [] : Set(live.lazy.map(ObjectIdentifier.init))
            for element in mounted where !kept.contains(ObjectIdentifier(element)) { unmount(element, later: true) }
            mounted = live
        }
        let theme = documentTheme, page = live.count > 1 ? runtime : nil
        for element in live {
            if let page, runtime !== page { return }
            let control = slots.mount(element, frame: place(of: element), theme: theme)
            slots.host(of: element)?.hostView.map { _ = house($0, of: element) }
            clipSlot(element)
            guard element.style.keyframes != nil || !controlTimelines.isEmpty,
                  let animated = control as? LoomNativeAnimatedControl else { continue }
            syncControlTimeline(animated, element, id: ObjectIdentifier(element))
        }
        slots.removeRetired()
        followCubes()
    }

    func stackHostedViews() {
        if nativesFollowPaintOrder || !pageSlots.mounts.isEmpty { stackHostedViews(in: self) }
        for route in presentationRoutes.values {
            if let host = route.host { stackHostedViews(in: host) }
        }
    }

    private func hostedViews(in parent: LoomHostView) -> [(element: Element, view: LoomHostView)] {
        let placed = mounted.map { ($0, slots?.host(of: $0)?.hostView) } + mountedLayers.map { ($0.element, $0.view) }
        return placed.compactMap { element, view in
            guard let view, view.superview === parent else { return nil }
            return (element, view)
        }
    }

    private func raisesAgain() {
        overMedia.removeAll()
        if committed { updateNow() }
    }

    private func stackHostedViews(in parent: LoomHostView) {
        guard let ranks = pageSlots.order({ _ in nil }) else { return }
        let hosted = hostedViews(in: parent).compactMap { element, view in ranks[ObjectIdentifier(element)].map { (rank: $0, view: view) } }
        HostedPaintOrder.restacked(parent.subviews, hosted: hosted)?.forEach(parent.addSubview)
    }

    func followOpacity(_ view: LoomHostView, of element: Element, pathOnly: Double? = nil) {
        guard runtime.hasOpacity || runtime.document.hasScrollPaths else { return }
        let id = ObjectIdentifier(view), known = followedOpacity[id].flatMap { $0.view === view ? $0.levels : nil }
        let path = hostedPath(of: element), levels = pathOnly.map { [$0] } ?? path.map { Double(min(1, max(0, $0.style.opacity))) }
        guard levels != known, pathOnly == nil || known != nil || levels.contains(where: { $0 != 1 }) else { return }
        followedOpacity[id] = FollowedOpacity(view: view, levels: levels)
        let level = levels.reduce(1, *), previous = known?.reduce(1, *)
        guard level != previous ?? 1 else { return }
        guard pathOnly == nil, let known, known.count == levels.count,
              let changed = zip(path, zip(known, levels)).first(where: { $1.0 != $1.1 })?.0, changed.style.animation > 0, LoomScrollPath(changed)?.fades != true else {
            view.alphaValue = CGFloat(level)
            return
        }
        view.fade(from: view.shownOpacity, to: level, changed.style.animationCurve ?? LoomCurve(kind: .timing("default"), duration: changed.style.animation, delay: 0), completion: nil)
    }

    func resetOpacity(of view: LoomHostView) {
        view.stopFollowing()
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

    private func onDetachedPage(_ element: Element) -> Bool {
        runtime.hasPagers && sequence(first: element, next: \.layoutParent).contains { e in e.kind == .hscroll && e.style.hidden || e.layoutParent.map { $0.isPager && !$0.pageAttached(e) } == true }
    }

    public var slotsLag: Bool {
        guard committed, slots != nil || hostedLayers != nil else { return false }
        return followedPageOffset != pageOffset || mountedHierarchy != hierarchy || pageSlots.mounts.values.contains { $0.flags & 4 != 0 }
            || mounted.contains { slots?.isPlaced($0, at: place(of: $0)) == false || onDetachedPage($0) && slots?.host(of: $0)?.hostView?.viewport?.isNull != true }
            || mountedLayers.contains { $0.isCurrent && ($0.posed != posedLayer(of: $0.element) || onDetachedPage($0.element) && $0.view.viewport?.isNull != true) }
    }

    func followScrolling() {
        guard committed, !isUpdating, !awaitsLayout else { return }
        if runtime.publishGeometry(feedback: .heldUntilSettled) { return updateNow() }
        followPlaces()
        _ = retireRemovedRows()
        anchoredPopover?.refreshAnchor()
    }

    private func followPlaces() {
        syncPresentationHostFrames(animation: 0, curve: nil)
        guard slotsLag else { return }
        followedPageOffset = pageOffset
        mountMedia()
    }

    private var hierarchy: (Int, Int) { (runtime.hierarchyGeneration, layoutEngine.alternativeSwitchCount) }

    private func clipSlot(_ element: Element) {
        guard let host = slots?.host(of: element)?.hostView else { return }
        let frame = place(of: element), clips = hostedClips(of: element, at: frame, roundsItself: true, inStrips: slots?.clipsToScrollViewport(element) == true)
        host.viewport = clips.viewport
        if onDetachedPage(element) { host.stopFollowing() }
        host.roundedClips = clips.rounded.filter { $0.radius(filling: frame) == nil }
        round(host, clips.rounded.compactMap { $0.radius(filling: frame) }.max() ?? 0)
    }

    func clips(of view: LoomHostView, slid: CGPoint) -> (viewport: CGRect?, rounded: [LoomRoundedClip])? {
        guard let element = element(mounting: view) else { return nil }
        let isLayer = view is LoomLayerView, frame = place(of: element).offsetBy(dx: slid.x, dy: slid.y)
        let clips = hostedClips(of: element, at: frame, roundsItself: !isLayer, inStrips: isLayer || slots?.clipsToScrollViewport(element) == true, slid: slid)
        return (clips.viewport, isLayer ? clips.rounded : clips.rounded.filter { $0.radius(filling: frame) == nil })
    }

    func hostedClips(of element: Element, at frame: CGRect, roundsItself: Bool, inStrips: Bool, slid: CGPoint = .zero) -> (viewport: CGRect?, rounded: [LoomRoundedClip]) {
        var slid = slid, viewport: CGRect?, rounded: [LoomRoundedClip] = []
        func round(by owner: Element, _ bounds: CGRect) {
            guard let clip = roundedClip(of: owner, bounds), clip.cuts(frame) else { return }
            rounded.append(clip)
        }
        if element.kind == .media, roundsItself || element.style.clip { round(by: element, frame) }
        var page = element
        for ancestor in hostedPath(of: element).dropFirst() {
            if ancestor.kind == .scroll { slid = .zero }
            if ancestor.isPager && !ancestor.pageAttached(page) || ancestor.kind == .hscroll && ancestor.style.hidden { return (.null, []) }
            let clip = HostedClipPlan.clip(of: ancestor, viewports: inStrips)
            if ancestor.kind == .scroll || ancestor.isPager || clip != nil {
                let bounds = place(of: ancestor).offsetBy(dx: slid.x, dy: slid.y)
                viewport = viewport?.intersection(bounds) ?? bounds
                if clip == .bounds { round(by: ancestor, bounds) }
            }
            if !ancestor.kind.isTransparent { page = ancestor }
        }
        return (viewport, rounded)
    }

    private func roundedClip(of element: Element, _ bounds: CGRect) -> LoomRoundedClip? {
        let style = element.style, radius = style.cornerRadius
        var curve: Value?
        if case let .record(fields) = style.corners { curve = fields["curve"] }
        let corners = LoomCornerGeometry(style.corners, fallback: radius) ?? LoomCornerGeometry(topLeading: radius, topTrailing: radius, bottomLeading: radius, bottomTrailing: radius)
        guard max(corners.topLeading, corners.topTrailing, corners.bottomLeading, corners.bottomTrailing) > 0, element.frame.width > 0, element.frame.height > 0 else { return nil }
        let scale = CGSize(width: bounds.width / element.frame.width, height: bounds.height / element.frame.height)
        return LoomRoundedClip(CGRect(origin: .zero, size: element.frame.size), corners: corners.fitted(to: element.frame.size), isContinuous: curve?.asString == "continuous")
            .placed(at: bounds.origin, scale: scale)
    }

    public override func frameOriginDidChange(from previous: CGPoint) {
        super.frameOriginDidChange(from: previous)
        anchoredPopover?.refreshAnchor(settled: false)
    }

    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        runtime.publishViewSize(frame.size)
        let change = LoomSizeChange(keepsLayout: keepsLayoutOnResize, committed: committed, passes: renderPasses)
        onFrameSizeChange?(previous, frame.size)
        guard committed, !keepsLayoutOnResize, change.needsUpdate(hasHost: onFrameSizeChange != nil, passes: renderPasses) else {
            anchoredPopover?.refreshAnchor(settled: false)
            return
        }
        if isUpdating { needsLayout = true } else { updateNow() }
    }

    private static var defaultHostRules: LoomHostRules {
        var rules = LoomHostRules()
        rules.rowKeep = 4
        return rules
    }

    private func adoptHostSettings() {
        if structuralAnimation > 0 { surface.session.structuralAnimation = structuralAnimation }
        surface.measuresMedia = childDocuments.isEmpty ? mediaMeasure : { [weak self] element, maxWidth in
            guard let self else { return nil }
            guard let id = (runtime.pageSession ?? layoutEngine.hostedSession)?.measuringMedia, childDocuments[element.style.image] != nil else { return measureChildDocument(element, maxWidth: maxWidth) ?? mediaMeasure?(element, maxWidth) }
            let slot = pendingChildViews.target(id, pageSlots, element)
            return measureChildDocument(element, maxWidth: maxWidth, slot: slot)
        }
        _ = turnLayout(rightToLeft: isRightToLeftLayout)
    }

    public override func accessibilityLabel() -> String? { documentTextInput?.accessibility.label ?? accessibility.label }

    public override func setAccessibilityLabel(_ label: String?) {
        if let documentTextInput {
            documentTextInput.setAccessibilityLabel(label)
            return LoomHostMotion.requestFrame()
        }
        guard accessibility.label != label else { return }
        accessibility.label = label
        LoomHostMotion.requestFrame()
    }

    public override func accessibilityParent() -> Any? {
        if let hostAccessibilityParent { return hostAccessibilityParent(defaultAccessibilityParent) }
        return defaultAccessibilityParent()
    }

    private func defaultAccessibilityParent() -> Any? {
        if hostedListHidesAccessibilityParent { return nil }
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

    public override func viewWillMove(toWindow window: LoomViewWindow?) {
        super.viewWillMove(toWindow: window)
        if self.window !== window {
            if self.window != nil { (surface as? LoomDesktopGlassPressSurface)?.cancelExternalGlassPresses() }
            surface.resetPointerTransforms()
        }
        isPointerInside = false
        onWindowWillChange?(window)
    }

    public override func liveResizeChanged(_ resizing: Bool) {
        notifyLiveResize(resizing)
        super.liveResizeChanged(resizing)
    }

    public override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        rescaleHostedLayers()
        notifyWindowBackingChange()
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncThemeSources()
        if window != nil {
            if explicitLayoutDirection != nil { registerLiveView() }
            updateIfPending()
        } else {
            anchoredPopover?.close(.noneDelayed(0))
            endActionsOutsideAWindow()
            endPaging()
            closeWindowOverlays()
            releaseOutsideGlass(animated: false)
            clearTextSelection()
            surface.closeSwipedRow()
        }
        syncHostedLayers()
        followsKeyWindow()
        observeControlFocus()
        observeVisibleRect()
        (documentTextInput as? LoomTextEditor)?.visibilityChanged()
        plugins.forEach { $0.windowChanged(self) }
        notifyWindowAttachment()
    }

    public override var nextResponder: LoomHostView? {
        get { bypassesLoomParentResponder ? (superview as? LoomView)?.superview ?? super.nextResponder : super.nextResponder }
        set { super.nextResponder = newValue }
    }

    public override func rightMouseDown(with event: LoomInputEvent) {
        if isPassingRightClick || !takesSecondaryPress(event) { super.rightMouseDown(with: event) }
    }

    public override func deliver(_ event: LoomInputEvent) {
        if [.secondaryDown, .scroll, .magnify, .rotate].contains(event.eventKind) || !takesHostEvent(event) { super.deliver(event) }
    }

    private weak var declinedEvent: LoomInputEvent?
    private weak var offeredEvent: LoomInputEvent?
    private var isPassingWheel = false

    @_spi(LoomDesktop) public func hostTakesWheel(_ event: LoomInputEvent) -> Bool { offeredEvent !== event && takesWheel(event) }
    func takesWheel(_ event: LoomInputEvent) -> Bool { onHostScrollWheel?(event) == true || pluginTakes(event) }
    @_spi(LoomDesktop) public func refusesWheel(_ event: LoomInputEvent) -> Bool { offeredEvent !== event && shouldScroll?(event) == false }

    @_spi(LoomDesktop) public func endWheel(_ event: LoomInputEvent, hearsFallback: Bool) {
        if !hostTakesWheel(event) { _ = refusesWheel(event) }
        if hearsFallback { _ = passesWheel(event) }
    }

    package func passesWheel(_ event: LoomInputEvent) -> Bool {
        guard !isPassingWheel else { return true }
        isPassingWheel = true
        defer { isPassingWheel = false }
        return onUnconsumedScrollWheel?(event) == true
    }

    func takesOffered(_ event: LoomInputEvent) -> Bool {
        if event.eventKind == .scroll {
            offeredEvent = event
            (event as? LoomTrackedEvent)?.reached(self)
        }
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
        guard hit !== self, !isPresented(hit) else { return false }
        if liesUnderRaisedContent(hit, at: local) { return true }
        guard runtime.document.uses(.aboveNatives), LoomStillPoses.foregroundHit(runtime.root, local, shape: inHitShape, isRaised: isRaisedOverAll) else { return false }
        guard let slot = mounted.first(where: { nativeView(for: $0).map(hit.isDescendant) == true }) else { return true }
        return !sequence(first: slot, next: \.parent).contains(where: isRaisedOverAll)
    }

    @_spi(LoomDesktop) public func isReached(at local: CGPoint) -> Bool {
        guard !opensOutsideThePointer, let hit = reachedHit(at: convert(local, to: nil)) else { return false }
        let hosts = { [self] (e: Element) in nativeView(for: e).map(hit.isDescendant) == true }
        return contentLayer.zPosition <= 0 || sequence(first: hit, next: \.superview).first { $0 is LoomView } === self
            || deepestElement(at: local) { hosts($0) || $0.stopsClick(interactive: isInteractive) }.map(hosts) == false
    }

    private var opensOutsideThePointer: Bool {
        guard let pointer = window?.mouseLocationOutsideOfEventStream else { return false }
        return sequence(first: self as LoomHostView, next: \.superview).contains { $0.layer?.animationKeys()?.contains("popoverScale") == true && !$0.bounds.contains($0.convert(pointer, from: nil)) }
    }

    private func isRaisedOverAll(_ e: Element) -> Bool {
        guard case .root? = raisedSpace(of: e) else { return false }
        return true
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

    public func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { enqueue() }
}

extension LoomHostView {
    @_spi(LoomDesktop) public func reachedHit(at point: CGPoint) -> LoomHostView? {
        guard let hit = hitTest(superview?.convert(point, from: nil) ?? point) else { return nil }
        let isOwner = (self as? LoomPresentationHost)?.owner === hit
        var child = self
        while let holder = child.superview {
            guard holder.userInteractionEnabled, (holder as? LoomDocumentModalView)?.takes(hit) != false else { return nil }
            if let view = holder as? LoomView, !view.leaves(hit, to: child, at: point, isOwner: isOwner) { return nil }
            if let view = (holder as? LoomPresentationHost)?.presented?.view, !view.acceptsNativeHit(child, hit, in: holder) { return nil }
            child = holder
        }
        return hit
    }
}

private extension LoomView {
    func leaves(_ hit: LoomHostView, to child: LoomHostView, at point: CGPoint, isOwner: Bool) -> Bool {
        let local = convert(point, from: nil)
        let routed = { [self] in routeHit(at: local, overflowing: { nil }, native: { (isOwner || acceptsNativeHit(child, hit, in: self)) && !liesUnderAnElement(hit, at: local) ? hit : nil }) }
        return (hostHitTest.map { $0(superview?.convert(point, from: nil) ?? point, routed) } ?? routed()) === hit
    }
}

struct LoomStillPoses: LoomHitWalkHost, LoomPaintedHitHost {
    let surface: LoomViewSurface

    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? { surface.hit(p, match) }

    static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool { e.inHitShape(p) }

    static func isPosed(_ e: Element) -> Bool {
        let s = e.style
        return s.offsetX != 0 || s.offsetY != 0 || s.rotation != 0 || s.scale != 1 || s.scaleX != 1 || s.scaleY != 1
    }

    static func escapesFrame(_ e: Element) -> Bool { !e.kind.isScroll && !e.style.clip }
    func hasMovedChild(_ e: Element) -> Bool { true }
    static func pinnedRow(of rows: Element) -> (row: Element, dy: CGFloat)? { rows.pinnedHeader }
    static func pinnedShift(of child: Element, in parent: Element) -> CGFloat? { parent.headerShift(of: child) }

    static func localPose(_ e: Element) -> LoomTransform3D? {
        let s = e.style, angle = s.rotation * .pi / 180, x = s.scale * s.scaleX, y = s.scale * s.scaleY
        var pose = LoomTransform3D.identity
        (pose.m11, pose.m12, pose.m21, pose.m22) = (x * cos(angle), y * sin(angle), -x * sin(angle), y * cos(angle))
        (pose.m41, pose.m42) = (s.offsetX, s.offsetY)
        return pose
    }
}
#endif
