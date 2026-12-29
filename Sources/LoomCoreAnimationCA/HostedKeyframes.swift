import AppKit
import LoomCore
import LoomCoreAnimation

public enum LoomHostedKeyframes {
    public static let tracks: [String] = LoomHostedKeyframePlan.tracks
    public static let strokeMaskName = LoomHostedKeyframePlan.strokeMaskName

    private static func objects(_ samples: LoomHostedKeyframePlan.Samples, color: ((Double) -> CGColor)?) -> [Any] {
        switch samples {
        case let .numbers(numbers): return numbers.map { NSNumber(value: $0) }
        case let .points(points): return points.map { NSValue(point: $0) }
        case let .sizes(sizes): return sizes.map { NSValue(rect: CGRect(origin: .zero, size: $0)) }
        case let .transforms(transforms): return transforms.map { NSValue(caTransform3D: CATransform3D($0)) }
        case let .colors(progress): return color.map { progress.map($0) } ?? []
        case let .stops(stops): return stops.map(locations)
        }
    }

    private static func locations(_ stops: [Double]) -> [NSNumber] { stops.map { NSNumber(value: $0) } }

    private static func strokeMask(_ stroke: LoomHostedKeyframePlan.Stroke, on layer: CALayer) -> CAShapeLayer? {
        guard layer.mask == nil || layer.mask?.name == strokeMaskName, layer.bounds.width > 0,
              let path = LoomPathData.path(stroke.path) else { return nil }
        let scale = stroke.scale(width: layer.bounds.width)
        let scaled = CGMutablePath()
        scaled.addPath(path, transform: CGAffineTransform(scaleX: scale, y: scale))
        let shape = CAShapeLayer()
        shape.name = strokeMaskName
        shape.frame = layer.bounds
        shape.path = scaled
        shape.fillColor = nil
        shape.strokeColor = CGColor(gray: 0, alpha: 1)
        shape.lineWidth = CGFloat(stroke.lineWidth) * scale
        shape.lineCap = .round
        shape.lineJoin = .round
        return shape
    }

    @discardableResult
    public static func run(_ value: Value, on layer: CALayer, key: String, timing: CAMediaTimingFunction? = nil, color: ((Double) -> CGColor)? = nil, completion: (() -> Void)? = nil) -> Bool {
        let gradient = layer as? CAGradientLayer
        let surface: LoomHostedSurface = gradient.map { LoomHostedSurface.gradient(stops: $0.colors?.count) } ?? (layer is CAShapeLayer ? .shape : .plain)
        guard let plan = LoomHostedKeyframePlan(value, on: surface, colored: color != nil) else { return false }
        if let gradient { plan.applyGradient(end: { gradient.endPoint = $0 }, stops: { gradient.locations = locations($0) }) }
        let stroke = plan.strokeMask { strokeMask($0, on: layer) }
        guard stroke.valid else { return false }
        let mask = stroke.mask
        let timeline = timing ?? plan.timeline.map(LoomCurve.timingFunction)
        let curves = LoomKeyframeTiming(plan.frames)
        let now = CACurrentMediaTime()
        let isolated = mask != nil || timeline != nil
        if isolated {
            LoomLayerTransaction.begin(animated: false)
            if let timeline { CATransaction.setAnimationTimingFunction(timeline) }
        }
        defer { if isolated { LoomLayerTransaction.commit() } }
        for (index, channel) in plan.channels.enumerated() {
            let host: CALayer = channel.track == "strokeEnd" ? (mask ?? layer) : layer
            let values = objects(channel.samples, color: color)
            let animation = CAKeyframeAnimation(keyPath: channel.keyPath)
            animation.values = values
            if let times = plan.frames.times(for: values.count) { animation.keyTimes = locations(times) }
            animation.calculationMode = .linear
            animation.timingFunction = timeline
            if timeline == nil { animation.timingFunctions = curves.functions(for: channel.track, values: values.count) }
            animation.isAdditive = channel.additive
            animation.duration = plan.frames.duration
            if plan.startsLater { animation.beginTime = host.convertTime(plan.frames.since ?? now, from: nil) + plan.frames.delay }
            animation.fillMode = CAMediaTimingFillMode(before: plan.startsLater, after: plan.keeps)
            if plan.keeps { animation.isRemovedOnCompletion = false }
            if index == plan.channels.count - 1, let completion { animation.delegate = LoomAnimationCompletion { _ in completion() } }
            host.add(animation, forKey: plan.name(of: channel, key: key))
        }
        if let mask {
            layer.mask = mask
            guard let lifetime = plan.strokeMaskLifetime else { return true }
            DispatchQueue.main.asyncAfter(deadline: .now() + lifetime) { [weak layer, weak mask] in
                guard let layer, let mask, layer.mask === mask else { return }
                LoomLayerTransaction.begin(animated: false)
                layer.mask = nil
                LoomLayerTransaction.commit()
            }
        }
        return true
    }
}

