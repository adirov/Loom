#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry
import LoomNavigation

public typealias LoomAccessibilitySubrole = LoomNavigation.LoomAccessibilitySubrole

public enum LoomRedrawMarks {
    public static var show: (Bool) -> Void = { _ in }
    static let shownAtStart = ProcessInfo.processInfo.environment["LOOM_GPUI_DAMAGE"] == "1"
}

public struct LoomHostAccessibility {
    public var role: String?
    public var label: String?
    public var value: Any?
    public var help: String?
    public var isSelected = false
    public var isEnabled = true
    public var actions: [(name: String, run: () -> Bool)] = []
    public var press: (() -> Bool)?
    public var showMenu: (() -> Bool)?
    public weak var parent: LoomHostView?
    public var isElement = true
    public var isFocused = false
    public var isSecure = false
    public var screenFrame: CGRect?
    public var children: [Any] = []
    public var adjust: ((_ up: Bool) -> Bool)?
    public var reveal: (() -> Bool)?
    public init() {}

    public func isWithheld(readsSensitive: Bool) -> Bool { LoomAccessibilityRole.isWithheld(role, readsSensitive: readsSensitive) }
}

@_spi(LoomDesktop) public final class LoomSpokenPart {
    public let read: () -> LoomHostAccessibility
    init(read: @escaping () -> LoomHostAccessibility) { self.read = read }
}

func inPaintOrder<Item>(_ items: [Item], _ depth: (Item) -> CGFloat) -> [Item] {
    guard items.contains(where: { depth($0) != 0 }) else { return items }
    return items.enumerated().sorted { (depth($0.element), $0.offset) < (depth($1.element), $1.offset) }.map(\.element)
}

public extension LoomView {
    func artworkImage(source: String, scale: CGFloat) -> LoomPixelImage? {
        guard scale > 0, let artwork = element(id: source) else { return nil }
        return surface.picture(of: artwork, in: artwork.frame.offsetBy(dx: artwork.style.offsetX, dy: artwork.style.offsetY), scale: scale)
    }

    static func glassPressTransform(size: CGSize, stretch: CGPoint) -> LoomTransform3D { LoomGlassTouchPlan.stretch(size: size, tracking: true, delta: stretch).transform }

    @discardableResult
    func pressGlass(id: String, transform: LoomTransform3D?, motion: LoomGlassPressMotion) -> Bool {
        guard !id.isEmpty, let desktop = surface as? LoomDesktopGlassPressSurface else { return false }
        surface.wakeForReading()
        guard let element = LoomExternalGlassPress.element(id: id, in: runtime.root, isCandidate: desktop.canPressGlass, hasHostedGlass: { MetalGlassLook.isGlass($0.style.backdrop) }) else { return false }
        return desktop.pressGlass(element, transform: transform, timing: motion.timing)
    }

    func setAccessibilityParent(_ parent: LoomHostView?) { accessibility.parent = parent }
    func setAccessibilityValue(_ value: Any?) {
        let previous = accessibility.value.map { String(describing: $0) }
        accessibility.value = value
        if previous != value.map({ String(describing: $0) }) { LoomHostMotion.requestFrame() }
    }
    func setAccessibilityHelp(_ help: String?) { describe(\.help, help) }
    func setAccessibilitySelected(_ selected: Bool) { describe(\.isSelected, selected) }
    func setAccessibilityEnabled(_ enabled: Bool) { describe(\.isEnabled, enabled) }

    private func describe<Value: Equatable>(_ part: WritableKeyPath<LoomHostAccessibility, Value>, _ value: Value) {
        guard accessibility[keyPath: part] != value else { return }
        accessibility[keyPath: part] = value
        LoomHostMotion.requestFrame()
    }

    func hostedAccessibilityChildren(of parts: [Any]) -> [Any]? {
        let list = activeHostedAccessibilityList
        func defaults() -> [Any] { list.map { $0.rows() + $0.supplementaryViews() } ?? parts }
        if let hostAccessibilityChildren { return hostAccessibilityChildren(defaults) ?? [] }
        return list == nil ? nil : defaults()
    }
    func shownOpacity(of element: Element) -> Double? { surface.shownOpacity(of: element) }
}

