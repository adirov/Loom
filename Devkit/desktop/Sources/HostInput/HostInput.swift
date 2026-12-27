import Foundation
import LoomCore
import PlatformServices

public final class HostInput: PlatformInput {
    private let base: PlatformInput
    private let idle: () -> TimeInterval
    private let languages: () -> (all: [String], selected: String?)?
    private let selectionDidChange: Notification.Name?
    private let shortcuts: DesktopShortcutMonitor?

    public init(base: PlatformInput, idle: @escaping () -> TimeInterval, languages: @escaping () -> (all: [String], selected: String?)? = { nil },
                selectionDidChange: Notification.Name? = nil, shortcuts: DesktopShortcutMonitor? = nil) {
        self.base = base
        self.idle = idle
        self.languages = languages
        self.selectionDidChange = selectionDidChange
        self.shortcuts = shortcuts
    }

    public var idleTime: TimeInterval { idle() }
    public var interactionIdleTime: TimeInterval { idle() }
    public var hardwareClickOrKeyIdleTime: TimeInterval { base.hardwareClickOrKeyIdleTime }
    public var keyboardLanguages: [String] { languages()?.all ?? base.keyboardLanguages }
    public var keyboardLanguage: String? {
        guard let languages = languages() else { return base.keyboardLanguage }
        return languages.selected
    }
    public var keyboardSelectionDidChange: Notification.Name { selectionDidChange ?? base.keyboardSelectionDidChange }
    public var currentEvent: PlatformInputEvent? { base.currentEvent }
    public var mouseLocation: CGPoint { base.mouseLocation }
    public var pressedMouseButtons: Int { base.pressedMouseButtons | LoomHostPointerButtons.pressed }
    public var hasMonitoringPermission: Bool { shortcuts != nil || base.hasMonitoringPermission }

    public func requestMonitoringPermission() { base.requestMonitoringPermission() }
    public func latinCharacter(forKeyCode keyCode: UInt16) -> String? { base.latinCharacter(forKeyCode: keyCode) }
    public func pointerEvent(_ kind: PlatformEventKind, at point: CGPoint, in window: PlatformWindow) -> PlatformInputEvent? { base.pointerEvent(kind, at: point, in: window) }
    public func postEvent(_ event: PlatformInputEvent, atStart: Bool) { base.postEvent(event, atStart: atStart) }
    public func monitorGlobalShortcuts(_ handler: @escaping (PlatformShortcutEvent) -> Void) -> PlatformObservation? { shortcuts?.monitorShortcuts(handler) ?? base.monitorGlobalShortcuts(handler) }
    public func monitorLocalShortcuts(_ handler: @escaping (PlatformShortcutEvent, Int) -> Void) -> PlatformObservation? { base.monitorLocalShortcuts(handler) }
    public func monitorLocal(mask: UInt64, handler: @escaping (PlatformInputEvent) -> PlatformInputEvent?) -> PlatformObservation? { base.monitorLocal(mask: mask, handler: handler) }
    public func monitorGlobal(mask: UInt64, handler: @escaping (PlatformInputEvent) -> Void) -> PlatformObservation? { base.monitorGlobal(mask: mask, handler: handler) }
}