public extension LoomHostedKeyframes {
    static func clip(_ layer: CALayer, size: CGSize, style: LoomRecord) {
        guard let plan = LoomHostedClipPlan(style, size: size) else { return }
        let mask = layer.mask as? LoomPathMask ?? LoomPathMask()
        let path = LoomCornerRadii(fitted: plan.corners).path(CGRect(origin: .zero, size: size))
        if path == mask.path && plan.duration > 0 { return }
        let from = mask.presentation()?.path ?? mask.path
        mask.removeAnimation(forKey: "path")
        mask.path = path
        if layer.mask !== mask { layer.mask = mask }
        if let from, from != path, let curve = plan.curve {
            mask.add(curve.animation(keyPath: "path", from: from, to: path), forKey: "path")
        }
    }

    static func transition(_ spec: LoomRecord, on layer: CALayer, key: String) {
        guard let fade = LoomHostedFade(spec) else { return }
        let transition = CATransition()
        transition.type = .fade
        transition.duration = fade.duration
        transition.timingFunction = fade.timing.map(LoomCurve.timingFunction)
        layer.add(transition, forKey: key)
    }

    static func sequence(_ spec: LoomRecord, frames: [CGImage], on layer: CALayer, key: String) {
        layer.removeAnimation(forKey: key)
        guard let pictures = LoomHostedPictures(spec, count: frames.count) else { layer.contents = nil; return }
        layer.contents = frames[pictures.shown]
        guard let playback = pictures.playback else { return }
        let animation = CAKeyframeAnimation("contents", values: frames, seconds: playback.duration, mode: .discrete)
        if playback.repeats {
            animation.repeatCount = .infinity
            animation.isRemovedOnCompletion = false
        }
        if let since = playback.since {
            animation.beginTime = layer.convertTime(since, from: nil)
        }
        if let offset = playback.offset { animation.timeOffset = offset }
        layer.add(animation, forKey: key)
    }
}

public extension LoomModifierFlags {
    init(_ flags: NSEvent.ModifierFlags) { self.init(rawValue: flags.rawValue) }
}

public extension LoomEventPhase {
    init(_ phase: NSEvent.Phase) { self.init(rawValue: phase.rawValue) }
}

public extension LoomEventKind {
    init(_ type: NSEvent.EventType) {
        self = LoomEventKind(rawValue: LoomInputEventsPolicy.kindCode(rawValue: Int(type.rawValue))) ?? .other
    }

    static func mask(_ wanted: Set<LoomEventKind>) -> NSEvent.EventTypeMask {
        LoomInputEventsPolicy.eventTypes(for: Set(wanted.map(\.rawValue))).reduce(into: NSEvent.EventTypeMask()) {
            if let type = NSEvent.EventType(rawValue: UInt($1)) { $0.insert(NSEvent.EventTypeMask(type: type)) }
        }
    }
}

extension NSEvent: LoomInputEvent {
    public var eventKind: LoomEventKind { LoomEventKind(type) }
    public var eventWindow: LoomHostWindow? { window }
    public var eventPhase: LoomEventPhase { LoomEventPhase(phase) }
    public var eventMomentum: LoomEventPhase { LoomEventPhase(momentumPhase) }
    public var eventModifiers: LoomModifierFlags { LoomModifierFlags(modifierFlags) }

    public var rawScrollDelta: (x: Double, y: Double, count: Int) {
        guard let source = cgEvent else { return (Double(scrollingDeltaX), Double(scrollingDeltaY), 0) }
        return (Double(source.getIntegerValueField(.scrollWheelEventPointDeltaAxis2)), Double(source.getIntegerValueField(.scrollWheelEventPointDeltaAxis1)), Int(source.getIntegerValueField(.scrollWheelEventScrollCount)))
    }
}

private final class EventMonitor: LoomEventMonitor {
    private var token: Any?

    init(_ token: Any?) { self.token = token }

    func cancel() {
        guard let token else { return }
        self.token = nil
        NSEvent.removeMonitor(token)
    }

    deinit { cancel() }
}

private final class NotificationMonitor: LoomEventMonitor {
    private let center: NotificationCenter
    private var tokens: [NSObjectProtocol] = []
    private var restore: (() -> Void)?

    init(_ center: NotificationCenter = .default, restore: (() -> Void)? = nil) { (self.center, self.restore) = (center, restore) }

    func observe(_ names: [Notification.Name], of object: AnyObject? = nil, on queue: OperationQueue? = nil, _ action: @escaping (Notification) -> Void) {
        tokens += names.map { center.addObserver(forName: $0, object: object, queue: queue, using: action) }
    }

    func cancel() {
        tokens.forEach(center.removeObserver)
        tokens = []
        restore?()
        restore = nil
    }

    deinit { cancel() }
}

public extension LoomPointerCapture {
    static let system = LoomPointerCapture(lock: {
        NSCursor.hide()
        _ = CGAssociateMouseAndMouseCursorPosition(0)
    }, unlock: {
        _ = CGAssociateMouseAndMouseCursorPosition(1)
        NSCursor.unhide()
    })
}

