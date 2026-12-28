#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public typealias LoomHostedLayerPlatform = AnyObject
public typealias LoomLayerProviderPlatform = LoomNativeContentProvider

public protocol LoomNativeContentProvider: AnyObject {
    var nativeContent: LoomHostLayer { get }
    func attached(to host: LoomHost?)
}

public extension LoomNativeContentProvider {
    var layer: SimpleLayer { nativeContent as? SimpleLayer ?? SimpleLayer() }
    func attached(to host: LoomHost?) {}
}

public extension LoomLayerProvider {
    var layer: SimpleLayer { nativeContent as? SimpleLayer ?? SimpleLayer() }
    func mount(in host: LoomHost?) { attached(to: host) }
}

public protocol LoomAttachedContent: AnyObject {
    var attachedHost: LoomHost? { get }
}

public extension LoomAttachedContent {
    var host: LoomPlatformView? { attachedHost?.hostView }
}

public extension LoomHostLayer {
    var appKitLayer: SimpleLayer? { self as? SimpleLayer }
}

public extension Element {
    var appKitLayer: SimpleLayer? { renderObject as? SimpleLayer }
}

final class LoomMountedLayer {
    let element: Element
    private var source: String
    var size: CGSize?
    var posed = LoomPosedLayer()
    let hosted: LoomHostedLayer
    let motion: LoomHostedMotionLayer?
    let view: LoomLayerView
    private var shown = false
    private var playable: Bool?
    private var stopped = false
    var visibleSince = 0.0
    private var ownsSlot: Bool { view.hosted.hostedMount === self }
    var layer: SimpleLayer? { hosted.mountLayer as? SimpleLayer }
    var isCurrent: Bool { !stopped && ownsSlot && !reattached }
    var isPlayable: Bool { playable == true }

    init?(_ element: Element, _ hosted: LoomHostedLayer) {
        guard let layer = hosted.mountLayer as? SimpleLayer else { return nil }
        let previous = layer.superlayer?.hostedMount
        (self.element, source, self.hosted) = (element, element.style.image, hosted)
        motion = hosted as? LoomHostedMotionLayer
        view = previous?.view ?? LoomLayerView(SimpleLayer())
        view.hosted.hostedMount = self
        if layer.superlayer !== view.hosted { view.hosted.addSublayer(layer) }
        if let previous {
            if previous.hosted === hosted { (shown, playable) = (previous.shown, previous.playable) }
            else { previous.stop() }
        }
    }

    func reuse(for element: Element) -> Bool {
        guard self.element === element, isCurrent else { return false }
        let next = element.style.image
        if source == next { return true }
        guard LoomHostedLayersPlan.sourceChange(from: source, to: next, isPlayback: hosted is LoomHostedPlaybackLayer) != .replaces else { return false }
        source = next
        return true
    }

    func setShown(_ value: Bool) {
        guard shown != value, let motion else { return }
        shown = value
        motion.setShown(value)
    }

    func setPlayable(_ value: Bool) {
        guard LoomHostedLayersPlan.shouldNotifyPlayable(current: playable, next: value, retriggersWhenPlaying: hosted.playbackVisibleAncestorID != nil) else { return }
        playable = value
        hosted.setPlayable(value)
    }

    private var reattached: Bool {
        guard let mount = layer?.superlayer?.hostedMount else { return false }
        return mount !== self && mount.hosted === hosted
    }

    private func stop() {
        stopped = true
        if !reattached { setShown(false) }
        guard !reattached else { return }
        setPlayable(false)
        if !reattached { hosted.mount(in: nil) }
    }

    func unmount() {
        guard !stopped, ownsSlot else { return }
        stop()
        guard ownsSlot else { return }
        (view.superview as? LoomView ?? (view.superview as? LoomPresentationHost)?.owner)?.resetOpacity(of: view)
        view.removeFromSuperview()
        view.syncHost()
        guard ownsSlot else { return }
        view.hosted.hostedMount = nil
        for layer in view.hosted.sublayers ?? [] { layer.removeFromSuperlayer() }
    }
}

@_spi(LoomDesktop) public final class LoomMountedEmoji {
    fileprivate private(set) weak var element: Element?
    fileprivate let plane = LoomPlaneLayer.make()
    fileprivate let emoji = LoomInlineEmoji()
    fileprivate var turn = 0
    public var drawn: [Int: AnyObject] = [:]

    public var pictures: [(image: LoomPixelImage?, frame: CGRect)?] { emoji.layers.map { $0.isKnown ? $0.layer.inlinePicture : nil } }

