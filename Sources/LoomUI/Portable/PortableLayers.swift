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

public enum LoomLayerFilter { case linear, nearest, trilinear }

public struct LoomLayerAutoresizingMask: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let layerMinXMargin = LoomLayerAutoresizingMask(rawValue: 1)
    public static let layerWidthSizable = LoomLayerAutoresizingMask(rawValue: 2)
    public static let layerMaxXMargin = LoomLayerAutoresizingMask(rawValue: 4)
    public static let layerMinYMargin = LoomLayerAutoresizingMask(rawValue: 8)
    public static let layerHeightSizable = LoomLayerAutoresizingMask(rawValue: 16)
    public static let layerMaxYMargin = LoomLayerAutoresizingMask(rawValue: 32)
}

open class SimpleLayer: LoomHostLayer {
    public struct EdgeMask: OptionSet, Sendable {
        public static let all = EdgeMask(rawValue: 1)
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
    }

    public enum CornerCurve { case circular, continuous }

    public static var screenScale: CGFloat = 2
    public private(set) weak var superlayer: SimpleLayer?
    weak var hostedMount: LoomMountedLayer?
    public private(set) var sublayers: [SimpleLayer]?
    weak var keeper: LoomHostView?
    weak var shownIn: LoomHostView? { didSet { if (shownIn == nil) != (oldValue == nil) { hierarchyChanged() } } }
    public var hostView: LoomHostView? { shownIn ?? superlayer?.hostView }
    var shownWindow: LoomViewWindow? { hostView?.window ?? masked?.hostView?.window }
    public var didEnterHierarchy: (() -> Void)?
    public var didExitHierarchy: (() -> Void)?
    public private(set) var isInHierarchy = false

    open var position = CGPoint.zero { didSet { if position != oldValue { changed() } } }
    open var anchorPoint = CGPoint(x: 0.5, y: 0.5) { didSet { if anchorPoint != oldValue { changed() } } }
    open var bounds = CGRect.zero {
        didSet {
            guard bounds != oldValue else { return }
            if bounds.size != oldValue.size {
                resizeSublayers(from: oldValue.size)
                layoutSublayers()
            }
            changed()
        }
    }
    open var isHidden = false { didSet { if isHidden != oldValue { changed() } } }
    open var opacity: Float = 1 { didSet { if opacity != oldValue { changed() } } }
    open var cornerRadius: CGFloat = 0 { didSet { if cornerRadius != oldValue { changed() } } }
    open var maskedCorners = CACornerMask.all { didSet { if maskedCorners != oldValue { changed() } } }
    open var masksToBounds = false { didSet { if masksToBounds != oldValue { changed() } } }
    open var backgroundColor: LoomColor? { didSet { changed() } }
    open var contents: Any? {
        didSet {
            if contents == nil { enlarged = nil }
            bump()
            let time = LoomHostMotion.now(), isSlow = time - pictured >= Self.shortestShared
            (pace, pictured) = (time - pictured, time)
            if let stepped, time - stepped.time < Self.patience, picture?.pointSize(scale: 1) == stepped.size { didChangeContents?(); return }
            if !isSlow || !isInHierarchy || LoomWindowFrames.driving(movesIn)?.brings({ [weak self] in self?.redraw() }) != true { redraw() }
            didChangeContents?()
        }
    }
    private static let shortestShared = 0.015
    private static let patience = 0.25
    private var pace = Double.infinity
    private var stepped: (time: Double, size: CGSize)?
    private var tries = (count: 0, last: 0.0)

    package var changesPicture: Bool { runs == nil && max(pace, LoomHostMotion.now() - pictured) < Self.patience }

    public func step(after elapsed: Double) -> Double? {
        let time = LoomHostMotion.now()
        if elapsed > 0 || time - tries.last > 1 { tries.count = 0 }
        guard elapsed >= 0, let picture, changesPicture, tries.count < 3 else {
            stepped = nil
            return nil
        }
        if elapsed == 0 { tries = (tries.count + 1, time) }
        stepped = (time, picture.pointSize(scale: 1))
        return 1.0 / 60
    }

