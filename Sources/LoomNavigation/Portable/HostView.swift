#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

package protocol LoomHostMotionPlayer: AnyObject {
    func advance(to time: TimeInterval) -> Bool
}

public enum LoomHostMotion {
    package static let timeline = LoomAnimationTimeline()
    public static var now: () -> TimeInterval = { LoomHostClock.now }
    public static var onNeedsFrame: (() -> Void)?
    public static var isRunning: Bool { timeline.hasAnimations || !players.isEmpty }
    private static var players: [LoomHostMotionPlayer] = []

    package static func play(_ player: LoomHostMotionPlayer) {
        if !players.contains(where: { $0 === player }) { players.append(player) }
        requestFrame()
    }

    package static func stop(_ player: LoomHostMotionPlayer) { players.removeAll { $0 === player } }

    package private(set) static var latest = 0.0

    public static func advance(to time: TimeInterval) {
        latest = max(latest, time)
        timeline.advance(to: time)
        for player in players where !player.advance(to: time) { stop(player) }
    }

    public static func requestFrame() { onNeedsFrame?() }
}

public protocol LoomTrackedEvent: LoomInputEvent {
    func reached(_ view: LoomHostView)
}

open class LoomHostView: NSObject, LoomFocusHost {
    public enum Order { case above, below }

