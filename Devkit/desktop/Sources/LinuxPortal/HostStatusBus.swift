import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostStatusBus: StatusNotifierBus {
    private static let lock = NSLock()
    static let calls = DispatchQueue(label: "loom.tray")
    private static var connected: HostStatusBus?

    private let lock = NSLock()
    private let observers = HostEventObservers<StatusNotifierEvent>()
    private var numbers: [String: Int32] = [:]
    private var names: [Int32: String] = [:]
    private var nextID: Int32 = 1
    private let addSeparator: (Int32, Int32) -> Void
    private let addCommand: (Int32, Int32, String, Bool, Bool) -> Void
    private let publishItem: (String, String, String, String) -> Void
    private let registerItem: () -> Bool
    private let withdrawItem: () -> Void

    init(
        addSeparator: @escaping (Int32, Int32) -> Void = { loom_tray_separator($0, $1) },
        addCommand: @escaping (Int32, Int32, String, Bool, Bool) -> Void = { loom_tray_command($0, $1, $2, $3, $4) },
        publishItem: @escaping (String, String, String, String) -> Void = { loom_tray_publish($0, $1, $2, $3) },
        registerItem: @escaping () -> Bool = { loom_tray_register() },
        withdrawItem: @escaping () -> Void = { loom_tray_withdraw() }
    ) {
        self.addSeparator = addSeparator
        self.addCommand = addCommand
        self.publishItem = publishItem
        self.registerItem = registerItem
        self.withdrawItem = withdrawItem
    }

    static var current: HostStatusBus? { lock.withLock { connected } }

    public static func connect() -> HostStatusBus? {
        connect {
            loom_tray_connect { kind, id in HostStatusBus.current?.receive(kind, id: id) }
        }
    }

    static func connect(using open: () -> Bool, make: () -> HostStatusBus = { HostStatusBus() }) -> HostStatusBus? {
        lock.withLock {
            if let connected { return connected }
            let bus = make()
            guard open() else { return nil }
            connected = bus
            return bus
        }
    }

    public func observe(_ handler: @escaping (StatusNotifierEvent) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func register(_ item: StatusNotifierItemDescriptor, reply: @escaping (Bool) -> Void) {
        Self.calls.async {
            guard Self.current === self else {
                HostMainQueue.async { reply(false) }
                return
            }
            self.publish(item)
            let accepted = self.registerItem()
            HostMainQueue.async { reply(accepted) }
        }
    }

    public func update(_ item: StatusNotifierItemDescriptor) {
        Self.calls.async {
            guard Self.current === self else { return }
            self.publish(item)
        }
    }

    public func remove() {
        Self.calls.async {
            guard Self.current === self else { return }
            self.withdrawItem()
        }
    }

    private func publish(_ item: StatusNotifierItemDescriptor) {
        var separators = 0
        var activeKeys: Set<String> = []
        add(item.menu, to: 0, separators: &separators, activeKeys: &activeKeys)
        lock.withLock {
            numbers = numbers.filter { activeKeys.contains($0.key) }
            let activeIDs = Set(numbers.values)
            names = names.filter { activeIDs.contains($0.key) }
        }
        publishItem(item.id, item.title, item.iconName ?? "", item.tooltip)
    }

    private func add(_ items: [PlatformStatusMenuItem], to parent: Int32, separators: inout Int, activeKeys: inout Set<String>) {
        for item in items {
            if item.isSeparator {
                separators += 1
                let key = "separator \(separators)"
                activeKeys.insert(key)
                addSeparator(number(key, nil), parent)
            } else {
                let key = "\(parent) item \(item.id)"
                activeKeys.insert(key)
                let id = number(key, item.id)
                addCommand(id, parent, item.title.replacingOccurrences(of: "_", with: "__"), item.isChecked, item.isEnabled)
                add(item.children, to: id, separators: &separators, activeKeys: &activeKeys)
            }
        }
    }

    private func number(_ key: String, _ name: String?) -> Int32 {
        lock.withLock {
            if let number = numbers[key] { return number }
            let number = nextID
            nextID += 1
            numbers[key] = number
            names[number] = name
            return number
        }
    }

    func receive(_ kind: UInt32, id: Int32) {
        if kind == 5 {
            Self.lock.withLock {
                if Self.connected === self { Self.connected = nil }
            }
        }
        let event: StatusNotifierEvent? = switch kind {
        case 0: .watcherAvailable
        case 1, 5: .watcherLost
        case 2: .activated
        case 3: .secondaryActivated
        default: lock.withLock { names[id] }.map { .menuItem($0) }
        }
        guard let event else { return }
        HostMainQueue.async { self.observers.notify(event) }
    }
}