    private var pictured = -Double.infinity
    public var didChangeContents: (() -> Void)?
    public var contentsFade: LoomContentsFade? { runs?.pose.arrival }
    open var contentsGravity = LoomLayerGravity.resize { didSet { if contentsGravity != oldValue { changed() } } }
    open var contentsScale: CGFloat = SimpleLayer.screenScale { didSet { if contentsScale != oldValue { changed() } } }
    public var contentsTint: LoomColor? { didSet { changed() } }
    open var mask: SimpleLayer? {
        didSet {
            guard mask !== oldValue else { return }
            oldValue?.masked = nil
            mask?.masked = self
            if isAttached { mask?.playRuns() }
            changed()
        }
    }
    private weak var masked: SimpleLayer?
    public var borderWidth: CGFloat = 0 { didSet { if borderWidth != oldValue { changed() } } }
    public var borderColor: LoomColor? = .black { didSet { changed() } }
    public var magnificationFilter = LoomLayerFilter.linear { didSet { if magnificationFilter != oldValue { filterChanged() } } }
    public var minificationFilter = LoomLayerFilter.linear { didSet { if minificationFilter != oldValue { filterChanged() } } }
    public var isGeometryFlipped = false { didSet { if isGeometryFlipped != oldValue { changed() } } }
    public var autoresizingMask: LoomLayerAutoresizingMask = []
    public var actions: [String: Any]?
    public var name: String?
    var runs: LoomLayerRuns?
    var flat: LoomFlatLayer?
    var ring: (look: LoomBorderLook, image: LoomPixelImage)?
    private var enlarged: (source: LoomPixelImage, size: CGSize, scale: CGFloat, image: LoomPixelImage)?
    public var isOpaque = false
    var isHeldFromCapture = false
    public var cornerCurve = CornerCurve.circular
    public var loomContinuousCorners: Bool { get { cornerCurve == .continuous } set { cornerCurve = newValue ? .continuous : .circular } }
    public var compositingFilter: String?
    open var zPosition: CGFloat = 0 { didSet { if zPosition != oldValue { changed() } } }
    public private(set) var affineTransform = LoomTransform.identity
    var cullsBackface = false { didSet { if cullsBackface != oldValue { changed() } } }
    public var edgeAntialiasingMask = EdgeMask.all { didSet { if edgeAntialiasingMask != oldValue { changed() } } }

    public init() {}

    public init(frame: CGRect) { self.frame = frame }

    public init(layer: Any) {
        guard let layer = layer as? SimpleLayer else { return }
        (position, anchorPoint, bounds, isHidden, opacity) = (layer.position, layer.anchorPoint, layer.bounds, layer.isHidden, layer.opacity)
        (cornerRadius, masksToBounds, backgroundColor, contents) = (layer.cornerRadius, layer.masksToBounds, layer.backgroundColor, layer.contents)
        maskedCorners = layer.maskedCorners
        (contentsGravity, contentsScale, contentsTint) = (layer.contentsGravity, layer.contentsScale, layer.contentsTint)
        (zPosition, affineTransform, isHeldFromCapture) = (layer.zPosition, layer.affineTransform, layer.isHeldFromCapture)
        (borderWidth, borderColor, magnificationFilter) = (layer.borderWidth, layer.borderColor, layer.magnificationFilter)
        (isGeometryFlipped, autoresizingMask) = (layer.isGeometryFlipped, layer.autoresizingMask)
        (minificationFilter, edgeAntialiasingMask) = (layer.minificationFilter, layer.edgeAntialiasingMask)
    }

    open func setAffineTransform(_ transform: LoomTransform) {
        guard transform != affineTransform else { return }
        affineTransform = transform
        changed()
    }
    #if canImport(CoreGraphics)
    @_disfavoredOverload public final func setAffineTransform(_ transform: CGAffineTransform) {
        setAffineTransform(LoomTransform(a: transform.a, b: transform.b, c: transform.c, d: transform.d, tx: transform.tx, ty: transform.ty))
    }
    #endif

