import AppKit
import LoomCore
import LoomNavigation
@_exported import struct LoomNavigation.LoomSwipeTracker

public final class LoomPresentationHost: NSView {
    public var followsElementFrame = false
    private(set) var loadedForeground: CALayer?
    weak var owner: LoomView?
    weak var element: Element?

    var foreground: CALayer {
        if let loadedForeground { return loadedForeground }
        let created = CALayer()
        created.zPosition = 1
        layer?.addSublayer(created)
        loadedForeground = created
        return created
    }

    public override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
    }

    public required init?(coder: NSCoder) { fatalError() }

    public override var isFlipped: Bool { true }
    public override var wantsUpdateLayer: Bool { true }
    public override func updateLayer() {}
    public override func hitTest(_ point: NSPoint) -> NSView? {
        presentedHit(at: convert(point, from: superview)) { $0.resolveNativeHit(super.hitTest(point), point: point, root: self, rootHit: nil)?.appKitView }
    }
    public override func isAccessibilityElement() -> Bool { false }

    func follow(to frame: CGRect, _ curve: LoomCurve) {
        guard let layer else { return self.frame = frame }
        LoomCurve.update(layer, properties: [.position, .bounds], curve: curve) { self.frame = frame }
    }
}

final class LoomHostedPresentation: LoomPresentationRoute {
    weak var originalLayer: CALayer?
    var originalOffset: CGPoint = .zero

    func originalFrame(in root: CALayer) -> CGRect? {
        guard let element, let originalLayer, LoomLayerOrder.reaches(originalLayer, root) else { return nil }
        return originalLayer.convert(LoomPresentationHostPlan.originalFrame(elementFrame: element.frame, offset: originalOffset), to: root)
    }
}

extension LoomFlights {
    static var overlays: [ObjectIdentifier: LoomPresentationHost] = [:]
    static let dropKey = LoomPresentationHostPlan.dropKey

    static func contentView(of window: LoomHostWindow) -> NSView? {
        (window as? NSWindow)?.contentView
    }

    static func unclippedHost(frame: CGRect) -> LoomPresentationHost {
        let host = LoomPresentationHost(frame: frame)
        host.layer?.masksToBounds = false
        return host
    }

    static func overlay(in window: LoomHostWindow) -> LoomPresentationHost? {
        guard let content = contentView(of: window) else { return nil }
        let key = ObjectIdentifier(window)
        if let existing = overlays[key], existing.superview === content {
            if content.subviews.last !== existing { content.addSubview(existing, positioned: .above, relativeTo: nil) }
            return existing
        }
        overlays[key]?.removeFromSuperview()
        let created = unclippedHost(frame: content.bounds)
        created.autoresizingMask = [.width, .height]
        content.addSubview(created, positioned: .above, relativeTo: nil)
        overlays[key] = created
        return created
    }

    static func releaseOverlay(_ window: AnyObject?) {
        guard let window else { return }
        let key = ObjectIdentifier(window)
        guard let overlay = overlays[key] else { return }
        guard LoomPresentationHostPlan.shouldReleaseOverlay(
            usesOverlay: registry.usesOverlay(of: window),
            hasDropAnimation: overlay.layer?.sublayers?.contains(where: { $0.animation(forKey: dropKey) != nil }) == true
        ) else { return }
        overlay.removeFromSuperview()
        overlays[key] = nil
    }

    static func park(_ launch: LoomFlightLaunch, in window: LoomHostWindow) -> CALayer? {
        guard let snapshot = launch.snapshot, let overlay = overlay(in: window), let layer = overlay.layer else { return nil }
        let parked = CALayer()
        parked.contents = snapshot
        parked.contentsGravity = .resize
        parked.cornerRadius = launch.cornerRadius
        parked.masksToBounds = LoomPresentationHostPlan.shouldMaskParked(cornerRadius: launch.cornerRadius)
        LoomLayerTransaction.still {
            parked.frame = overlay.convert(LoomPresentationHostPlan.parkedFrame(snapshotFrame: launch.snapshotFrame, launchFrame: launch.frame), from: nil)
            layer.addSublayer(parked)
        }
        return parked
    }

