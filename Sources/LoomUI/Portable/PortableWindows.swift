#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public protocol LoomWindowPresenter: AnyObject {
    func present(_ window: LoomPresentedWindow)
    func withdraw(_ window: LoomPresentedWindow)
    func place(_ window: LoomPresentedWindow, _ frame: CGRect)
    func setFullScreen(_ window: LoomPresentedWindow, _ full: Bool)
    func setTitle(_ window: LoomPresentedWindow, _ title: String)
}

open class LoomPresentedWindow: LoomViewWindow {
    public static weak var presenter: LoomWindowPresenter?

    public var name = "Window"
    open override var title: String { didSet { Self.presenter?.setTitle(self, title) } }
    public var minSize = CGSize.zero
    public var ignoresMouseEvents = false
    public var closeInterceptor: (() -> Bool)?
    public var onToggleFullScreen: ((Bool) -> Void)?
    public var _canBecomeKey = true
    public private(set) var isShownFullScreen = false

    open func shownChanged(_ shown: Bool) {}
    open func fullScreenChanged(_ full: Bool) {}
    open func willClose() {}

    private func show(_ shown: Bool) {
        isVisible = shown
        shownChanged(shown)
        shown ? Self.presenter?.present(self) : Self.presenter?.withdraw(self)
    }

    open override func makeKeyAndOrderFront(_ sender: Any?) {
        show(true)
        if canBecomeKey { super.makeKeyAndOrderFront(sender) }
    }

    open override var isFullScreen: Bool? { super.isFullScreen ?? isShownFullScreen }
    open override var canBecomeKey: Bool { _canBecomeKey }
    open override func orderFrontRegardless() { show(true) }
    public func orderFront(_ sender: Any?) { show(true) }
    public func orderOut(_ sender: Any?) { show(false) }

    open func close() {
        guard closeInterceptor?() != true else { return }
        willClose()
        show(false)
    }

    public func toggleFullScreen(_ sender: Any?) {
        isShownFullScreen.toggle()
        onToggleFullScreen?(isShownFullScreen)
        fullScreenChanged(isShownFullScreen)
        Self.presenter?.setFullScreen(self, isShownFullScreen)
    }

    public func setFrame(_ frame: CGRect, display: Bool, animate: Bool = false) {
        self.frame = frame
        Self.presenter?.place(self, frame)
    }

    public func setFrameOrigin(_ origin: CGPoint) { setFrame(CGRect(origin: origin, size: frame.size), display: true) }
    public func slide(by offset: CGSize) { setFrame(frame.offsetBy(dx: offset.width, dy: offset.height), display: true) }

    public func fill(with content: LoomHostView) {
        root.subviews.forEach { $0.removeFromSuperview() }
        (content.frame, content.autoresizingMask) = (root.bounds, [.width, .height])
        root.addSubview(content)
    }
}

public final class LoomPopoverSurface {
    public enum Motion { case classic, reveal, bottomRight }

    private let view: LoomHostView
    private let tinted: Bool
    private let restore: () -> Void

    public init(_ host: LoomHost, in parent: LoomHost, frame: CGRect, corner: CGFloat, background: LoomColor) {
        let view = host.hostView ?? LoomHostView(frame: frame), old = (view.frame, view.autoresizingMask, view.cornerRadius, view.masksToBounds, view.backgroundColor)
        self.view = view
        tinted = view.backgroundColor.alpha == 0
        restore = { (view.frame, view.autoresizingMask, view.cornerRadius, view.masksToBounds, view.backgroundColor) = old }
        (view.autoresizingMask, view.masksToBounds) = ([], true)
        tint(background)
        move(to: frame, corner: corner)
        parent.hostView?.addSubview(view)
    }

    public func move(to frame: CGRect, corner: CGFloat) { (view.frame, view.cornerRadius) = (frame, corner) }
    public func tint(_ background: LoomColor) { if tinted { view.backgroundColor = background } }

    public func appear(_ motion: Motion, from source: CGRect, of owner: LoomHost, completion: @escaping (Bool) -> Void) {
        view.fade(from: 0, to: 1, .named("easeOut", 0.2), completion: completion)
    }

    public func fade(completion: @escaping () -> Void) { view.fade(from: view.shownOpacity, to: 0, .named("easeOut", 0.15)) { _ in completion() } }

    public func remove() {
        view.removeFromSuperview()
        view.alphaValue = 1
        restore()
    }
}

public final class LoomFloatingPicture {
    private let view = LoomLayerView(SimpleLayer())

    public init(_ image: LoomPixelImage, frame: CGRect, in window: LoomViewWindow?) {
        view.hosted.contents = image
        view.frame = frame
        window?.root.addSubview(view)
    }

    public var shown: (frame: CGRect, alpha: CGFloat) { (view.shownFrame, CGFloat(view.shownOpacity)) }
    public func move(to frame: CGRect, alpha: CGFloat) { (view.frame, view.alphaValue) = (frame, alpha) }

    deinit { view.removeFromSuperview() }
}

open class LoomPictureLayer: LoomLayerProvider {
    public let layer = SimpleLayer()
    public var onResize: ((CGSize) -> Void)?
    public var nativeContent: LoomHostLayer { layer }
    public init(_ onResize: ((CGSize) -> Void)? = nil) { self.onResize = onResize }

    public func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
        guard layer.bounds.size != size else { return }
        layer.bounds.size = size
        onResize?(size)
    }

    public func setImage(_ image: LoomPixelImage?, scale: CGFloat) { (layer.contents, layer.contentsScale) = (image, scale) }

    public func fadeOut(duration: Double, animated: Bool) {
        let transition: ContainedViewLayoutTransition = animated ? .animated(duration: duration, curve: .easeOut) : .immediate
        transition.updateAlpha(layer: layer, alpha: 0)
    }
}

public extension LoomHostView {
    func _change(pos position: CGPoint, animated: Bool, removeOnCompletion: Bool = true, duration: Double = 0.2, timingFunction: LoomStageCurve = .easeOut, completion: ((Bool) -> Void)? = nil) {
        guard let layer else { return completion?(true) ?? () }
        let transition: ContainedViewLayoutTransition = animated ? .animated(duration: duration, curve: timingFunction) : .immediate
        transition.updateFrame(layer: layer, frame: CGRect(origin: position, size: frame.size), completion: completion)
    }

    func _change(opacity: CGFloat, animated: Bool = true, removeOnCompletion: Bool = true, duration: Double = 0.2, timingFunction: LoomStageCurve = .easeOut, completion: ((Bool) -> Void)? = nil) {
        guard let layer else { return completion?(true) ?? () }
        let transition: ContainedViewLayoutTransition = animated ? .animated(duration: duration, curve: timingFunction) : .immediate
        transition.updateAlpha(layer: layer, alpha: opacity, completion: completion)
    }

    func trackHover(moved: ((CGPoint?) -> Void)? = nil, exited: @escaping () -> Void = {}) -> LoomEventMonitor {
        var inside = false
        return LoomView.input.monitor([.moved]) { [weak self] event in
            guard let self, event.eventWindow === window else { return false }
            let point = convert(event.locationInWindow, from: nil), contains = bounds.contains(point) && !isHiddenOrHasHiddenAncestor
            if contains { moved?(point) } else if inside { moved?(nil); exited() }
            inside = contains
            return false
        }
    }
}
#endif
