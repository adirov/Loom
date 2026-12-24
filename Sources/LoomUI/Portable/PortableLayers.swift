#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public enum LoomLayerGravity {
    case center
    case resize
    case resizeAspect
    case resizeAspectFill

    public func frame(of picture: CGSize, in bounds: CGSize) -> CGRect {
        guard picture.width > 0, picture.height > 0 else { return CGRect(origin: .zero, size: bounds) }
        let across = bounds.width / picture.width, down = bounds.height / picture.height
        let size: CGSize
        switch self {
        case .resize: return CGRect(origin: .zero, size: bounds)
        case .center: size = picture
        case .resizeAspect, .resizeAspectFill:
            let scale = self == .resizeAspect ? min(across, down) : max(across, down)
            size = CGSize(width: picture.width * scale, height: picture.height * scale)
        }
        return CGRect(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2, width: size.width, height: size.height)
    }
}

open class SimpleLayer: LoomHostLayer {
    public struct EdgeMask: OptionSet, Sendable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
    }

    public enum CornerCurve { case circular, continuous }

    public static var screenScale: CGFloat = 2
    public private(set) weak var superlayer: SimpleLayer?
    weak var hostedMount: LoomMountedLayer?
    public private(set) var sublayers: [SimpleLayer]?
    public internal(set) weak var hostView: LoomHostView? { didSet { if (hostView == nil) != (oldValue == nil) { hierarchyChanged() } } }
    public var didEnterHierarchy: (() -> Void)?
    public var didExitHierarchy: (() -> Void)?
    public private(set) var isInHierarchy = false

    open var position = CGPoint.zero { didSet { if position != oldValue { changed() } } }
    open var anchorPoint = CGPoint(x: 0.5, y: 0.5) { didSet { if anchorPoint != oldValue { changed() } } }
    open var bounds = CGRect.zero {
        didSet {
            guard bounds != oldValue else { return }
            if bounds.size != oldValue.size { layoutSublayers() }
            changed()
        }
    }
    open var isHidden = false { didSet { if isHidden != oldValue { changed() } } }
    open var opacity: Float = 1 { didSet { if opacity != oldValue { changed() } } }
    open var cornerRadius: CGFloat = 0 { didSet { if cornerRadius != oldValue { changed() } } }
    open var masksToBounds = false { didSet { if masksToBounds != oldValue { changed() } } }
    open var backgroundColor: LoomColor? { didSet { changed() } }
    open var contents: Any? {
        didSet {
            changed()
            didChangeContents?()
        }
    }
    public var didChangeContents: (() -> Void)?
    open var contentsGravity = LoomLayerGravity.resize { didSet { if contentsGravity != oldValue { changed() } } }
    open var contentsScale: CGFloat = SimpleLayer.screenScale { didSet { if contentsScale != oldValue { changed() } } }
    public var contentsTint: LoomColor? { didSet { changed() } }
    open var mask: SimpleLayer? {
        didSet {
            guard mask !== oldValue else { return }
            oldValue?.masked = nil
            mask?.masked = self
            changed()
        }
    }
    private weak var masked: SimpleLayer?
    public var isOpaque = false
    public var cornerCurve = CornerCurve.continuous
    public var compositingFilter: String?
    open var zPosition: CGFloat = 0 { didSet { if zPosition != oldValue { changed() } } }
    public private(set) var affineTransform = LoomTransform.identity
    private lazy var motion = LoomHostMotion.timeline.makeLayer()
    private var moves = false
    private var fades = 0
    private var slides = 0
    public var edgeAntialiasingMask: EdgeMask = []

    public init() {}

    public init(frame: CGRect) { self.frame = frame }

    public init(layer: Any) {
        guard let layer = layer as? SimpleLayer else { return }
        (position, anchorPoint, bounds, isHidden, opacity) = (layer.position, layer.anchorPoint, layer.bounds, layer.isHidden, layer.opacity)
        (cornerRadius, masksToBounds, backgroundColor, contents) = (layer.cornerRadius, layer.masksToBounds, layer.backgroundColor, layer.contents)
        (contentsGravity, contentsScale, contentsTint) = (layer.contentsGravity, layer.contentsScale, layer.contentsTint)
        (zPosition, affineTransform) = (layer.zPosition, layer.affineTransform)
    }

    open func setAffineTransform(_ transform: LoomTransform) {
        guard transform != affineTransform else { return }
        affineTransform = transform
        changed()
    }

    public func presentation() -> SimpleLayer? {
        let shown = SimpleLayer(layer: self)
        shown.affineTransform = .identity
        shown.opacity = Float(shownOpacity)
        shown.frame = shownFrame
        return shown
    }

    public var paintedSublayers: [SimpleLayer] { inPaintOrder(sublayers ?? []) { $0.zPosition } }

    deinit {
        if moves { LoomHostMotion.timeline.remove(motion) }
        for layer in sublayers ?? [] { layer.superlayer = nil }
    }

    public var frame: CGRect {
        get { CGRect(x: position.x - anchorPoint.x * bounds.width, y: position.y - anchorPoint.y * bounds.height, width: bounds.width, height: bounds.height) }
        set {
            bounds.size = newValue.size
            position = CGPoint(x: newValue.minX + anchorPoint.x * newValue.width, y: newValue.minY + anchorPoint.y * newValue.height)
        }
    }

    public var picture: LoomPixelImage? {
        #if canImport(CoreGraphics)
        guard let contents, CFGetTypeID(contents as CFTypeRef) == LoomPixelImage.typeID else { return nil }
        return (contents as! LoomPixelImage)
        #else
        contents as? LoomPixelImage
        #endif
    }

    public var pictureFrame: CGRect? {
        picture.map { contentsGravity.frame(of: $0.pointSize(scale: contentsScale), in: bounds.size) }
    }

    private var stencil: (image: LoomPixelImage, layer: SimpleLayer)? {
        guard contents == nil, let mask, let image = mask.picture else { return nil }
        return (image, mask)
    }

    public var paintedPicture: (image: LoomPixelImage, frame: CGRect, tint: LoomColor?)? {
        if let stencil, let frame = stencil.layer.pictureFrame {
            return (stencil.image, frame.offsetBy(dx: stencil.layer.frame.minX, dy: stencil.layer.frame.minY), backgroundColor)
        }
        guard let picture, let frame = pictureFrame else { return nil }
        return (picture, frame, contentsTint)
    }

    public var paintedFill: LoomColor? { stencil == nil ? backgroundColor : nil }

    var keyframes: LoomLayerKeyframes?
    var concealed: [String: TimeInterval] = [:] { didSet { redraw() } }
    var isConcealed: Bool { !concealed.isEmpty && concealed.values.contains { $0 > LoomHostMotion.now() } }

    var slid: CGPoint? { slides > 0 ? CGPoint(x: motion.presentation.positionX, y: motion.presentation.positionY) : nil }
    var faded: Double? { fades > 0 ? motion.presentation.opacity : nil }
    public var isMoving: Bool { slid != nil || keyframes?.moves == true }
    public var shownOpacity: Double { isConcealed ? 0 : keyframes?.pose.opacity ?? faded ?? Double(opacity) }

    var placedTransform: LoomTransform { affineTransform }
    private var transformScale: CGSize { CGSize(width: hypot(placedTransform.a, placedTransform.b), height: hypot(placedTransform.c, placedTransform.d)) }

    public var shownScale: CGSize {
        let own = transformScale, played = keyframes?.pose.scale ?? CGSize(width: 1, height: 1)
        return CGSize(width: own.width * played.width, height: own.height * played.height)
    }

    func transformedFrame(around anchor: CGPoint) -> CGRect {
        guard !placedTransform.isIdentity else { return frame }
        let own = frame, scale = transformScale, pivot = CGPoint(x: own.minX + anchor.x * own.width, y: own.minY + anchor.y * own.height)
        let middle = CGPoint(x: (0.5 - anchor.x) * own.width, y: (0.5 - anchor.y) * own.height)
        let center = CGPoint(x: placedTransform.a * middle.x + placedTransform.c * middle.y + placedTransform.tx, y: placedTransform.b * middle.x + placedTransform.d * middle.y + placedTransform.ty)
        let size = CGSize(width: own.width * scale.width, height: own.height * scale.height)
        return CGRect(x: pivot.x + center.x - size.width / 2, y: pivot.y + center.y - size.height / 2, width: size.width, height: size.height)
    }

    public var shownFrame: CGRect {
        let placed = transformedFrame(around: anchorPoint), resting = slid.map { placed.offsetBy(dx: $0.x, dy: $0.y) } ?? placed
        guard let pose = keyframes?.pose else { return resting }
        let size = CGSize(width: resting.width * pose.scale.width, height: resting.height * pose.scale.height)
        return CGRect(x: resting.minX + pose.offset.x + anchorPoint.x * (resting.width - size.width), y: resting.minY + pose.offset.y + anchorPoint.y * (resting.height - size.height),
                      width: size.width, height: size.height)
    }

    public func animateAlpha(from: CGFloat, to: CGFloat, duration: Double, timingFunction: LoomStageCurve = .easeOut, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        fades += 1
        move([(.opacity, Double(from), Double(to))], duration, timingFunction) { [weak self] finished in
            self?.fades -= 1
            if finished, !removeOnCompletion { self?.opacity = Float(to) }
            completion?(finished)
        }
    }

    public func animatePosition(from: CGPoint, to: CGPoint, duration: Double, timingFunction: LoomStageCurve = .easeOut, completion: ((Bool) -> Void)? = nil) {
        slides += 1
        move([(.positionX, Double(from.x - to.x), 0), (.positionY, Double(from.y - to.y), 0)], duration, timingFunction) { [weak self] finished in
            self?.slides -= 1
            completion?(finished)
        }
    }

    public func removeAnimation(forKey key: String) {
        let still: [(LoomAnimationProperty, Double)] = key == "position" && slides > 0 ? [(.positionX, 0), (.positionY, 0)] : key == "opacity" && fades > 0 ? [(.opacity, Double(opacity))] : []
        guard !still.isEmpty else { return }
        LoomHostMotion.timeline.commit(at: LoomHostMotion.now()) { transaction in
            for (property, value) in still { transaction.set(motion, property, to: value) }
        }
        LoomHostMotion.requestFrame()
    }

    private func move(_ changes: [(LoomAnimationProperty, Double, Double)], _ duration: Double, _ curve: LoomStageCurve, completion: @escaping (Bool) -> Void) {
        moves = true
        let now = LoomHostMotion.now(), motion = motion
        LoomHostMotion.timeline.commit(at: now) { transaction in
            for (property, start, _) in changes { transaction.set(motion, property, to: start) }
        }
        let longest = changes.lastIndex { $0.1 != $0.2 } ?? changes.count - 1
        LoomHostMotion.timeline.commit(at: now) { transaction in
            for (index, (property, _, end)) in changes.enumerated() {
                transaction.set(motion, property, to: end, timing: LoomAnimationTiming(kind: curve.kind, duration: duration, delay: 0), completion: index == longest ? completion : nil)
            }
        }
        LoomHostMotion.requestFrame()
    }

    public func setNeedsDisplay() { changed() }

    open func layoutSublayers() {}
    open func hierarchyDidChange() {}

    public func addSublayer(_ layer: SimpleLayer) { insertSublayer(layer, at: UInt32(sublayers?.count ?? 0)) }

    public func insertSublayer(_ layer: SimpleLayer, at index: UInt32) {
        guard layer !== self, !sequence(first: self, next: \.superlayer).contains(where: { $0 === layer }) else { return }
        layer.removeFromSuperlayer()
        var layers = sublayers ?? []
        layers.insert(layer, at: min(Int(index), layers.count))
        sublayers = layers
        layer.superlayer = self
        layer.hierarchyChanged()
        changed()
    }

    public func removeFromSuperlayer() {
        guard let superlayer else { return }
        superlayer.sublayers?.removeAll { $0 === self }
        self.superlayer = nil
        hierarchyChanged()
        superlayer.changed()
    }

    public func convert(_ point: CGPoint, to layer: SimpleLayer?) -> CGPoint {
        let own = origin, other = layer?.origin ?? .zero
        return CGPoint(x: point.x + own.x - other.x, y: point.y + own.y - other.y)
    }

    public func convert(_ point: CGPoint, from layer: SimpleLayer?) -> CGPoint {
        let own = origin, other = layer?.origin ?? .zero
        return CGPoint(x: point.x + other.x - own.x, y: point.y + other.y - own.y)
    }

    private var origin: CGPoint {
        sequence(first: self, next: \.superlayer).reduce(.zero) { CGPoint(x: $0.x + $1.frame.minX, y: $0.y + $1.frame.minY) }
    }

    private func changed() { redraw() }

    func redraw() {
        if isInHierarchy { LoomHostMotion.requestFrame() } else { masked?.redraw() }
    }

    private func hierarchyChanged() {
        let inside = superlayer?.isInHierarchy ?? (hostView != nil)
        guard inside != isInHierarchy else { return }
        isInHierarchy = inside
        hierarchyDidChange()
        (inside ? didEnterHierarchy : didExitHierarchy)?()
        for layer in sublayers ?? [] { layer.hierarchyChanged() }
    }
}