    static func fadeParked(_ parked: LoomHostLayer, _ drop: LoomFlightDrop, completion: @escaping () -> Void) {
        guard let parked = parked as? CALayer, parked.superlayer != nil else { return parked.removeFromSuperlayer() }
        LoomLayerTransaction.begin()
        CATransaction.setCompletionBlock { [weak parked] in
            parked?.removeFromSuperlayer()
            completion()
        }
        let group = CAAnimationGroup()
        group.animations = dropAnimations(drop)
        group.duration = drop.span
        group.fillMode = .forwards
        group.isRemovedOnCompletion = false
        parked.add(group, forKey: dropKey)
        LoomLayerTransaction.commit()
    }

    static func dropAnimations(_ drop: LoomFlightDrop) -> [CAAnimation] {
        drop.tracks.map { track in
            let animation = track.curve.animation(keyPath: track.keyPath, from: CGFloat(1), to: track.to)
            animation.fillMode = .forwards
            animation.isRemovedOnCompletion = false
            return animation
        }
    }
}

enum LoomFlightStandIns {
    static let fadeKey = LoomPresentationHostPlan.standInFadeKey
    static var queue = LoomFlightStandInQueue<CALayer, ImageLayer>()

    static func watch(_ poster: CALayer, image: ImageLayer, until: CFTimeInterval) {
        queue.add(poster, over: image, until: until)
        check()
    }

    static func check() {
        let pass = queue.check(at: CACurrentMediaTime(), covers: { $0.superlayer === $1 }, isDrawn: { hasVisiblePixels($0.contents) })
        for poster in pass.dropped { poster.removeFromSuperlayer() }
        for poster in pass.fading { fade(poster) }
        guard pass.schedulesNext else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + LoomPresentationHostPlan.standInPollInterval) {
            queue.pollFired()
            check()
        }
    }

    static func fade(_ poster: CALayer) {
        LoomLayerTransaction.begin(animated: false)
        CATransaction.setCompletionBlock { [weak poster] in poster?.removeFromSuperlayer() }
        poster.opacity = 0
        let fade = CABasicAnimation("opacity", from: 1, to: 0, seconds: LoomPresentationHostPlan.standInFadeDuration, curve: .init(name: .easeInEaseOut))
        poster.add(fade, forKey: fadeKey)
        LoomLayerTransaction.commit()
    }

    static func hasVisiblePixels(_ contents: Any?) -> Bool {
        guard let contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID else { return false }
        let image = contents as! CGImage
        switch image.alphaInfo {
        case .none, .noneSkipFirst, .noneSkipLast:
            return true
        default:
            let size = LoomPictureSample.side
            let format = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
            guard let sample = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: size * 4,
                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: format) else { return false }
            sample.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
            return (sample.makeImage()?.dataProvider?.data as Data?).map(LoomPictureSample.isVisible(rgba:)) ?? false
        }
    }
}

extension LoomView {
    public func attachImagePlaceholder(_ layer: CALayer, to element: Element, clip options: LoomImageOptions) -> Bool {
        guard let image = element.renderObject as? ImageLayer, image.owner === element else { return false }
        image.sublayers?.first(where: { $0.name == ImageLayer.placeholderName })?.removeFromSuperlayer()
        if options.hasCorners {
            let mask = CAShapeLayer()
            mask.frame = layer.bounds
            mask.path = LoomCornerRadii(options).path(mask.bounds)
            layer.mask = mask
        }
        layer.name = ImageLayer.placeholderName
        image.addSublayer(layer)
        return true
    }