    public static func wholePixels(_ rect: CGRect, _ scale: CGFloat) -> CGRect {
        func edge(_ place: CGFloat) -> CGFloat { (place * scale - 1.0 / 256).rounded() / scale }
        return CGRect(x: edge(rect.minX), y: edge(rect.minY), width: edge(rect.maxX) - edge(rect.minX), height: edge(rect.maxY) - edge(rect.minY))
    }

    public func presentation() -> SimpleLayer? {
        let shown = SimpleLayer(layer: self)
        shown.affineTransform = .identity
        shown.opacity = Float(shownOpacity)
        shown.frame = shownFrame
        shown.bounds.origin = playedBounds?.origin ?? bounds.origin
        shown.cornerRadius = shownCornerRadius
        shown.backgroundColor = shownBackground
        return shown
    }

    public var paintedSublayers: [SimpleLayer] { inPaintOrder(sublayers ?? []) { $0.zPosition } }

    deinit {
        runs?.removeAll()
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
        if let played = runs?.pose.contents { return played }
        #if canImport(CoreGraphics)
        guard let contents, CFGetTypeID(contents as CFTypeRef) == LoomPixelImage.typeID else { return nil }
        return (contents as! LoomPixelImage)
        #else
        return contents as? LoomPixelImage
        #endif
    }

    public var pictureFrame: CGRect? {
        picture.map { contentsGravity.frame(of: $0.pointSize(scale: contentsScale), in: runFrame.size) }
    }

    var drawsItself: Bool { false }

    var stencil: (image: LoomPixelImage, layer: SimpleLayer)? {
        guard contents == nil, !drawsItself, shownBackground != nil, shownBorderWidth == 0, sublayers?.isEmpty != false else { return nil }
        guard let mask, mask.mask == nil, mask.sublayers?.isEmpty != false, mask.shownOpacity == 1, mask.placedTransform.isIdentity,
              let image = mask.picture else { return nil }
        return (image, mask)
    }

    var drawnContent: (image: LoomPixelImage, frame: CGRect)? { nil }

    public var paintedPicture: (image: LoomPixelImage, frame: CGRect, tint: LoomColor?)? {
        if let stencil, let frame = stencil.layer.pictureFrame {
            return (stencil.image, frame.offsetBy(dx: stencil.layer.runFrame.minX, dy: stencil.layer.runFrame.minY), shownBackground)
        }
        if let drawn = drawnContent { return (drawn.image, drawn.frame, nil) }
        guard let picture, let frame = pictureFrame else { return nil }
        if filter(for: picture, across: frame.width * Self.screenScale) == .nearest, let sharp = sharpened(picture, to: frame.size) { return (sharp, frame, contentsTint) }
        return (picture, frame, contentsTint)
    }

    public var paintedFill: LoomColor? { stencil == nil ? shownBackground : nil }

    private func filterChanged() {
        enlarged = nil
        changed()
    }

    func filter(for picture: LoomPixelImage, across pixels: CGFloat) -> LoomLayerFilter {
        CGFloat(picture.width) > pixels ? minificationFilter : magnificationFilter
    }

    private func sharpened(_ picture: LoomPixelImage, to size: CGSize) -> LoomPixelImage? {
        let scale = Self.screenScale
        if let known = enlarged, known.source === picture, known.size == size, known.scale == scale { return known.image }
        enlarged = LoomLayerRaster.magnified(picture, size: size, scale: scale).map { (picture, size, scale, $0) }
        return enlarged?.image
    }

    var keyframes: LoomLayerKeyframes?
    var concealed: [String: TimeInterval] = [:] { didSet { redraw() } }
    var isConcealed: Bool { !concealed.isEmpty && concealed.values.contains { $0 > LoomHostMotion.now() } }

    var slid: CGPoint? { nil }
    var restingFrame: CGRect { frame }
    var faded: Double? { nil }
    func stopOwnMotion(forKey key: String) {}
    var playedOpacity: Double? { played("opacity", over: CGFloat(opacity), keyframed: keyframes?.pose.opacity, in: 0 ... 1).map { Double($0) } }

