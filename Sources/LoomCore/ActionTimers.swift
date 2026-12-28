import Foundation

public extension LoomRuntimeDelegate {
    func loomRuntimeWillScheduleActions(_ runtime: LoomRuntime) {}
}

public extension LoomRuntime {
    var keepsTimers: Bool { trust == .app && document.meta["keepsTimers"]?.isTruthy == true }

    func endTimers() {
        if !keepsTimers { cancelScheduledActions() }
    }

    func endTimers(unless isBack: @escaping () -> Bool) {
        guard !keepsTimers else { return }
        DispatchQueue.main.async { [weak self] in
            if !isBack() { self?.endTimers() }
        }
    }
}

public enum LoomTimerKind: UInt8 {
    case after, every, debounce, throttle
}

public enum LoomTimerTarget: Hashable {
    case discard, bind, local(Int32), state(Int32)
}

final class LoomActionTimers {
    enum Scheduling { case scheduled(Value), suppressed, rejected }

    private struct Key: Hashable { let kind: LoomTimerKind, name: String }

    static var scheduleFactory: ((LoomTimerKind, Double, @escaping () -> Void) -> () -> Void)?

    typealias Clock = (LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?
    private let clock: Clock?
    init(clock: Clock? = nil) { self.clock = clock }

    private typealias Entry = (cancel: () -> Void, key: Key?)
    private var active: [String: Entry] = [:], keyed: [Key: String] = [:]

    var inventory: [(id: String, kind: LoomTimerKind?, key: String?)] {
        active.map { ($0.key, $0.value.key?.kind, $0.value.key?.name) }.sorted { $0.0 < $1.0 }
    }

    deinit { cancelAll() }

    func schedule(_ kind: LoomTimerKind, key name: String?, seconds: Double, trust: LoomTrust, fire: @escaping (Value) -> Void) -> Scheduling {
        let maximumSeconds = trust == .app ? 3600.0 : 300.0
        guard Thread.isMainThread, seconds.isFinite, seconds >= 0, seconds <= maximumSeconds else { return .rejected }
        let key = name.map { Key(kind: kind, name: $0) }
        if let key, let existing = keyed[key] {
            if kind == .throttle { return .suppressed }
            cancel(.string(existing))
        }
        let limit = trust == .app ? 256 : trust == .user ? 32 : 8
        guard active.count < limit else { return .rejected }
        let fast = kind == .after || kind == .debounce
        let minimumSeconds = trust == .app ? (fast ? 0.001 : 0.01) : (fast ? 0.01 : 0.1)
        let interval = max(seconds, minimumSeconds)
        let handle = "loom-timer:" + (LoomStandardLibrary.hostTime?.timerIdentifier?() ?? UUID().uuidString)
        let callback = kind == .throttle ? nil : fire
        let cancelTimer = arm(kind, interval) { [weak self] in
            guard let self, self.active[handle] != nil else { return }
            if kind != .every { self.cancel(.string(handle)) }
            callback?(.string(handle))
        }
        active[handle] = Entry(cancel: cancelTimer, key: key)
        if let key { keyed[key] = handle }
        return .scheduled(.string(handle))
    }

    private func arm(_ kind: LoomTimerKind, _ interval: Double, _ fire: @escaping () -> Void) -> () -> Void {
        if let cancel = clock?(kind, interval, fire) ?? Self.scheduleFactory?(kind, interval, fire) { return cancel }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        let delay = DispatchTimeInterval.milliseconds(Int((interval * 1000).rounded(.up)))
        timer.schedule(deadline: .now() + delay, repeating: kind == .every ? delay : .never, leeway: .milliseconds(1))
        timer.setEventHandler(handler: fire)
        timer.resume()
        return { timer.cancel() }
    }

    func host(_ id: UInt64, _ kind: LoomTimerKind, _ interval: Double, _ fire: @escaping () -> Void) {
        let handle = String(id)
        active[handle] = Entry(cancel: arm(kind, interval) { [weak self] in
            if self?.active[handle] != nil { fire() }
        }, key: nil)
    }

    func cancel(_ value: Value) {
        guard let handle = value.asString, let entry = active.removeValue(forKey: handle) else { return }
        if let key = entry.key { keyed.removeValue(forKey: key) }
        entry.cancel()
    }

    func cancelAll() {
        let entries = active.values
        active.removeAll()
        keyed.removeAll()
        for entry in entries { entry.cancel() }
    }
}

extension LoomTimerTarget {
    func storeLocally(_ value: Value, in locals: inout [Value]) {
        switch self {
        case .bind: locals.append(value)
        case let .local(index) where locals.indices.contains(Int(index)): locals[Int(index)] = value
        default: break
        }
    }
}