    func standIn(_ snapshot: LoomPixelImage, inside target: Element, of arrival: LoomFlightArrival, until: CFTimeInterval) {
        let placed = layoutFrame(of: target).origin
        let shown = rect(of: target).origin
        let shift = CGPoint(x: placed.x - shown.x, y: placed.y - shown.y)
        target.forEachDescendant { child in
            guard child.kind == .image, let image = child.renderObject as? ImageLayer, image.owner === child, image.isSourceBacked, image.superlayer != nil,
                  let crop = arrival.crop(rect(of: child).offsetBy(dx: shift.x, dy: shift.y)) else { return }
            let poster = CALayer()
            poster.contents = snapshot
            poster.contentsGravity = .resize
            poster.contentsRect = crop
            poster.frame = image.bounds
            guard attachImagePlaceholder(poster, to: child, clip: image.sourceKey?.options ?? LoomImageOptions()) else { return }
            LoomFlightStandIns.watch(poster, image: image, until: until)
        }
    }

    var presentationRoutes: [ObjectIdentifier: LoomHostedPresentation] {
        get { renderer.presentations }
        set { renderer.presentations = newValue }
    }

    func renders(_ element: Element, in host: LoomPresentationHost) -> Bool { rustDeferredLayout ? rustPage?.presents(host) == true : element.rendered }

    func showPresentationRoutes() {
        renderer.presentationRoutesChanged = true
        LoomLayer.geometryGeneration &+= 1
        updateForReorder(animation: 0, curve: nil)
        rustPage?.showRoutesAgain()
    }

    public func unprojectedFrame(of element: Element) -> CGRect? {
        presentationRoutes[ObjectIdentifier(element)]?.originalFrame(in: renderer.root)
    }
}

public extension LoomLayerSlot {
    convenience init(_ control: LoomNativeControl, flipped: Bool = true) {
        self.init(content: control.view, flipped: flipped, interactive: control.hitPolicy != .none)
    }
}

extension LoomNativeContainerView {
    static func holding(_ control: LoomNativeControl) -> LoomNativeContainerView { LoomLayerSlot(control).slotView }

    func move(to frame: CGRect, curve: LoomCurve?, with control: LoomNativeControl) {
        guard let layer else {
            self.frame = frame
            return
        }
        var targets: [(CALayer, [LoomLayerProperty])] = [(layer, [.position, .bounds, .sublayerTransform])]
        if let inner = control.view.layer { targets.append((inner, [.position, .bounds])) }
        LoomCurve.update(targets, curve: curve) { self.frame = frame }
    }
}

public final class LoomModalView: LoomPresentationSlot, ModalHost {
    var anchorPending: Bool { popover?.source?.rustPage?.awaitingResize == true }
    public struct WindowTarget {
        public let window: NSWindow
        public let parent: NSView?
        public let inset: CGFloat
        public let overlay: LoomModalOverlayPresentation?

        public init(window: NSWindow, parent: NSView?, inset: CGFloat, overlay: LoomModalOverlayPresentation?) {
            self.window = window
            self.parent = parent
            self.inset = inset
            self.overlay = overlay
        }
    }

    final class Container {
        let view = LoomLayerSlot(interactive: true).view
        let clip = LoomLayerSlot(interactive: true).view
        let border: CALayer?