    private func played(_ property: String, over model: CGFloat, keyframed: Double?, in range: ClosedRange<CGFloat>) -> CGFloat? {
        guard let keyframed = keyframed.map({ CGFloat($0) }) else { return runs?.pose.number(property, over: model, in: range) }
        return runs?.pose.number(property, over: keyframed, in: range, uncovered: true) ?? keyframed
    }

    var isBackfaceHidden: Bool { cullsBackface && !LoomCubeGeometry.isFrontFacing(placedTransform) }
    public var isMoving: Bool { slid != nil || runs?.moves == true || keyframes?.moves == true }
    public var shownOpacity: Double { isConcealed || isBackfaceHidden ? 0 : playedOpacity ?? faded ?? Double(opacity) }
    public var shownCornerRadius: CGFloat { played("cornerRadius", over: cornerRadius, keyframed: keyframes?.pose.cornerRadius, in: 0 ... .greatestFiniteMagnitude) ?? cornerRadius }
    var shownBorderWidth: CGFloat { runs?.pose.number("borderWidth", over: borderWidth) ?? borderWidth }
    var shownBorderColor: LoomColor? { runs?.pose.color("borderColor", over: borderColor) ?? borderColor }
    public var shownBackground: LoomColor? { runs?.pose.color("backgroundColor", over: backgroundColor) ?? backgroundColor }
    public var shownTurn: Double {
        let turned = placedTransform
        return atan2(Double(turned.b), Double(turned.a)) * 180 / .pi
    }

    var placedTransform: LoomTransform {
        guard case let .transform(played)? = runs?.pose.plain("transform", over: .transform(LoomTransform3D(affine: affineTransform))) else { return affineTransform }
        return LoomTransform(a: played.m11, b: played.m12, c: played.m21, d: played.m22, tx: played.m41, ty: played.m42)
    }

    var hasFlippedSublayers: Bool { holders.reduce(false) { $0 != $1.isGeometryFlipped } }

    private func mirrored(_ own: CGRect) -> CGRect {
        guard let parent = superlayer ?? masked, parent.hasFlippedSublayers else { return own }
        return CGRect(x: own.minX, y: parent.playedFrame.height - own.maxY, width: own.width, height: own.height)
    }

    var runFrame: CGRect {
        let own = mirrored(playedFrame)
        guard let scrolled = (superlayer ?? masked)?.playedScroll else { return own }
        return own.offsetBy(dx: scrolled.x, dy: scrolled.y)
    }

    private var playedBounds: CGRect? {
        guard case let .rect(played)? = runs?.pose.plain("bounds", over: .rect(CGRect(origin: bounds.origin, size: restingFrame.size))) else { return nil }
        return CGRect(origin: played.origin, size: CGSize(width: max(0, played.size.width), height: max(0, played.size.height)))
    }

    var playedScroll: CGPoint? {
        guard let played = playedBounds, played.origin != bounds.origin else { return nil }
        return CGPoint(x: bounds.minX - played.minX, y: (bounds.minY - played.minY) * (hasFlippedSublayers ? -1 : 1))
    }

    public var shownContent: CGRect? { playedBounds.map { _ in CGRect(origin: playedScroll ?? .zero, size: bounds.size) } }

    private var restingPosition: CGPoint {
        let size = restingFrame.size
        return CGPoint(x: position.x + anchorPoint.x * (size.width - bounds.width), y: position.y + anchorPoint.y * (size.height - bounds.height))
    }

    private var playedFrame: CGRect {
        guard let pose = runs?.pose else { return restingFrame }
        var at = restingPosition
        let size = playedBounds?.size ?? restingFrame.size
        if case let .point(played)? = pose.plain("position", over: .point(at)) { at = played }
        return CGRect(x: at.x - anchorPoint.x * size.width, y: at.y - anchorPoint.y * size.height, width: size.width, height: size.height)
    }
    private var transformScale: CGSize { CGSize(width: hypot(placedTransform.a, placedTransform.b), height: hypot(placedTransform.c, placedTransform.d)) }