public enum LoomHostCursor {
    public static func named(_ name: String) -> NSCursor? {
        guard let cursor = LoomCursorName(named: name) else { return nil }
        switch cursor {
        case .arrow: return .arrow
        case .pointingHand: return .pointingHand
        case .iBeam: return .iBeam
        case .iBeamVertical: return .iBeamCursorForVerticalLayout
        case .crosshair: return .crosshair
        case .openHand: return .openHand
        case .closedHand: return .closedHand
        case .resizeLeftRight: return .resizeLeftRight
        case .resizeUpDown: return .resizeUpDown
        case .resizeLeft: return .resizeLeft
        case .resizeRight: return .resizeRight
        case .resizeUp: return .resizeUp
        case .resizeDown: return .resizeDown
        case .operationNotAllowed: return .operationNotAllowed
        case .dragCopy: return .dragCopy
        case .dragLink: return .dragLink
        case .contextualMenu: return .contextualMenu
        case .disappearingItem: return .disappearingItem
        case .resizeNorthWestSouthEast: return system("_windowResizeNorthWestSouthEastCursor")
        case .resizeNorthEastSouthWest: return system("_windowResizeNorthEastSouthWestCursor")
        }
    }

    private static func system(_ selector: String) -> NSCursor? {
        let sel = NSSelectorFromString(selector)
        guard NSCursor.responds(to: sel) else { return nil }
        return NSCursor.perform(sel)?.takeUnretainedValue() as? NSCursor
    }
}

public enum LoomHostPasteboard {
    public static func copy(_ text: String) {
        let board = NSPasteboard.general
        board.clearContents()
        board.declareTypes([.string], owner: nil)
        board.setString(text, forType: .string)
    }
}

public struct LoomAppKitInput: LoomInputHost {
    public init() {}

    public var modifiers: LoomModifierFlags { LoomModifierFlags(NSEvent.modifierFlags) }

    public var reducesMotion: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
    public var reducesTransparency: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency }

    public func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor {
        let monitor = NotificationMonitor(NSWorkspace.shared.notificationCenter)
        monitor.observe([NSWorkspace.accessibilityDisplayOptionsDidChangeNotification], on: .main) { _ in action() }
        return monitor
    }

    public var isActive: Bool { NSApp?.isActive == true }
    public var eventTime: TimeInterval { NSApp?.currentEvent?.timestamp ?? LoomHostClock.now }

    public func hasModal(over window: LoomHostWindow) -> Bool {
        (window as? NSWindow)?.attachedSheet != nil || NSApp?.modalWindow != nil
    }

    public func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor {
        let window = window as? NSWindow, enablesMoves = window?.acceptsMouseMovedEvents == false
        if enablesMoves { window?.acceptsMouseMovedEvents = true }
        let monitor = NotificationMonitor { [weak window] in if enablesMoves { window?.acceptsMouseMovedEvents = false } }
        monitor.observe([NSWindow.didResignKeyNotification, NSWindow.willBeginSheetNotification, NSWindow.willCloseNotification, NSWindow.didMiniaturizeNotification],
                        of: window, on: .main) { _ in lost() }
        monitor.observe([NSWindow.didChangeOcclusionStateNotification], of: window, on: .main) { [weak window] _ in
            if window?.occlusionState.contains(.visible) != true { lost() }
        }
        monitor.observe([NSApplication.willResignActiveNotification, NSApplication.didResignActiveNotification, NSApplication.willTerminateNotification], on: .main) { _ in lost() }
        return monitor
    }

    public func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor {
        let monitor = NotificationMonitor()
        monitor.observe([NSApplication.didResignActiveNotification]) { _ in action() }
        return monitor
    }

    public func onKeyLoss(of window: LoomHostWindow, _ action: @escaping () -> Void) -> LoomEventMonitor {
        let monitor = NotificationMonitor()
        monitor.observe([NSWindow.didResignKeyNotification], of: window, on: .main) { _ in action() }
        return monitor
    }

    public func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor {
        EventMonitor(NSEvent.addLocalMonitorForEvents(matching: LoomEventKind.mask(kinds)) { consumes($0) ? nil : $0 })
    }
}

extension LoomNativeMotion {
    package func move(_ view: NSView, to frame: CGRect) {
        Self.animate(view, to: frame, duration: duration, timing: LoomCurve.timingFunction(timing))
    }

    private static func isFlipped(_ view: NSView) -> Bool { view.superview?.isFlipped ?? true }

    package func appear(_ view: NSView, springPivot: () -> CGPoint?) {
        guard let plan = entering(size: view.bounds.size, flipped: Self.isFlipped(view)) else { return }
        view.wantsLayer = true
        guard let layer = view.layer else { return }
        if let (offset, curve) = plan.slide { layer.add(curve.animation(keyPath: "position", from: NSValue(point: offset), to: NSValue(point: .zero), additive: true), forKey: Self.appearKey) }
        if let (scale, curve) = plan.scale {
            let from = Self.scaledTransform(scale.factor, size: layer.bounds.size, anchor: layer.anchorPoint, pivot: scale.aroundPivot ? springPivot() : nil)
            layer.add(curve.animation(keyPath: "transform", from: NSValue(caTransform3D: CATransform3D(from)), to: NSValue(caTransform3D: layer.transform)), forKey: Self.appearKey)
        }
        if let curve = plan.fade { layer.add(curve.animation(keyPath: "opacity", from: 0, to: layer.opacity), forKey: Self.appearOpacityKey) }
    }

