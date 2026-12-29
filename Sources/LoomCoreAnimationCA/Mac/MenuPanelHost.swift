import AppKit
import LoomCore
import LoomGeometry

public final class LoomMenuPanel: LoomPresentationSlot {
    public protocol Viewport { var menuVisibleFrame: CGRect { get } }
    public static let identifier = NSUserInterfaceItemIdentifier("loom.menu.panel")

    public typealias Backdrop = LoomMenuBackdrop
    public typealias Shadow = LoomMenuShadow

    public static let cornerRadius: CGFloat = LoomMenuSubtree.cornerRadius
    public static let appearScale: CGFloat = LoomMenuBubble.appearScale
    public static let submenuAppearScale: CGFloat = LoomMenuSubtree.submenuAppearScale
    public static let fadeDuration: Double = LoomMenuBubble.fadeDuration
    public static var motion: LoomMenuMotion?

    package static var dismissDuration: Double { motion?.hide ?? fadeDuration }
    package static var dismissTiming: CAMediaTimingFunction? { motion?.hide == nil ? nil : CAMediaTimingFunction(name: .linear) }

    package static func runDismiss(_ fade: () -> Void, completion: @escaping () -> Void) {
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = dismissDuration
            if let timing = dismissTiming { context.timingFunction = timing }
            fade()
        }, completionHandler: completion)
    }

    public static var supportsGlass: Bool {
        glassClass != nil
    }

    private static var glassClass: NSView.Type? {
        #if arch(x86_64)
        return nil
        #else
        guard let cls = NSClassFromString("NSGlassEffectView") as? NSView.Type else { return nil }
        let setters = ["setStyle:", "setCornerRadius:", "setTintColor:", "setContentView:"]
        return setters.allSatisfy { cls.instancesRespond(to: NSSelectorFromString($0)) } ? cls : nil
        #endif
    }

    public let content: NSView
    public let radius: CGFloat
    private let look: LoomMenuPanelLook
    private let effect: NSView?
    private let glassClip: NSView?
    private let fill = LoomLayerSlot(interactive: true).view
    private let contentHost: NSView?
    private let shadowLayer: LoomMenuShadowLayer?
    private let rimLayer = CALayer()
    private let hairlineLayer = CALayer()
    private let hasRim: Bool

    public var backdrop: Backdrop { look.backdrop }
    public var materialView: NSView? { effect }

    public var clipsContentHitsToReveal = false

    public var bodyRect: NSRect? { didSet { if oldValue != bodyRect { relayout() } } }
    public var backdropRect: NSRect? { didSet { if oldValue != backdropRect { relayout() } } }

    public init(content: NSView, backdrop: Backdrop, dark: Bool, fill color: CGColor, glassTint: CGColor? = nil, scale: CGFloat = 2, cornerRadius: CGFloat = LoomMenuPanel.cornerRadius, rim: Bool = true, shadow: Shadow? = .menu, glassHostsContent: Bool = true, rasterizesVeil: Bool = true) {
        self.content = content
        self.radius = cornerRadius
        self.hasRim = rim
        self.shadowLayer = shadow.map { LoomMenuShadowLayer(radius: $0.radius, opacity: $0.opacity, drop: $0.drop) }
        let glass = backdrop == .glass ? LoomMenuPanel.makeGlass(cornerRadius: cornerRadius) : nil
        if let glassTint { glass?.setValue(glassTint.native, forKey: "tintColor") }
        look = LoomMenuPanelLook(backdrop, hasGlass: glass != nil, dark: dark, scale: scale, glassHostsContent: glassHostsContent, rasterizesVeil: rasterizesVeil)
        let appearance = NSAppearance.loom(dark: dark)
        switch look.backdrop {
        case .glass:
            effect = glass
        case .blur:
            let visual = NSVisualEffectView(frame: .zero)
            visual.wantsLayer = true
            visual.state = .active
            visual.blendingMode = .behindWindow
            visual.material = .menu
            visual.autoresizingMask = []
            effect = visual
        case .veil:
            effect = nil
        }
        effect?.appearance = appearance
        glassClip = look.backdrop == .glass ? LoomLayerSlot(interactive: true).view : nil
        contentHost = look.hostsContentInGlass ? LoomLayerSlot(interactive: true).view : nil
        super.init(frame: .zero)
        route = { [weak self] hit, point in
            guard let self else { return hit }
            guard self.clipsContentHitsToReveal, hit === self.content || hit.isDescendant(of: self.content) else { return hit }
            let local = self.view.convert(point, from: self.view.superview)
            switch LoomMenuPanelLayout.hit(at: local, body: self.bodyRect, backdrop: self.backdropRect, glass: self.backdrop == .glass,
                                           revealed: self.content.layer?.mask?.presentation()?.frame.contains(self.content.convert(local, from: self.view)) != false) {
            case .content:
                return hit
            case .panel:
                return self.view
            case .siblings:
                for sibling in self.view.subviews.reversed() where sibling !== self.content && !self.content.isDescendant(of: sibling) {
                    if let fallback = sibling.hitTest(local) { return fallback }
                }
                return self.view
            }
        }
        view.identifier = Self.identifier
        view.autoresizesSubviews = false
        fill.autoresizesSubviews = false
        glassClip?.autoresizesSubviews = false
        contentHost?.autoresizesSubviews = false
        fill.layer?.isOpaque = false
        fill.layer?.backgroundColor = color
        if let effect, let glassClip {
            glassClip.wantsLayer = true
            glassClip.layer?.masksToBounds = true
            glassClip.addSubview(effect)
            view.addSubview(glassClip)
        } else if let effect {
            view.addSubview(effect)
        }
        if let contentHost, let effect {
            contentHost.wantsLayer = true
            contentHost.addSubview(fill)
            contentHost.addSubview(content)
            effect.setValue(contentHost, forKey: "contentView")
        } else {
            view.addSubview(fill)
            view.addSubview(content)
        }
        guard let layer else { return }
        if let shadowLayer { layer.insertSublayer(shadowLayer, at: 0) }
        if rim {
            for (sub, edge) in [(rimLayer, look.rim), (hairlineLayer, look.hairline)] {
                sub.borderWidth = edge.width
                sub.borderColor = CGColor(gray: edge.gray, alpha: edge.alpha)
                sub.zPosition = 1
                layer.addSublayer(sub)
            }
        }
        layer.isOpaque = false
        layer.shouldRasterize = look.rasterizes
        if let scale = look.rasterizationScale { layer.rasterizationScale = scale }
        for sub in [layer, glassClip?.layer, effect is NSVisualEffectView ? effect?.layer : nil, fill.layer, content.layer, rim ? rimLayer : nil, rim ? hairlineLayer : nil] {
            sub?.cornerRadius = cornerRadius
            if #available(macOS 10.15, *) { sub?.cornerCurve = .continuous }
        }
        layer.masksToBounds = false
        if #available(macOS 14.0, *) { view.clipsToBounds = false }
        if effect is NSVisualEffectView { effect?.layer?.masksToBounds = true }
        if look.clipsParts {
            for sub in [fill.layer, content.layer, rimLayer, hairlineLayer] { sub?.masksToBounds = true }
        }
        layer.backgroundColor = CGColor(gray: 0, alpha: 0.001)
    }

    public override func resize(from previous: CGSize) { relayout() }

    private func relayout() {
        let layout = LoomMenuPanelLayout(bounds: bounds, body: bodyRect, backdrop: backdropRect,
                                         clipsBackdrop: glassClip != nil, hostsContent: contentHost != nil)
        let shape = layout.shape
        glassClip?.frame = layout.backdrop
        effect?.frame = layout.effect
        contentHost?.frame = layout.contentHost
        fill.frame = layout.content
        content.frame = layout.content
        let outline = CGPath(roundedRect: shape, cornerWidth: radius, cornerHeight: radius, transform: nil)
        LoomLayerTransaction.begin(animated: false)
        shadowLayer?.update(shape: outline, in: shape)
        if hasRim {
            rimLayer.frame = shape
            hairlineLayer.frame = layout.hairline
            hairlineLayer.cornerRadius = radius + look.hairline.outset
        }
        LoomLayerTransaction.commit()
    }

    package static func makeGlass(cornerRadius: CGFloat) -> NSView? {
        guard let cls = glassClass else { return nil }
        let glass = cls.init(frame: .zero)
        glass.setValue(0, forKey: "style")
        glass.setValue(cornerRadius, forKey: "cornerRadius")
        glass.wantsLayer = true
        return glass
    }

    public func animateAppearance(anchor: NSPoint, fromScale: CGFloat = LoomMenuPanel.appearScale) {
        guard let selfLayer = layer else { return }
        let pivot = LoomMenuPlacement.appearanceOrigin(anchor: anchor, bounds: bounds, anchorPoint: selfLayer.anchorPoint, flipped: view.superview?.isFlipped ?? selfLayer.isGeometryFlipped)
        let growth = LoomMenuGrowth(LoomMenuBubble(fromScale: fromScale, restingRadius: selfLayer.cornerRadius, size: frame.size), about: pivot, look: look)
        LoomMenuLayerAnimation.animateAppearance(layer: selfLayer, sublayers: [effect is NSVisualEffectView ? effect?.layer : nil, fill.layer, content.layer, rimLayer].compactMap { $0 }, hairline: hairlineLayer, growth: growth, look: look)
    }

    public func animateUnfold(anchor: NSPoint, duration: Double) {
        let shape = backdropRect ?? bounds
        let reveal = LoomMenuPanel.motion?.reveal ?? LoomMenuReveal(nil)
        let point = CGPoint(x: anchor.x, y: bounds.height - anchor.y)
        guard let selfLayer = layer, let plan = reveal.plan(anchor: point, shape: shape, duration: duration) else { return }
        let views: [NSView] = [fill, content, effect is NSVisualEffectView ? effect : nil].compactMap { $0 }
        var targets: [(layer: CALayer, size: CGSize, local: (CGRect) -> CGRect)] = views.compactMap { view in view.layer.map { ($0, view.bounds.size, { rect in view.convert(rect, from: self.view) }) } }
        if hasRim { targets += [rimLayer, hairlineLayer].map { sublayer in let frame = sublayer.frame; return (sublayer, frame.size, { rect in rect.offsetBy(dx: -frame.minX, dy: -frame.minY) }) } }
        let fade = plan.fade.map { (starts: $0.starts, ends: $0.ends) }
        LoomMenuLayerAnimation.animateUnfold(layer: selfLayer, shadow: shadowLayer, shape: shape, rects: plan.rects, fractions: plan.fractions, opacities: plan.opacities, fade: fade, fillColor: fill.layer?.backgroundColor, targets: targets, radius: radius, duration: duration)
    }

    public static func unfold(_ fraction: Double, within share: Double) -> Double {
        LoomMenuReveal.unfold(fraction, within: share)
    }

    public func animateShow(anchor: NSPoint, fromScale: CGFloat = LoomMenuPanel.appearScale) {
        if let show = LoomMenuPanel.motion?.show {
            animateUnfold(anchor: anchor, duration: show)
        } else {
            animateAppearance(anchor: anchor, fromScale: fromScale)
        }
    }
}