        init(size: NSSize, style: Style, bordered: Bool, scale: CGFloat) {
            border = bordered ? style.border.map { color in
                let layer = CALayer()
                layer.anchorPoint = .zero
                layer.borderWidth = LoomModalViewPlan.borderWidth(scale: scale)
                layer.borderColor = color
                layer.cornerRadius = style.cornerRadius
                if #available(macOS 10.15, *) { layer.cornerCurve = .continuous }
                return layer
            } : nil
            view.frame = NSRect(origin: .zero, size: size)
            view.autoresizesSubviews = false
            view.layerContentsRedrawPolicy = .never
            guard let layer = view.layer else { return }
            layer.cornerRadius = style.cornerRadius
            if #available(macOS 10.15, *) { layer.cornerCurve = .continuous }
            layer.backgroundColor = style.background
            layer.masksToBounds = false
            layer.isOpaque = false
            layer.shouldRasterize = true
            layer.rasterizationScale = scale
            if style.shadow {
                let shadow = NSShadow()
                shadow.shadowBlurRadius = LoomModalViewPlan.shadowBlurRadius
                shadow.shadowColor = NSColor.black.withAlphaComponent(LoomModalViewPlan.shadowAlpha)
                shadow.shadowOffset = .zero
                view.shadow = shadow
            }
            if let border {
                border.frame = view.bounds
                layer.addSublayer(border)
            }
            clip.wantsLayer = true
            clip.layerContentsRedrawPolicy = .never
            clip.layer?.masksToBounds = true
            clip.layer?.cornerRadius = style.cornerRadius
            if #available(macOS 10.15, *) { clip.layer?.cornerCurve = .continuous }
            clip.frame = ModalContainerLayout.clip(in: size, bordered: bordered)
            view.addSubview(clip)
        }
    }

    public static var reduceMotion: () -> Bool = { false }
    public static var resolveWindowTarget: ((NSWindow) -> WindowTarget?)?

    public let content: NSView
    public let style: Style
    public internal(set) var overlayPresentation: LoomModalOverlayPresentation?
    public var onBackgroundClick: (() -> Void)?
    public var onPopoverKey: ((UInt16) -> Bool)?
    public var onEscape: (() -> Bool)?
    public var onAppear: (() -> Void)?
    public var onDisappear: (() -> Void)?
    public var onParentResize: ((NSSize) -> Void)?

    var state: ModalState<ModalViewSurface>
    private(set) lazy var surfaces = ModalSurfaces(view: ModalViewSurface.of(view), effect: effect.map(ModalViewSurface.of), container: .of(containerView), clip: .of(container.clip), content: .of(content))
    let effect: NSVisualEffectView?
    let container: Container

    public var containerView: NSView { container.view }

    private static func scale(_ view: NSView) -> CGFloat {
        view.window?.loomRasterScale ?? NSScreen.main?.backingScaleFactor ?? 2
    }

    init(content: NSView, size: NSSize, parent: NSView, style: Style, traits: ModalTraits) {
        self.content = content
        self.style = style
        state = ModalState(traits: traits, size: size)
        let bounds = parent.bounds.insetBy(dx: style.inset, dy: style.inset)
        container = Container(size: traits.containerSize(for: state.contentSize, in: bounds.size), style: style, bordered: traits.bordered, scale: LoomModalView.scale(parent))
        let effect = traits.visualEffect ? NSVisualEffectView(frame: bounds) : nil
        self.effect = effect
        super.init(frame: bounds)
        finishModalInit(style: style, traits: traits, clip: container.clip)
    }

    deinit {
        removeEventHandlers()
        state.hold.release()
    }

    public override var retainWhilePresented: Bool { true }
    public override var passive: Bool { traits.passive }
    public override var blocksScroll: Bool { traits.blocksScroll }

    public override func resize(from oldSize: CGSize) { parentDidResize(from: oldSize) }

    func configurePlatformModal(style: Style, traits: ModalTraits) {
        route = { [weak self] hit, _ in self?.accepts(.of(hit)) == false ? nil : hit }
        view.layerContentsRedrawPolicy = .never
        cursor = { LoomDocumentModal.host.arrowCursor() }
        press = { [weak self] event in self.map { $0.pressBegan(at: $0.point(of: event)) } }
        release = { [weak self] event in self.map { $0.pressEnded(at: $0.point(of: event)) } }
        exited = { [weak self] _ in self.map { $0.pointerExited(tracked: $0.popover?.exitArea != nil) } }
        layer?.backgroundColor = style.fullScreen ? style.background : style.dim
        layer?.cornerRadius = style.inset
        if let effect {
            effect.material = NSVisualEffectView.Material(rawValue: LoomMaterialTemplates.ultraDarkRaw) ?? .titlebar
            effect.blendingMode = .withinWindow
            effect.state = .active
            effect.wantsLayer = true
            effect.autoresizingMask = [.width, .height]
            frame = effect.bounds
            effect.addSubview(view)
        }
    }

