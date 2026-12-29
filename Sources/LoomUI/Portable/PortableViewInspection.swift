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
        guard let view, let element else { return }
        if focused { _ = view.surface.focusInput(element, selectAll: false) } else if view.focusedOwnInput == nil { view.surface.leaveInput(element) }
    }
}

extension LoomViewInput: LoomFocusProxy {
    package var focusHost: LoomFocusHost? { view }

    package var resolvedFocus: LoomFocusTarget? {
        guard let view, let element, view.isBuilt(element), !element.style.disabled else { return nil }
        return view.inputTarget(of: element)
    }
}

extension LoomView: LoomFocusObserver {
    public func focusChanged(_ focused: Bool) {
        if !focused {
            documentTextInput?.unmark()
            hostedTextSelection?.clear()
            clearTextSelection()
            if pointerLocked { releasePointerLock() }
            hideInputCaptureHint()
        }
        onKeyboardFocus?(focused)
    }
}

public extension LoomHostView {
    var visibleRect: CGRect {
        guard window != nil, !isHiddenOrHasHiddenAncestor else { return .zero }
        var rect = bounds, view = self
        while let parent = view.superview {
            rect = view.placed(rect)
            if let viewport = view.viewport { rect = rect.intersection(viewport) }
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

@_spi(LoomDesktop) extension LoomView {
    public var accessibilityRowID: String? {
        guard trust == .app, let policy = accessibilityRowProxyPolicy?(), policy.includes, policy.model != nil, !policy.id.isEmpty else { return nil }
        return policy.id
    }

    public var accessibilityRow: Element? { accessibilityRowID.flatMap { element(id: $0) ?? runtime.realizeRow(withId: $0) } }

    public func leavesOutAccessibilityRow() -> (Element) -> Bool {
        guard trust == .app, let policy = accessibilityRowProxyPolicy?(), !policy.includes || policy.model == nil else { return { _ in false } }
        return { [weak self] in $0.style.id == policy.id && self?.wantsAccessibilityRowProxy($0) == true }
    }
}

public extension LoomView {
    internal var focusedOwnInput: Element? { (window?.focusTarget as? LoomViewInput).flatMap { $0.view === self ? $0.element : nil } }
    internal var focusedInput: Element? { focusedOwnInput ?? focusedControl }
    private var inputs: [Element] {
        updateIfPending()
        return elements(where: LoomInputLookup.isInput, limit: .max)
    }

    var focusedFieldId: String? { focusedInput.flatMap(LoomFocusTraversal.fieldId) }
    var hasTextInput: Bool { !inputs.isEmpty }
    var hasEnteredText: Bool { inputs.contains { !$0.style.text.isEmpty } }
    var focusesKeyField: Bool { focusedInput.map { [.timePicker, .codeField, .keyEntry].contains($0.kind) } == true }
    var focusesCodeField: Bool { focusedInput?.kind == .codeField }

    func isRendered(_ element: Element) -> Bool { isBuilt(element) && !element.isOutsideRenderedRows }

    internal func isBuilt(_ element: Element) -> Bool { committed && element.isShown(in: runtime.root) && element.isOnShownPage }

    func elementActivated(_ element: Element) { activeElement = element }

    func fieldFocused(_ element: Element?) {
        guard let window else { return }
        if let element {
            guard focusedOwnInput !== element else { return }
            window.makeFirstResponder(LoomInputLookup.isInput(element) ? focusTarget(of: element) : self)
        } else if focusedOwnInput != nil {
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
    public static var shadesDocumentsOnGraphicsCard: Bool { false }
    public static func register(bundle: Bundle) {}
    public static func compileError(_ document: Document) -> (message: String, line: Int, column: Int)? { nil }
}

private final class LoomViewFrames: LoomHostMotionPlayer {
    private weak var view: LoomView?
    var movesIn: LoomHostWindow? { view?.window }
    var isWaiting: Bool { view?.showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible) != true }
    private let interval: Double
    private let tick: (Double) -> Void
    private var due = -Double.infinity

    init(_ view: LoomView, interval: Double, _ tick: @escaping (Double) -> Void) { (self.view, self.interval, self.tick) = (view, interval, tick) }

    func advance(to time: TimeInterval) -> Bool {
        guard let view else { return false }
        guard view.showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible), time >= due - 0.001 else { return true }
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

    func absoluteFrame(_ element: Element) -> CGRect { hosted.posedFrame(of: element) }

    func renderedFrame(_ element: Element) -> CGRect {
        RenderedInspection.childBounds(element, frame: renderedFrame) ?? rect(of: element)
    }

    func hasControl(at point: CGPoint) -> Bool {
        guard !isHidden, bounds.contains(point) else { return false }
        if interactiveElement(at: point) != nil { return true }
        guard let hit = hitTest(placed(point)) else { return false }
        return hit !== self
    }

    package var registeredTextNames: (version: UInt64, list: Value)? { trust == .app && runtime.document.uses(.spans) ? (hostTextRegistry ?? .shared).registeredNames : nil }

    package func attachHostText(_ id: String, to cache: HostTextCache) {
        if trust == .app { _ = (hostTextRegistry ?? .shared).entry(id, attaching: cache) }
    }

    func hostText(_ spans: Value) -> (id: String, generation: UInt64, layout: LoomHostTextLayout)? {
        LoomHostText.id(spans).flatMap(hostText(id:))
    }

    func hostText(id: String) -> (id: String, generation: UInt64, layout: LoomHostTextLayout)? {
        guard trust >= .app, let entry = (hostTextRegistry ?? .shared).entry(id), entry.layout.supported,
              entry.layout.matchesPalette(theme.identity) else { return nil }
        return (id, entry.generation, entry.layout)
    }

    func hideFromAccessibility() {
        isAccessibilityHidden = true
        hostAccessibilityIsElement = { false }
        hostAccessibilityChildren = { _ in [] }
    }
    var hidesElementsFromAccessibility: Bool { isAccessibilityHidden || usesAppKitAccessibility }

    func snapshotImage(scale: CGFloat) -> LoomPixelImage? {
        snapshot(scale: scale, region: nil)
    }

    func nextPicture(scale: CGFloat) -> LoomPixelImage? { snapshot(scale: scale, region: nil, moves: true) }

    func snapshotPicture(in region: CGRect) -> LoomPixelImage? { snapshot(scale: window?.backingScaleFactor ?? SimpleLayer.screenScale, region: region) }

    private func snapshot(scale requested: CGFloat, region: CGRect?, moves: Bool = false) -> LoomPixelImage? {
        updateIfPending()
        guard let scale = AutomationSnapshotPlan.viewPixels(size: bounds.size, scale: requested)?.scale else { return nil }
        if let region, region != bounds {
            guard region.minX.isFinite, region.minY.isFinite, region.maxX.isFinite, region.maxY.isFinite else { return nil }
            let cut = CGRect(x: region.minX * scale, y: region.minY * scale, width: region.width * scale, height: region.height * scale).integral
            let part = cut.intersection(CGRect(x: 0, y: 0, width: bounds.width * scale, height: bounds.height * scale).integral)
            guard !part.isEmpty, let document = surface.snapshot(scale: scale, pixels: part) else { return nil }
            return drawingHostedLayers(over: document, scale: scale, part: part.origin)
        }
        guard let document = moves ? surface.nextPicture(scale: scale) : surface.snapshot(scale: scale) else { return nil }
        return drawingHostedLayers(over: document, scale: scale, part: region.map { _ in .zero })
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

    func interactionView(id: String, capturesSnapshot: Bool) -> LoomHostView? {
        updateIfPending()
        if let proxy = interactionProxies[id], proxy.superview !== self {
            proxy.detach()
            interactionProxies[id] = nil
        }
        return interactionProxy(id: id, capturesSnapshot: capturesSnapshot)
    }

    internal func takesPointer(_ event: LoomInputEvent) -> Bool {
        let point = convert(event.locationInWindow, from: nil)
        switch event.eventKind {
        case .primaryDown, .primaryDragged, .primaryUp: return pluginTakes(event) || onHostPrimaryPointer?(event, point) == true
        case .secondaryDown, .secondaryUp: return onHostSecondaryPointer?(event, point) == true
        case .scroll: return takesWheel(event) || shouldScroll?(event) == false
        default: return false
        }
    }

    internal func surfaceTakes(_ event: LoomInputEvent) -> Bool {
        updateIfPending()
        return surface.deliver(event, at: convert(event.locationInWindow, from: nil))
    }

    internal func takesFirstPress(_ event: LoomInputEvent) -> Bool {
        guard let firstMouse else { return true }
        return deepestElement(at: convert(event.locationInWindow, from: nil)) { [.timePicker, .codeField, .keyEntry].contains($0.kind) } != nil || firstMouse(event)
    }

    func showInputCaptureHint() { surface.showInputCaptureHint() }

    func releasePointerLock() { surface.releasePointerLock() }

    @discardableResult
    func focusField(id: String, selectAll: Bool = false) -> Bool {
        updateIfPending()
        guard let window, let input = element(id: id).flatMap(LoomInputLookup.input), !input.style.disabled else { return false }
        let target = inputTarget(of: input)
        guard window.makeFirstResponder(target) else { return false }
        if selectAll { selectText(of: target) }
        return true
    }

    private func selectText(of target: LoomFocusTarget) {
        if let input = target as? LoomViewInput, let element = input.element {
            _ = input.view?.surface.focusInput(element, selectAll: true)
        } else {
            _ = (target as? LoomView)?.documentTextInput?.performCommand("selectAll:")
        }
    }

    internal func focusTarget(of element: Element) -> LoomViewInput {
        if let current = window?.focusTarget as? LoomViewInput, current.view === self, current.element === element { return current }
        return LoomViewInput(element, in: self)
    }
}

extension LoomView: LoomInteractionHost {
    var interactionScale: CGFloat { max(1, window?.backingScaleFactor ?? 1) }
    func interactionFrame(_ element: Element) -> CGRect { renderedFrame(element) }
    func interactionDidChange() {
        dropRenderedText()
        LoomHostMotion.requestFrame()
    }
    func concealElement(_ element: Element, _ hidden: Bool) { surface.conceal(element, hidden) }
}

extension Element {
    var isOutsideRenderedRows: Bool {
        var node = self
        while let list = node.parent {
            if list.isLazy, !list.renderedRange.isEmpty, let index = node.locals.last?.asInt, !list.renderedRange.contains(index), list.pinnedHeader?.row !== node { return true }
            node = list
        }
        return false
    }
}
#endif
