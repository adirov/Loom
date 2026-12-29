import Foundation

public extension LoomRuntimeDelegate {
    func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession) {}
}

public extension LoomRustSession {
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
    static var scheduleFactory: ((LoomTimerKind, Double, @escaping () -> Void) -> () -> Void)?

    typealias Clock = (LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?
    private let clock: Clock?
    init(clock: Clock? = nil) { self.clock = clock }

    private var active: [UInt64: () -> Void] = [:]

    deinit { cancelAll() }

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
        active[id] = arm(kind, interval) { [weak self] in
            if self?.active[id] != nil { fire() }
        }
    }

    func cancel(_ id: UInt64) { active.removeValue(forKey: id)?() }

    func cancelAll() {
        let entries = active.values
        active.removeAll()
        for cancel in entries { cancel() }
    }
}
