#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public final class LoomViewInput: LoomFocusObserver {
    public private(set) weak var view: LoomView?
    public private(set) weak var element: Element?

    init(_ element: Element, in view: LoomView) { (self.element, self.view) = (element, view) }

    public func focusChanged(_ focused: Bool) {
        guard focused, let view, let element else { return }
        _ = view.surface.focusInput(element)
    }
}

extension LoomView: LoomFocusObserver {
    public func focusChanged(_ focused: Bool) {
        if !focused {
            documentTextInput?.unmark()
            hostedTextSelection?.clear()
            clearTextSelection()
        }
        onKeyboardFocus?(focused)
    }
}

public extension LoomHostView {
    var visibleRect: CGRect {
        guard window != nil, !isHiddenOrHasHiddenAncestor else { return .zero }
        var rect = bounds, view = self
        while let parent = view.superview {
            rect = rect.offsetBy(dx: view.frame.minX, dy: view.frame.minY)
            if parent.masksToBounds { rect = rect.intersection(parent.bounds) }
            guard !rect.isNull else { return .zero }
            view = parent
        }
        return convert(rect, from: view)
    }

    var backingScaleFactor: CGFloat { window?.backingScaleFactor ?? 1 }
    var isLiveResizing: Bool { window?.inLiveResize == true }
    var inLiveResize: Bool { isLiveResizing }
}

public extension LoomView {
    private var focusedInput: Element? { (window?.focusTarget as? LoomViewInput).flatMap { $0.view === self ? $0.element : nil } }
    private var inputs: [Element] { elements(where: LoomInputLookup.isInput, limit: .max) }

    var focusedFieldId: String? { focusedInput.flatMap(LoomFocusTraversal.fieldId) }
    var hasTextInput: Bool {
        updateIfPending()
        return !inputs.isEmpty
    }
    var hasEnteredText: Bool {
        updateIfPending()
        return inputs.contains { !$0.style.text.isEmpty }
    }
    var focusesKeyField: Bool { focusedInput.map { [.timePicker, .codeField, .keyEntry].contains($0.kind) } == true }
    var focusesCodeField: Bool { focusedInput?.kind == .codeField }
    func keyFieldTakes(_ keyCode: UInt16) -> Bool { [48, 123, 124].contains(keyCode) && focusesKeyField }

    func fieldKey(_ name: String, send: Bool) -> Bool {
        guard let id = focusedFieldId else { return false }
        return handleTaking("fieldKey", [.string(name), .string(id), .bool(send)])
    }

    func deepestRenderedElement(at point: CGPoint, where match: (Element) -> Bool) -> Element? {
        RenderedInspection.hit(in: runtime.root, at: point, frame: renderedFrame, where: match)
    }

    func elementActivated(_ element: Element) { activeElement = element }

    func fieldFocused(_ element: Element?) {
        guard let window else { return }
        if let element {
            guard focusedInput !== element else { return }
            window.makeFirstResponder(focusTarget(of: element))
        } else if focusedInput != nil {
            window.makeFirstResponder(nil)
        }
    }
}

extension LoomView: LoomFrameDriver {
    public func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void {
        let fps = LoomFrameClockPolicy.clampedRequestedFps(maxFps, untrusted: trust == .untrusted), frames = LoomViewFrames(self, interval: fps > 0 ? 1 / fps : 0, tick)
        LoomHostMotion.play(frames)
        return { LoomHostMotion.stop(frames) }
    }
}

extension LoomView: LoomControlTimelineHost {
    var reducesControlMotion: Bool { LoomPortableInput.shared.reducesMotion }
    var animationLocalTime: Double { LoomHostMotion.now() }
    func animationLocalTime(at hostTime: Double) -> Double { hostTime }
}

public enum LoomShaders {
    public static var isAvailable: Bool { LoomView.makeSurface != nil }
}