public final class LoomMenuSurface {
    public static let inset = LoomMenuPlacement.inset
    public let panel: LoomMenuPanel
    package let slot = LoomLayerSlot(interactive: true)

    public init(panel: LoomMenuPanel) {
        self.panel = panel
        slot.view.layer?.isOpaque = false
        slot.view.layer?.masksToBounds = false
        slot.view.autoresizesSubviews = false
        slot.view.addSubview(panel.view)
        slot.onResize = { [weak panel] size in
            panel?.frame = LoomMenuPlacement.panelFrame(in: size)
        }
        slot.passThroughBackground = true
    }

    public var frame: CGRect {
        get { slot.view.frame }
        set { slot.view.frame = newValue }
    }

    package func dismiss(completion: @escaping () -> Void) {
        slot.ignoreHits = true
        LoomMenuPanel.runDismiss({ slot.view.animator().alphaValue = 0 }) {
            self.slot.view.removeFromSuperview()
            completion()
        }
    }
}

extension LoomMenuSurface {
    package convenience init(content: NSView, style: (backdrop: LoomMenuPanel.Backdrop, dark: Bool, fill: CGColor, radius: CGFloat, rim: Bool), size: CGSize, scale: CGFloat) {
        content.setAccessibilityRole(.menu)
        let panel = LoomMenuPanel(content: content, backdrop: style.backdrop, dark: style.dark, fill: style.fill, scale: scale, cornerRadius: style.radius, rim: style.rim,
                                  shadow: .under(style.backdrop, supportsGlass: LoomMenuPanel.supportsGlass))
        self.init(panel: panel)
        frame = CGRect(origin: .zero, size: LoomMenuPlacement.surfaceSize(content: size))
        panel.view.addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: panel.view, userInfo: nil))
    }

    package func contains(_ screenPoint: CGPoint) -> Bool {
        panel.bounds.contains(panel.view.point(fromScreen: screenPoint))
    }

    package func fadeIn() {
        panel.layer?.add(LoomMenuLayerAnimation.fade(), forKey: "opacity")
    }

    static func appear(_ container: NSView, menu: CGRect, frame: CGRect, cursor: CGPoint) {
        guard let layer = container.layer else { return }
        let growth = LoomTopPanelGrowth(menu: menu, frame: frame, cursor: cursor, bounds: container.bounds, anchorPoint: layer.anchorPoint, flipped: container.superview?.isFlipped ?? false)
        LoomMenuLayerAnimation.animateTopPanelAppear(layer, growth: growth)
    }
}

