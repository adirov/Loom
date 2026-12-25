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
        guard let element, let originalLayer, Renderer.reaches(originalLayer, root) else { return nil }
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
        CATransaction.begin()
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
        CATransaction.commit()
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
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        CATransaction.setCompletionBlock { [weak poster] in poster?.removeFromSuperlayer() }
        poster.opacity = 0
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        fade.duration = LoomPresentationHostPlan.standInFadeDuration
        fade.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        poster.add(fade, forKey: fadeKey)
        CATransaction.commit()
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

    func renders(_ element: Element, in host: LoomPresentationHost) -> Bool { element.rendered }

    func showPresentationRoutes() {
        renderer.presentationRoutesChanged = true
        LoomLayer.geometryGeneration &+= 1
        updateForReorder(animation: 0, curve: nil)
    }

    public func unprojectedFrame(of element: Element) -> CGRect? {
        presentationRoutes[ObjectIdentifier(element)]?.originalFrame(in: renderer.root)
    }
}

public final class LoomPreviewWindow {
    private static var open: [NSWindow] = []

    @discardableResult
    public static func present(_ bytes: Data, fileName: String, dark: Bool, onEmit: ((String, [Value]) -> Void)? = nil) -> NSWindow {
        present(bytes, fileName: fileName, context: LoomUIContext(theme: dark ? .dark : .light, localize: { $0 }), prelude: nil, onEmit: onEmit)
    }

    @discardableResult
    public static func present(_ bytes: Data, fileName: String, context: LoomUIContext, prelude: String?, onEmit: ((String, [Value]) -> Void)? = nil) -> NSWindow {
        let content: NSView
        let title: String
        do {
            let doc = try LoomFile.load(bytes, fileName: fileName, prelude: prelude)
            let view = LoomView(document: doc, theme: context.theme, frame: NSRect(x: 0, y: 0, width: 440, height: 720))
            view.onEmit = { name, args in onEmit?(name, args) }
            view.onUpdate = { [weak view] _ in
                guard let view = view, let limit = view.runtime.exceeded else { return }
                view.onUpdate = nil
                DispatchQueue.main.async { [weak view] in
                    guard let window = view?.window else { return }
                    let label = NSTextField(wrappingLabelWithString: "\(fileName)\n\n\(limit)")
                    label.frame = view?.frame ?? .zero
                    label.autoresizingMask = [.width, .height]
                    window.contentView = label
                }
            }
            content = view
            title = doc.title.isEmpty ? fileName : doc.title
        } catch {
            let label = NSTextField(wrappingLabelWithString: "\(fileName)\n\n\(error)")
            label.frame = NSRect(x: 0, y: 0, width: 440, height: 200)
            content = label
            title = fileName
        }
        let window = NSWindow(contentRect: content.frame, styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.title = "Loom · \(title)"
        window.isReleasedWhenClosed = false
        content.autoresizingMask = [.width, .height]
        window.contentView = content
        window.center()
        window.makeKeyAndOrderFront(nil)
        if let v = content as? LoomView { window.makeFirstResponder(v) }
        open.removeAll { !$0.isVisible }
        open.append(window)
        return window
    }
}

public extension LoomLayerSlot {
    convenience init(_ control: LoomNativeControl, flipped: Bool = true) {
        self.init(content: control.view, flipped: flipped, interactive: control.hitPolicy != .none)
    }
}

public class LoomNativeContainer: LoomNativeMotionControl {
    public let control: LoomNativeControl
    private let slot: LoomLayerSlot
    private var container: LoomNativeContainerView { slot.slotView }

    public static func wrapping(_ control: LoomNativeControl) -> LoomNativeContainer {
        control is LoomNativePlaybackControl ? LoomNativePlaybackContainer(control) : LoomNativeContainer(control)
    }

    fileprivate init(_ control: LoomNativeControl) {
        self.control = control
        slot = LoomLayerSlot(control)
    }

    public var view: NSView { container }
    public var hitPolicy: LoomNativeHitPolicy { control.hitPolicy }
    public var followsAncestorOpacity: Bool { control.followsAncestorOpacity }
    public var followsAncestorMotion: Bool { control.followsAncestorMotion }
    public var clipsToScrollViewport: Bool { control.clipsToScrollViewport }
    public func frame(for rect: CGRect) -> CGRect { control.frame(for: rect) }

    public func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        control.update(element, theme: theme, animated: animated)
        let style = element.style
        container.setMirror(LoomNativeContainerPlan.mirrorScale(scaleX: style.scaleX, scaleY: style.scaleY))
        round(style, animated: animated)
    }

    public func move(to frame: CGRect, curve: LoomCurve?) {
        guard let layer = container.layer else {
            container.frame = frame
            return
        }
        var targets: [(CALayer, [LoomLayerProperty])] = [(layer, [.position, .bounds, .sublayerTransform])]
        if let inner = control.view.layer { targets.append((inner, [.position, .bounds])) }
        LoomCurve.update(targets, curve: curve) { container.frame = frame }
    }

    private func round(_ style: ElementStyle, animated: Bool) {
        guard let layer = container.layer else { return }
        let corners = LoomCornerRadii(style.corners, fallback: style.cornerRadius)
        let maxCorner = corners.map { max($0.topLeading, $0.topTrailing, $0.bottomLeading, $0.bottomTrailing) }
        let radius = LoomNativeContainerPlan.resolvedCornerRadius(maxCornerRadius: maxCorner, fallback: style.cornerRadius)
        let mask = corners?.maskedCorners ?? LoomCornerRadii.all
        if layer.maskedCorners != mask { layer.maskedCorners = mask }
        layer.loomContinuousCorners = corners?.continuous ?? false
        let current = layer.cornerRadius
        guard current != radius else { return }
        let from = (layer.presentation() ?? layer).cornerRadius
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.cornerRadius = radius
        CATransaction.commit()
        guard LoomNativeContainerPlan.shouldAnimateCornerRadius(current: current, next: radius, animated: animated, animationDuration: style.animation) else { return }
        let curve = style.animationCurve ?? LoomCurve(kind: .timing("default"), duration: style.animation, delay: 0)
        layer.add(curve.animation(keyPath: "cornerRadius", from: from, to: radius), forKey: "cornerRadius")
    }
}

