#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public final class LoomPortableInput: LoomInputHost {
    private final class Monitor: LoomEventMonitor {
        let kinds: Set<LoomEventKind>
        let consumes: (LoomInputEvent) -> Bool
        var restore: (() -> Void)?
        private(set) var isActive = true

        init(_ kinds: Set<LoomEventKind> = [], _ consumes: @escaping (LoomInputEvent) -> Bool = { _ in false }) { (self.kinds, self.consumes) = (kinds, consumes) }

        func cancel() {
            isActive = false
            restore?()
            restore = nil
        }

        deinit { cancel() }
    }

    private struct Held { weak var monitor: Monitor? }

    public static let shared = LoomPortableInput()
    public static let accessibilityDidChange = Notification.Name("LoomPortableInputAccessibilityDidChange")
    public static let didActivate = Notification.Name("LoomPortableInputDidActivate")
    public static let didDeactivate = Notification.Name("LoomPortableInputDidDeactivate")

    private var monitors: [Held] = []
    public private(set) var modifiers: LoomModifierFlags = []
    public private(set) var pointer = CGPoint.zero
    public private(set) weak var currentEvent: LoomInputEvent?
    public private(set) var eventTime = LoomHostClock.now
    weak var pressedText: LoomView?
    private weak var offered: LoomInputEvent?
    public var isActive = true { didSet { if isActive != oldValue { NotificationCenter.default.post(name: isActive ? Self.didActivate : Self.didDeactivate, object: nil) } } }
    public var reducesMotion = false { didSet { if reducesMotion != oldValue { accessibilityChanged() } } }
    public var reducesTransparency = false { didSet { if reducesTransparency != oldValue { accessibilityChanged() } } }

    private func accessibilityChanged() { NotificationCenter.default.post(name: Self.accessibilityDidChange, object: nil) }

    func observe(_ name: Notification.Name, of object: AnyObject? = nil, _ action: @escaping () -> Void) -> LoomEventMonitor {
        let token = NotificationCenter.default.observe(name, of: object, action), monitor = Monitor()
        monitor.restore = { NotificationCenter.default.removeObserver(token) }
        return monitor
    }

    public func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor { observe(Self.accessibilityDidChange, action) }
    public func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor { observe(Self.didDeactivate, action) }
    public func onKeyLoss(of window: LoomHostWindow, _ action: @escaping () -> Void) -> LoomEventMonitor { observe(LoomViewWindow.didResignKeyNotification, of: window, action) }
    package func onResize(of window: LoomViewWindow, _ action: @escaping () -> Void) -> LoomEventMonitor {
        let size = window.root.frame.size
        return observe(LoomHostView.frameDidChangeNotification, of: window.root) { [weak window] in if window?.root.frame.size != size { action() } }
    }
    public func hasModal(over window: LoomHostWindow) -> Bool { LoomDocumentModal.presented.contains { $0.presentingWindow === window } || (window as? LoomViewWindow).map(LoomModalView.hasModals) == true }
    public func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor { onKeyLoss(of: window, lost) }

    public func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor {
        let monitor = Monitor(kinds, consumes)
        monitors.append(Held(monitor: monitor))
        return monitor
    }

    public func offer(_ event: LoomInputEvent) -> Bool {
        offered = event
        return handling(event) { isConsumed(event) }
    }

    func deliver(_ event: LoomInputEvent, to send: (LoomInputEvent) -> Bool) -> Bool {
        handling(event) { route(event, to: send) }
    }

    public func handling<Result>(_ event: LoomInputEvent, _ body: () -> Result) -> Result {
        let previous = currentEvent
        currentEvent = event
        defer { currentEvent = previous }
        return body()
    }

    private func route(_ event: LoomInputEvent, to send: (LoomInputEvent) -> Bool) -> Bool { offered !== event && event.keyCode != LoomKeyNames.pointerBack && isConsumed(event) || send(event) }

    private func isConsumed(_ event: LoomInputEvent) -> Bool {
        (modifiers, eventTime) = (event.eventModifiers, event.timestamp)
        if ![.keyDown, .keyUp, .modifiersChanged].contains(event.eventKind), let window = event.eventWindow { pointer = window.convertPoint(toScreen: event.locationInWindow) }
        monitors.removeAll { $0.monitor?.isActive != true }
        for case let monitor? in monitors.map(\.monitor).reversed() where monitor.isActive && monitor.kinds.contains(event.eventKind) {
            if monitor.consumes(event) { return true }
        }
        return false
    }
}

public extension LoomView {
    static var input: LoomPortableInput { .shared }
}
#endif