public final class LoomMenuWindow: NSPanel {
    private weak var previousMain: NSWindow?
    private var tookMain = false
    private weak var dismissalOwner: NSWindow?
    private weak var topPanel: NSView?

    public override var canBecomeKey: Bool { false }
    public override var canBecomeMain: Bool { true }

    package func show(asMain: Bool, currentMain: NSWindow? = NSApp.mainWindow) {
        if asMain { previousMain = currentMain }
        orderFront(nil)
        if asMain {
            tookMain = true
            makeMain()
        }
    }

    package func dismiss(over owner: LoomHostWindow?, animated: Bool) {
        ignoresMouseEvents = true
        dismissalOwner = owner as? NSWindow
        guard animated else { return finishDismissal() }
        if screen == nil { return DispatchQueue.main.asyncAfter(deadline: .now() + LoomMenuPanel.dismissDuration) { self.finishDismissal() } }
        LoomMenuPanel.runDismiss({ animator().alphaValue = 0 }) { self.finishDismissal() }
    }

    package func finishDismissal(active: Bool = NSApp.isActive, currentMain: NSWindow? = NSApp.mainWindow, key: NSWindow? = NSApp.keyWindow) {
        let candidate: (NSWindow?) -> LoomMenuWindowDismissalPolicy.Candidate? = { window in
            window.map { .init(isSelf: $0 === self, isVisible: $0.isVisible, canBecomeMain: $0.canBecomeMain) }
        }
        switch LoomMenuWindowDismissalPolicy.restoration(
            tookMain: tookMain,
            appActive: active,
            currentMainIsSelf: currentMain === self,
            currentMainVisible: currentMain?.isVisible == true,
            previousMain: candidate(previousMain),
            keyWindow: candidate(key)
        ) {
        case .previousMain: previousMain?.makeMain()
        case .keyWindow: key?.makeMain()
        case .none: break
        }
        tookMain = false
        (previousMain, dismissalOwner) = (nil, nil)
        orderOut(nil)
        contentView = nil
    }