    public var shownScale: CGSize {
        let own = transformScale, played = keyframes?.pose.scale ?? CGSize(width: 1, height: 1)
        return CGSize(width: own.width * played.width, height: own.height * played.height)
    }

    func transformedFrame(around anchor: CGPoint) -> CGRect {
        guard !placedTransform.isIdentity else { return runFrame }
        let own = runFrame, scale = transformScale, pivot = CGPoint(x: own.minX + anchor.x * own.width, y: own.minY + anchor.y * own.height)
        let middle = CGPoint(x: (0.5 - anchor.x) * own.width, y: (0.5 - anchor.y) * own.height)
        let center = CGPoint(x: placedTransform.a * middle.x + placedTransform.c * middle.y + placedTransform.tx, y: placedTransform.b * middle.x + placedTransform.d * middle.y + placedTransform.ty)
        let size = CGSize(width: own.width * scale.width, height: own.height * scale.height)
        return CGRect(x: pivot.x + center.x - size.width / 2, y: pivot.y + center.y - size.height / 2, width: size.width, height: size.height)
    }

    public var shownFrame: CGRect {
        let placed = transformedFrame(around: anchorPoint), resting = slid.map { placed.offsetBy(dx: $0.x, dy: $0.y) } ?? placed
        guard let pose = keyframes?.pose else { return resting }
        let size = CGSize(width: resting.width * pose.scale.width, height: resting.height * pose.scale.height)
        return CGRect(x: resting.midX + pose.offset.x - size.width / 2, y: resting.midY + pose.offset.y - size.height / 2, width: size.width, height: size.height)
    }

    public func apply(_ curve: LoomCurve, keyPath: String, from: Any? = nil, to: Any, key: String? = nil, removeOnCompletion: Bool = true, additive: Bool = false, completion: ((Bool) -> Void)? = nil) {
        let name = key ?? keyPath
        guard let end = LoomRunValue(to), let start = from.map(LoomRunValue.init) ?? shownValue(at: keyPath) ?? end else {
            completion?(false)
            return
        }
        stopOwnMotion(forKey: name)
        var run = LoomLayerRun(curve, keyPath, from: start, to: end, at: LoomHostMotion.now())
        (run.additive, run.removes, run.fillsAfter, run.completion) = (additive, removeOnCompletion, !removeOnCompletion, completion)
        LoomLayerRuns.of(self).add(run, forKey: name)
    }

    private func shownValue(at text: String) -> LoomRunValue? {
        let path = LoomLayerKeyPath(text)
        switch path.property {
        case "opacity": return .number(CGFloat(shownOpacity))
        case "cornerRadius": return .number(shownCornerRadius)
        default: break
        }
        guard let model = modelValue(of: path.property) else { return nil }
        let shown = runs?.pose.value(of: path.property, over: model) ?? model
        return path.part == .whole ? shown : shown.plain?.value(of: path.part).map { .plain($0) }
    }

    func modelValue(of property: String) -> LoomRunValue? {
        switch property {
        case "position": return .plain(.point(CGPoint(x: restingPosition.x + (slid?.x ?? 0), y: restingPosition.y + (slid?.y ?? 0))))
        case "bounds": return .plain(.rect(CGRect(origin: bounds.origin, size: restingFrame.size)))
        case "transform": return .plain(.transform(LoomTransform3D(affine: affineTransform)))
        case "backgroundColor": return .plain(.color(backgroundColor ?? .clear))
        case "borderColor": return .plain(.color(borderColor ?? .clear))
        case "borderWidth": return .number(borderWidth)
        default: return nil
        }
    }

    public func animateAlpha(from: CGFloat, to: CGFloat, duration: Double, timingFunction: LoomStageCurve = .easeOut, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        apply(LoomCurve(kind: timingFunction.kind, duration: duration, delay: 0), keyPath: "opacity", from: from, to: to, removeOnCompletion: removeOnCompletion, completion: completion)
    }

    public func stopLoomMotion() { removeKeyframes() }