private final class LoomViewFrames: LoomHostMotionPlayer {
    private weak var view: LoomView?
    private let interval: Double
    private let tick: (Double) -> Void
    private var due = -Double.infinity

    init(_ view: LoomView, interval: Double, _ tick: @escaping (Double) -> Void) { (self.view, self.interval, self.tick) = (view, interval, tick) }

    func advance(to time: TimeInterval) -> Bool {
        guard let view else { return false }
        guard view.window != nil, !view.isHiddenOrHasHiddenAncestor, time >= due - 0.001 else { return true }
        due = time - due < interval ? due + interval : time + interval
        tick(time)
        return true
    }
}

extension LoomView: LoomHitRoutingHost {
    var ownHit: LoomHostView { self }
    var isHosted: Bool { superview != nil }
}

public extension LoomView {
    func update(theme context: LoomUIContext) { theme = context.theme }

    func replaceTheme(_ next: LoomTheme) {
        theme = next
        updateIfPending()
    }

    func startSources() { runtime.activateSources() }

    func absoluteFrame(_ element: Element) -> CGRect { rect(of: element) }

    func renderedFrame(_ element: Element) -> CGRect { RenderedInspection.frame(element) { _ in nil } }

    func elements(where match: (Element) -> Bool, limit: Int = 256) -> [Element] {
        RenderedInspection.elements(in: runtime.root, limit: limit, where: match)
    }

    func deepestElement(at point: CGPoint, where match: (Element) -> Bool) -> Element? { hosted.hit(point, where: match)?.element }

    func interactiveElement(at point: CGPoint) -> Element? { deepestElement(at: point, where: isInteractive) }

    func hasControl(at point: CGPoint) -> Bool {
        guard !isHidden, bounds.contains(point) else { return false }
        if interactiveElement(at: point) != nil { return true }
        guard let hit = hitTest(CGPoint(x: point.x + frame.minX, y: point.y + frame.minY)) else { return false }
        return hit !== self
    }

    func hostText(_ spans: Value) -> (id: String, generation: UInt64, layout: LoomHostTextLayout)? {
        guard trust >= .app, let id = LoomHostText.id(spans), let entry = (hostTextRegistry ?? .shared).entry(id), entry.layout.supported,
              entry.layout.matchesPalette(theme.identity) else { return nil }
        return (id, entry.generation, entry.layout)
    }

    func hideFromAccessibility() { isAccessibilityHidden = true }
    var hidesElementsFromAccessibility: Bool { isAccessibilityHidden || usesAppKitAccessibility }

    func snapshotImage(scale: CGFloat) -> LoomPixelImage? {
        updateIfPending()
        guard let pixels = AutomationSnapshotPlan.viewPixels(size: bounds.size, scale: scale) else { return nil }
        return surface.snapshot(scale: pixels.scale)
    }

    func snapshotPicture(in region: CGRect) -> LoomPixelImage? {
        let scale = window?.backingScaleFactor ?? SimpleLayer.screenScale
        guard let whole = snapshotImage(scale: scale) else { return nil }
        guard region != bounds else { return whole }
        return whole.cropping(to: CGRect(x: region.minX * scale, y: region.minY * scale, width: region.width * scale, height: region.height * scale).integral)
    }

    @_spi(LoomTools) func snapshotPNG(scale: CGFloat) -> Data? {
        guard let image = snapshotImage(scale: scale).flatMap({ LoomPixelGrid($0) }) else { return nil }
        var pixels: [UInt8] = []
        pixels.reserveCapacity(image.width * image.height * 4)
        for row in 0 ..< image.height {
            for start in stride(from: row * image.bytesPerRow, to: row * image.bytesPerRow + image.width * 4, by: 4) {
                let alpha = image.pixels[start + 3], divisor = max(1, Int(alpha))
                for channel in stride(from: 2, through: 0, by: -1) { pixels.append(UInt8(min(255, (Int(image.pixels[start + channel]) * 255 + divisor / 2) / divisor))) }
                pixels.append(alpha)
            }
        }
        return LoomPortablePNG.encodeRGBA(width: image.width, height: image.height, pixels: pixels).map { Data($0) }
    }

