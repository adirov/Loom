import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostNotificationBus: DesktopNotificationBus {
    private static let lock = NSLock()
    private static var connected: HostNotificationBus?

    private let lock = NSLock()
    private let sending = NSLock()
    private let tones = NotificationTones()
    private var names: [UInt32: [String]] = [:]
    private let questions = HostReplies<[String]?>()
    private let inhibitions = HostReplies<Bool?>()
    private let replies = HostReplies<UInt32?>()
    private let observers = HostEventObservers<DesktopNotificationSignal>()

    private let askCapabilities: (UInt32) -> Bool
    private let askInhibited: (UInt32) -> Bool

    init(
        askCapabilities: @escaping (UInt32) -> Bool = { loom_notifications_capabilities($0) },
        askInhibited: @escaping (UInt32) -> Bool = { loom_notifications_inhibited($0) }
    ) {
        self.askCapabilities = askCapabilities
        self.askInhibited = askInhibited
    }

    static var current: HostNotificationBus? { lock.withLock { connected } }

    public static func connect() -> HostNotificationBus? {
        connect {
            loom_notifications_connect { kind, id, code, text in
                HostNotificationBus.current?.receive(kind, id: id, code: code, text: String(cString: text))
            }
        }
    }

    static func connect(open: () -> Bool) -> HostNotificationBus? {
        lock.withLock {
            if let connected { return connected }
            let bus = HostNotificationBus()
            connected = bus
            guard open() else {
                connected = nil
                return nil
            }
            return bus
        }
    }

    public func observe(_ handler: @escaping (DesktopNotificationSignal) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func capabilities(_ reply: @escaping ([String]?) -> Void) {
        let id = questions.add(reply)
        if !askCapabilities(id) { questions.answer(id, nil) }
    }

    public func isInhibited(_ reply: @escaping (Bool?) -> Void) {
        let id = inhibitions.add(reply)
        if !askInhibited(id) { inhibitions.answer(id, nil) }
    }

    public func notify(_ call: DesktopNotificationCall, replaces: UInt32, reply: @escaping (UInt32?) -> Void) {
        let id = replies.add(reply)
        let sent = sending.withLock {
            for index in stride(from: 0, to: call.actions.count - 1, by: 2) { loom_notifications_action(call.actions[index], call.actions[index + 1]) }
            for (name, hint) in call.hints {
                switch hint {
                case let .string(path) where name == "sound-file":
                    if let file = tones.playableFile(path) { loom_notifications_text(name, file) } else { loom_notifications_text("sound-name", "message-new-instant") }
                case let .string(text): loom_notifications_text(name, text)
                case let .flag(on): loom_notifications_flag(name, on)
                }
            }
            loom_notifications_text("desktop-entry", HostLauncher.applicationID())
            return loom_notifications_send(id, replaces, call.summary, call.body)
        }
        if !sent { replies.answer(id, nil) }
    }

    public func close(id: UInt32) { loom_notifications_close(id) }

    func receive(_ kind: UInt32, id: UInt32, code: UInt32, text: String) {
        switch kind {
        case 1:
            lock.withLock { names[id, default: []].append(text) }
        case 2:
            let names = lock.withLock { self.names.removeValue(forKey: id) ?? [] }
            questions.answer(id, code == 1 ? names : nil)
        case 3:
            replies.answer(id, code == 0 ? nil : code)
        case 4:
            observers.notify(.closed(id))
        case 5:
            observers.notify(.invoked(id, action: text))
        case 6:
            observers.notify(.replied(id, text: text))
        case 7:
            observers.notify(.serverChanged)
        case 9:
            inhibitions.answer(id, code == 0 ? nil : code == 2)
        default:
            Self.lock.withLock {
                if Self.connected === self { Self.connected = nil }
            }
            lock.withLock { names.removeAll() }
            let (questions, inhibitions, replies) = (questions.removeAll(), inhibitions.removeAll(), replies.removeAll())
            questions.forEach { $0(nil) }
            inhibitions.forEach { $0(nil) }
            replies.forEach { $0(nil) }
            observers.notify(.serverChanged)
        }
    }
}