    fileprivate init(_ element: Element, in view: LoomView) {
        self.element = element
        plane.keeper = view
        plane.shownIn = view.isShown ? view : nil
    }

    deinit { emoji.removeAll() }
}

private extension SimpleLayer {
    var inlinePicture: (image: LoomPixelImage?, frame: CGRect) {
        guard !isHidden, shownOpacity > 0 else { return (nil, frame) }
        let isPlain = shownOpacity == 1 && sublayers?.isEmpty != false && mask == nil && !needsFlattening && !masksToBounds && paintedFill == nil && borderWidth == 0
            && shownCornerRadius == 0 && contentsTint == nil && placedTransform.isIdentity
        if isPlain { return (paintedPicture?.image, paintedPicture?.frame.offsetBy(dx: shownFrame.minX, dy: shownFrame.minY) ?? frame) }
        let whole = flattened(scale: contentsScale, visible: frame)
        return (whole?.image, whole?.frame ?? frame)
    }
}

@_spi(LoomDesktop) extension LoomView {
    public func mountEmoji(_ items: [(rect: CGRect, id: String, spoiler: Bool)], of element: Element, at origin: CGPoint, tint: LoomColor?) -> LoomMountedEmoji {
        let id = ObjectIdentifier(element), known = mountedEmoji[id].flatMap { $0.element === element ? $0 : nil }
        let mounted = known ?? LoomMountedEmoji(element, in: self)
        mountedEmoji[id] = mounted
        mounted.turn = emojiTurn
        mounted.plane.contentsScale = themeScale
        mounted.plane.frame = rect(of: element)
        let pictures = theme.images.map { images in { LoomImageNames.isWatched($0) ? nil : images($0) } }
        if mounted.emoji.update(items, at: origin, in: mounted.plane, revealed: false, tint: tint ?? theme.color(element.effectiveForeground, default: "text"),
                                images: images, themed: pictures, host: self) { syncPlayback(of: mounted) }
        return mounted
    }

    public func keepEmoji(_ mounted: LoomMountedEmoji) { mounted.turn = emojiTurn }

    public func didDrawEmoji() {
        guard !mountedEmoji.isEmpty else { return }
        emojiTurn += 1
        for (id, mounted) in mountedEmoji where mounted.element == nil || emojiTurn - mounted.turn > Self.keptEmojiTurns { mountedEmoji[id] = nil }
        syncEmojiPlayback()
    }
}

extension LoomView {
    @_spi(LoomDesktop) public var hostedLayersInPlace: [(element: Element, view: LoomLayerView, visible: CGRect)] {
        mountedLayers.lazy.filter { $0.isCurrent && $0.view.superview === self }.map { ($0.element, $0.view, $0.posed.visible(in: self.bounds)) }
    }

    private static let keptEmojiTurns = 120

    private func syncEmojiPlayback() { mountedEmoji.values.forEach { syncPlayback(of: $0) } }

    private func syncPlayback(of mounted: LoomMountedEmoji) {
        guard mounted.emoji.hasMedia, let element = mounted.element else { return }
        let origin = rect(of: element).origin
        mounted.emoji.updatePlayback(visible: mounted.turn >= emojiTurn - 1 ? viewport(playing: element) : nil) { $0.offsetBy(dx: origin.x, dy: origin.y) }
    }