final class LoomNativePlaybackContainer: LoomNativeContainer, LoomNativePlaybackControl {
    var playsInBackgroundWindow: Bool { (control as? LoomNativePlaybackControl)?.playsInBackgroundWindow ?? false }
    func setPlayable(_ playable: Bool) { (control as? LoomNativePlaybackControl)?.setPlayable(playable) }
}

public final class LoomModalView: LoomPresentationSlot, ModalHost {
    public struct Style {
        public var sheet: SheetEdge?
        var anchor: LoomPopoverAnchor?
        public var dim: CGColor?
        public var background: CGColor?
        public var border: CGColor?
        public var cornerRadius: CGFloat
        public var inset: CGFloat
        public var fullScreen: Bool
        public var visualEffect: Bool
        public var closable: Bool
        public var shadow: Bool

        public init(dim: CGColor? = CGColor(gray: 0, alpha: 0.6), background: CGColor? = nil, border: CGColor? = nil, cornerRadius: CGFloat = LoomModalViewPlan.defaultCornerRadius, inset: CGFloat = 0, fullScreen: Bool = false, visualEffect: Bool = false, closable: Bool = true, shadow: Bool = true, sheet: SheetEdge? = nil) {
            self.sheet = sheet
            self.dim = dim
            self.background = background
            self.border = border
            self.cornerRadius = cornerRadius
            self.inset = inset
            self.fullScreen = fullScreen
            self.visualEffect = visualEffect
            self.closable = closable
            self.shadow = shadow
        }

        func traits(_ options: Options) -> ModalTraits {
            ModalTraits(options: options, fullScreen: fullScreen, visualEffect: visualEffect, bordered: border != nil, closable: closable,
                        dimAlpha: dim?.alpha, sheet: sheet, anchored: anchor != nil, transient: anchor?.transient != false)
        }
    }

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

    public enum Disappear: Equatable {
        case common
        case noneDelayed(CFTimeInterval)
        case noMorph
        case scaleToRect(NSRect, NSView)

        var request: ModalClosing.Request {
            switch self {
            case .common: return .common
            case .noMorph: return .withoutMorph
            case let .noneDelayed(delay): return .after(delay)
            case let .scaleToRect(rect, _): return .flight(to: rect)
            }
        }