    package static func move(_ view: NSView, to frame: CGRect, curve: LoomCurve?) {
        guard let curve, curve.duration > 0 else {
            view.frame = frame
            return
        }
        switch curve.kind {
        case .spring:
            view.wantsLayer = true
            guard let layer = view.layer else {
                view.frame = frame
                return
            }
            let from = layer.presentation() ?? layer
            let position = from.position
            let bounds = from.bounds
            LoomLayerTransaction.begin(animated: false)
            view.frame = frame
            LoomLayerTransaction.commit()
            layer.add(curve.animation(keyPath: "position", from: NSValue(point: position), to: NSValue(point: layer.position)), forKey: "position")
            layer.add(curve.animation(keyPath: "bounds", from: NSValue(rect: bounds), to: NSValue(rect: layer.bounds)), forKey: "bounds")
        case let .timing(name):
            animate(view, to: frame, duration: curve.duration, timing: curve.timingFunction(name))
        case let .bezier(a, b, c, d):
            animate(view, to: frame, duration: curve.duration, timing: CAMediaTimingFunction(controlPoints: Float(a), Float(b), Float(c), Float(d)))
        }
    }

    private static func animate(_ view: NSView, to frame: CGRect, duration: Double, timing: CAMediaTimingFunction) {
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = duration
            ctx.timingFunction = timing
            ctx.allowsImplicitAnimation = true
            view.animator().frame = frame
        }
    }

    package func leave(_ view: NSView, live: @escaping (NSView) -> Bool) {
        guard let layer = view.layer, let plan = leaving(size: view.bounds.size, flipped: Self.isFlipped(view)) else {
            view.removeFromSuperview()
            return
        }
        func retire(_ animation: CAAnimation, _ key: String) {
            animation.fillMode = .forwards
            animation.isRemovedOnCompletion = false
            layer.add(animation, forKey: key)
        }
        LoomLayerTransaction.begin()
        CATransaction.setCompletionBlock { [weak view] in
            guard let view else { return }
            if !live(view) { view.removeFromSuperview() }
            for key in Self.exitKeys { view.layer?.removeAnimation(forKey: key) }
        }
        if let (offset, curve) = plan.slide { retire(curve.animation(keyPath: "position", from: NSValue(point: .zero), to: NSValue(point: offset), additive: true), Self.retireSlideKey) }
        if let curve = plan.fade { retire(curve.animation(keyPath: "opacity", from: layer.presentation()?.opacity ?? layer.opacity, to: 0), Self.retireKey) }
        if let (factor, curve) = plan.scale {
            retire(curve.animation(keyPath: "transform", from: NSValue(caTransform3D: layer.transform), to: NSValue(caTransform3D: CATransform3D(Self.scaledTransform(factor, size: layer.bounds.size, anchor: layer.anchorPoint)))), Self.retireScaleKey)
        }
        LoomLayerTransaction.commit()
    }
}

public protocol LoomRowMotionHost: NSView {
    var renderMargins: (create: CGFloat, keep: CGFloat) { get set }
    var isRescaling: Bool { get }

    func rect(of element: Element) -> CGRect
    func nativeView(for element: Element) -> NSView?
    func rowImage(of layers: [CALayer], in frame: CGRect, relativeTo root: CALayer) -> CGImage?
}

public extension LoomRowMotionPolicy {
    var curve: CAMediaTimingFunctionName { CAMediaTimingFunctionName(rawValue: curveName) }
    var timing: CAMediaTimingFunction { CAMediaTimingFunction(name: curve) }
}

public final class LoomRowMotion {
    public typealias Policy = LoomRowMotionPolicy

    public static let positionKey = LoomRowMotionRuntimePlan.positionKey
    public static let boundsKey = LoomRowMotionRuntimePlan.boundsKey
    public static let enterKey = LoomRowMotionRuntimePlan.enterKey
    public static let clipKey = LoomRowMotionRuntimePlan.clipKey
    public static let innerKey = LoomRowMotionRuntimePlan.innerKey
    package static let fadeKey = LoomRowMotionRuntimePlan.fadeKey

    public let policy: Policy
    public var isActive: Bool { depth > 0 }

    public struct Target {
        public let layers: [CALayer]
        public var frame: CGRect
        public let isLayerless: Bool
        public let natives: [CALayer]
        public var hostedView: NSView?
        public var isClipping: Bool = false
        package var movesTogether = false, holdsRows = false
        package var followSlide: ((CABasicAnimation) -> Void)?
    }