    static func customWindowTarget(_ window: NSWindow) -> (NSWindow, NSView?, CGFloat, LoomModalOverlayPresentation?)? {
        resolveWindowTarget?(window).map { ($0.window, $0.parent, $0.inset, $0.overlay) }
    }

    static func resolveOverlay(for window: NSWindow) -> LoomModalOverlayPresentation? {
        LoomModalOverlayPresentation.resolve(for: window)
    }

    static func overlayWindow(_ overlay: LoomModalOverlayPresentation) -> NSWindow { overlay.window }

    static func dismissAll(in presentation: LoomModalOverlayPresentation) {
        for modal in stack.presented(over: presentation) { modal.dismiss(.after(0)) }
    }

    private func point(of event: NSEvent) -> CGPoint { view.convert(event.locationInWindow, from: nil) }

    public func mouseDown(with event: NSEvent) { pressBegan(at: point(of: event)) }
    public func mouseUp(with event: NSEvent) { pressEnded(at: point(of: event)) }
}

extension LoomModalView {
    static func commit() { LoomLayerTransaction.flush() }

    func changeBorder(to size: CGSize, duration: Double?) {
        guard let layer = container.border else { return }
        if let duration, layer.bounds.size != size { ModalLayer(layer: layer).resize(to: size, duration: duration) }
        LoomLayerTransaction.begin(animated: false)
        layer.bounds = NSRect(origin: .zero, size: size)
        LoomLayerTransaction.commit()
    }

    func growContainer() {
        guard let layer = containerView.layer else { return }
        let growth = ModalGrowth(size: containerView.frame.size, scale: LoomModalView.scale(view)), spring = ModalGrowth.spring
        LoomBlobLayers.animateSpring(on: layer, mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping,
                                     duration: LoomBlobLayers.settlingDuration(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping),
                                     playback: ModalGrowth.duration, from: growth.from, to: growth.to, removeOnCompletion: true)
    }

    func paintDim(visible: Bool, handover: ModalDimHandover?, duration: Double) {
        guard let color = style.dim, let layer else { return }
        layer.backgroundColor = visible ? color : CGColor(gray: 0, alpha: 0)
        guard let handover else { return }
        let animation = CAKeyframeAnimation("backgroundColor", values: handover.alphas.map { alpha -> CGColor in color.copy(alpha: alpha) ?? color }, times: handover.times.map { NSNumber(value: $0) }, seconds: duration, curve: .init(name: .easeOut))
        layer.add(animation, forKey: "backgroundColor")
    }

    func clearDim(duration: Double) {
        guard let layer else { return }
        let from = layer.backgroundColor
        layer.backgroundColor = CGColor(gray: 0, alpha: 0)
        let dim = CABasicAnimation("backgroundColor", from: from, to: CGColor(gray: 0, alpha: 0), seconds: duration, curve: .init(name: .easeOut))
        dim.isRemovedOnCompletion = false
        dim.fillMode = .forwards
        layer.add(dim, forKey: "modalMorph.dim")
    }

    func morph(_ flight: ModalMorphFlight<ModalViewSurface>, completion: @escaping () -> Void) -> LoomDocumentModalMorphing? {
        LoomModalMorph.start(.init(flight, in: view, content: container.clip, border: (container.border?.borderWidth ?? 0, container.border?.borderColor), style: style, modal: containerView.frame,
                                   restore: { [weak self] _ in self?.reattachClip() }, completion: completion), realView: containerView)
    }

