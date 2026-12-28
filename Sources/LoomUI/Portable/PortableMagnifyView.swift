import Foundation
import LoomCore
import LoomGeometry
#if LOOM_PORTABLE
import LoomNavigation
#else
import AppKit
import LoomCoreAnimationCA
#endif

public final class LoomMagnifyView: LoomPlatformView {
    private let interaction: LoomMagnifyInteraction
    public private(set) var contentView: LoomPlatformView
    public var onLayout: (() -> Void)?
    public var onRelease: ((LoomPlatformEvent) -> Void)?
    #if LOOM_PORTABLE
    private var glide: LoomFrameMotion? { didSet { oldValue.map(LoomHostMotion.stop); glide.map(LoomHostMotion.play) } }
    #endif

    public var onMagnify: ((CGFloat) -> Void)? {
        get { interaction.onMagnify }
        set { interaction.onMagnify = newValue }
    }

    public var onSmartSize: ((CGSize) -> Void)? {
        get { interaction.onSmartSize }
        set { interaction.onSmartSize = newValue }
    }

    public var magnify: CGFloat { interaction.model.magnify }

    public var maxMagnify: CGFloat {
        get { interaction.model.maximum }
        set { interaction.model.maximum = newValue }
    }

    public var minMagnify: CGFloat {
        get { interaction.model.minimum }
        set { interaction.model.minimum = newValue }
    }

    public var contentSize: CGSize {
        get { interaction.model.contentSize }
        set { if interaction.model.resize(to: newValue) { place(interaction.model.centered(in: canvas), animated: false) } }
    }

    public init(_ contentView: LoomPlatformView, contentSize: CGSize) {
        self.contentView = contentView
        interaction = LoomMagnifyInteraction(contentSize: contentSize)
        contentView.setFrameSize(contentSize)
        super.init(frame: .zero)
        #if !LOOM_PORTABLE
        contentView.wantsLayer = true
        wantsLayer = true
        layer?.backgroundColor = .clear
        contentView.layer?.backgroundColor = .clear
        #endif
        addSubview(contentView)
    }

    #if LOOM_PORTABLE
    required public init(frame: CGRect) {
        contentView = LoomPlatformView(frame: .zero)
        interaction = LoomMagnifyInteraction(contentSize: frame.size)
        super.init(frame: frame)
    }
    #else
    required init?(coder: NSCoder) { fatalError() }
    #endif

    private var goal: CGRect {
        #if LOOM_PORTABLE
        glide?.target ?? contentView.frame
        #else
        contentView.frame
        #endif
    }

    public var contentFrame: CGRect { interaction.model.unmagnified(goal) }