    public struct AutoresizingMask: OptionSet, Sendable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let width = AutoresizingMask(rawValue: 1)
        public static let height = AutoresizingMask(rawValue: 2)
        public static let minXMargin = AutoresizingMask(rawValue: 4)
        public static let maxXMargin = AutoresizingMask(rawValue: 8)
        public static let minYMargin = AutoresizingMask(rawValue: 16)
        public static let maxYMargin = AutoresizingMask(rawValue: 32)
    }

    public private(set) weak var superview: LoomHostView?
    public private(set) var subviews: [LoomHostView] = []
    public private(set) weak var window: LoomViewWindow?
    public static let frameDidChangeNotification = Notification.Name("LoomHostViewFrameDidChange")
    public static let didMoveToWindowNotification = Notification.Name("LoomHostViewDidMoveToWindow")
    public var isEventLess = false
    public var hostIdentifier: String?
    public var autoresizesSubviews = false
    public var autoresizingMask: AutoresizingMask = []
    public var userInteractionEnabled = true
    public var masksToBounds = true { didSet { LoomHostMotion.requestFrame() } }
    public var cornerRadius: CGFloat = 0 { didSet { LoomHostMotion.requestFrame() } }
    open var backgroundColor: LoomColor = .clear { didSet { LoomHostMotion.requestFrame() } }
    private let motion = LoomHostMotion.timeline.makeLayer()
    private var slide = 0
    private var fade = 0
    public private(set) var isSliding = false
    public private(set) var isFading = false

    required public init(frame: CGRect) {
        self.frame = Self.sanitized(frame)
        super.init()
    }

    public override convenience init() { self.init(frame: .zero) }

    deinit {
        LoomHostMotion.timeline.remove(motion)
        for view in subviews { view.superview = nil }
    }

    public var frame: CGRect {
        didSet {
            let fitted = Self.sanitized(frame)
            if fitted != frame { frame = fitted }
            guard frame != oldValue else { return }
            LoomHostMotion.requestFrame()
            if frame.size != oldValue.size { return frameSizeDidChange(from: oldValue.size) }
            NotificationCenter.default.post(name: Self.frameDidChangeNotification, object: self)
        }
    }

    public var bounds: CGRect { CGRect(origin: .zero, size: frame.size) }

    public var isHidden = false {
        didSet {
            guard isHidden != oldValue else { return }
            LoomHostMotion.requestFrame()
            if superview?.isHiddenOrHasHiddenAncestor != true { report(isHidden) }
        }
    }

    private func report(_ hidden: Bool) {
        if hidden { viewDidHide() } else { viewDidUnhide() }
        for view in subviews where !view.isHidden { view.report(hidden) }
    }

    open func viewDidHide() {}
    open func viewDidUnhide() {}

    public var alphaValue: CGFloat = 1 {
        didSet {
            stopFading()
            LoomHostMotion.requestFrame()
        }
    }

    public var preventsCapture = false { didSet { if preventsCapture != oldValue { LoomHostMotion.requestFrame() } } }
    open var shownColor: LoomColor { backgroundColor }
    public var childHosts: [LoomHost] { subviews }
    public var frameWindow: LoomHostWindow? { window }
    public weak var chosenResponder: LoomHostView?
    public var nextResponder: LoomHostView? { get { chosenResponder ?? superview } set { chosenResponder = newValue === superview ? nil : newValue } }

    public var isHiddenOrHasHiddenAncestor: Bool {
        sequence(first: self) { $0.superview }.contains { $0.isHidden }
    }

    package func isInside(_ host: LoomHost) -> Bool {
        sequence(first: self) { $0.superview }.contains { $0 === host }
    }

    public func isDescendant(of view: LoomHostView) -> Bool { isInside(view) }

    package var backing: AnyObject?
    package var contextProvider: (() -> AnyObject?)?
    package var windowChanged: (() -> Void)?
    package var pose: (() -> (opacity: Double?, offset: CGPoint, scale: CGSize)?)?

    public var shownScale: CGSize { pose?()?.scale ?? CGSize(width: 1, height: 1) }

    public var shownFrame: CGRect {
        let resting = frame.offsetBy(dx: CGFloat(motion.presentation.positionX), dy: CGFloat(motion.presentation.positionY))
        let offset = pose?()?.offset ?? .zero, scale = shownScale
        guard offset != .zero || scale != CGSize(width: 1, height: 1) else { return resting }
        let size = CGSize(width: resting.width * scale.width, height: resting.height * scale.height)
        return CGRect(x: resting.midX - size.width / 2 + offset.x, y: resting.midY - size.height / 2 + offset.y, width: size.width, height: size.height)
    }

    public var shownOpacity: Double { pose?()?.opacity ?? (isFading ? motion.presentation.opacity : Double(alphaValue)) }

    open func frameSizeDidChange(from previous: CGSize) {
        if autoresizesSubviews {
            for view in subviews { view.resize(by: CGSize(width: frame.width - previous.width, height: frame.height - previous.height)) }
        }
        NotificationCenter.default.post(name: Self.frameDidChangeNotification, object: self)
    }

    private func resize(by change: CGSize) {
        func share(_ change: CGFloat, _ before: AutoresizingMask, _ size: AutoresizingMask, _ after: AutoresizingMask) -> (origin: CGFloat, size: CGFloat) {
            let flexible = [before, size, after].filter(autoresizingMask.contains).count
            guard flexible > 0 else { return (0, 0) }
            let part = change / CGFloat(flexible)
            return (autoresizingMask.contains(before) ? part : 0, autoresizingMask.contains(size) ? part : 0)
        }
        let across = share(change.width, .minXMargin, .width, .maxXMargin), down = share(change.height, .minYMargin, .height, .maxYMargin)
        frame = CGRect(x: frame.minX + across.origin, y: frame.minY + down.origin, width: frame.width + across.size, height: frame.height + down.size)
    }

    open func layout() {}
    open func scrollWheel(with event: LoomInputEvent) { superview?.scrollWheel(with: event) }
    open func magnify(with event: LoomInputEvent) {
        guard let next = nextResponder else { return }
        (event as? LoomTrackedEvent)?.reached(next)
        next.magnify(with: event)
    }

    open var needsLayout = false { didSet { if needsLayout, !oldValue { LoomHostMotion.requestFrame() } } }
    private var laidOutSize: CGSize?

    public func layoutIfNeeded() {
        guard needsLayout || laidOutSize != frame.size else { return }
        laidOutSize = frame.size
        layout()
        needsLayout = false
    }

    open func layoutSubtreeIfNeeded() {
        layoutIfNeeded()
        for view in subviews { view.layoutSubtreeIfNeeded() }
    }

    open func rightMouseDown(with event: LoomInputEvent) { nextResponder?.rightMouseDown(with: event) }

    private var subrole: LoomAccessibilitySubrole?
    open func accessibilitySubrole() -> LoomAccessibilitySubrole? { subrole }

    open func setAccessibilitySubrole(_ subrole: LoomAccessibilitySubrole?) {
        guard self.subrole != subrole else { return }
        self.subrole = subrole
        LoomHostMotion.requestFrame()
    }

    public var isInSecureTextField: Bool { sequence(first: self, next: \.superview).contains { $0.accessibilitySubrole() == .secureTextField } }

    open func deliver(_ event: LoomInputEvent) {
        switch event.eventKind {
        case .secondaryDown: rightMouseDown(with: event)
        case .scroll: scrollWheel(with: event)
        case .magnify: magnify(with: event)
        default: nextResponder?.deliver(event)
        }
    }

    open var isFlipped: Bool { true }
    public func setFrameOrigin(_ origin: CGPoint) { frame.origin = origin }
    public func setFrameSize(_ size: CGSize) { frame.size = size }
    open func viewWillMove(toWindow window: LoomViewWindow?) {}
    open func viewDidMoveToWindow() {}
    open func liveResizeChanged(_ resizing: Bool) { for view in subviews { view.liveResizeChanged(resizing) } }

    open func hitTest(_ point: CGPoint) -> LoomHostView? {
        hitTest(point, accepting: { _, _ in true })
    }

    package final func hitTest(_ point: CGPoint, accepting: (LoomHostView, LoomHostView) -> Bool) -> LoomHostView? {
        guard !isHidden, alphaValue > 0, userInteractionEnabled else { return nil }
        let local = CGPoint(x: point.x - frame.minX, y: point.y - frame.minY)
        let inside = bounds.contains(local)
        guard inside || !masksToBounds else { return nil }
        for view in subviews.reversed() {
            if let hit = view.hitTest(local), accepting(view, hit) { return hit }
        }
        return inside && !isEventLess ? self : nil
    }

    open func accessibilityParent() -> Any? { superview }

    open func accessibilityHitTest(_ point: CGPoint) -> Any? {
        guard let window else { return self }
        let local = convert(window.convertPoint(fromScreen: point), from: nil)
        return subviews.reversed().lazy.filter { !$0.isHidden && !$0.isEventLess && $0.frame.contains(local) }.compactMap { $0.accessibilityHitTest(point) }.first ?? self
    }

    public func addSubview(_ view: LoomHostView) { addSubview(view, positioned: .above, relativeTo: nil) }

    public func addSubview(_ view: LoomHostView, positioned order: Order, relativeTo other: LoomHostView?) {
        guard view !== self, !isInside(view) else { return }
        if view.superview !== self {
            view.removeFromSuperview()
        } else {
            subviews.removeAll { $0 === view }
        }
        let edge = order == .above ? subviews.count : 0
        let index = other.flatMap { other in subviews.firstIndex { $0 === other } }.map { order == .above ? $0 + 1 : $0 } ?? edge
        subviews.insert(view, at: index)
        LoomHostMotion.requestFrame()
        guard view.superview !== self else { return }
        view.superview = self
        view.move(to: window)
        if !view.isHidden, isHiddenOrHasHiddenAncestor { view.report(true) }
    }

    public func removeFromSuperview() {
        guard let superview else { return }
        let appears = !isHidden && superview.isHiddenOrHasHiddenAncestor
        superview.subviews.removeAll { $0 === self }
        self.superview = nil
        move(to: nil)
        if appears { report(false) }
        stopSliding()
        stopFading()
        LoomHostMotion.requestFrame()
    }

    public func convert(_ point: CGPoint, from view: LoomHostView?) -> CGPoint {
        let origin = windowOrigin, other = view?.windowOrigin ?? .zero
        return CGPoint(x: point.x + other.x - origin.x, y: point.y + other.y - origin.y)
    }

    public func convert(_ point: CGPoint, to view: LoomHostView?) -> CGPoint {
        let origin = windowOrigin, other = view?.windowOrigin ?? .zero
        return CGPoint(x: point.x + origin.x - other.x, y: point.y + origin.y - other.y)
    }

    public func convert(_ rect: CGRect, from view: LoomHostView?) -> CGRect { CGRect(origin: convert(rect.origin, from: view), size: rect.size) }
    public func convert(_ rect: CGRect, to view: LoomHostView?) -> CGRect { CGRect(origin: convert(rect.origin, to: view), size: rect.size) }

    private var windowOrigin: CGPoint {
        sequence(first: self) { $0.superview }.reduce(.zero) { CGPoint(x: $0.x + $1.frame.minX, y: $0.y + $1.frame.minY) }
    }

    func move(to next: LoomViewWindow?) {
        guard window !== next else { return }
        viewWillMove(toWindow: next)
        if next == nil { window?.forget(self) }
        window = next
        viewDidMoveToWindow()
        windowChanged?()
        NotificationCenter.default.post(name: Self.didMoveToWindowNotification, object: self)
        for view in subviews { view.move(to: next) }
    }

    public func slide(from offset: CGPoint, _ timing: LoomAnimationTiming, completion: ((Bool) -> Void)?) {
        slide += 1
        let turn = slide, now = LoomHostMotion.now()
        LoomHostMotion.timeline.commit(at: now) {
            $0.set(motion, .positionX, to: Double(offset.x))
            $0.set(motion, .positionY, to: Double(offset.y))
        }
        isSliding = true
        let along: LoomAnimationProperty = offset.x != 0 ? .positionX : .positionY
        LoomHostMotion.timeline.commit(at: now) {
            $0.set(motion, along == .positionX ? .positionY : .positionX, to: 0, timing: timing)
            $0.set(motion, along, to: 0, timing: timing) { [weak self] finished in
                if let self, self.slide == turn { self.isSliding = false }
                completion?(finished)
            }
        }
        LoomHostMotion.requestFrame()
    }

    public func stopSliding() {
        guard isSliding else { return }
        slide += 1
        isSliding = false
        LoomHostMotion.timeline.commit(at: LoomHostMotion.now()) {
            $0.set(motion, .positionX, to: 0)
            $0.set(motion, .positionY, to: 0)
        }
    }

    package var slid: CGPoint? { isSliding ? CGPoint(x: motion.presentation.positionX, y: motion.presentation.positionY) : nil }

    package func showFade(from start: Double, to target: Double, _ timing: LoomAnimationTiming, completion: ((Bool) -> Void)?) {
        stopFading()
        runFade(from: start, to: target, timing, completion: completion)
    }

    public func fade(from start: Double, to target: Double, _ timing: LoomAnimationTiming, completion: ((Bool) -> Void)?) {
        alphaValue = CGFloat(target)
        runFade(from: start, to: target, timing, completion: completion)
    }

    private func runFade(from start: Double, to target: Double, _ timing: LoomAnimationTiming, completion: ((Bool) -> Void)?) {
        fade += 1
        let turn = fade, now = LoomHostMotion.now()
        LoomHostMotion.timeline.commit(at: now) { $0.set(motion, .opacity, to: start) }
        isFading = true
        LoomHostMotion.timeline.commit(at: now) {
            $0.set(motion, .opacity, to: target, timing: timing) { [weak self] finished in
                if let self, self.fade == turn { self.isFading = false }
                completion?(finished)
            }
        }
        LoomHostMotion.requestFrame()
    }

    package func stopFading() {
        guard isFading else { return }
        fade += 1
        isFading = false
        LoomHostMotion.timeline.commit(at: LoomHostMotion.now()) { $0.set(motion, .opacity, to: Double(alphaValue)) }
    }

    private static func sanitized(_ frame: CGRect) -> CGRect {
        func finite(_ value: CGFloat) -> CGFloat { value.isFinite ? value : 0 }
        return CGRect(x: finite(frame.origin.x), y: finite(frame.origin.y), width: max(0, finite(frame.size.width)), height: max(0, finite(frame.size.height)))
    }
}