        var flyingView: NSView? {
            guard case let .scaleToRect(_, view) = self else { return nil }
            return view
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

    static var stack = ModalStack<LoomModalView>()

    public static var reduceMotion: () -> Bool = { false }
    public static var windowRedirect: ((NSWindow) -> NSWindow)?
    public static var parentViewRedirect: ((NSWindow) -> NSView?)?
    public static var installWindowEscapeHandler: ((NSWindow, @escaping () -> Void) -> (() -> Void)?)?
    public static var resolveWindowTarget: ((NSWindow) -> WindowTarget?)?
    public static var isExternalOverlayRoot: ((NSView) -> Bool)?
    public static var floatsAboveModals: (NSView) -> Bool = { $0 is LoomFloatingAboveModals }

    public let content: NSView
    public let style: Style
    public var options: Options { state.traits.options }
    public var key: String? { state.key }
    public internal(set) var overlayPresentation: LoomModalOverlayPresentation?
    public var onBackgroundClick: (() -> Void)?
    public var onPopoverKey: ((UInt16) -> Bool)?
    public var onEscape: (() -> Bool)?
    public var onAppear: (() -> Void)?
    public var onDisappear: (() -> Void)?
    public var onParentResize: ((NSSize) -> Void)?

    var state: ModalState<ModalViewSurface>
    private(set) lazy var surfaces = ModalSurfaces(view: ModalViewSurface.of(view), effect: effect.map(ModalViewSurface.of), container: .of(containerView), clip: .of(container.clip), content: .of(content))
    let effect: NSView?
    let container: Container

    public var isClosing: Bool { state.isClosing }
    public var isPresented: Bool { isShown }
    public var containerFrame: NSRect { containerView.frame }
    public var containerView: NSView { container.view }

    private static func scale(_ view: NSView) -> CGFloat {
        view.window?.loomRasterScale ?? NSScreen.main?.backingScaleFactor ?? 2
    }

    private init(content: NSView, size: NSSize, parent: NSView, style: Style, traits: ModalTraits) {
        self.content = content
        self.style = style
        state = ModalState(traits: traits, size: size)
        let bounds = parent.bounds.insetBy(dx: style.inset, dy: style.inset)
        container = Container(size: traits.containerSize(for: state.contentSize, in: bounds.size), style: style, bordered: traits.bordered, scale: LoomModalView.scale(parent))
        let effect = traits.visualEffect ? NSVisualEffectView(frame: bounds) : nil
        self.effect = effect
        super.init(frame: bounds)
        route = { [weak self] hit, _ in self?.accepts(.of(hit)) == false ? nil : hit }
        view.layerContentsRedrawPolicy = .never
        view.layer?.masksToBounds = false
        view.autoresizesSubviews = false
        cursor = { LoomDocumentModal.host.arrowCursor() }
        press = { [weak self] event in self.map { $0.pressBegan(at: $0.point(of: event)) } }
        release = { [weak self] event in self.map { $0.pressEnded(at: $0.point(of: event)) } }
        exited = { [weak self] _ in self.map { $0.pointerExited(tracked: $0.style.anchor?.exitArea != nil) } }
        layer?.backgroundColor = style.fullScreen ? style.background : style.dim
        layer?.cornerRadius = style.inset
        view.autoresizingMask = [.width, .height]
        if let effect {
            effect.material = NSVisualEffectView.Material(rawValue: LoomMaterialTemplates.ultraDarkRaw) ?? .titlebar
            effect.blendingMode = .withinWindow
            effect.state = .active
            effect.wantsLayer = true
            effect.autoresizingMask = [.width, .height]
            frame = effect.bounds
            effect.addSubview(view)
        }
        if traits.contentBelow {
            content.frame = NSRect(origin: .zero, size: state.contentSize)
            content.wantsLayer = true
        } else {
            content.frame = NSRect(origin: .zero, size: style.fullScreen ? container.clip.bounds.size : state.contentSize)
            container.clip.addSubview(content)
        }
        view.addSubview(containerView)
        center()
    }

    deinit {
        removeEventHandlers()
        state.hold.release()
    }

    public override var retainWhilePresented: Bool { true }
    public override var passive: Bool { traits.passive }
    public override var blocksScroll: Bool { traits.blocksScroll }

    public override func resize(from oldSize: CGSize) { parentDidResize(from: oldSize) }

    @discardableResult
    public static func present(_ content: NSView, size: NSSize, in parent: NSView, style: Style = Style(), appear: Appear = .bottomToCenter, animated: Bool = true, key: String? = nil, morphFrom source: (() -> NSView?)? = nil, morphSnapshot: (image: CGImage, screenRect: CGRect)? = nil, options: Options = []) -> LoomModalView {
        present(content, size: size, in: parent, style: style, overlay: nil,
                ModalPresentation(traits: style.traits(options), appear: appear, animated: animated, key: key, source: source.map(ModalViewSurface.source), snapshot: morphSnapshot))
    }

    @discardableResult
    public static func present(_ content: NSView, size: NSSize, for window: NSWindow, style: Style = Style(), appear: Appear = .bottomToCenter, animated: Bool = true, key: String? = nil, morphFrom source: (() -> NSView?)? = nil, morphSnapshot: (image: CGImage, screenRect: CGRect)? = nil, options: Options = []) -> LoomModalView? {
        guard let target = ModalWindowRoute(window, preserveFocus: options.contains(.preserveFocus), inset: style.inset,
            custom: { resolveWindowTarget?($0).map { ($0.window, $0.parent, $0.inset, $0.overlay) } },
            redirect: { windowRedirect?($0) }, resolveOverlay: { LoomModalOverlayPresentation.resolve(for: $0) },
            overlayWindow: \.window, redirectParent: { parentViewRedirect?($0) }, content: \.contentView) else { return nil }
        var style = style
        style.inset = target.inset
        if target.activate { target.window.makeKeyAndOrderFront(nil) }
        return present(content, size: size, in: target.parent, style: style, overlay: target.overlay,
                       ModalPresentation(traits: style.traits(options), appear: appear, animated: animated, key: key, source: source.map(ModalViewSurface.source), snapshot: morphSnapshot))
    }

    private static func present(_ content: NSView, size: NSSize, in parent: NSView, style: Style, overlay: LoomModalOverlayPresentation?, _ presentation: ModalPresentation<ModalViewSurface>) -> LoomModalView {
        present(presentation, in: .of(parent), overlay: overlay) { traits in
            var style = style
            style.visualEffect = traits.visualEffect
            return LoomModalView(content: content, size: size, parent: parent, style: style, traits: traits)
        }
    }

    public func isPresented(in window: NSWindow) -> Bool {
        self.window === window || overlayPresentation?.contains(window) == true
    }

    public static func hasModals(in window: NSWindow) -> Bool {
        stack.blocksInput(in: window)
    }

    public static func closeAll(in window: NSWindow? = nil) {
        for modal in stack.closable(in: window) { modal.dismiss() }
    }

    static func dismissAll(in presentation: LoomModalOverlayPresentation) {
        for modal in stack.presented(over: presentation) { modal.dismiss(.after(0)) }
    }

    public static func isOverlayRoot(_ view: NSView) -> Bool { isRootOfOverlay(.of(view)) }

    public func setFooter(_ view: LoomView?, height: CGFloat = 0) { replaceFooter(with: view.map(ModalViewSurface.of), height: height) }

    public func resize(_ size: NSSize, animated: Bool = true) { resizeContent(to: size, animated: animated) }

    public func close(_ disappear: Disappear = .common, completion: (() -> Void)? = nil) {
        dismiss(disappear.request, flying: disappear.flyingView.map(ModalViewSurface.of), completion: completion)
    }

    private func point(of event: NSEvent) -> CGPoint { view.convert(event.locationInWindow, from: nil) }

    public func mouseDown(with event: NSEvent) { pressBegan(at: point(of: event)) }
    public func mouseUp(with event: NSEvent) { pressEnded(at: point(of: event)) }
}

extension LoomModalView {
    static var reduceMorph: () -> Bool { LoomModalMorph.reduceMotion }
    static var allCorners: CACornerMask { LoomModalMorph.allCorners }
    static var currentSource: (() -> ModalViewSurface?)? { LoomModalMorphContext.current.map(ModalViewSurface.source) }
    static func takeOwner() -> ModalViewSurface? { LoomModalMorphContext.consumeOwner().map(ModalViewSurface.of) }
    static func takeSnapshot() -> (image: CGImage, screenRect: CGRect)? { LoomModalMorphContext.consumeSnapshot().map { ($0.image, $0.screenRect) } }
    static func releasePointerLock() { LoomView.releaseActivePointerLock() }
    static func commit() { CATransaction.flush() }