    @_spi(LoomTools) static func withSoftwareSnapshot<T>(_ body: () throws -> T) rethrows -> T { try body() }

    func renderedImage(of rect: CGRect, scale: CGFloat) -> LoomPixelImage? {
        updateIfPending()
        return LoomElementPicturePlan.fits(rect.size, scale: scale) ? surface.picture(in: rect, scale: scale) : nil
    }

    func tokenRect(_ e: Element, token id: Int64) -> CGRect? {
        updateIfPending()
        guard sequence(first: e, next: \.parent).contains(where: { $0 === runtime.root }) else { return nil }
        let origin = rect(of: e).origin
        return surface.tokenRect(e, token: id)?.offsetBy(dx: origin.x, dy: origin.y)
    }

    func interactionView(id: String, capturesSnapshot: Bool) -> LoomHostView? { interactionView(id: id) }

    func interactionView(id: String) -> LoomHostView? {
        updateIfPending()
        interactionViews = interactionViews.filter { $0.value.superview === self }
        guard let element = element(id: id) else { return nil }
        let view = interactionViews[id] ?? LoomHostView(frame: .zero)
        view.isEventLess = true
        view.frame = renderedFrame(element)
        if view.superview == nil { addSubview(view) }
        interactionViews[id] = view
        return view
    }

    internal func takesPointer(_ event: LoomInputEvent) -> Bool {
        let point = convert(event.locationInWindow, from: nil)
        if event.eventKind == .primaryDown || event.eventKind == .secondaryDown { noteActivation(event) }
        switch event.eventKind {
        case .primaryDown, .primaryDragged, .primaryUp: return pluginTakes(event, at: point) || onHostPrimaryPointer?(event, point) == true
        case .secondaryDown, .secondaryUp: return onHostSecondaryPointer?(event, point) == true
        case .scroll: return shouldScroll?(event) == false || onHostScrollWheel?(event) == true
        default: return false
        }
    }

    internal func surfaceTakes(_ event: LoomInputEvent) -> Bool {
        updateIfPending()
        return surface.deliver(event, at: convert(event.locationInWindow, from: nil))
    }

    internal func takesFirstPress(_ event: LoomInputEvent) -> Bool {
        guard let firstMouse else { return true }
        let keyed: Set<NodeKind> = [.timePicker, .codeField, .keyEntry]
        return deepestElement(at: convert(event.locationInWindow, from: nil)) { keyed.contains($0.kind) } != nil || firstMouse(event)
    }

    func showInputCaptureHint() { surface.showInputCaptureHint() }

    func releasePointerLock() { surface.releasePointerLock() }

    @discardableResult
    func focusField(id: String) -> Bool {
        updateIfPending()
        guard let window, let input = element(id: id).flatMap(LoomInputLookup.input), !input.style.disabled else { return false }
        return window.makeFirstResponder(focusTarget(of: input))
    }

    func firstTextInputResponder() -> LoomFocusTarget? {
        LoomInputLookup.first(in: runtime.root) { focusTarget(of: $0) }
    }

    internal func focusTarget(of element: Element) -> LoomViewInput {
        if let current = window?.focusTarget as? LoomViewInput, current.view === self, current.element === element { return current }
        return LoomViewInput(element, in: self)
    }

    func passEvent() {
        eventPassed = true
        surface.passEvent()
    }

    @discardableResult
    func handleTaking(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        guard runtime.document.handlers.contains(where: { $0.name == name }) else { return false }
        let outer = eventPassed
        eventPassed = false
        let taken = handle(name, arguments, directInput: directInput) && !eventPassed
        eventPassed = outer
        return taken
    }
}
#endif