    public func animateContents() {
        guard isInHierarchy, picture != nil else { return }
        let now = LoomHostMotion.now(), parts = [0.0, 1].map { LoomRunValue.arrival(LoomContentsFade(start: now, progress: $0)) }
        LoomLayerRuns.of(self).add(LoomLayerRun(LoomRunProperty.arrival, values: parts, begin: now, duration: LoomHostedFade.contentsDuration) { (0, 1, $0) }, forKey: "contents")
    }

    public func removeAnimation(forKey key: String) {
        stopOwnMotion(forKey: key)
        runs?.remove(key)
    }

    public func setNeedsDisplay() { changed() }

    open func layoutSublayers() {}
    open func hierarchyDidChange() {}

    enum Spot { case top, index(Int), above(SimpleLayer), below(SimpleLayer) }

    func stand(_ layer: SimpleLayer, at spot: Spot) {}

    public func addSublayer(_ layer: SimpleLayer) { insert(layer, at: .max, .top) }
    public func insertSublayer(_ layer: SimpleLayer, at index: UInt32) { insert(layer, at: Int(index), .index(Int(index))) }

    private func insert(_ layer: SimpleLayer, at index: Int, _ spot: Spot) {
        guard layer !== self, !sequence(first: self, next: \.superlayer).contains(where: { $0 === layer }) else { return }
        layer.removeFromSuperlayer()
        var layers = sublayers ?? []
        layers.insert(layer, at: min(index, layers.count))
        sublayers = layers
        layer.superlayer = self
        stand(layer, at: spot)
        layer.hierarchyChanged()
        changed()
    }

    public func insertSublayer(_ layer: SimpleLayer, above sibling: SimpleLayer?) {
        guard layer !== sibling else { return }
        let others = (sublayers ?? []).filter { $0 !== layer }
        let index = others.firstIndex { $0 === sibling }.map { $0 + 1 } ?? others.count
        insert(layer, at: index, sibling.map(Spot.above) ?? .top)
    }

    public func insertSublayer(_ layer: SimpleLayer, below sibling: SimpleLayer?) {
        guard layer !== sibling else { return }
        let others = (sublayers ?? []).filter { $0 !== layer }
        insert(layer, at: others.firstIndex { $0 === sibling } ?? others.count, sibling.map(Spot.below) ?? .top)
    }

    public func animationKeys() -> [String]? {
        guard let keys = runs?.keys, !keys.isEmpty else { return nil }
        return keys
    }

    public func replaceSublayer(_ old: SimpleLayer, with new: SimpleLayer) {
        guard old !== new, old.superlayer === self, !sequence(first: self, next: \.superlayer).contains(where: { $0 === new }) else { return }
        new.removeFromSuperlayer()
        guard let index = sublayers?.firstIndex(where: { $0 === old }) else { return }
        insert(new, at: index, .above(old))
        old.removeFromSuperlayer()
    }

    public func removeFromSuperlayer() {
        guard let superlayer else { return }
        superlayer.sublayers?.removeAll { $0 === self }
        self.superlayer = nil
        hierarchyChanged()
        superlayer.changed()
    }

    public func convert(_ point: CGPoint, to layer: SimpleLayer?) -> CGPoint {
        let shared = toRoot(point)
        return layer.map { $0.fromRoot(shared.moved(by: gap(to: $0))) } ?? shared
    }

    public func convert(_ point: CGPoint, from layer: SimpleLayer?) -> CGPoint { layer?.convert(point, to: self) ?? fromRoot(point) }

    var origin: CGPoint {
        sequence(first: self, next: \.superlayer).reduce(.zero) { point, layer in
            let placed = layer.mirrored(layer.frame)
            return CGPoint(x: point.x + placed.minX, y: point.y + placed.minY)
        }
    }

    private func turnedOver(_ point: CGPoint) -> CGPoint { hasFlippedSublayers ? CGPoint(x: point.x, y: bounds.height - point.y) : point }

    private func toRoot(_ point: CGPoint) -> CGPoint {
        let own = turnedOver(point), start = origin
        return CGPoint(x: own.x + start.x, y: own.y + start.y)
    }