    private func viewport(playing element: Element) -> CGRect? {
        guard playsHostedLayers, playbackActive else { return nil }
        if documentLayer != nil { return bounds }
        let viewport = visibleRect
        guard showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible), !viewport.isEmpty, window?.isForeground == true, !LoomDocumentModal.covers(self), LoomHostedPlayback.shows(element, in: viewport, rect: { rect(of: $0) }) else { return nil }
        return viewport
    }

    func unmountHostedLayers() {
        let previous = mountedLayers
        mountedLayers = []
        for mounted in previous { mounted.unmount() }
    }

    func mountHostedLayers(_ elements: [Element], factory: LoomHostedLayerFactory) {
        var kept = 0
        while kept < elements.count, kept < mountedLayers.count, mountedLayers[kept].reuse(for: elements[kept]) { kept += 1 }
        if kept != elements.count || kept != mountedLayers.count {
            replaceLayers(after: kept, with: elements.dropFirst(kept), factory: factory)
        }
        let theme = documentTheme
        for mounted in mountedLayers where mounted.isCurrent { place(mounted, theme: theme) }
    }

    private func replaceLayers(after kept: Int, with elements: ArraySlice<Element>, factory: LoomHostedLayerFactory) {
        let previous = mountedLayers.dropFirst(kept)
        var displaced: [ObjectIdentifier: LoomMountedLayer] = [:]
        if !elements.isEmpty {
            displaced.reserveCapacity(previous.count)
            for mounted in previous where mounted.isCurrent { displaced[ObjectIdentifier(mounted.element)] = mounted }
        }
        var shown: [LoomMountedLayer] = []
        shown.reserveCapacity(kept + elements.count)
        shown.append(contentsOf: mountedLayers.prefix(kept))
        for element in elements {
            let id = ObjectIdentifier(element)
            if let known = displaced[id], known.reuse(for: element) {
                displaced[id] = nil
                shown.append(known)
                continue
            }
            guard let hosted = factory(element), let mounted = LoomMountedLayer(element, hosted), mounted.isCurrent else { continue }
            addSubview(mounted.view)
            hosted.mount(in: self)
            mounted.view.syncHost()
            if mounted.isCurrent, let player = hosted as? LoomHostedPlaybackLayer {
                player.onPlaybackEvent = { [weak self, weak mounted] event in
                    guard let self, let mounted, mounted.isCurrent else { return }
                    LoomHostedLayersPlan.dispatchPlaybackEvent(event, on: mounted.element, in: self.runtime)
                }
            }
            shown.append(mounted)
        }
        mountedLayers = shown
        if elements.isEmpty {
            for mounted in previous { mounted.unmount() }
        } else {
            for mounted in previous where !mounted.isCurrent || displaced[ObjectIdentifier(mounted.element)] === mounted { mounted.unmount() }
        }
    }

    @_spi(LoomDesktop) public var isShown: Bool { window != nil || documentLayer?.isInHierarchy == true }

    func syncHostedLayers() {
        for mounted in mountedLayers where mounted.isCurrent { mounted.view.syncHost() }
        for mounted in mountedEmoji.values { mounted.plane.shownIn = isShown ? self : nil }
        refreshInlinePlayback()
    }

    func refreshInlinePlayback() {
        syncEmojiPlayback()
        let viewport = visibleRect
        var starts = hostedPace.starts(in: viewport, at: LoomHostMotion.now())
        let isCovered = LoomDocumentModal.covers(self)
        var waits = syncNativePlayback(in: viewport, isCovered: isCovered, &starts)
        for mounted in mountedLayers where mounted.isCurrent {
            mounted.setShown(documentLayer != nil ? playsHostedLayers : isShown)
            if mounted.isCurrent, mounted.hosted.playsMedia {
                let plays = canPlay(mounted, in: viewport, isCovered: isCovered, dwell: starts.dwell), admitted = plays && admits(mounted, &starts, in: viewport)
                if !plays { mounted.visibleSince = 0 }
                mounted.setPlayable(admitted)
                if plays, !admitted { waits = true }
            }
        }
        if waits { retryHostedStarts() }
    }

    func rescaleHostedLayers() {
        let scale = themeScale
        for mounted in mountedLayers where mounted.isCurrent && mounted.view.hosted.contentsScale != scale { place(mounted, theme: documentTheme) }
    }

    func drawingHostedLayers(over document: LoomPixelImage, scale: CGFloat, part: CGPoint?) -> LoomPixelImage {
        let origin = part ?? .zero, visible = CGRect(x: origin.x / scale, y: origin.y / scale, width: CGFloat(document.width) / scale, height: CGFloat(document.height) / scale)
        let layers = contextPaintLayers(visible: bounds).map { (layer: $0, frame: CGRect.zero, scale: CGSize(width: 1, height: 1), opacity: Float(1)) } + paintedSubviews.compactMap { view -> (layer: SimpleLayer, frame: CGRect, scale: CGSize, opacity: Float)? in
            guard !view.isHidden, view.alphaValue > 0 else { return nil }
            if let view = view as? LoomLayerView { return view.hosted.hostedMount?.isCurrent != false ? (view.hosted, view.frame, view.contentScale, Float(view.alphaValue)) : nil }
            guard part != nil, !(view is LoomInteractionView), view.frame.intersects(visible), let image = view.picture(in: view.bounds, scale: scale) else { return nil }
            let layer = SimpleLayer(frame: CGRect(origin: .zero, size: view.bounds.size))
            layer.contents = image
            return (layer, view.frame, CGSize(width: 1, height: 1), Float(view.alphaValue))
        }
        return layers.isEmpty ? document : LoomLayerRaster.composed(layers, over: document, scale: scale, origin: origin) ?? document
    }

    private func canPlay(_ mounted: LoomMountedLayer, in viewport: CGRect, isCovered: Bool, dwell: Double) -> Bool {
        guard playsHostedLayers, playbackActive, !isCovered || mounted.hosted.playsInBackgroundWindow else { return false }
        if documentLayer != nil { return true }
        let element = mounted.element, ancestor = mounted.hosted.playbackVisibleAncestorID, plays = mounted.hosted.playsInBackgroundWindow || window?.isForeground == true
        guard !mounted.view.isHidden, !mounted.view.hosted.isHidden, mounted.layer?.isHidden == false else { return false }
        if showsPresented(mounted.view) { return plays || ancestor != nil }
        guard showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible), !viewport.isEmpty, mounted.view.superview === self else { return false }
        if let id = ancestor {
            guard let anchor = LoomHostedPlayback.visibleAncestor(of: element, id: id) else { return false }
            return LoomHostedPlayback.shows(anchor, in: viewport) { rect(of: $0) }
        }
        guard plays else { return false }
        let area = LoomHostedPlayback.area(viewport, playing: mounted.isPlayable && dwell == 0)
        return LoomHostedPlayback.shows(element, in: area) { $0 === element ? mounted.view.frame : rect(of: $0) }
    }

    func moveHostedLayers() {
        for mounted in mountedLayers where mounted.isCurrent {
            let posed = posedLayer(of: mounted.element)
            if mounted.size == posed.size { move(mounted, to: posed) } else { place(mounted, theme: documentTheme) }
        }
    }

    private func move(_ mounted: LoomMountedLayer, to posed: LoomPosedLayer) {
        let frame = posed.frame
        mounted.posed = posed
        mounted.view.contentScale = posed.scale
        if mounted.view.frame != frame { mounted.view.frame = frame }
        (mounted.view.viewport, mounted.view.roundedClips) = hostedClips(of: mounted.element, at: frame, roundsItself: false, inStrips: true)
    }

    private func place(_ mounted: LoomMountedLayer, theme: LoomTheme) {
        guard let layer = mounted.layer else { return }
        let element = mounted.element, posed = posedLayer(of: element), size = posed.size
        if house(mounted.view, of: element) { mounted.view.syncHost() }
        move(mounted, to: posed)
        followOpacity(mounted.view, of: element)
        let bounds = CGRect(origin: .zero, size: size), scale = themeScale, previous = mounted.size
        mounted.size = size
        mounted.view.hosted.frame = bounds
        (mounted.view.hosted.contentsScale, layer.contentsScale) = (scale, scale)
        LoomHostedLayersPlan.syncLayer(mounted.hosted, element: element, bounds: bounds, previousSize: previous, scale: scale, space: LoomRasterSpace.sRGB, theme: theme)
    }
}