public final class LoomLayerView: LoomHostView {
    public let hosted: SimpleLayer

    public init(_ layer: SimpleLayer) {
        hosted = layer
        super.init(frame: CGRect(origin: .zero, size: layer.bounds.size))
        isEventLess = true
        masksToBounds = false
    }

    required public convenience init(frame: CGRect) { self.init(SimpleLayer(frame: CGRect(origin: .zero, size: frame.size))) }

    deinit { hosted.hostView = nil }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncHost()
    }

    func syncHost() { hosted.hostView = window != nil || (superview as? LoomView)?.isShown == true ? self : nil }
}

public final class LoomLayerHostRootLayer: SimpleLayer {
    public internal(set) weak var host: LoomLayerHost?

    public override func layoutSublayers() { host?.rootLayerDidLayout() }
    public override func hierarchyDidChange() { host?.view.syncHostedLayers() }
}

open class LoomDocumentLayer: SimpleLayer {
    public var host: LoomLayerHost? {
        didSet {
            guard host !== oldValue else { return }
            oldValue?.layer.removeFromSuperlayer()
            guard let host else { return }
            host.scale = contentsScale
            addSublayer(host.layer)
        }
    }

    open override var contentsScale: CGFloat {
        didSet { host?.scale = contentsScale }
    }
}