    private var depth = 0
    private var captured: [AnyHashable: LoomRowCapture] = [:]
    private var ghosts: [AnyHashable: (image: CGImage, frame: CGRect)] = [:]
    private var fading: [AnyHashable: CALayer] = [:]
    private var pending = LoomRowMotionPlan(), began = 0.0
    private var keepMargin = LoomRowKeepMargin()
    public var scheduleRestore: (TimeInterval, @escaping () -> Void) -> Void = { delay, work in
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    public init(policy: Policy) { self.policy = policy }

    public func begin<Host: LoomRowMotionHost>(view: Host?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], targets: (Host, CALayer) -> [AnyHashable: Target]) {
        depth += 1
        guard depth == 1, let view, !view.isRescaling, let root = view.layer else { return }
        let targets = targets(view, root)
        guard !targets.isEmpty else { return }
        began = CACurrentMediaTime()
        let margins = view.renderMargins
        if let raised = keepMargin.raise(margins.keep, to: view.bounds.height) { view.renderMargins = (margins.create, raised) }
        func frames(of layers: [CALayer], including include: (CALayer) -> Bool = { _ in true }) -> [ObjectIdentifier: CGRect] {
            layers.reduce(into: [:]) { if include($1) { $0[ObjectIdentifier($1)] = Self.frame(of: $1, presented: true, in: root) } }
        }
        for (id, target) in targets {
            let drawnFrames = target.hostedView == nil && !target.movesTogether ? frames(of: target.layers) {
                LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: target.isLayerless, isFirst: $0 === target.layers.first)
            } : [:]
            var inner: [ObjectIdentifier: CGFloat] = [:]
            if target.hostedView == nil, reshaping.contains(id) {
                let motion = Self.innerMotion(presented: true, root: root)
                for layer in target.layers { motion.capture(layer, into: &inner) }
            }
            captured[id] = LoomRowCapture(frame: target.frame, wasClipping: target.isClipping, drawnFrames: drawnFrames, nativeFrames: frames(of: target.natives), inner: inner)
            if removing.contains(id), let image = Self.snapshot(target, root: root, in: view) {
                ghosts[id] = (image, target.frame)
            }
        }
    }

    public func end<Host: LoomRowMotionHost>(_ motion: LoomRowMotionPlan, view: Host?, targets: (Host, CALayer) -> [AnyHashable: Target]) {
        pending.merge(motion)
        depth -= 1
        guard depth == 0 else { return }
        defer {
            if let view { restoreKeepMargin(in: view) }
            captured.removeAll(keepingCapacity: true)
            ghosts.removeAll(keepingCapacity: true)
            pending = LoomRowMotionPlan()
        }
        let motion = pending
        guard LoomRowMotionRuntimePlan.shouldRunEnd(hasMotion: !motion.isEmpty, hasFading: !fading.isEmpty, rescaling: view?.isRescaling == true), let view, let root = view.layer else { return }
        let targets = targets(view, root)
        if !fading.isEmpty {
            for id in targets.keys { fading.removeValue(forKey: id)?.removeFromSuperlayer() }
            guard !motion.isEmpty else { return }
        }
        let down = LoomRowMotionRuntimePlan.verticalDirection(isFlipped: view.isFlipped)
        let held = motion.anchor.flatMap { anchor in
            targets[anchor].flatMap { target in
                captured[anchor]?.heldShift(to: target.frame, drawnBy: target.isLayerless && target.hostedView == nil ? target.layers : nil) { LoomLayerPresentation.owned($0) < self.began ? Self.frame(of: $0, presented: false, in: root) : nil }
            }
        } ?? 0
        func settled(_ layer: CALayer) -> CGRect? {
            Self.frame(of: layer, presented: false, in: root)?.offsetBy(dx: 0, dy: held)
        }
        LoomLayerTransaction.begin()
        for (id, target) in targets {
            let previous = captured[id]
            let destination = LoomRowMotionRuntimePlan.shiftedFrame(target.frame, held: held)
            let step = policy.step(of: id, in: motion, captured: previous, target: destination, hosted: target.hostedView != nil, down: down)
            let entering = step.entry.contains(.enters), fades = step.entry.contains(.fades)
            let movesParts = step.start != destination || destination.intersection(root.bounds).height > 0
            func drawnStart(of layer: CALayer) -> CGRect? { LoomLayerPresentation.owned(layer) < began ? previous?.drawnFrames[ObjectIdentifier(layer)] : nil }
            lazy var last = !target.holdsRows || previous?.drawnFrames.isEmpty != false ? nil : target.layers.compactMap { layer in drawnStart(of: layer).flatMap { from in settled(layer).map { (from: from, to: $0) } } }.max { $0.to.maxY < $1.to.maxY }
            func start(of layer: CALayer, _ old: CGRect) -> CGRect {
                guard movesParts, let last, let to = settled(layer), to.minY >= last.to.minY else { return old }
                return destination.offsetBy(dx: 0, dy: last.from.minY - last.to.minY)
            }
            for layer in target.layers {
                if motion.resizes, previous?.wasClipping == true, step.clipsFrom == nil, layer.mask?.name == Self.clipKey { layer.mask = nil }
                if let old = step.start {
                    if movesParts, let from = drawnStart(of: layer), let to = settled(layer) {
                        moveDrawnLayer(layer, from: from, to: to, in: root, resizes: motion.resizes)
                    } else {
                        animate(layer, from: start(of: layer, old), to: destination, root: root, entering: entering, resizes: motion.resizes)
                    }
                    if step.holdsParts, let previous, let to = settled(layer) {
                        holdInner(layer, start: drawnStart(of: layer)?.minY ?? (start(of: layer, old).minY + to.minY - destination.minY), end: to.minY, captured: previous.inner, root: root, shift: held)
                    }
                }
                if fades { fadeIn(layer) }
            }
            if let follow = target.followSlide, let distance = step.start.map({ $0.minY - destination.minY }), abs(distance) > 0.25,
               target.layers.contains(where: { layer in drawnStart(of: layer).map { abs($0.minY - (settled(layer)?.minY ?? 0) - distance) < 0.01 } ?? true }) {
                follow(Self.slide(from: CGPoint(x: 0, y: distance), duration: policy.duration, timing: policy.timing))
            }
            if let height = step.clipsFrom {
                for layer in target.layers { clip(layer, row: target.frame, from: height, down: down, root: root) }
            }
            for layer in target.natives {
                if let old = step.start {
                    if let from = step.entry.nativeStart(of: layer, in: previous), let to = settled(layer) {
                        move(layer, from: from, to: to, root: root)
                    } else {
                        animate(layer, from: start(of: layer, old), to: destination, root: root, entering: entering, resizes: false)
                    }
                }
                if fades { fadeIn(layer) }
            }
        }
        for (id, ghost) in ghosts where motion.fadeOut.contains(id) && targets[id] == nil {
            let layer = CALayer()
            layer.contents = ghost.image
            layer.contentsGravity = .resize
            layer.frame = ghost.frame
            layer.zPosition = 1
            fading.updateValue(layer, forKey: id)?.removeFromSuperlayer()
            root.addSublayer(layer)
            layer.opacity = 0
            fadeOutGhost(layer, id: id)
        }
        LoomLayerTransaction.commit()
    }

    private func fadeIn(_ layer: CALayer) {
        guard layer.opacity > 0 else { return }
        layer.add(Self.opacity(from: 0, to: layer.opacity < 1 ? nil : 1, duration: policy.duration), forKey: Self.fadeKey)
    }

    package static func cancelEntrance(of element: Element? = nil, in view: some LoomRowMotionHost, shownBy shown: [CALayer]?) {
        let layers = shown ?? element.map { renderLayers(in: $0) } ?? []
        let native = element.map { nativeLayers(in: $0, view: view, rowLayers: layers) } ?? []
        for layer in layers + native {
            for key in [fadeKey, positionKey, enterKey, boundsKey] { layer.removeAnimation(forKey: key) }
        }
    }

    private func fadeOutGhost(_ layer: CALayer, id: AnyHashable) {
        let animation = Self.opacity(from: 1, to: 0, duration: policy.duration)
        animation.delegate = LoomAnimationCompletion { [weak self, weak layer] _ in
            layer?.removeFromSuperlayer()
            if let self, self.fading[id] === layer { self.fading.removeValue(forKey: id) }
        }
        layer.add(animation, forKey: Self.fadeKey)
    }

    private static func opacity(from: Float, to: Float?, duration: Double) -> CABasicAnimation {
        let animation = CABasicAnimation("opacity", from: NSNumber(value: from), to: to.map(NSNumber.init(value:)), seconds: duration, curve: .init(name: .easeOut))
        animation.fillMode = .forwards
        return animation
    }

    private func clip(_ layer: CALayer, row: CGRect, from old: CGFloat, down: CGFloat, root: CALayer) {
        let reused = layer.mask?.name == Self.clipKey ? layer.mask : nil
        guard layer.mask == nil || reused != nil else { return }
        func region(_ height: CGFloat) -> CGRect {
            layer.convert(LoomRowCapture.clipRegion(of: row, height: height, down: down), from: root)
        }
        let start = region(old)
        let end = region(row.height)
        let mask = reused ?? CALayer()
        LoomLayerTransaction.begin(animated: false)
        mask.name = Self.clipKey
        mask.backgroundColor = NSColor.black.cgColor
        mask.frame = end
        layer.mask = mask
        LoomLayerTransaction.commit()
        let bounds = Self.boundsAnimation(from: CGRect(origin: .zero, size: start.size), to: CGRect(origin: .zero, size: end.size))
        let position = Self.positionAnimation(from: CGPoint(x: start.midX, y: start.midY), to: CGPoint(x: end.midX, y: end.midY))
        let group = CAAnimationGroup()
        group.animations = [bounds, position]
        group.duration = policy.duration
        group.timingFunction = policy.timing
        group.delegate = LoomAnimationCompletion { [weak layer, weak mask] finished in
            guard let layer, let mask, layer.mask === mask else { return }
            if finished || mask.animation(forKey: LoomRowMotion.clipKey) == nil { layer.mask = nil }
        }
        mask.removeAnimation(forKey: Self.clipKey)
        mask.add(group, forKey: Self.clipKey)
    }

    private func restoreKeepMargin(in view: some LoomRowMotionHost) {
        guard let restore = keepMargin.scheduleRestore() else { return }
        scheduleRestore(policy.duration) { [weak self, weak view] in
            guard let self, let keep = self.keepMargin.finish(restore, keep: view?.renderMargins.keep), let view else { return }
            view.renderMargins = (view.renderMargins.create, keep)
        }
    }

    private func animate(_ layer: CALayer, from old: CGRect, to new: CGRect, root: CALayer, entering: Bool, resizes: Bool) {
        guard let superlayer = layer.superlayer else { return }
        let sign = Self.axisSign(from: root, to: superlayer)
        let delta = (old.minY - new.minY) * sign
        move(layer, delta: NSMakePoint(0, delta), entering: entering)
        if resizes, !entering, layer.delegate is NSView, abs(old.height - new.height) > 0.25 {
            layer.removeAnimation(forKey: Self.boundsKey)
            let bounds = Self.boundsAnimation(from: NSMakeRect(layer.bounds.minX, layer.bounds.minY, layer.bounds.width, old.height), to: layer.bounds)
            bounds.duration = policy.duration
            bounds.timingFunction = policy.timing
            layer.add(bounds, forKey: Self.boundsKey)
        }
    }

    public func move(_ layer: CALayer, from old: CGRect, to new: CGRect, root: CALayer) {
        guard let superlayer = layer.superlayer else { return }
        let a = superlayer.convert(old, from: root).origin
        let b = superlayer.convert(new, from: root).origin
        move(layer, delta: CGPoint(x: a.x - b.x, y: a.y - b.y))
    }

    private func moveDrawnLayer(_ layer: CALayer, from old: CGRect, to new: CGRect, in root: CALayer, resizes: Bool) {
        guard let superlayer = layer.superlayer else { return }
        let path = LoomRowCapture.drawnPath(from: old, to: new, resizes: resizes, grows: resizes && layer.animation(forKey: "bounds") != nil)
        let from = superlayer.convert(path.from, from: root), to = superlayer.convert(path.to, from: root)
        if resizes { layer.removeAnimation(forKey: "position") }
        move(layer, delta: CGPoint(x: from.x - to.x, y: from.y - to.y))
    }

    private func move(_ layer: CALayer, delta: CGPoint, entering: Bool = false) {
        layer.removeAnimation(forKey: Self.positionKey)
        layer.removeAnimation(forKey: Self.enterKey)
        guard abs(delta.x) > 0.25 || abs(delta.y) > 0.25 else { return }
        layer.add(Self.slide(from: delta, duration: policy.duration, timing: policy.timing), forKey: entering ? Self.enterKey : Self.positionKey)
    }

    private static func boundsAnimation(from start: CGRect, to end: CGRect) -> CABasicAnimation {
        CABasicAnimation("bounds", from: NSValue(rect: start), to: NSValue(rect: end))
    }

    public static func positionAnimation(from start: CGPoint, to end: CGPoint) -> CABasicAnimation {
        CABasicAnimation("position", from: NSValue(point: start), to: NSValue(point: end))
    }

    public static func slide(from offset: CGPoint, duration: Double, timing: CAMediaTimingFunction) -> CABasicAnimation {
        let animation = positionAnimation(from: offset, to: .zero)
        animation.isAdditive = true
        animation.duration = duration
        animation.timingFunction = timing
        return animation
    }

    public static func verticalKeyframes(values: [NSValue], keyTimes: [NSNumber], duration: Double) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation("position", values: values, times: keyTimes, seconds: duration)
        animation.isAdditive = true
        return animation
    }

    public static func glide(values: [CGFloat], keyTimes: [NSNumber], beginTime: Double, duration: Double) -> CAKeyframeAnimation {
        let animation = verticalKeyframes(values: values.map { NSValue(point: NSMakePoint(0, $0)) }, keyTimes: keyTimes, duration: duration)
        animation.fillMode = .both
        animation.isRemovedOnCompletion = false
        animation.beginTime = beginTime
        return animation
    }

    private static func innerMotion(presented: Bool, root: CALayer, shift: CGFloat = 0) -> LoomRowInnerMotion<CALayer> {
        LoomRowInnerMotion(children: { $0.sublayers ?? [] }, top: { (frame(of: $0, presented: presented, in: root)?.minY).map { $0 + shift } })
    }

    private static func movesItself(_ layer: CALayer) -> Bool {
        for key in layer.animationKeys() ?? [] where key != innerKey && key != positionKey && key != enterKey {
            guard let animation = layer.animation(forKey: key) as? CAPropertyAnimation, let path = animation.keyPath else { continue }
            if LoomRowLayers.movesLayer(path) { return true }
        }
        return false
    }

    private func holdInner(_ layer: CALayer, start: CGFloat, end: CGFloat, captured: [ObjectIdentifier: CGFloat], root: CALayer, shift: CGFloat) {
        Self.innerMotion(presented: false, root: root, shift: shift).hold(layer, start: start, end: end, captured: captured, isNew: { LoomLayerPresentation.owned($0) >= self.began }, movesItself: Self.movesItself) { child, parent, distance in
            child.removeAnimation(forKey: Self.innerKey)
            guard distance != 0 else { return }
            child.add(Self.slide(from: NSMakePoint(0, distance * Self.axisSign(from: root, to: parent)), duration: policy.duration, timing: policy.timing), forKey: Self.innerKey)
        }
    }

    private static func axisSign(from root: CALayer, to target: CALayer) -> CGFloat {
        let a = target.convert(CGPoint(x: 0, y: 0), from: root)
        let b = target.convert(CGPoint(x: 0, y: 1), from: root)
        return b.y - a.y >= 0 ? 1 : -1
    }

    public static func frame(of layer: CALayer, presented: Bool, in root: CALayer) -> CGRect? {
        guard let superlayer = layer.superlayer else { return nil }
        guard presented else { return root.convert(layer.frame, from: superlayer) }
        let key = LoomRowMotionRuntimePlan.glideKey, content = gliding(above: layer, below: root)
        if !LoomLayerPresentation.evaluatesAnimations, layer.animation(forKey: key) == nil, let presentation = layer.presentation(), LoomLayerPresentation.owned(presentation) == LoomLayerPresentation.owned(layer), let ancestor = root.presentation() {
            if let content, let moving = content.presentation() {
                return root.convert(presentation.convert(presentation.bounds, to: moving), from: content)
            }
            return presentation.convert(presentation.bounds, to: ancestor)
        }
        return LoomLayerPresentation.frame(of: layer, in: root, through: content, excluding: key)
    }

    private static func gliding(above layer: CALayer, below root: CALayer) -> CALayer? {
        var node = layer.superlayer
        while let current = node, current !== root, current.animation(forKey: LoomRowMotionRuntimePlan.glideKey) == nil { node = current.superlayer }
        return node === root ? nil : node
    }

    public static func drawnTarget(of element: Element, view: some LoomRowMotionHost, root: CALayer, presented: Bool, shownBy shown: [CALayer]? = nil) -> Target? {
        let layers = shown ?? renderLayers(in: element)
        let natives = nativeLayers(in: element, view: view, rowLayers: layers)
        let rowLayer = shown == nil ? element.renderObject as? CALayer : nil
        var frame = rowLayer.flatMap { Self.frame(of: $0, presented: presented, in: root) } ?? view.rect(of: element)
        var isClipping = false
        if presented {
            if rowLayer == nil,
               let moving = (layers + natives).first(where: { $0.animation(forKey: positionKey) != nil || $0.animation(forKey: enterKey) != nil }),
               let from = Self.frame(of: moving, presented: true, in: root), let to = Self.frame(of: moving, presented: false, in: root) {
                frame.origin.y += from.minY - to.minY
            }
            if let layer = layers.first(where: { $0.mask?.name == clipKey }), let mask = layer.mask, let shown = LoomLayerPresentation.shownBounds(of: mask) {
                frame.size.height = layer.convert(CGRect(origin: .zero, size: shown.size), to: root).height
                isClipping = true
            }
        }
        guard !layers.isEmpty || !natives.isEmpty else { return nil }
        return Target(layers: layers, frame: frame, isLayerless: shown == nil ? rowLayer == nil : element.kind == .scroll || !element.needsLayer, natives: natives, isClipping: isClipping)
    }

    public static func renderLayers(in element: Element) -> [CALayer] {
        LoomRowLayers.drawn(in: element, parent: \.superlayer)
    }

    public static func nativeLayers(in element: Element, view: some LoomRowMotionHost, rowLayers: [CALayer]) -> [CALayer] {
        LoomRowLayers.hosted(in: element, outside: rowLayers, parent: \.superlayer) { view.nativeView(for: $0)?.layer }
    }

    private static func snapshot(_ target: Target, root: CALayer, in host: some LoomRowMotionHost) -> CGImage? {
        let layers = target.layers + target.natives
        guard layers.contains(where: { !$0.isHidden }) else { return nil }
        if let view = target.hostedView, !view.isHidden, view.bounds.width >= 1, view.bounds.height >= 1,
           let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
            view.cacheDisplay(in: view.bounds, to: rep)
            return rep.cgImage
        }
        return host.rowImage(of: layers, in: target.frame, relativeTo: root)
    }
}