    static func controlShape(_ view: NSView) -> (radius: CGFloat, corners: CACornerMask) {
        let smallestSide = min(view.bounds.width, view.bounds.height) * 0.7
        return LoomModalMorphGeometry.controlShape(
            root: view,
            allCorners: LoomModalMorph.allCorners,
            boundsSize: { $0.bounds.size },
            overrideRadius: { _ in nil },
            providedShape: { ($0 as? LoomMorphCornerProviding).map { ($0.morphCornerRadius, $0.morphCorners) } },
            layerCornerRadius: { node in
                guard let layer = node.layer else { return 0 }
                return LoomModalMorphGeometry.largestCornerRadius(in: layer, smallestSide: smallestSide, cornerRadius: { $0.cornerRadius },
                                                                  boundsSize: { $0.bounds.size }, sublayers: { $0.sublayers ?? [] })
            },
            children: { $0.subviews }
        )
    }

    static func prepare(_ views: [NSView], attach: () -> Void) -> () -> Void {
        let layers = views.compactMap(\.layer).filter { $0.superlayer == nil }
        let opacities = layers.map(\.opacity)
        layers.forEach { $0.opacity = 0 }
        attach()
        if !layers.isEmpty { LoomLayerTransaction.flush() }
        return {
            for (layer, opacity) in zip(layers, opacities) { layer.opacity = opacity }
        }
    }

    fileprivate static func add(_ layer: CALayer?, _ track: ModalLayerTrack, duration: CFTimeInterval, spring: Bool = false, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        guard let layer else { return }
        let animation = ModalLayerAnimation.curve(duration: duration, springs: spring).animation(keyPath: track.keyPath, from: track.from.layerValue, to: track.to.layerValue)
        animation.isRemovedOnCompletion = removeOnCompletion
        animation.fillMode = .forwards
        if let completion { animation.delegate = LoomAnimationCompletion(completion) }
        layer.add(animation, forKey: track.keyPath)
    }
}

private struct ModalLayer: ModalMotionLayer {
    let layer: CALayer

    var bounds: CGRect { layer.bounds }
    var presentedOrigin: CGPoint? { layer.presentation()?.frame.origin }
    var presentedSize: CGSize? { layer.presentation()?.bounds.size }
    func isAnimating(_ key: ModalMotionKey) -> Bool { layer.animation(forKey: key.rawValue) != nil }
    func stop(_ key: ModalMotionKey) { layer.removeAnimation(forKey: key.rawValue) }

    func animate(_ track: ModalMotionTrack, duration: Double) {
        LoomModalView.add(layer, track.layerTrack, duration: duration)
    }
}

private extension ModalTrackValue {
    var layerValue: Any {
        switch self {
        case let .number(value): return value
        case let .point(value): return NSValue(point: value)
        case let .rect(value): return NSValue(rect: value)
        }
    }
}

final class ModalViewSurface: ModalSurface {
    private static var key: UInt8 = 0
    private(set) weak var view: NSView?

    private init(_ view: NSView) { self.view = view }

    static func of(_ view: NSView) -> ModalViewSurface {
        if let known = objc_getAssociatedObject(view, &key) as? ModalViewSurface { return known }
        let surface = ModalViewSurface(view)
        objc_setAssociatedObject(view, &key, surface, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return surface
    }

    static func footer(_ view: NSView) -> ModalViewSurface { of(view) }

    var bounds: CGRect { view?.bounds ?? .zero }
    var displayedBounds: CGRect { view.map(LoomModalMorph.displayedBounds) ?? .zero }
    var outline: (radius: CGFloat, corners: CACornerMask) { view.map(LoomModalView.controlShape) ?? (0, LoomModalMorph.allCorners) }
    var hostsVisualEffect: Bool { view is NSVisualEffectView || children.contains(where: \.hostsVisualEffect) }

    var frame: CGRect {
        get { view?.frame ?? .zero }
        set { view?.frame = newValue }
    }

    var heldOpacity: Float? {
        get { view?.layer?.opacity }
        set { if let newValue { view?.layer?.opacity = newValue } }
    }

    func setFrameOrigin(_ origin: CGPoint) { view?.setFrameOrigin(origin) }
    func setFrameSize(_ size: CGSize) { view?.setFrameSize(size) }
    func removeFromSuperview() { view?.removeFromSuperview() }

    func play(_ animation: ModalLayerAnimation, holds: Bool, completion: (() -> Void)?) {
        LoomModalView.add(view?.layer, animation.change.track, duration: animation.duration, spring: animation.springs, removeOnCompletion: !holds, completion: completion.map { done in { _ in done() } })
    }

    func change(to frame: CGRect, duration: Double?) {
        guard let view else { return }
        if let layer = view.layer { ModalLayer(layer: layer).move(from: view.frame, to: frame, duration: duration) }
        view.frame = frame
    }
}

extension NSWindow {
    var isComposingText: Bool { (firstResponder as? NSTextInputClient)?.hasMarkedText() == true }
}

extension LoomModalMorph {
    static func systemBeep() { NSSound.beep() }