public final class LoomLayerHost {
    public let layer = LoomLayerHostRootLayer()
    public let view: LoomView
    public var onEmit: ((String, [Value]) -> Void)?
    public var onUpdate: (() -> Void)?
    public var onIntrinsicSizeChange: ((CGSize) -> Void)?
    public private(set) var intrinsicSize = CGSize.zero
    public let foreground = LoomPlaneLayer.make()
    weak var foregroundSlot: LoomLayerHostSlot?
    private var arranging = false

    public init(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], size: CGSize = .zero, images: LoomImageSource? = nil,
                layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil, startsSources: Bool = true, rendersInitially: Bool = true) {
        view = LoomView(document: document, context: context, initialState: initialState, frame: CGRect(origin: .zero, size: size), images: images, trust: trust,
                        startsSources: false, rendersInitially: false)
        view.backgroundToken = "clear"
        view.acceptsFocus = false
        view.passesThroughUnpainted = true
        view.playsHostedLayers = false
        view.hostedLayers = layers
        layer.host = self
        view.documentLayer = layer
        layer.anchorPoint = .zero
        layer.bounds.size = size
        if let scale { layer.contentsScale = scale }
        if startsSources { view.startSources() }
        view.onEmit = { [weak self] name, arguments in self?.onEmit?(name, arguments) }
        view.onUpdate = { [weak self] _ in self?.documentDidUpdate() }
        if rendersInitially { updateNow() }
    }

    public convenience init(document: Document, theme: LoomTheme = .light, initialState: [String: Value] = [:], size: CGSize = .zero, libraries: LoomLibraries = .standard,
                            images: LoomImageSource? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil,
                            startsSources: Bool = true, rendersInitially: Bool = true) {
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.libraries = libraries
        self.init(document: document, context: context, initialState: initialState, size: size, images: images, layers: layers, trust: trust, scale: scale,
                  startsSources: startsSources, rendersInitially: rendersInitially)
    }

    public var runtime: LoomRuntime { view.runtime }
    public var layoutEngine: LayoutEngine { view.layoutEngine }
    public var hasPendingUpdate: Bool { view.hasPendingUpdate }

    public var size: CGSize {
        get { layer.bounds.size }
        set { layer.bounds.size = newValue }
    }

    public var sizesToFit = false { didSet { if sizesToFit != oldValue { refresh() } } }
    public var fittingWidth: CGFloat? { didSet { if fittingWidth != oldValue { refresh() } } }

    public var scale: CGFloat {
        get { layer.contentsScale }
        set { if newValue > 0 { layer.contentsScale = newValue } }
    }

    public var theme: LoomTheme {
        get { view.theme }
        set { if newValue.identity != view.theme.identity { view.theme = newValue } }
    }

    public var backgroundToken: String? { didSet { view.backgroundToken = backgroundToken ?? "clear" } }

    public var images: LoomImageSource? {
        get { view.images }
        set { view.images = newValue }
    }

    public var hostedLayers: LoomHostedLayerFactory? {
        get { view.hostedLayers }
        set { view.hostedLayers = newValue }
    }

    public var playsMedia: Bool {
        get { view.playsHostedLayers }
        set { view.playsHostedLayers = newValue }
    }

    public func startSources() { runtime.activateSources() }
    public func publish(_ name: String, _ value: Value) { runtime.publish(name, value) }
    public func set(_ name: String, _ value: Value) { runtime.set(name, value) }
    public func value(of name: String) -> Value? { runtime.value(of: name) }

    @discardableResult
    public func handle(_ name: String, _ arguments: [Value] = []) -> Bool { runtime.handle(name, arguments) }

    public func updateNow() { view.updateNow() }

    public func fittingSize(for proposal: CGSize = CGSize(width: CGFloat.infinity, height: .infinity)) -> CGSize {
        view.updateIfPending()
        return LoomHostedDocumentCycle.fitted(layoutEngine.size(runtime.root, proposal))
    }

    public func element(id: String) -> Element? { view.element(id: id) }
    public func shownShaderFrames(id: String) -> Int { element(id: id).map(view.surface.shownShaderFrames) ?? 0 }
    public func frame(of element: Element) -> CGRect { view.rect(of: element) }
    public func element(at point: CGPoint, where match: (Element) -> Bool = { _ in true }) -> Element? { view.deepestElement(at: point, where: match) }
    public func takesClick(at point: CGPoint) -> Bool { view.takesClick(at: point) }

    @discardableResult
    public func click(at point: CGPoint) -> Bool { view.click(at: point) }

    func rootLayerDidLayout() {
        guard !arranging, view.frame.size != layer.bounds.size else { return }
        view.frame.size = layer.bounds.size
    }

    private func refresh() {
        if view.committed { view.updateNow() }
    }

    private func documentDidUpdate() {
        guard !arranging else { return }
        arranging = true
        let measured = LoomHostedDocumentCycle.fitted(layoutEngine.size(runtime.root, CGSize(width: fittingWidth ?? .infinity, height: .infinity)))
        if sizesToFit { layer.bounds.size = measured }
        view.frame.size = layer.bounds.size
        arranging = false
        let changed = intrinsicSize != measured
        intrinsicSize = measured
        foregroundSlot?.align()
        if changed { onIntrinsicSizeChange?(measured) }
        onUpdate?()
    }
}