public extension LoomView {
    var pacesHostedStartsWhileScrolling: Bool {
        get { hostedPace.isOn }
        set {
            guard newValue != pacesHostedStartsWhileScrolling else { return }
            hostedPace.isOn = newValue
            hostedPace.follower.map(removeScrollObserver)
            hostedPace.follower = newValue ? addScrollObserver { [weak self] in self?.hostedPace.note($0.scrollOffset, at: LoomHostMotion.now()) } : nil
            refreshInlinePlayback()
        }
    }

    internal func admits(_ mounted: LoomMountedLayer, _ starts: inout LoomHostedStarts, in visible: CGRect) -> Bool {
        if mounted.isPlayable { return true }
        return admits(mounted.view.frame, since: &mounted.visibleSince, &starts, in: visible)
    }

    internal func admits(_ frame: CGRect, since: inout Double, _ starts: inout LoomHostedStarts, in visible: CGRect) -> Bool {
        if starts.dwell == 0 { return true }
        return starts.admits(since: &since, leaves: LoomHostedStarts.leaves(frame, visible: visible, velocity: hostedPace.velocity))
    }

    internal func retryHostedStarts() {
        guard !hostedPace.retries else { return }
        hostedPace.retries = true
        DispatchQueue.main.asyncAfter(deadline: .now() + LoomHostedPace.dwell + 0.02) { [weak self] in
            guard let self else { return }
            self.hostedPace.retries = false
            self.refreshInlinePlayback()
        }
    }
}
#endif