    static func start(_ request: LoomDocumentModal.MorphRequest, realView: NSView? = nil) -> LoomModalMorph? {
        LoomModalTransition.run(host: request.host, realView: realView, liveContent: request.liveContent, restoreLiveContent: { $0.appKitView.map(request.restore) },
                                controlImage: request.image, backgroundColor: request.background, borderWidth: request.borderWidth, borderColor: request.borderColor,
                                cornerRadius: request.cornerRadius, controlCornerRadius: request.controlCornerRadius, controlCorners: request.controlCorners,
                                control: request.control, modal: request.modal, opening: request.opening, liveControl: request.liveControl.map { (layer: $0.layer, host: $0.host) },
                                startingFrame: request.startingFrame, settings: settings, completion: request.completion).map(LoomModalMorph.init)
    }
}

public final class LoomModalOverlayPresentation: ModalOverlayHost {
    final class OverlayWindow: NSWindow {
        override var canBecomeKey: Bool { true }
        override var canBecomeMain: Bool { false }
    }

    private static let overlays = ModalOverlayRegistry<LoomModalOverlayPresentation>()

    public static var presentationParent: (NSWindow) -> NSWindow? = { _ in nil }

    public let window: NSWindow
    public private(set) weak var sourceWindow: NSWindow?
    public private(set) weak var mainWindow: NSWindow?
    let hostedPresentation: AnyObject?
    private var lifecycle: ModalOverlayLifecycle<NSObjectProtocol>?

    public static func resolve(for requested: NSWindow) -> LoomModalOverlayPresentation? {
        overlays.resolve(
            for: requested,
            keyWindow: { NSApp.keyWindow },
            parent: { presentationParent($0) },
            isVisible: { $0.isVisible },
            create: LoomModalOverlayPresentation.init(main:source:)
        )
    }

    public static func adopt(
        window: NSWindow,
        main: NSWindow?,
        source: NSWindow?,
        retaining host: AnyObject,
        observeClosing: (@escaping () -> Void) -> (() -> Void)
    ) -> LoomModalOverlayPresentation {
        overlays.adopt(window: window, host: host) {
            let presentation = LoomModalOverlayPresentation(window: window, main: main, source: source, host: host)
            let removeObserver = observeClosing { [weak presentation] in
                guard let presentation else { return }
                LoomModalView.dismissAll(in: presentation)
            }
            presentation.lifecycle = .hosted(removeCloseObserver: removeObserver)
            return presentation
        }
    }

    private init(window: NSWindow, main: NSWindow?, source: NSWindow?, host: AnyObject) {
        self.window = window
        mainWindow = main
        sourceWindow = source
        hostedPresentation = host
    }