public extension LoomHostView {
    func isWithheldFromAccessibility(readsSensitive: Bool) -> Bool {
        var isDetached = false
        for view in sequence(first: self, next: \.viewAround) {
            let document = view as? LoomView
            if view !== self, !isDetached, document?.isAccessibilityHidden == true, document?.hostAccessibilityChildren == nil { return true }
            if let spoken = document?.accessibility, spoken.isWithheld(readsSensitive: readsSensitive) || spoken.isSecure && view !== self { return true }
            if document?.hostAccessibilityParent != nil { isDetached = true }
            guard let page = view.superview as? LoomView else { continue }
            if let element = page.element(mounting: view) {
                if LoomFocusTraversal.isWithheld(element, readsSensitive: readsSensitive) { return true }
            } else if page.runtime.root.style.accessibilityRole == "sensitive", !readsSensitive { return true }
        }
        return false
    }
}

@_spi(LoomDesktop) public extension LoomHostView {
    var viewAround: LoomHostView? {
        superview ?? (self as? LoomView)?.documentLayer.flatMap { layer in sequence(first: layer, next: \.superlayer).first { $0.keeper != nil && ($0 is LoomViewLayer || $0.superlayer == nil) }?.keeper }
    }
}

extension LoomView: LoomFrameHost {
    public var frameScreenRate: Int? { window?.frameScreen?.frameRate }
    public func showsFrames(ignoringOcclusion: Bool) -> Bool { windowIsVisible(ignoringOcclusion: ignoringOcclusion) && !isHiddenOrHasHiddenAncestor && !bounds.isEmpty }
    public func makeDisplayLink(_ step: @escaping (LoomFrameTick) -> Void) -> LoomDisplayLink? { window?.frameScreen?.makeDisplayLink(step) }

    public func observeFrameWindow(_ window: LoomHostWindow, _ changed: @escaping () -> Void) -> () -> Void {
        let observations = LoomHostObservations()
        for name in LoomViewWindow.keyAndVisibilityNotifications + [LoomViewWindow.didChangeFrameScreenNotification] { observations.watch(name, of: window, changed) }
        let stop = LoomPlatformScreens.observe(changed)
        return {
            observations.stopAll()
            stop()
        }
    }
}

extension LoomHostView {
    func embeddedInHost(drawsOutsideFrame: Bool) -> LoomHost {
        if drawsOutsideFrame { masksToBounds = false }
        return self
    }
}

public extension SimpleLayer {
    func contentsAreFlipped() -> Bool { !hasFlippedSublayers }
}

public enum LoomMaterialWarmup {
    public static func warm(_ name: String, dark: Bool, behindWindow: Bool = false) {}
}

extension LoomView {
    func insetScrollers() {
        let insets = (top: scrollerInsets.top, bottom: scrollerInsets.bottom)
        guard insets.top != 0 || insets.bottom != 0 || insetsScrollers else { return }
        guard insetScrollersRuntime !== runtime || insetScrollersTop != insets.top || insetScrollersBottom != insets.bottom
            || insetScrollersChildGeneration != runtime.childGeneration
            || insetScrollersHierarchyGeneration != runtime.hierarchyGeneration else { return }
        insetsScrollers = insets.top != 0 || insets.bottom != 0
        func inset(_ element: Element) { if element.kind == .scroll { element.hostScrollerInsets = insets } }
        inset(runtime.root)
        runtime.root.forEachDescendant(inset)
        insetScrollersTop = insets.top
        insetScrollersBottom = insets.bottom
        insetScrollersChildGeneration = runtime.childGeneration
        insetScrollersHierarchyGeneration = runtime.hierarchyGeneration
        insetScrollersRuntime = runtime
    }

    func windowIsVisible(ignoringOcclusion: Bool) -> Bool {
        guard let window else { return false }
        return window.isVisible && !window.isMiniaturized && (ignoringOcclusion || window.isOccluded != true)
    }

    private var inactivePause: ((Element) -> Bool)? {
        guard pausesWhenInactive, let window, !window.isKeyWindow else { return nil }
        guard let id = inactivePauseRootId else { return { _ in true } }
        return { sequence(first: $0) { $0.layoutParent }.contains { $0.style.id == id } }
    }