    package static func finishDismissals(over owner: LoomHostWindow) {
        for case let window as LoomMenuWindow in NSApp.windows where window.dismissalOwner === owner {
            window.finishDismissal()
        }
    }

    package convenience init(over parent: LoomHostWindow?, dark: Bool) {
        self.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isReleasedWhenClosed = false
        level = max(.popUpMenu, (parent as? NSWindow)?.level ?? .popUpMenu)
        backgroundColor = .clear
        isOpaque = false
        hasShadow = false
        becomesKeyOnlyIfNeeded = true
        hidesOnDeactivate = false
        animationBehavior = .none
        colorSpace = (parent as? NSWindow)?.colorSpace ?? .sRGB
        appearance = NSAppearance.loom(dark: dark)
        let content = NSView(frame: .zero)
        content.autoresizesSubviews = false
        content.wantsLayer = true
        content.layer?.isOpaque = false
        contentView = content
    }

    package func add(_ surface: LoomMenuSurface) {
        contentView?.addSubview(surface.slot.view)
    }

    package func fit() {
        guard let content = contentView else { return }
        let views = content.subviews.map { (view: $0, frame: convertToScreen($0.frame)) }
        guard let fitted = LoomMenuPlacement.hostFrame(containing: views.map { $0.frame }), frame != fitted else { return }
        setFrame(fitted, display: false)
        for (view, rect) in views {
            view.frame = convertFromScreen(rect)
        }
    }