    private init(main: NSWindow, source: NSWindow) {
        mainWindow = main
        sourceWindow = source
        hostedPresentation = nil
        let window = OverlayWindow(contentRect: .zero, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = false
        window.isReleasedWhenClosed = false
        window.isMovableByWindowBackground = false
        window.level = source.level
        window.collectionBehavior = [.fullScreenAuxiliary]
        window.appearance = main.appearance
        window.colorSpace = main.colorSpace
        window.contentView?.wantsLayer = true
        self.window = window
        lifecycle = .startOwned(
            main: main,
            source: source,
            updateFrame: { [weak self] in
                self?.updateFrame()
            },
            attach: { source.addChildWindow(window, ordered: .above) },
            dismiss: { [weak self] in
                guard let self else { return }
                LoomModalView.dismissAll(in: self)
            },
            observe: { event, target, action in
                let name: Notification.Name
                switch event {
                case .resize: name = NSWindow.didResizeNotification
                case .move: name = NSWindow.didMoveNotification
                case .close: name = NSWindow.willCloseNotification
                }
                return NotificationCenter.default.addObserver(forName: name, object: target, queue: .main) { _ in action() }
            }
        )
    }

    deinit {
        lifecycle?.finish(
            isKey: { window.isKeyWindow },
            detach: { window.parent?.removeChildWindow(window) },
            hide: { window.orderOut(nil) },
            removeObserver: NotificationCenter.default.removeObserver,
            source: { sourceWindow },
            isVisible: { $0.isVisible },
            makeKey: { $0.makeKey() }
        )
    }

    public func contains(_ window: NSWindow) -> Bool {
        self.window === window || mainWindow === window || sourceWindow === window
    }

    private func updateFrame() {
        guard let mainWindow, let view = mainWindow.contentView else { return }
        window.setFrame(mainWindow.convertToScreen(view.convert(view.bounds, to: nil)), display: true)
    }
}

extension LoomHostWindow {
    public var canStayOnTop: Bool { true }
    var isComposing: Bool { (self as? NSWindow)?.isComposingText == true }
}

extension LoomDocumentModalView {
    func layerRect(_ rect: CGRect) -> CGRect { view.convertToLayer(rect) }

    var outline: CGFloat {
        get { layer?.cornerRadius ?? 0 }
        set { layer?.cornerRadius = newValue }
    }

    static func of(_ view: NSView) -> LoomDocumentModalView? { (view as? LoomNativeContainerView)?.surface as? LoomDocumentModalView }
}

extension LoomModalMorph: LoomDocumentModalMorphing {}

public typealias LoomPlatformLayer = CALayer
public typealias LoomPlatformCorners = CACornerMask

extension LoomDocumentModal {
    static let platform = PlatformHost(morph: { LoomModalMorph.start($0) }, hold: { hideSource(ModalViewSurface.of($0)) },
                                       arrowCursor: { NSCursor.arrow.set() }, prepare: LoomModalView.prepare,
                                       controlShape: { LoomModalView.controlShape($0) })
}

public typealias LoomDocumentModalBase = LoomPresentationSlot

extension LoomDocumentModalView {
    static func makeContentView() -> NSView {
        let view = LoomLayerSlot(interactive: true).view
        view.autoresizesSubviews = false
        view.setAccessibilityElement(false)
        view.layerContentsRedrawPolicy = .never
        return view
    }

    func configureChrome() {
        route = { [weak self] hit, _ in
            guard let self else { return hit }
            return passesThrough(hit: hit) ? nil : hit
        }
        view.layerContentsRedrawPolicy = .never
        cursor = { LoomDocumentModal.host.arrowCursor() }
    }

    func attachContainerHost() { loomView.addSubview(containerHost) }
    func prepareContentRefresh() {}

    public static func joinRunLoopCommit() {
        CATransaction.setValue(true, forKey: LoomDocumentModalViewPlan.chromeTransactionKey)
    }
}

extension NSWindow {
    static var closeNotification: Notification.Name { NSWindow.willCloseNotification }
    func rect(fromScreen rect: CGRect) -> CGRect { convertFromScreen(rect) }
    func rect(toScreen rect: CGRect) -> CGRect { convertToScreen(rect) }
}
