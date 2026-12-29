#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public final class LoomModalView: LoomHostView, ModalHost {
    typealias Overlay = LoomViewWindow

    fileprivate final class Container: LoomHostView {
        var isResizing = false { didSet { if !isResizing { follow() } } }
        let clip = LoomHostView(frame: .zero)
        private let shade: LoomLayerView?
        private let shadow: LoomMenuShadowLayer?
        let border: LoomLayerView?

        init(size: CGSize, style: Style, bordered: Bool, scale: CGFloat) {
            shadow = style.shadow ? LoomMenuShadowLayer(radius: LoomModalViewPlan.shadowBlurRadius, opacity: Float(LoomModalViewPlan.shadowAlpha)) : nil
            shade = shadow.map(LoomLayerView.init)
            border = bordered ? LoomLayerView(SimpleLayer()) : nil
            super.init(frame: CGRect(origin: .zero, size: size))
            (masksToBounds, cornerRadius, backgroundColor) = (false, style.cornerRadius, style.background ?? .clear)
            (clip.cornerRadius, clip.frame) = (style.cornerRadius, ModalContainerLayout.clip(in: size, bordered: bordered))
            border?.hosted.borderWidth = LoomModalViewPlan.borderWidth(scale: scale)
            border?.hosted.borderColor = style.border
            border?.hosted.cornerRadius = style.cornerRadius
            for part in [shade, border, clip].compactMap({ $0 }) { addSubview(part) }
            follow()
        }

        required convenience init(frame: CGRect) { self.init(size: frame.size, style: Style(), bordered: false, scale: 1) }

        override func frameSizeDidChange(from previous: CGSize) {
            super.frameSizeDidChange(from: previous)
            follow()
        }

        private func follow() {
            for part in [shade, border] { part?.frame = bounds }
            if isResizing {
                shadow?.frame = bounds.insetBy(dx: -LoomMenuShadowLayer.inset, dy: -LoomMenuShadowLayer.inset)
            } else {
                shadow?.update(roundedRect: bounds, cornerRadius: cornerRadius)
            }
        }
    }

    public static var reduceMotion: () -> Bool = { LoomModalMorph.reduceMotion() }

    public let content: LoomHostView
    public let style: Style
    public var onBackgroundClick: (() -> Void)?
    public var onPopoverKey: ((UInt16) -> Bool)?
    public var onEscape: (() -> Bool)?
    public var onAppear: (() -> Void)?
    public var onDisappear: (() -> Void)?
    public var onParentResize: ((CGSize) -> Void)?

    var overlayPresentation: LoomViewWindow?
    var state: ModalState<ModalViewSurface>
    private let container: Container
    private(set) lazy var surfaces = ModalSurfaces(view: ModalViewSurface.of(self), effect: nil, container: .of(container), clip: .of(container.clip), content: .of(content, settlesAtOnce: true))

    public var view: LoomHostView { self }
    public var containerView: LoomHostView { container }

    convenience init(content: LoomHostView, size: CGSize, parent: LoomHostView, style: Style, traits: ModalTraits) {
        self.init(content: content, size: size, bounds: parent.bounds.insetBy(dx: style.inset, dy: style.inset), scale: parent.window?.backingScaleFactor ?? 1, style: style, traits: traits)
    }

    private init(content: LoomHostView, size: CGSize, bounds: CGRect, scale: CGFloat, style: Style, traits: ModalTraits) {
        (self.content, self.style) = (content, style)
        state = ModalState(traits: traits, size: size)
        container = Container(size: traits.containerSize(for: state.contentSize, in: bounds.size), style: style, bordered: traits.bordered, scale: scale)
        super.init(frame: bounds)
        finishModalInit(style: style, traits: traits, clip: container.clip)
    }

    required convenience init(frame: CGRect) {
        self.init(content: LoomHostView(frame: .zero), size: frame.size, bounds: frame, scale: 1, style: Style(), traits: ModalTraits())
    }

    deinit {
        state.morph?.cancel()
        removeEventHandlers()
        state.hold.release()
    }

    func configurePlatformModal(style: Style, traits: ModalTraits) {
        cornerRadius = style.inset
        backgroundColor = (style.fullScreen ? style.background : style.dim) ?? .clear
    }

    static func customWindowTarget(_ window: LoomViewWindow) -> (LoomViewWindow, LoomHostView?, CGFloat, LoomViewWindow?)? { nil }
    static func resolveOverlay(for window: LoomViewWindow) -> LoomViewWindow? { nil }
    static func overlayWindow(_ overlay: LoomViewWindow) -> LoomViewWindow { overlay }

    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        parentDidResize(from: previous)
    }

    public override func hitTest(_ point: CGPoint) -> LoomHostView? {
        guard !traits.passive, let hit = super.hitTest(point) else { return nil }
        return accepts(.of(hit)) ? hit : nil
    }

    public override func deliver(_ event: LoomInputEvent) {
        let point = convert(event.locationInWindow, from: nil)
        switch event.eventKind {
        case .primaryDown: pressBegan(at: point)
        case .primaryUp: pressEnded(at: point)
        case .scroll where !traits.blocksScroll: super.deliver(event)
        default: break
        }
    }

    public override func mouseUp(with event: LoomInputEvent) { pressEnded(at: convert(event.locationInWindow, from: nil)) }
    public func mouseExited(with event: LoomInputEvent) { pointerExited(tracked: popover?.exitArea != nil) }
    public override func scrollWheel(with event: LoomInputEvent) { if !traits.blocksScroll { super.scrollWheel(with: event) } }
    public override var shownColor: LoomColor { layer?.shownBackground ?? backgroundColor }
}