    var isComposingText: Bool { window?.isComposingText == true }

    func anchorFrame(for size: CGSize) -> CGRect? { style.anchor?.frame(in: self, size: size) }

    func detachAnchor() {
        style.anchor?.detach()
        if let source = style.anchor?.source, source.anchoredPopover === self { source.anchoredPopover = nil }
    }

    func insetContent(by footerHeight: CGFloat) { (content as? LoomView)?.footerInset = footerHeight }

    func changeBorder(to size: CGSize, duration: Double?) {
        guard let layer = container.border else { return }
        if let duration, layer.bounds.size != size { ModalLayer(layer: layer).resize(to: size, duration: duration) }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.bounds = NSRect(origin: .zero, size: size)
        CATransaction.commit()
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
        let animation = CAKeyframeAnimation(keyPath: "backgroundColor")
        animation.values = handover.alphas.map { alpha -> CGColor in color.copy(alpha: alpha) ?? color }
        animation.keyTimes = handover.times.map { NSNumber(value: $0) }
        animation.duration = duration
        animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer.add(animation, forKey: "backgroundColor")
    }

    func clearDim(duration: Double) {
        guard let layer else { return }
        let from = layer.backgroundColor
        layer.backgroundColor = CGColor(gray: 0, alpha: 0)
        let dim = CABasicAnimation(keyPath: "backgroundColor")
        dim.fromValue = from
        dim.toValue = CGColor(gray: 0, alpha: 0)
        dim.duration = duration
        dim.timingFunction = CAMediaTimingFunction(name: .easeOut)
        dim.isRemovedOnCompletion = false
        dim.fillMode = .forwards
        layer.add(dim, forKey: "modalMorph.dim")
    }

    func morph(_ flight: ModalMorphFlight<ModalViewSurface>, completion: @escaping () -> Void) -> LoomDocumentModalMorphing? {
        let restore: (NSView) -> Void = { [weak self] _ in self?.reattachClip() }
        let width = container.border?.borderWidth ?? 0, color = container.border?.borderColor
        switch flight.direction {
        case .opening:
            return LoomModalMorph.open(host: view, realView: containerView, liveContent: container.clip, restoreLiveContent: restore, controlImage: flight.image, modalImage: nil, backgroundColor: style.background, borderWidth: width, borderColor: color, cornerRadius: style.cornerRadius, controlCornerRadius: flight.control.radius, controlCorners: flight.control.corners, from: flight.control.rect, to: containerView.frame, completion: completion)
        case let .closing(startingFrame):
            return LoomModalMorph.close(host: view, realView: containerView, liveContent: container.clip, restoreLiveContent: restore, controlImage: flight.image, modalImage: nil, backgroundColor: style.background, borderWidth: width, borderColor: color, cornerRadius: style.cornerRadius, controlCornerRadius: flight.control.radius, controlCorners: flight.control.corners, to: flight.control.rect, from: containerView.frame, liveControl: flight.live.map { ($0.layer, $0.host) }, startingFrame: startingFrame, completion: completion)
        }
    }

    func observeClosing(of window: NSWindow, _ action: @escaping () -> Void) -> () -> Void {
        let observer = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { _ in action() }
        return { NotificationCenter.default.removeObserver(observer) }
    }

    func bindEscape(in window: NSWindow, _ action: @escaping () -> Void) -> (() -> Void)? { Self.installWindowEscapeHandler?(window, action) }

