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
    public static let didDeactivate = Notification.Name("LoomPortableInputDidDeactivate")

    private var monitors: [Held] = []
    public private(set) var modifiers: LoomModifierFlags = []
    public private(set) var pointer = CGPoint.zero
    public private(set) weak var currentEvent: LoomInputEvent?
    public private(set) var eventTime = LoomHostClock.now
    weak var pressedText: LoomView?
    public var isActive = true { didSet { if oldValue, !isActive { NotificationCenter.default.post(name: Self.didDeactivate, object: nil) } } }
    public var reducesMotion = false { didSet { if reducesMotion != oldValue { accessibilityChanged() } } }
    public var reducesTransparency = false { didSet { if reducesTransparency != oldValue { accessibilityChanged() } } }

    private func accessibilityChanged() { NotificationCenter.default.post(name: Self.accessibilityDidChange, object: nil) }

    private func observe(_ name: Notification.Name, of object: AnyObject? = nil, _ action: @escaping () -> Void) -> LoomEventMonitor {
        let token = NotificationCenter.default.addObserver(forName: name, object: object, queue: nil) { _ in action() }, monitor = Monitor()
        monitor.restore = { NotificationCenter.default.removeObserver(token) }
        return monitor
    }

    public func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor { observe(Self.accessibilityDidChange, action) }
    public func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor { observe(Self.didDeactivate, action) }
    public func onKeyLoss(of window: LoomHostWindow, _ action: @escaping () -> Void) -> LoomEventMonitor { observe(LoomViewWindow.didResignKeyNotification, of: window, action) }
    public func hasModal(over window: LoomHostWindow) -> Bool { LoomDocumentModal.presented.contains { $0.presentingWindow === window } }
    public func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor { onKeyLoss(of: window, lost) }

    public func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor {
        let monitor = Monitor(kinds, consumes)
        monitors.append(Held(monitor: monitor))
        return monitor
    }

    func deliver(_ event: LoomInputEvent, to send: (LoomInputEvent) -> Bool) -> Bool {
        let previous = currentEvent
        currentEvent = event
        defer { currentEvent = previous }
        (modifiers, eventTime) = (event.eventModifiers, event.timestamp)
        if event.eventKind != .keyDown, event.eventKind != .keyUp, let window = event.eventWindow { pointer = window.convertPoint(toScreen: event.locationInWindow) }
        monitors.removeAll { $0.monitor?.isActive != true }
        for case let monitor? in monitors.map(\.monitor).reversed() where monitor.isActive && monitor.kinds.contains(event.eventKind) {
            if monitor.consumes(event) { return true }
        }
        return send(event)
    }
}

public extension LoomView {
    static var input: LoomPortableInput { .shared }
}
#endif