extension LoomModalView {
    static func commit() {}

    func trackExit(of target: LoomHostView) -> LoomEventMonitor {
        var inside = Self.pointerInside(target, at: target.window?.mouseLocationOutsideOfEventStream)
        return LoomView.input.monitor([.entered, .moved, .exited]) { [weak self, weak target] event in
            guard let self, let target, let window = target.window, event.eventWindow === window else { return false }
            if event.eventKind != .exited, Self.pointerInside(target, at: event.locationInWindow) {
                inside = true
                return false
            }
            if inside {
                inside = false
                self.mouseExited(with: event)
            }
            return false
        }
    }

    private static func pointerInside(_ target: LoomHostView, at point: CGPoint?) -> Bool {
        guard let point, let window = target.window, window.isKeyWindow, LoomPortableInput.shared.isActive, !target.isHiddenOrHasHiddenAncestor else { return false }
        return target.visibleRect.contains(target.convert(point, from: nil))
    }

    func changeBorder(to size: CGSize, duration: Double?) {
        guard !container.isResizing else { return }
        container.border?.frame = CGRect(origin: .zero, size: size)
    }

    func morph(_ flight: ModalMorphFlight<ModalViewSurface>, completion: @escaping () -> Void) -> LoomDocumentModalMorphing? {
        let restore: (LoomHostView) -> Void = { [weak self] _ in
            guard let self else { return }
            self.container.takeSubview(self.container.clip)
            self.reattachClip()
        }
        let border = container.border?.hosted
        let request = LoomDocumentModal.MorphRequest(flight, in: view, content: container.clip, border: (border?.borderWidth ?? 0, border?.borderColor), style: style, modal: containerFrame,
                                                     restore: restore, completion: completion)
        if let bubble = LoomModalBubble(request, realView: containerView, reducesMotion: Self.reduceMotion() || Self.reduceMorph()) { return bubble }
        completion()
        return nil
    }

    func growContainer() {
        let growth = ModalGrowth(size: containerFrame.size, scale: window?.backingScaleFactor ?? 1), spring = ModalGrowth.spring
        let curve = LoomCurve(kind: .spring(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping, springDuration: ModalGrowth.duration), duration: ModalGrowth.duration, delay: 0)
        containerView.layer?.anchorPoint = .zero
        containerView.layer?.apply(curve, keyPath: "transform", from: growth.from, to: growth.to)
    }

    func paintDim(visible: Bool, handover: ModalDimHandover?, duration: Double) {
        guard let color = style.dim, let layer else { return }
        backgroundColor = visible ? color : .clear
        guard let handover else { return }
        run(layer, handover.alphas.compactMap { color.copy(alpha: $0) }, duration)
    }

    func clearDim(duration: Double) {
        guard let layer else { return }
        let from = shownColor
        backgroundColor = .clear
        run(layer, [from, from.copy(alpha: 0) ?? .clear], duration)
    }

    private func run(_ layer: SimpleLayer, _ colors: [LoomColor], _ duration: Double) {
        let curve = LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0), last = colors.count - 1
        let run = LoomLayerRun("backgroundColor", values: colors.map { .plain(.color($0)) }, begin: LoomHostMotion.now(), duration: duration) { part in
            let along = curve.progress(at: part * duration) * Double(last), index = max(0, min(last - 1, Int(along)))
            return (index, min(last, index + 1), along - Double(index))
        }
        LoomLayerRuns.of(layer).add(run, forKey: "modal.dim")
    }
}

final class LoomFrameMotion: LoomHostMotionPlayer {
    let target: CGRect, offset: CGFloat
    var movesIn: LoomHostWindow? { view?.window }
    private weak var view: LoomHostView?
    private let start: CGRect
    private let begin = LoomHostMotion.now()
    private let curve: LoomCurve
    private let show: (CGRect, CGFloat, Bool) -> Void

    init(_ view: LoomHostView, from start: CGRect, to target: CGRect, offset: CGFloat = 0, curve: LoomCurve, _ show: @escaping (CGRect, CGFloat, Bool) -> Void) { (self.view, self.start, self.target, self.offset, self.curve, self.show) = (view, start, target, offset, curve, show) }