public enum LoomAccessibilitySubrole { case secureTextField }

public protocol LoomWindowSystem: AnyObject {
    func isOccluded(_ window: LoomViewWindow) -> Bool?
    func visibleScreenFrame(of window: LoomViewWindow) -> CGRect?
    func setCaptureExclusion(_ rect: CGRect?, of window: LoomViewWindow) -> Bool
    func isFullScreen(_ window: LoomViewWindow) -> Bool?
    func titleChanged(of window: LoomViewWindow)
}

open class LoomViewWindow: NSObject, LoomHostWindow {
    private static var numbers = 0
    public static let didBecomeKeyNotification = Notification.Name("LoomViewWindowDidBecomeKey")
    public static let didResignKeyNotification = Notification.Name("LoomViewWindowDidResignKey")
    public static let didChangeFocusNotification = Notification.Name("LoomViewWindowDidChangeFocus")
    public let root: LoomHostView
    public let router = LoomWindowRouter(endsSwipeWithOwner: true)
    public var blocksSwipe: ((LoomViewWindow) -> Bool)?
    public weak var system: LoomWindowSystem?
    open var title = "" { didSet { if title != oldValue { system?.titleChanged(of: self) } } }
    public var isMovable = true
    public var contentView: LoomHostView? { root }
    public var firstResponder: LoomFocusTarget? { focusTarget }
    public var mouseLocationOutsideOfEventStream = CGPoint(x: -1, y: -1)
    public let windowNumber: Int
    public var origin = CGPoint.zero
    public var backingScaleFactor: CGFloat = 1
    public var isVisible = true
    public var inLiveResize = false { didSet { if inLiveResize != oldValue { root.liveResizeChanged(inLiveResize) } } }
    public private(set) var focusTarget: LoomFocusTarget?
    public var onFocusChange: ((LoomFocusTarget?) -> Void)?
    public var isKeyWindow = true {
        didSet {
            guard isKeyWindow != oldValue else { return }
            NotificationCenter.default.post(name: isKeyWindow ? Self.didBecomeKeyNotification : Self.didResignKeyNotification, object: self)
         }
    }