    private func fromRoot(_ point: CGPoint) -> CGPoint {
        let start = origin
        return turnedOver(CGPoint(x: point.x - start.x, y: point.y - start.y))
    }

    func resizeSublayers(from previous: CGSize) {
        let change = CGSize(width: bounds.width - previous.width, height: bounds.height - previous.height)
        for layer in sublayers ?? [] where !layer.autoresizingMask.isEmpty {
            layer.frame = layer.frame.resized(by: change, mask: layer.autoresizingMask,
                                              horizontal: (.layerMinXMargin, .layerWidthSizable, .layerMaxXMargin),
                                              vertical: (.layerMinYMargin, .layerHeightSizable, .layerMaxYMargin))
        }
    }

    private static let longestChain = 64
    private var holders: some Sequence<SimpleLayer> { sequence(first: self) { $0.superlayer ?? $0.masked }.prefix(Self.longestChain) }

    var ownWindow: LoomViewWindow? { shownIn?.window }
    var movesIn: LoomHostWindow? { holders.first { $0.ownWindow != nil }?.ownWindow }
    var isAttached: Bool { holders.contains(where: \.isInHierarchy) }

    func bump() {
        for layer in holders { layer.flat = nil }
    }

    func changed() {
        bump()
        redraw()
    }

    func redraw() {
        if isInHierarchy { LoomHostMotion.requestFrame(in: movesIn) } else { masked?.redraw() }
    }

    private func playRuns(depth: Int = 0) {
        guard depth < Self.longestChain else { return }
        runs.map(LoomHostMotion.play)
        mask?.playRuns(depth: depth + 1)
        for layer in sublayers ?? [] { layer.playRuns(depth: depth + 1) }
    }

    private func hierarchyChanged() {
        let inside = superlayer?.isInHierarchy ?? (shownIn != nil)
        guard inside != isInHierarchy else { return }
        isInHierarchy = inside
        if inside {
            runs.map(LoomHostMotion.play)
            mask?.playRuns()
        }
        hierarchyDidChange()
        (inside ? didEnterHierarchy : didExitHierarchy)?()
        for layer in sublayers ?? [] { layer.hierarchyChanged() }
    }
}

public final class LoomLayerView: LoomHostView {
    public let hosted: SimpleLayer
    public internal(set) var contentScale = CGSize(width: 1, height: 1)

    public init(_ layer: SimpleLayer) {
        hosted = layer
        super.init(frame: CGRect(origin: .zero, size: layer.bounds.size))
        layer.keeper = self
        isEventLess = true
        masksToBounds = false
    }

    required public convenience init(frame: CGRect) { self.init(SimpleLayer(frame: CGRect(origin: .zero, size: frame.size))) }

    deinit { hosted.shownIn = nil }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncHost()
    }

    func syncHost() { hosted.shownIn = window != nil || (superview as? LoomView)?.isShown == true ? self : nil }
}

public final class LoomLayerHostRootLayer: SimpleLayer {
    public internal(set) weak var host: LoomLayerHost?

    public override func layoutSublayers() { host?.rootLayerDidLayout() }
    public override func hierarchyDidChange() { host?.view.syncHostedLayers() }
}

open class LoomDocumentLayer: SimpleLayer {
    public var host: LoomLayerHost? { didSet { replaceHost(oldValue) } }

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
    public let foreground: SimpleLayer = LoomPlaneLayer.make()
    weak var foregroundSlot: LoomLayerHostSlot?
    weak var contentSlot: LoomLayerHostSlot?
    private var arranging = false

