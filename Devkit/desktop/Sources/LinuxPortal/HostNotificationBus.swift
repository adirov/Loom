import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostNotificationBus: DesktopNotificationBus {
    private enum CallOutcome {
        case rejected
        case sent
        case failed(UInt32)
    }

    private static let lock = NSLock()
    private static let sending = NSRecursiveLock()
    private static var connected: HostNotificationBus?

    private let lock = NSLock()
    private let tones = NotificationTones()
    private var names: [UInt32: [String]] = [:]
    private var pendingQuestions: Set<UInt32> = []
    private var isConnected = true
    private let questions = HostReplies<[String]?>()
    private let inhibitions = HostReplies<Bool?>()
    private let replies = HostReplies<UInt32?>()
    private let observers = HostEventObservers<DesktopNotificationSignal>()

    private let askCapabilities: (UInt32) -> Bool
    private let askInhibited: (UInt32) -> Bool
    private let addAction: (String, String) -> Void
    private let addText: (String, String) -> Void
    private let addFlag: (String, Bool) -> Void
    private let sendNotification: (UInt32, UInt32, String, String) -> Bool
    private let closeNotification: (UInt32) -> Void

    init(
        askCapabilities: @escaping (UInt32) -> Bool = { loom_notifications_capabilities($0) },
        askInhibited: @escaping (UInt32) -> Bool = { loom_notifications_inhibited($0) },
        addAction: @escaping (String, String) -> Void = { loom_notifications_action($0, $1) },
        addText: @escaping (String, String) -> Void = { loom_notifications_text($0, $1) },
        addFlag: @escaping (String, Bool) -> Void = { loom_notifications_flag($0, $1) },
        sendNotification: @escaping (UInt32, UInt32, String, String) -> Bool = { loom_notifications_send($0, $1, $2, $3) },
        closeNotification: @escaping (UInt32) -> Void = { loom_notifications_close($0) }
    ) {
        self.askCapabilities = askCapabilities
        self.askInhibited = askInhibited
        self.addAction = addAction
        self.addText = addText
        self.addFlag = addFlag
        self.sendNotification = sendNotification
        self.closeNotification = closeNotification
    }

    static var current: HostNotificationBus? { lock.withLock { connected } }
    var bufferedNameCount: Int { lock.withLock { names.count } }

    private var isCurrent: Bool {
        Self.lock.withLock {
            Self.connected === self && lock.withLock { isConnected }
        }
    }

    public static func connect() -> HostNotificationBus? {
        connect {
            loom_notifications_connect { kind, id, code, text in
                HostNotificationBus.current?.receive(kind, id: id, code: code, text: String(cString: text))
            }
        }
    }

    static func connect(open: () -> Bool) -> HostNotificationBus? {
        connect(open: open, make: { HostNotificationBus() })
    }

    static func connect(open: () -> Bool, make: () -> HostNotificationBus) -> HostNotificationBus? {
        sending.withLock {
            lock.withLock {
                if let connected { return connected }
                let bus = make()
                connected = bus
                guard open() else {
                    connected = nil
                    return nil
                }
                return bus
            }
        }
    }

    public func observe(_ handler: @escaping (DesktopNotificationSignal) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func capabilities(_ reply: @escaping ([String]?) -> Void) {
        let outcome: CallOutcome = Self.sending.withLock {
            guard let id = begin(questions, reply, onAdded: { self.pendingQuestions.insert($0) }) else { return .rejected }
            if askCapabilities(id) { return .sent }
            lock.withLock {
                pendingQuestions.remove(id)
                names.removeValue(forKey: id)
            }
            return .failed(id)
        }
        switch outcome {
        case .rejected: reply(nil)
        case .sent: break
        case let .failed(id): questions.answer(id, nil)
        }
    }

    public func isInhibited(_ reply: @escaping (Bool?) -> Void) {
        let outcome: CallOutcome = Self.sending.withLock {
            guard let id = begin(inhibitions, reply) else { return .rejected }
            return askInhibited(id) ? .sent : .failed(id)
        }
        switch outcome {
        case .rejected: reply(nil)
        case .sent: break
        case let .failed(id): inhibitions.answer(id, nil)
        }
    }

    public func notify(_ call: DesktopNotificationCall, replaces: UInt32, reply: @escaping (UInt32?) -> Void) {
        guard isCurrent else { return reply(nil) }
        var hints: [(String, DesktopNotificationCall.Hint)] = []
        hints.reserveCapacity(call.hints.count)
        for (name, hint) in call.hints {
            switch hint {
            case let .string(path) where name == "sound-file":
                if let file = tones.playableFile(path) {
                    hints.append((name, .string(file)))
                } else {
                    hints.append(("sound-name", .string("message-new-instant")))
                }
            default:
                hints.append((name, hint))
            }
        }
        let applicationID = HostLauncher.applicationID()
        let outcome: CallOutcome = Self.sending.withLock {
            guard let id = begin(replies, reply) else { return .rejected }
            for index in stride(from: 0, to: call.actions.count - 1, by: 2) {
                guard isCurrent else { return .failed(id) }
                addAction(call.actions[index], call.actions[index + 1])
            }
            for (name, hint) in hints {
                guard isCurrent else { return .failed(id) }
                switch hint {
                case let .string(text): addText(name, text)
                case let .flag(on): addFlag(name, on)
                }
            }
            guard isCurrent else { return .failed(id) }
            addText("desktop-entry", applicationID)
            guard isCurrent else { return .failed(id) }
            return sendNotification(id, replaces, call.summary, call.body) ? .sent : .failed(id)
        }
        switch outcome {
        case .rejected: reply(nil)
        case .sent: break
        case let .failed(id): replies.answer(id, nil)
        }
    }

    public func close(id: UInt32) {
        Self.sending.withLock {
            guard isCurrent else { return }
            closeNotification(id)
        }
    }

    private func begin<Value>(
        _ pending: HostReplies<Value>,
        _ reply: @escaping (Value) -> Void,
        onAdded: ((UInt32) -> Void)? = nil
    ) -> UInt32? {
        Self.lock.withLock {
            guard Self.connected === self else { return nil }
            return lock.withLock {
                guard isConnected else { return nil }
                let id = pending.add(reply)
                onAdded?(id)
                return id
            }
        }
    }

    func receive(_ kind: UInt32, id: UInt32, code: UInt32, text: String) {
        switch kind {
        case 1:
            lock.withLock {
                guard isConnected, pendingQuestions.contains(id) else { return }
                names[id, default: []].append(text)
            }
        case 2:
            let names = lock.withLock {
                pendingQuestions.remove(id)
                return self.names.removeValue(forKey: id) ?? []
            }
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
            let (questions, inhibitions, replies) = Self.lock.withLock {
                if Self.connected === self { Self.connected = nil }
                return lock.withLock {
                    isConnected = false
                    pendingQuestions.removeAll()
                    names.removeAll()
                    return (self.questions.removeAll(), self.inhibitions.removeAll(), self.replies.removeAll())
                }
            }
            questions.forEach { $0(nil) }
            inhibitions.forEach { $0(nil) }
            replies.forEach { $0(nil) }
            observers.notify(.serverChanged)
        }
    }
}