    func advance(to time: TimeInterval) -> Bool {
        let part = min(1, max(0, (time - begin) / curve.duration)), along = CGFloat(curve.progress(at: part * curve.duration))
        func mix(_ from: CGFloat, _ to: CGFloat) -> CGFloat { from + (to - from) * along }
        show(part < 1 ? CGRect(x: mix(start.minX, target.minX), y: mix(start.minY, target.minY), width: mix(start.width, target.width), height: mix(start.height, target.height)) : target, along, part >= 1)
        return part < 1
    }
}

final class ModalViewSurface: ModalSurface {
    private(set) weak var view: LoomHostView?
    private var settlesAtOnce = false
    private var motion: LoomFrameMotion? { didSet { if let oldValue { LoomHostMotion.stop(oldValue); container?.isResizing = false } } }
    private var restingAlpha: CGFloat?

    private init(_ view: LoomHostView) { self.view = view }

    static func of(_ view: LoomHostView, settlesAtOnce: Bool = false) -> ModalViewSurface {
        let surface: ModalViewSurface
        if let known = view.modalSurface as? ModalViewSurface, known.view === view {
            surface = known
        } else {
            surface = ModalViewSurface(view)
            view.modalSurface = surface
        }
        surface.settlesAtOnce = surface.settlesAtOnce || settlesAtOnce
        return surface
    }

    static func footer(_ view: LoomHostView) -> ModalViewSurface { of(view, settlesAtOnce: true) }

    var bounds: CGRect { CGRect(origin: .zero, size: frame.size) }
    var displayedBounds: CGRect { bounds }
    var outline: (radius: CGFloat, corners: LoomPlatformCorners) { view.map { LoomModalMorph.controlShape($0) } ?? (0, .all) }
    var hostsVisualEffect: Bool { false }

    var frame: CGRect {
        get { motion?.target ?? view?.frame ?? .zero }
        set {
            motion = nil
            view?.frame = newValue
        }
    }

    var heldOpacity: Float? {
        get { (view?.alphaValue).map { Float($0) } }
        set { if let newValue, newValue != heldOpacity { view?.alphaValue = CGFloat(newValue) } }
    }

    func setFrameOrigin(_ origin: CGPoint) { frame = CGRect(origin: origin, size: frame.size) }
    func setFrameSize(_ size: CGSize) { frame = CGRect(origin: frame.origin, size: size) }

    func removeFromSuperview() {
        motion = nil
        view?.removeFromSuperview()
        guard let restingAlpha else { return }
        view?.alphaValue = restingAlpha
        self.restingAlpha = nil
    }

    func play(_ animation: ModalLayerAnimation, holds: Bool, completion: (() -> Void)?) {
        guard let view else {
            completion?()
            return
        }
        let curve = ModalLayerAnimation.curve(duration: animation.duration, springs: animation.springs)
        let timing = LoomAnimationTiming(kind: curve.kind, duration: animation.duration, delay: 0)
        switch animation.change {
        case let .opacity(from, to):
            if !holds { view.alphaValue = to }
            view.showFade(from: Double(from), to: Double(to), timing) { [weak self] finished in
                if finished, holds { self?.rest(at: to) }
                completion?()
            }
        case let .position(from, to):
            if holds { view.setFrameOrigin(to) }
            view.slide(from: CGPoint(x: from.x - to.x, y: from.y - to.y), timing) { _ in completion?() }
        case let .scaleX(from, to): scale("x", from, to, curve, holds, completion)
        case let .scaleY(from, to): scale("y", from, to, curve, holds, completion)
        }
    }

    private func scale(_ axis: String, _ from: CGFloat, _ to: CGFloat, _ curve: LoomCurve, _ holds: Bool, _ completion: (() -> Void)?) {
        guard let layer = view?.layer else {
            completion?()
            return
        }
        layer.anchorPoint = .zero
        layer.apply(curve, keyPath: "transform.scale." + axis, from: from, to: to, removeOnCompletion: !holds) { _ in completion?() }
    }

    private func rest(at alpha: CGFloat) {
        guard let view else { return }
        restingAlpha = restingAlpha ?? view.alphaValue
        view.alphaValue = alpha
    }

    func change(to frame: CGRect, duration: Double?) {
        guard let view, let duration, duration > 0, !settlesAtOnce else {
            settle(at: frame, duration: duration)
            return
        }
        motion = LoomFrameMotion(view, from: view.frame, to: frame, curve: LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0)) { [weak self] shown, _, ended in
            self?.view?.frame = shown
            if ended { self?.motion = nil }
        }
        container?.isResizing = true
        motion.map(LoomHostMotion.play)
        LoomHostMotion.requestFrame()
    }

    private func settle(at frame: CGRect, duration: Double?) {
        guard let view else { return }
        let start = view.shownFrame.origin
        self.frame = frame
        guard let duration, duration > 0, start != frame.origin else { return view.stopSliding() }
        view.slide(from: CGPoint(x: start.x - frame.minX, y: start.y - frame.minY), LoomAnimationTiming(kind: .timing("easeOut"), duration: duration, delay: 0), completion: nil)
    }

    private var container: LoomModalView.Container? { view as? LoomModalView.Container }
}
#endif