enum LoomPlaneLayer {
    static func make() -> SimpleLayer {
        let layer = SimpleLayer()
        layer.anchorPoint = .zero
        return layer
    }
}

extension LoomCurve {
    static func place(_ layer: SimpleLayer, in frame: CGRect, curve: LoomCurve?) { layer.frame = frame }
}

open class LoomHostedArtwork: LoomInlineMedia, LoomLayerProvider {
    public let nativeContent: LoomHostLayer
    public let playsMedia: Bool
    public let playbackVisibleAncestorID: String?
    public private(set) weak var attachedHost: LoomHost?
    public private(set) var isPlayable = false

    public init(_ layer: LoomHostLayer = SimpleLayer(), playsMedia: Bool = true, visibleAncestor: String? = nil) {
        (nativeContent, self.playsMedia, playbackVisibleAncestorID) = (layer, playsMedia, visibleAncestor)
    }

    public var host: LoomPlatformView? { attachedHost?.hostView }

    open func arrange(_ element: Element, size: CGSize, scale: CGFloat, theme: LoomTheme) {}
    open func hostChanged() {}
    open func playbackChanged() {}

    public func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
        arrange(element, size: size, scale: scale, theme: theme)
    }

    public func attached(to host: LoomHost?) {
        attachedHost = host
        hostChanged()
    }

    public func setPlayable(_ playable: Bool) {
        isPlayable = playable
        playbackChanged()
    }
}

open class LoomLayerSlot {
    public let view: LoomHostView
    public var onResize: ((CGSize) -> Void)?
    public var onMove: ((Bool) -> Void)?
    private weak var lastWindow: LoomViewWindow?
    private var size: CGSize
    private let observations = LoomHostObservations()

    public init(content: LoomHostView? = nil, flipped: Bool = true, interactive: Bool = false) {
        view = content ?? LoomHostView(frame: .zero)
        size = view.frame.size
        view.isEventLess = !interactive
        observations.watch(LoomHostView.frameDidChangeNotification, of: view) { [weak self] in
            guard let self, self.size != self.view.frame.size else { return }
            self.size = self.view.frame.size
            self.onResize?(self.size)
        }
        observations.watch(LoomHostView.didMoveToWindowNotification, of: view) { [weak self] in
            guard let self else { return }
            let changed = self.lastWindow !== self.view.window
            self.lastWindow = self.view.window
            self.onMove?(changed)
        }
    }
}
#endif