public final class LoomGlideFollower {
    public enum Outcome {
        case installed
        case shifted
        case kept
        case stopped
    }

    private struct Installed {
        weak var layer: CALayer?
        let trail: LoomGlideTrail
    }

    public let key: String
    private let shiftKey: String
    private var installed: [ObjectIdentifier: Installed] = [:]

    public init(key: String) {
        self.key = key
        shiftKey = key + ".shift"
    }

    public var isEmpty: Bool { installed.isEmpty }

    @discardableResult
    public func follow(_ layer: CALayer, times: [CFTimeInterval], values: [CGFloat], base: CGFloat, content: CALayer) -> Outcome {
        let id = ObjectIdentifier(layer)
        let current = installed[id].flatMap { $0.layer === layer && layer.animation(forKey: key) != nil ? $0.trail : nil }
        switch LoomGlideTrail.step(from: current, times: times, values: values, base: base, begin: { layer.convertTime($0, from: content) }) {
        case .stop:
            stop(layer)
            return .stopped
        case .keep:
            if layer.animation(forKey: shiftKey) != nil { layer.removeAnimation(forKey: shiftKey) }
            return .kept
        case let .shift(shift, trail):
            let offset = CGPoint(x: 0, y: shift)
            let animation = LoomRowMotion.positionAnimation(from: offset, to: offset)
            animation.isAdditive = true
            animation.fillMode = .both
            animation.isRemovedOnCompletion = false
            animation.beginTime = trail.begin
            animation.duration = trail.span
            layer.add(animation, forKey: shiftKey)
            return .shifted
        case let .install(trail):
            layer.removeAnimation(forKey: shiftKey)
            if installed.count > 64 { installed = installed.filter { $0.value.layer != nil } }
            installed[id] = Installed(layer: layer, trail: trail)
            layer.add(LoomRowMotion.glide(values: values, keyTimes: trail.keyTimes.map { NSNumber(value: $0) }, beginTime: trail.begin, duration: trail.span), forKey: key)
            return .installed
        }
    }

    public func stop(_ layer: CALayer) {
        guard !installed.isEmpty, installed.removeValue(forKey: ObjectIdentifier(layer)) != nil else { return }
        layer.removeAnimation(forKey: key)
        layer.removeAnimation(forKey: shiftKey)
    }

    public func stopAll() {
        guard !installed.isEmpty else { return }
        for entry in installed.values {
            entry.layer?.removeAnimation(forKey: key)
            entry.layer?.removeAnimation(forKey: shiftKey)
        }
        installed.removeAll()
    }

    public func forgetAll() {
        installed.removeAll()
    }
}