    public init(size: CGSize) {
        Self.numbers += 1
        windowNumber = Self.numbers
        root = LoomHostView(frame: CGRect(origin: .zero, size: size))
        super.init()
        root.autoresizesSubviews = true
        root.move(to: self)
    }

    deinit { root.move(to: nil) }

    public var frame: CGRect {
        get { CGRect(origin: origin, size: root.frame.size) }
        set {
            origin = newValue.origin
            root.frame = CGRect(origin: .zero, size: newValue.size)
        }
    }

    public func convertPoint(toScreen point: CGPoint) -> CGPoint { CGPoint(x: point.x + origin.x, y: point.y + origin.y) }
    public func convertPoint(fromScreen point: CGPoint) -> CGPoint { CGPoint(x: point.x - origin.x, y: point.y - origin.y) }
    open func makeKeyAndOrderFront(_ sender: Any?) { (isVisible, isKeyWindow) = (true, true) }
    open func orderFrontRegardless() { isVisible = true }
    open var canBecomeKey: Bool { true }
    public var isOccluded: Bool? { isVisible ? system?.isOccluded(self) : true }
    open var isFullScreen: Bool? { system?.isFullScreen(self) }
    public var visibleScreenFrame: CGRect? { system?.visibleScreenFrame(of: self) }

    @discardableResult
    public func setCaptureExclusion(_ rect: CGRect?) -> Bool { system?.setCaptureExclusion(rect, of: self) ?? (rect == nil) }

    @discardableResult
    open func makeFirstResponder(_ target: LoomFocusTarget?) -> Bool {
        guard focusTarget !== target else { return true }
        let left = focusTarget
        focusTarget = target
        (left as? LoomFocusObserver)?.focusChanged(false)
        if focusTarget === target { (target as? LoomFocusObserver)?.focusChanged(true) }
        onFocusChange?(target)
        NotificationCenter.default.post(name: Self.didChangeFocusNotification, object: self)
        return true
    }

    func forget(_ view: LoomHostView) {
        if focusTarget === view { makeFirstResponder(nil) }
    }
}

package extension LoomHostWindow {
    var focusedHost: LoomFocusHost? { focusTarget as? LoomFocusHost }

    func focus(_ host: LoomFocusHost) -> Bool { (self as? LoomViewWindow)?.makeFirstResponder(host) ?? false }
}

public extension LoomHost {
    var hostView: LoomHostView? { self as? LoomHostView }
}
#endif