    func monitorInput(presses: Bool, _ consumes: @escaping (UInt16?) -> Bool) -> () -> Void {
        let monitor = NSEvent.addLocalMonitorForEvents(matching: presses ? [.keyDown, .leftMouseDown] : .keyDown) { [weak self] event in
            guard let self, event.window === self.window else { return event }
            return consumes(event.type == .leftMouseDown ? nil : event.keyCode) ? nil : event
        }
        return { monitor.map(NSEvent.removeMonitor) }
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
        if !layers.isEmpty { CATransaction.flush() }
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

    static func source(_ source: @escaping () -> NSView?) -> () -> ModalViewSurface? { { source().map(of) } }

    var window: NSWindow? { view?.window }
    var parent: ModalViewSurface? { view?.superview.map(ModalViewSurface.of) }
    var children: [ModalViewSurface] { view?.subviews.map(ModalViewSurface.of) ?? [] }
    var bounds: CGRect { view?.bounds ?? .zero }
    var displayedBounds: CGRect { view.map(LoomModalMorph.displayedBounds) ?? .zero }
    var isHiddenOrHasHiddenAncestor: Bool { view?.isHiddenOrHasHiddenAncestor != false }
    var isExternalOverlayRoot: Bool { view.map { LoomModalView.isExternalOverlayRoot?($0) == true } == true }
    var floatsAboveModals: Bool { view.map { LoomModalView.floatsAboveModals($0) } == true }
    var landsLive: Bool { view is LoomMorphLiveLandingSource }
    var picture: CGImage? { view.flatMap { LoomModalMorph.controlImage($0) } }
    var outline: (radius: CGFloat, corners: CACornerMask) { view.map(LoomModalView.controlShape) ?? (0, LoomModalMorph.allCorners) }
    var hostsVisualEffect: Bool { view is NSVisualEffectView || children.contains(where: \.hostsVisualEffect) }

    var frame: CGRect {
        get { view?.frame ?? .zero }
        set { view?.frame = newValue }
    }

    var isHidden: Bool {
        get { view?.isHidden == true }
        set { view?.isHidden = newValue }
    }

    var heldOpacity: Float? {
        get { view?.layer?.opacity }
        set { if let newValue { view?.layer?.opacity = newValue } }
    }

    var liveLanding: ModalLiveControl? {
        guard let layer = (view as? LoomMorphLiveLandingSource)?.morphLandingLayer, let host = view?.superview else { return nil }
        return ModalLiveControl(layer: layer, host: host)
    }

    func holdDidChange(_ isHeld: Bool) { (view as? LoomMorphHoldObserving)?.morphHoldDidChange(isHeld) }
    func setFrameOrigin(_ origin: CGPoint) { view?.setFrameOrigin(origin) }
    func setFrameSize(_ size: CGSize) { view?.setFrameSize(size) }
    func removeFromSuperview() { view?.removeFromSuperview() }

    func insert(_ child: ModalViewSurface, below sibling: ModalViewSurface?) { insert(child, .below, sibling) }
    func insert(_ child: ModalViewSurface, above sibling: ModalViewSurface) { insert(child, .above, sibling) }

    private func insert(_ child: ModalViewSurface, _ order: NSWindow.OrderingMode, _ sibling: ModalViewSurface?) {
        guard let child = child.view else { return }
        if let sibling = sibling?.view { view?.addSubview(child, positioned: order, relativeTo: sibling) } else { view?.addSubview(child) }
    }

    func convert(_ rect: CGRect, from source: ModalViewSurface) -> CGRect { view?.convert(rect, from: source.view) ?? rect }
    func convert(screen rect: CGRect, in window: NSWindow) -> CGRect { view?.convert(window.convertFromScreen(rect), from: nil) ?? rect }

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

extension LoomModalMorphContext {
    public static var current: (() -> NSView?)? {
        sources.current.map { source in { source() as? NSView } }
    }

    public static func consumeOwner() -> NSView? { takeOwner() as? NSView }
}

extension LoomModalMorph {
    static func systemBeep() { NSSound.beep() }

    private static func hosted(_ restore: ((NSView) -> Void)?) -> ((LoomHost) -> Void)? {
        restore.map { restore in { host in host.appKitView.map(restore) } }
    }

    @discardableResult
    public static func open(host: NSView, realView: NSView?, liveContent: NSView?, restoreLiveContent: ((NSView) -> Void)? = nil, controlImage: CGImage?, modalImage: CGImage?, backgroundColor: CGColor?, borderWidth: CGFloat = 0, borderColor: CGColor? = nil, cornerRadius: CGFloat, controlCornerRadius: CGFloat, controlCorners: CACornerMask = LoomModalMorph.allCorners, from controlRect: NSRect, to modalRect: NSRect, completion: @escaping () -> Void) -> LoomModalMorph? {
        LoomModalTransition.open(host: host, realView: realView, liveContent: liveContent, restoreLiveContent: hosted(restoreLiveContent),
                                 controlImage: controlImage, modalImage: modalImage, backgroundColor: backgroundColor,
                                 borderWidth: borderWidth, borderColor: borderColor, cornerRadius: cornerRadius,
                                 controlCornerRadius: controlCornerRadius, controlCorners: controlCorners,
                                 from: controlRect, to: modalRect, settings: settings, completion: completion).map(LoomModalMorph.init)
    }

    @discardableResult
    public static func close(host: NSView, realView: NSView?, liveContent: NSView?, restoreLiveContent: ((NSView) -> Void)? = nil, controlImage: CGImage?, modalImage: CGImage?, backgroundColor: CGColor?, borderWidth: CGFloat = 0, borderColor: CGColor? = nil, cornerRadius: CGFloat, controlCornerRadius: CGFloat, controlCorners: CACornerMask = LoomModalMorph.allCorners, to controlRect: NSRect, from modalRect: NSRect, liveControl: (layer: CALayer, host: NSView)? = nil, startingFrame: NSRect? = nil, completion: @escaping () -> Void) -> LoomModalMorph? {
        LoomModalTransition.close(host: host, realView: realView, liveContent: liveContent, restoreLiveContent: hosted(restoreLiveContent),
                                 controlImage: controlImage, modalImage: modalImage, backgroundColor: backgroundColor,
                                 borderWidth: borderWidth, borderColor: borderColor, cornerRadius: cornerRadius,
                                 controlCornerRadius: controlCornerRadius, controlCorners: controlCorners,
                                 to: controlRect, from: modalRect, liveControl: liveControl.map { (layer: $0.layer, host: $0.host) }, startingFrame: startingFrame, settings: settings, completion: completion).map(LoomModalMorph.init)
    }
}

struct ModalLiveControl {
    let layer: CALayer
    let host: NSView
}

extension ModalMorphOrigin.Control where Image == CGImage, Corners == CACornerMask, Live == ModalLiveControl {
    init(view: NSView, isHeld: Bool, in target: NSView, shape: @escaping (NSView) -> (radius: CGFloat, corners: CACornerMask)) {
        let source = view as? LoomMorphLiveLandingSource
        self.init(isHeld: isHeld, landsLive: source != nil, live: {
            guard let layer = source?.morphLandingLayer, let host = view.superview else { return nil }
            return ModalLiveControl(layer: layer, host: host)
        }, shape: {
            let rect = target.convert(view.bounds, from: view)
            let outline = shape(view)
            return .init(rect: rect, radius: outline.radius, corners: outline.corners)
        })
    }

    init(region: LoomDocumentModal.Region, isHeld: Bool, in target: NSView) {
        self.init(isHeld: isHeld, landsLive: region.landingLayer != nil, live: {
            region.landingLayer?().map { ModalLiveControl(layer: $0, host: region.view) }
        }, shape: {
            .init(rect: target.convert(region.rect, from: region.view), radius: region.cornerRadius, corners: LoomModalMorph.allCorners)
        })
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

final class LoomModalStage {
    let window: NSWindow
    let parentView: NSView?
    var presents: ((NSWindow) -> Bool)?
    private(set) weak var held: NSView?
    private let source: (() -> NSView?)?
    private let region: (() -> LoomDocumentModal.Region?)?

    init(window: NSWindow, parentView: NSView?, source: (() -> NSView?)?, region: (() -> LoomDocumentModal.Region?)?) {
        self.window = window
        self.parentView = parentView
        self.source = source
        self.region = region
    }

    var hasSource: Bool { source != nil }
    var hasRegion: Bool { region != nil }
    var bounds: CGRect? { (parentView ?? window.contentView)?.bounds }
    var root: LoomHost? { parentView ?? window.contentView }

    func morphCandidate() -> NSView? {
        guard let source = source?(), ModalViewSurface.of(source).offersMorph(in: window, isHeld: source === held) else { return nil }
        return source
    }

    func morphRegionCandidate() -> LoomDocumentModal.Region? {
        guard let region = region?(),
              ModalMorphSource.accepts(inWindow: region.view.window === window,
                                       hidden: region.view.isHiddenOrHasHiddenAncestor, bounds: region.rect) else { return nil }
        return region
    }

    func hold(_ view: NSView) -> () -> Void {
        held = view
        return LoomDocumentModal.host.hold(view)
    }

    func letGo() { held = nil }

    func insertionAnchor(in root: LoomHost, isOverlay: Bool) -> LoomHost? {
        modalInsertionAnchor(
            isOverlay: isOverlay, subviews: { root.appKitView?.subviews ?? [] },
            isOverlayRoot: LoomDocumentModal.isOverlayRoot, isExternalOverlayRoot: { LoomDocumentModal.host.overlayRoot($0) },
            floatsAbove: LoomDocumentModal.host.floatsAbove
        )
    }

    func focus(_ target: LoomFocusTarget?) { window.makeFirstResponder(target as? NSResponder) }

    func rect(fromScreen rect: CGRect, in view: NSView) -> CGRect { view.convert(window.convertFromScreen(rect), from: nil) }
}

extension LoomHost {
    func addHost(_ child: LoomHost, below sibling: LoomHost? = nil) {
        guard let parent = appKitView, let child = child.appKitView else { return }
        if let sibling = sibling?.appKitView {
            parent.addSubview(child, positioned: .below, relativeTo: sibling)
        } else {
            parent.addSubview(child)
        }
    }
}

extension LoomHostWindow {
    var isComposing: Bool { (self as? NSWindow)?.isComposingText == true }
}

extension LoomDocumentModalView {
    func takeOver(_ content: NSView) -> CGRect {
        let frame = content.convert(content.bounds, to: view)
        view.addSubview(content)
        content.frame = frame
        return frame
    }

    func layerRect(_ rect: CGRect) -> CGRect { view.convertToLayer(rect) }

    var outline: CGFloat {
        get { layer?.cornerRadius ?? 0 }
        set { layer?.cornerRadius = newValue }
    }

    static func of(_ view: NSView) -> LoomDocumentModalView? { (view as? LoomNativeContainerView)?.surface as? LoomDocumentModalView }

    func fly(_ content: NSView, to rect: CGRect) {
        let frame = takeOver(content)
        play("fly", LoomDocumentModal.flight(layerRect(frame), layerRect(rect)), moving: [.flight], flight: content.layer, holdsLastFrame: true)
    }

    func fly(_ flying: CALayer, from rect: CGRect, of source: NSView, to destination: CGRect) {
        guard let layer else { return }
        let start = layerRect(source.convert(rect, to: view)), end = layerRect(destination)
        guard LoomDocumentModalDismissAction.shouldFlyLayer(oldRect: start) else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        flying.removeFromSuperlayer()
        flying.anchorPoint = .zero
        flying.frame = start
        layer.addSublayer(flying)
        play("fly", LoomDocumentModal.flight(start, end), moving: [.flight], flight: flying, holdsLastFrame: true)
        CATransaction.commit()
    }
}

extension LoomModalMorph: LoomDocumentModalMorphing {}

public typealias LoomPlatformLayer = CALayer
public typealias LoomPlatformCorners = CACornerMask

extension LoomDocumentModal {
    static let platform = PlatformHost(reduceMotion: { LoomModalMorph.reduceMotion() }, morph: engineMorph, hold: { hideSource(ModalViewSurface.of($0)) },
                                       arrowCursor: { NSCursor.arrow.set() }, prepare: LoomModalView.prepare,
                                       controlImage: { view, rect in rect.map { LoomModalMorph.controlImage(view, rect: $0) } ?? LoomModalMorph.controlImage(view) },
                                       displayedBounds: { LoomModalMorph.displayedBounds($0) }, controlShape: { LoomModalView.controlShape($0) },
                                       overlayRoot: LoomModalView.isOverlayRoot, floatsAbove: { LoomModalView.floatsAboveModals($0) })

    static func engineMorph(_ request: MorphRequest) -> LoomDocumentModalMorphing? {
        if request.opening {
            return LoomModalMorph.open(host: request.host, realView: nil, liveContent: request.liveContent, restoreLiveContent: request.restore, controlImage: request.image, modalImage: nil, backgroundColor: request.background, borderWidth: request.borderWidth, borderColor: request.borderColor, cornerRadius: request.cornerRadius, controlCornerRadius: request.controlCornerRadius, controlCorners: request.controlCorners, from: request.control, to: request.modal, completion: request.completion)
        }
        return LoomModalMorph.close(host: request.host, realView: nil, liveContent: request.liveContent, restoreLiveContent: request.restore, controlImage: request.image, modalImage: nil, backgroundColor: request.background, borderWidth: request.borderWidth, borderColor: request.borderColor, cornerRadius: request.cornerRadius, controlCornerRadius: request.controlCornerRadius, controlCorners: request.controlCorners, to: request.control, from: request.modal, liveControl: request.liveControl, startingFrame: request.startingFrame, completion: request.completion)
    }

    static func hideSource<Source: ModalHeldSource>(_ view: Source) -> () -> Void {
        let hold = ModalSourceHold<Source>()
        hold.hold(view)
        return hold.release
    }
}

public final class LoomDocumentModalView: LoomPresentationSlot {
    final class ContentSlot: LoomNativeSlot {
        let view: NSView

        init(wrapper: NSView) {
            view = wrapper
        }
    }

    public final class HostedControl: LoomNativeControl {
        public let view: NSView

        public init(view: NSView) {
            self.view = view
        }

        public func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    }

    typealias Carrier = LoomDocumentModalCarrier

    public let loomView: LoomView
    public let containerHost = LoomPresentationHost(frame: .zero)
    public let contentView = LoomLayerSlot(interactive: true).view
    let contentControl: ContentSlot
    public var isOverlay = false
    public var redirectsMouse = false
    var isPassivePreview = false
    public var isMorphing = false
    public var onEvent: ((String, [Value]) -> Void)?
    public var onParentResize: ((NSSize) -> Void)?
    public var footerView: NSView?
    private let imageStore = LoomDocumentModalImageStore<CGImage>()
    private var containerBinding = ModalContainerBinding()
    private var context: LoomUIContext

    public var images: [String: CGImage] {
        get { imageStore.images }
        set { imageStore.images = newValue }
    }

    public init(frame: NSRect, chrome: LoomDocumentModal.Chrome) {
        contentView.autoresizesSubviews = false
        contentView.setAccessibilityElement(false)
        contentView.layerContentsRedrawPolicy = .never
        contentControl = ContentSlot(wrapper: contentView)
        imageStore.images = chrome.images
        footerView = chrome.footerView
        let chromeContext = imageStore.context(chrome.context)
        context = chromeContext
        loomView = LoomView(document: chrome.document, context: chromeContext, initialState: chrome.state, frame: NSRect(origin: .zero, size: frame.size), trust: .app, rendersInitially: false)
        super.init(frame: frame)
        route = { [weak self] hit, _ in
            guard let self else { return hit }
            return LoomDocumentModalViewPolicy.passesThrough(redirectsMouse: redirectsMouse, hitsChrome: hit === view || hit === loomView) ? nil : hit
        }
        view.layerContentsRedrawPolicy = .never
        view.autoresizingMask = [.width, .height]
        cursor = { LoomDocumentModal.host.arrowCursor() }
        loomView.autoresizingMask = [.width, .height]
        loomView.backgroundToken = "clear"
        loomView.acceptsFocus = false
        containerHost.followsElementFrame = true
        loomView.nativesFollowPaintOrder = true
        loomView.usesWindowPointerForPressTarget = { $0.kind == .button }
        loomView.media = { [weak self] element, _ in
            self?.makeMedia(element)
        }
        loomView.onEmit = { [weak self] event, args in
            self?.onEvent?(event, args)
        }
        loomView.onUpdate = { [weak self] _ in
            self?.syncContainer()
        }
        view.addSubview(loomView)
        LoomDocumentModalView.joinRunLoopCommit()
        syncContainer()
        if LoomDocumentModalViewPlan.shouldUpdateInitially(isPresented: containerBinding.isPresented, hasPendingUpdate: loomView.hasPendingUpdate) { loomView.updateNow() }
        containerHost.frame = containerFrame
    }

    public override var retainWhilePresented: Bool { true }
    public override var passive: Bool { isPassivePreview }
    public override var blocksScroll: Bool { LoomDocumentModalViewPolicy.blocksScroll(redirectsMouse: redirectsMouse) }

    public override func resize(from previous: CGSize) {
        let newSize = bounds.size
        LoomDocumentModalView.joinRunLoopCommit()
        for (name, value) in LoomDocumentModalViewPolicy.resizeStateValues(size: newSize) {
            loomView.runtime.set(name, value)
        }
        loomView.frame = bounds
        loomView.updateNow()
        onParentResize?(newSize)
    }

    public var containerElement: Element? { loomView.element(id: LoomDocumentModalViewPlan.containerElementID) }

    public var containerFrame: NSRect {
        LoomDocumentModalViewPlan.resolvedFrame(elementFrame: containerElement.map { loomView.layoutFrame(of: $0) })
    }

    public var pageFrame: NSRect {
        LoomDocumentModal.relativeFrame(loomView.element(id: LoomDocumentModalViewPlan.pageElementID).map { loomView.layoutFrame(of: $0) },
                                        container: containerFrame, missing: clipFrame)
    }

    public var clipFrame: NSRect {
        LoomDocumentModal.relativeFrame(loomView.element(id: LoomDocumentModalViewPlan.contentElementID).map { loomView.layoutFrame(of: $0) },
                                        container: containerFrame, missing: containerHost.bounds)
    }

    private func syncContainer() {
        switch containerBinding.update(containerElement, isMorphing: isMorphing) {
        case .unchanged:
            break
        case let .attach(element):
            if LoomDocumentModalViewPlan.shouldAttachContainer(isAttached: containerHost.superview != nil) { loomView.addSubview(containerHost) }
            loomView.setPresentationHosts([(element, containerHost)])
        case .detach:
            loomView.setPresentationHosts([])
            containerHost.removeFromSuperview()
        }
    }

    func reattachContainer(_ view: LoomHost) {
        guard view === containerHost else { return }
        loomView.addSubview(containerHost)
        containerHost.frame = containerFrame
    }

    public func set(_ values: [String: Value], animation: (duration: Double, curve: LoomCurve?)? = nil) {
        guard LoomDocumentModal.apply(values, to: loomView.runtime) else { return }
        LoomDocumentModalView.joinRunLoopCommit()
        if let animation { loomView.runtime.animateNextFlush(animation.duration, curve: animation.curve) }
        loomView.updateNow()
    }

    public func value(_ key: String) -> Value? {
        loomView.runtime.value(of: key)
    }

    public func refreshContent() {
        if let element = loomView.element(id: LoomDocumentModalViewPlan.contentElementID) { contentControl.applySlot(element) }
    }

    public func update(context: LoomUIContext) {
        LoomDocumentModalView.joinRunLoopCommit()
        let chromeContext = imageStore.context(context)
        self.context = chromeContext
        loomView.update(context: chromeContext)
        refreshContent()
    }

    #if DEBUG
    public func reload(_ document: Document) {
        LoomDocumentModalView.joinRunLoopCommit()
        loomView.reload(context: context, document: document)
        refreshContent()
    }
    #endif

    public static func joinRunLoopCommit() {
        CATransaction.setValue(true, forKey: LoomDocumentModalViewPlan.chromeTransactionKey)
    }

    func play(_ event: String, _ arguments: [Value], moving carriers: [Carrier] = [], content: NSView? = nil, flight: CALayer? = nil, holdsLastFrame: Bool = false, completion: (() -> Void)? = nil) {
        LoomDocumentModalView.joinRunLoopCommit()
        loomView.handle(event, arguments)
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
        LoomDocumentModalView.joinRunLoopCommit()
        loomView.handle(event, arguments)
        for (carrier, ids) in elements {
            for id in ids {
                guard let layer = loomView.element(id: id)?.renderObject as? CALayer else { continue }
                loomView.mirrorKeyframes(of: LoomDocumentModalViewPlan.motionKey(for: carrier), onto: layer)
            }
        }
        loomView.forgetKeyframeMirrors()
    }

    private func makeMedia(_ element: Element) -> LoomNativeControl? {
        switch LoomDocumentModal.MediaSlot(element.style.image) {
        case .content: return contentControl
        case .footer: return footerView.map { HostedControl(view: $0) }
        case nil: return nil
        }
    }
}

private extension LoomDocumentModalImageStore where Image == CGImage {
    func context(_ context: LoomUIContext) -> LoomUIContext {
        var context = context
        base = context.theme.images
        context.theme.images = { [weak self] in self?.image(named: $0) }
        return context
    }
}

public protocol InteractionContentViewProtocol: AnyObject {
    func contentInteractionView(for stableId: AnyHashable, animateIn: Bool) -> NSView?
    func contentInteractionAnchor(for stableId: AnyHashable, animateIn: Bool) -> InteractionContentAnchor?
    func interactionControllerDidFinishAnimation(interactive: Bool, for stableId: AnyHashable)
    func addAccesoryOnCopiedView(for stableId: AnyHashable, view: NSView)
}

public extension InteractionContentViewProtocol {
    func contentInteractionView(for stableId: AnyHashable, animateIn: Bool) -> NSView? { nil }
    func addAccesoryOnCopiedView(for stableId: AnyHashable, view: NSView) {}

    func contentInteractionAnchor(for stableId: AnyHashable, animateIn: Bool) -> InteractionContentAnchor? {
        contentInteractionView(for: stableId, animateIn: animateIn).map(InteractionContentAnchor.init(view:))
    }
}

public struct InteractionContentAnchor {
    public struct Region {
        public let view: NSView
        public let rect: NSRect

        public init(view: NSView, rect: NSRect) {
            self.view = view
            self.rect = rect
        }

        public init(host: LoomHost, rect: CGRect) { self.init(view: host as! NSView, rect: rect) }
    }

    public struct Resolved {
        public let screenFrame: NSRect
        fileprivate let view: NSView
        fileprivate let region: NSRect?

        public func frame(in target: NSView) -> NSRect? {
            InteractionContentAnchor.frame(in: target.window) { window in
                target.convert(window.convertFromScreen(screenFrame), from: nil)
            }
        }

        public func snapshotView() -> NSView? {
            guard let region else { return view.copy() as? NSView }
            let snapshot = NSView(frame: NSRect(origin: .zero, size: region.size))
            snapshot.wantsLayer = true
            snapshot.layer?.contents = LoomModalMorph.controlImage(view, rect: region)
            return snapshot
        }

        public func transitionImage() -> LoomImage? {
            if let region {
                return LoomModalMorph.controlImage(view, rect: region).map { LoomImage($0, size: region.size) }
            }
            guard let snapshot = snapshotView() else { return nil }
            return LoomModalMorph.picture(snapshot.layer?.contents).map { LoomImage($0, size: snapshot.frame.size) }
        }
    }

    private let source: () -> (view: NSView, region: NSRect?)?

    public init(view: NSView) {
        source = { [weak view] in view.map { ($0, nil) } }
    }

    public init(host: LoomHost) { self.init(view: host as! NSView) }

    public func child(_ index: Int) -> InteractionContentAnchor? {
        source().flatMap { Self.child(index, in: $0.view.subviews) }.map(Self.init(view:))
    }

    public init(region: @escaping () -> Region?) {
        source = { region().map { ($0.view, $0.rect) } }
    }

    public var isAttached: Bool { source()?.view.window != nil }

    public func resolve() -> Resolved? {
        guard let source = source(),
              let screenFrame = Self.resolve(in: source.view.window, rect: source.region ?? source.view.bounds, convert: { window, rect in
                  window.convertToScreen(source.view.convert(rect, to: nil))
              }) else { return nil }
        return Resolved(screenFrame: screenFrame, view: source.view, region: source.region)
    }
}