    public init(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], size: CGSize = .zero, images: LoomImageSource? = nil,
                layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil, startsSources: Bool = true, rendersInitially: Bool = true,
                hostTextRegistry: LoomHostText? = nil) {
        view = LoomView(document: document, context: context, initialState: initialState, frame: CGRect(origin: .zero, size: size), images: images, trust: trust,
                        startsSources: false, rendersInitially: false, hostTextRegistry: hostTextRegistry, layoutDirection: .leftToRight)
        view.backgroundToken = "clear"
        view.acceptsFocus = false
        view.passesThroughUnpainted = true
        view.playsHostedLayers = false
        view.hostedLayers = layers
        layer.host = self
        (foreground as? LoomPlaneLayer)?.host = self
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
                            startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil) {
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.libraries = libraries
        self.init(document: document, context: context, initialState: initialState, size: size, images: images, layers: layers, trust: trust, scale: scale,
                  startsSources: startsSources, rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry)
    }

    public var runtime: LoomRustSession { view.runtime }
    public var layoutEngine: LoomHostLayout { view.layoutEngine }
    public var hasPendingUpdate: Bool { view.hasPendingUpdate }

    public var size: CGSize { get { layer.bounds.size } set { layer.bounds.size = newValue } }

    public var sizesToFit = false { didSet { if sizesToFit != oldValue { refresh() } } }
    public var fittingWidth: CGFloat? { didSet { if fittingWidth != oldValue { refresh() } } }

    public var scale: CGFloat { get { layer.contentsScale } set { if newValue > 0 { layer.contentsScale = newValue } } }

    public var theme: LoomTheme { get { view.theme } set { if newValue.identity != view.theme.identity { view.theme = newValue } } }

    public var backgroundToken: String? { didSet { view.backgroundToken = backgroundToken ?? "clear" } }

    public var images: LoomImageSource? { get { view.images } set { view.images = newValue } }

    public var hostedLayers: LoomHostedLayerFactory? { get { view.hostedLayers } set { view.hostedLayers = newValue } }

    public var playsMedia: Bool { get { view.playsHostedLayers } set { view.playsHostedLayers = newValue } }

    public func updateNow() { view.updateNow() }

    public func fittingSize(for proposal: CGSize = CGSize(width: CGFloat.infinity, height: .infinity)) -> CGSize {
        view.updateIfPending()
        return measure(proposal)
    }

    public func element(id: String) -> Element? { view.element(id: id) }
    public func shownShaderFrames(id: String) -> Int { element(id: id).map(view.surface.shownShaderFrames) ?? 0 }
    public func frame(of element: Element) -> CGRect { view.rect(of: element) }
    public func element(at point: CGPoint, where match: (Element) -> Bool = { _ in true }) -> Element? { view.deepestElement(at: point, where: match) }
    public func takesClick(at point: CGPoint) -> Bool { view.hosted.takesClick(at: point) }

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
        let measured = measure()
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

public final class LoomPlaneLayer: SimpleLayer {
    public internal(set) weak var host: LoomLayerHost?
    static func make() -> SimpleLayer {
        let layer = LoomPlaneLayer()
        layer.anchorPoint = .zero
        return layer
    }
}

extension LoomCurve {
    static func place(_ layer: SimpleLayer, in frame: CGRect, curve: LoomCurve?) { layer.frame = frame }
}

open class LoomLayerSlot {
    private final class Place {
        var resized: ((CGSize) -> Void)?, moved: ((Bool) -> Void)?
        var size = CGSize.zero
        weak var window: LoomViewWindow?
        let observations = LoomHostObservations()
    }

    public let view: LoomHostView
    private let place = Place()
    public var onResize: ((CGSize) -> Void)? { get { place.resized } set { place.resized = newValue } }
    public var onMove: ((Bool) -> Void)? { get { place.moved } set { place.moved = newValue } }

    public init(content: LoomHostView? = nil, flipped: Bool = true, interactive: Bool = false) {
        view = content ?? LoomHostView(frame: .zero)
        view.isEventLess = !interactive
        view.layerSlotPlace = place
        place.size = view.frame.size
        place.observations.watch(LoomHostView.frameDidChangeNotification, of: view) { [weak place, weak view] in
            guard let place, let size = view?.frame.size, place.size != size else { return }
            place.size = size
            place.resized?(size)
        }
        place.observations.watch(LoomHostView.didMoveToWindowNotification, of: view) { [weak place, weak view] in
            guard let place, let view else { return }
            let changed = place.window !== view.window
            place.window = view.window
            place.moved?(changed)
        }
    }
}
#endif