    @_spi(LoomDesktop) public func pausedLoops() -> ((Element) -> Bool)? {
        guard documentLayer != nil else { return inactivePause }
        guard let mount = viewAround as? LoomLayerView, let document = mount.superview as? LoomView, let holder = mount.hosted.hostedMount?.element else { return nil }
        return document.pausedLoops()?(holder) == true ? { _ in true } : nil
    }

    func inactivePauseChanged() { if let window { LoomHostMotion.requestFrame(in: window) } }

    func followsKeyWindow() {
        guard let window else { return windowObservations.stopAll() }
        for name in LoomViewWindow.keyAndVisibilityNotifications {
            windowObservations.watch(name, of: window) { [weak self] in
                guard let self else { return }
                refreshInlinePlayback()
                if pausesWhenInactive, LoomViewWindow.keyNotifications.contains(name) { inactivePauseChanged() }
            }
        }
        windowObservations.watch(LoomPresentedWindow.willCloseNotification, of: window) { [weak self] in self?.runtime.endTimers() }
    }
}

public extension LoomHostedLayer {
    var layer: SimpleLayer { mountLayer as? SimpleLayer ?? SimpleLayer() }
}

public final class LoomContentLayer {
    public var zPosition: CGFloat = 0 { didSet { if zPosition != oldValue { LoomHostMotion.requestFrame() } } }
}

public extension LoomHostView {
    var clipsToBounds: Bool {
        get { masksToBounds }
        set { masksToBounds = newValue }
    }

    enum LayerContentsRedrawPolicy { case duringViewResize }
    var layerContentsRedrawPolicy: LayerContentsRedrawPolicy {
        get { .duringViewResize }
        set {}
    }
}

public extension LoomView {
    @discardableResult
    func pressScale(_ element: Element, on: Bool) -> Bool {
        let scaling = LoomPressFeedback.scaling(of: element, pressed: on, allowed: Self.allowsPressScaling)
        guard scaling != .none else { return false }
        if scaling == .animated { surface.press(element, on) }
        return true
    }

    func setPointerRoll(_ roll: Double, reference: String) { surface.setPointerRoll(roll, reference: reference) }
    func pointerState(of id: String) -> LoomPointerState? { element(id: id).flatMap(surface.pointerState) }
    func pointerPosesChanged() { callPointerObservers() }

    @discardableResult func dragFiles(_ paths: [String], picture: (image: LoomPixelImage, frame: CGRect)? = nil) -> Bool { surface.dragFiles(paths, picture: picture) }
}

@_spi(LoomDesktop) extension LoomView {
    public func pressOutsideGlass(_ element: Element, at point: CGPoint) {
        releaseOutsideGlass(animated: false)
        guard case .outside = LoomGlassTouchPlan.answer(to: element), let externalGlassPress else { return }
        outsideGlassTouch = LoomGlassPull(on: element, at: point, press: externalGlassPress)
    }

    public func dragOutsideGlass(to point: CGPoint) { outsideGlassTouch?.drag(to: point) }

    public func releaseOutsideGlass(animated: Bool = true) {
        let touch = outsideGlassTouch
        outsideGlassTouch = nil
        touch?.end(animated: animated)
    }
}

public extension LoomHostedArtwork {
    func containsPointer(exposed: Bool = true) -> Bool {
        let layers = Array(sequence(first: layer, next: \.superlayer))
        guard let host, let window = host.window, let holder = layers.last?.hostView else { return false }
        let location = window.mouseLocationOutsideOfEventStream, frame = layers.reduce(layer.bounds) { $0.offsetBy(dx: $1.frame.minX, dy: $1.frame.minY) }
        guard host.convert(host.bounds, to: nil).contains(location), holder.convert(frame, to: nil).contains(location) else { return false }
        return !exposed || window.root.hitTest(location)?.isDescendant(of: host) == true
    }

    func hosted(in host: LoomHostView?) { mount(in: host) }
}

extension LoomViewWindow {
    static let keyNotifications = [didBecomeKeyNotification, didResignKeyNotification]
    static let keyAndVisibilityNotifications = keyNotifications + [didChangeOcclusionStateNotification, didMiniaturizeNotification, didDeminiaturizeNotification]
}

public extension LoomViewWindow {
    var colorSpace: LoomColorSpace? { LoomRasterSpace.sRGB }
}

public extension LoomColorSpace {
    var cgColorSpace: LoomColorSpace? { self }
}

#endif