    package func addTopPanel(_ panel: LoomHost, frame: CGRect, inset: CGFloat, below surface: LoomMenuSurface) {
        guard let view = panel as? NSView else { return }
        let container = NSView(frame: convertFromScreen(frame))
        container.wantsLayer = true
        container.layer?.isOpaque = false
        let size = view.frame.size
        view.removeFromSuperview()
        view.frame = LoomMenuPlacement.topPanelContentFrame(in: frame, content: size, extra: inset)
        container.addSubview(view)
        contentView?.addSubview(container, positioned: .below, relativeTo: surface.slot.view)
        topPanel = container
    }

    package func moveTopPanel(to frame: CGRect) {
        topPanel?.frame = convertFromScreen(frame)
    }

    package func showTopPanel(menu: CGRect, frame: CGRect, cursor: CGPoint) {
        if let topPanel { LoomMenuSurface.appear(topPanel, menu: menu, frame: frame, cursor: cursor) }
    }

    package func isTopPanel(_ event: LoomInputEvent, view: LoomHost?) -> Bool {
        guard let view = view as? NSView, event.eventWindow === self else { return false }
        return contentView?.hitTest(event.locationInWindow)?.isDescendant(of: view) ?? false
    }

    package func takes(_ event: LoomInputEvent) -> Bool { event.eventWindow === self }

    package func route(_ event: LoomInputEvent) -> LoomInputEvent? {
        guard let event = event as? NSEvent, event.window === self, let content = contentView else { return event }
        switch event.type {
        case .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .scrollWheel, .mouseMoved:
            if let hit = content.hitTest(event.locationInWindow), hit !== content, hit !== topPanel { return event }
        default:
            return event
        }
        let point = convertPoint(toScreen: event.locationInWindow)
        let number = NSWindow.windowNumber(at: point, belowWindowWithWindowNumber: windowNumber)
        guard let window = NSApp.window(withWindowNumber: number) else { return nil }
        let wheel = event.type == .scrollWheel
        let moved = wheel || event.type == .mouseMoved
        let mouse = NSEvent.mouseEvent(with: wheel ? .mouseMoved : event.type, location: window.convertPoint(fromScreen: point),
            modifierFlags: event.modifierFlags, timestamp: event.timestamp, windowNumber: number, context: nil,
            eventNumber: moved ? 0 : event.eventNumber, clickCount: moved ? 0 : event.clickCount, pressure: moved ? 0 : event.pressure)
        guard wheel else { return mouse }
        guard let source = event.cgEvent, let target = mouse?.cgEvent else { return nil }
        target.type = .scrollWheel
        for field: CGEventField in [.scrollWheelEventDeltaAxis1, .scrollWheelEventDeltaAxis2, .scrollWheelEventDeltaAxis3,
                                    .scrollWheelEventPointDeltaAxis1, .scrollWheelEventPointDeltaAxis2, .scrollWheelEventPointDeltaAxis3,
                                    .scrollWheelEventIsContinuous, .scrollWheelEventScrollPhase, .scrollWheelEventMomentumPhase, .scrollWheelEventScrollCount] {
            target.setIntegerValueField(field, value: source.getIntegerValueField(field))
        }
        for field: CGEventField in [.scrollWheelEventFixedPtDeltaAxis1, .scrollWheelEventFixedPtDeltaAxis2, .scrollWheelEventFixedPtDeltaAxis3] {
            target.setDoubleValueField(field, value: source.getDoubleValueField(field))
        }
        return NSEvent(cgEvent: target)
    }
}

package struct LoomMenuScreen {
    package let visibleFrame: CGRect, scale: CGFloat
    package var menuHeight: CGFloat { visibleFrame.height }
    package var menuWidth: CGFloat { visibleFrame.width }
    static func of(_ screen: NSScreen) -> Self { Self(visibleFrame: screen.visibleFrame, scale: screen.backingScaleFactor) }
    package static var main: LoomMenuScreen? { NSScreen.main.map(of) }
    package static var pointer: CGPoint { NSEvent.mouseLocation }
}