    public var mouseInContent: Bool {
        guard let window else { return false }
        return contentView.frame.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil))
    }

    private var canvas: LoomMagnifyModel.Canvas {
        #if LOOM_PORTABLE
        let fallback = System.backingScale
        #else
        let fallback = NSScreen.main?.backingScaleFactor ?? 2
        #endif
        return LoomMagnifyModel.Canvas(size: frame.size, scale: window?.backingScaleFactor ?? fallback, isFlipped: isFlipped)
    }

    public func swapView(_ newView: LoomPlatformView) {
        contentView.removeFromSuperview()
        newView.removeFromSuperview()
        contentView = newView
        addSubview(newView)
        resetMagnify()
    }

    public func resetMagnify() { place(interaction.reset(in: canvas), animated: false) }

    public func zoomIn() { zoomAroundCenter(by: LoomMagnifyModel.step) }

    public func zoomOut() { zoomAroundCenter(by: -LoomMagnifyModel.step) }

    private func zoomAroundCenter(by delta: CGFloat) {
        interaction.zoomAroundCenter(by: delta, from: goal, in: canvas, place: place)
    }

    public func updateLayout(size: CGSize, animated: Bool) {
        if let target = interaction.model.layout(size, content: goal.size) { place(target, animated: animated) }
    }

    private func finishLayout() {
        updateLayout(size: frame.size, animated: false)
        onLayout?()
    }

    private func place(_ target: CGRect, animated: Bool) {
        #if LOOM_PORTABLE
        glide = nil
        guard animated else {
            contentView.frame = target
            return
        }
        glide = LoomFrameMotion(contentView, from: contentView.frame, to: target, curve: LoomCurve(kind: .timing("easeInEaseOut"), duration: 0.25, delay: 0)) { [weak self] shown, _, ended in
            self?.contentView.frame = shown
            if ended { self?.glide = nil }
        }
        #else
        if animated { contentView.animator().frame = target } else { contentView.frame = target }
        #endif
    }

    public func addSmart(for location: CGPoint) {
        add(magnify: interaction.model.smartStep(in: canvas), for: location, animated: true)
    }

    public func add(magnify delta: CGFloat, for location: CGPoint, animated: Bool = false) {
        if let target = interaction.model.zoom(by: delta, at: location, from: goal, in: canvas) { place(target, animated: animated) }
    }

    private func settle() {
        #if LOOM_PORTABLE
        guard let glide else { return }
        (self.glide, contentView.frame) = (nil, glide.target)
        #endif
    }

    private func move(to origin: CGPoint) {
        if origin != contentView.frame.origin { contentView.setFrameOrigin(origin) }
    }

    private func press(at location: CGPoint) {
        settle()
        interaction.model.press(at: location, content: contentView.frame.origin)
    }

    private func smartMagnify(at location: CGPoint) {
        addSmart(for: location)
        interaction.smartMagnify(scale: canvas.scale)
    }

    public override func magnify(with event: LoomPlatformEvent) {
        add(magnify: event.magnification, for: convert(event.locationInWindow, from: nil))
        interaction.pinch(event.eventPhase, scale: canvas.scale)
    }

    public override func mouseDragged(with event: LoomPlatformEvent) {
        super.mouseDragged(with: event)
        move(to: interaction.model.dragged(contentView.frame.origin, to: convert(event.locationInWindow, from: nil), in: canvas))
    }

    public override func mouseUp(with event: LoomPlatformEvent) {
        interaction.model.release()
        if let onRelease { onRelease(event) } else { super.mouseUp(with: event) }
    }

    public override func scrollWheel(with event: LoomPlatformEvent) {
        switch interaction.model.wheel(event) {
        case .ignore:
            break
        case let .zoom(delta):
            add(magnify: delta, for: convert(event.locationInWindow, from: nil))
            interaction.reportMagnify()
        case let .scroll(forwards, pans):
            if pans { settle() }
            if forwards { super.scrollWheel(with: event) }
            if pans { move(to: interaction.model.scrolled(contentView.frame.origin, by: event, in: canvas)) }
        }
    }

    public override func viewWillMove(toWindow newWindow: LoomPlatformWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if newWindow == nil {
            #if LOOM_PORTABLE
            glide = nil
            #endif
            interaction.detach()
        }
    }

    #if LOOM_PORTABLE
    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        finishLayout()
    }

    package func takesNotch(_ event: LoomInputEvent) -> Bool {
        if case .scroll(forwards: true, _) = interaction.model.wheel(event) { return false }
        scrollWheel(with: event)
        return true
    }

    func takesPointer(_ event: LoomInputEvent) -> Bool {
        switch event.eventKind {
        case .primaryDown: press(at: convert(event.locationInWindow, from: nil))
        case .primaryDragged: mouseDragged(with: event)
        case .primaryUp: mouseUp(with: event)
        case .magnify: magnify(with: event)
        case .smartMagnify: smartMagnify(at: convert(event.locationInWindow, from: nil))
        case .scroll: scrollWheel(with: event)
        default: return false
        }
        return true
    }
    #else
    public override func resizeSubviews(withOldSize oldSize: CGSize) {
        super.resizeSubviews(withOldSize: oldSize)
        updateLayout(size: frame.size, animated: false)
    }

    public override func layout() {
        super.layout()
        finishLayout()
    }

    public override func smartMagnify(with event: NSEvent) { smartMagnify(at: convert(event.locationInWindow, from: nil)) }
    public override func mouseDown(with event: NSEvent) { press(at: convert(event.locationInWindow, from: nil)) }
    #endif
}