extension LoomHostWindow {
    package var menuScreen: LoomMenuScreen? {
        if let screen = (self as? NSWindow)?.screen { return .of(screen) }
        return (self as? LoomMenuPanel.Viewport).map { LoomMenuScreen(visibleFrame: $0.menuVisibleFrame, scale: backingScaleFactor) }
    }
    package var menuFrame: CGRect { frame }
    package func menuPoint(_ point: CGPoint) -> CGPoint { convertPoint(toScreen: point) }
    package var fillsScreen: Bool { (self as? NSWindow)?.styleMask.contains(.fullScreen) == true }
}

extension LoomHost {
    package var owningWindow: LoomHostWindow? { (self as? NSView)?.window }

    package var screenFrame: CGRect? {
        guard let view = self as? NSView, let window = view.window, let superview = view.superview else { return nil }
        return window.convertToScreen(superview.convert(view.frame, to: nil))
    }

    package func screenRect(_ rect: CGRect) -> CGRect {
        guard let view = self as? NSView, let window = view.window else { return rect }
        return window.convertToScreen(view.convert(rect, to: nil))
    }

    package func windowScreenRect(_ rect: CGRect) -> CGRect { screenRect(rect) }

    package func point(fromScreen point: CGPoint) -> CGPoint {
        guard let view = self as? NSView, let window = view.window else { return point }
        return view.convert(window.convertPoint(fromScreen: point), from: nil)
    }

    package func isInside(_ host: LoomHost) -> Bool {
        guard let view = self as? NSView, let other = host as? NSView else { return false }
        return view.isDescendant(of: other)
    }

    package func postLayoutChange() {
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }
}

package final class LoomMenuMonitor: LoomEventMonitor {
    private var attachment: NSKeyValueObservation?
    private var events: Any?
    private var observers: [NSObjectProtocol] = []
    private weak var parent: NSWindow?
    private let enablesMoves: Bool

    package init(over parent: LoomHostWindow?, source: LoomHost?, crossings: Bool, owns: @escaping (LoomHostWindow) -> Bool, handle: @escaping (LoomInputEvent) -> LoomInputEvent?,
                 sourceMoved: @escaping () -> Void, closeAll: @escaping () -> Void, close: @escaping () -> Void) {
        let parent = parent as? NSWindow
        self.parent = parent
        enablesMoves = parent?.acceptsMouseMovedEvents == false
        if enablesMoves { parent?.acceptsMouseMovedEvents = true }
        var mask: NSEvent.EventTypeMask = [.keyDown, .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .mouseMoved, .scrollWheel]
        if crossings { mask.formUnion([.mouseEntered, .mouseExited]) }
        attachment = source?.appKitView?.observe(\.window, options: [.new]) { _, _ in sourceMoved() }
        events = NSEvent.addLocalMonitorForEvents(matching: mask) { handle($0) as? NSEvent }
        let center = NotificationCenter.default
        if let parent {
            let origin = parent.frame.origin
            observers.append(center.addObserver(forName: NSWindow.didMoveNotification, object: parent, queue: .main) { [weak parent] _ in
                if let parent, parent.frame.origin != origin { closeAll() }
            })
            observers.append(center.addObserver(forName: NSWindow.didResignKeyNotification, object: parent, queue: .main) { _ in
                if NSApp.keyWindow.map(owns) != true { closeAll() }
            })
            observers.append(center.addObserver(forName: NSWindow.willCloseNotification, object: parent, queue: .main) { _ in close() })
        }
        observers.append(center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { _ in closeAll() })
    }

    package func cancel() {
        if let events { NSEvent.removeMonitor(events) }
        events = nil; attachment = nil
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        if enablesMoves { parent?.acceptsMouseMovedEvents = false }
        parent = nil
    }

    deinit { cancel() }

    package static func followPress(_ event: LoomInputEvent, _ decide: @escaping (_ sameButton: Bool, _ drag: Bool, _ up: Bool) -> (swallows: Bool, ends: Bool)) {
        guard let button = (event as? NSEvent)?.buttonNumber else { return }
        var monitor: Any?
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown, .leftMouseUp, .rightMouseUp, .otherMouseUp, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged]) { next in
            let decision = decide(next.buttonNumber == button,
                                  [.leftMouseDragged, .rightMouseDragged, .otherMouseDragged].contains(next.type),
                                  [.leftMouseUp, .rightMouseUp, .otherMouseUp].contains(next.type))
            if decision.ends {
                if let monitor { NSEvent.removeMonitor(monitor) }
                monitor = nil
            }
            return decision.swallows ? nil : next
        }
    }
}
