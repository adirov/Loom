import Foundation

struct LoomExclusiveKey: Hashable {
    let action: Int32
    let element: ElementLink?

    static func == (a: LoomExclusiveKey, b: LoomExclusiveKey) -> Bool {
        a.action == b.action && a.element === b.element
    }

    func hash(into hasher: inout Hasher) {
        hasher.combine(action)
        hasher.combine(element.map(ObjectIdentifier.init))
    }
}

final class LoomPendingAwait {
    let id: UInt64
    let token: LoomCallToken
    var locals: [Value]
    let resultLocal: Int32
    let resume: Int32
    let catchLocal: Int32
    let onError: Int32
    let exclusiveKey: LoomExclusiveKey?
    let cost: Int
    var cancelTimer: (() -> Void)?

    init(id: UInt64, token: LoomCallToken, locals: [Value], resultLocal: Int32, resume: Int32, catchLocal: Int32, onError: Int32, exclusiveKey: LoomExclusiveKey?, cost: Int) {
        self.id = id
        self.token = token
        self.locals = locals
        self.resultLocal = resultLocal
        self.resume = resume
        self.catchLocal = catchLocal
        self.onError = onError
        self.exclusiveKey = exclusiveKey
        self.cost = cost
    }

    func stopTimer() {
        cancelTimer?()
        cancelTimer = nil
    }

    deinit {
        cancelTimer?()
    }
}

final class LoomAsyncState {
    var nextCallId: UInt64 = 1
    var pending: [UInt64: LoomPendingAwait] = [:]
    var pendingCost: Int { pending.values.reduce(0) { $0 + $1.cost } }
    var activeExclusive: Set<LoomExclusiveKey> = []
    let queueLock = LoomUnfairLock()
    var completed: [(id: UInt64, result: Result<Value, LoomCallError>)] = []
    var drainScheduled = false
    var closed = false
    var rateTokens: Double = 0
    var rateLastTime: Double = 0
    var rateInitialized = false
    var rateNow: () -> Double = { ProcessInfo.processInfo.systemUptime }

    func enqueue(id: UInt64, result: Result<Value, LoomCallError>) -> Bool {
        queueLock.lock()
        if closed {
            queueLock.unlock()
            return false
        }
        completed.append((id, result))
        let shouldSchedule = !drainScheduled
        drainScheduled = true
        queueLock.unlock()
        return shouldSchedule
    }

    func takeCompleted() -> [(id: UInt64, result: Result<Value, LoomCallError>)] {
        queueLock.lock()
        let batch = completed
        completed.removeAll(keepingCapacity: true)
        drainScheduled = false
        queueLock.unlock()
        return batch
    }

    func takeRateToken(trust: LoomTrust, count: Int = 1) -> Bool {
        guard let (rate, burst) = LoomRuntimeLimits.awaitRate(for: trust) else { return true }
        let now = rateNow()
        if !rateInitialized {
            rateTokens = burst
            rateLastTime = now
            rateInitialized = true
        } else {
            rateTokens = min(burst, rateTokens + max(0, now - rateLastTime) * rate)
            rateLastTime = now
        }
        guard rateTokens >= Double(count) else { return false }
        rateTokens -= Double(count)
        return true
    }

    func cancelAll(close: Bool) {
        queueLock.lock()
        if close { closed = true }
        completed.removeAll(keepingCapacity: false)
        drainScheduled = false
        queueLock.unlock()
        let items = Array(pending.values)
        pending.removeAll(keepingCapacity: false)
        if close {
            activeExclusive.removeAll(keepingCapacity: false)
        } else {
            for item in items {
                if let key = item.exclusiveKey { activeExclusive.remove(key) }
            }
        }
        for item in items {
            item.stopTimer()
            item.token.cancel()
        }
    }
}

final class LoomAsyncGroup {
    private weak var parent: LoomCallToken?
    private let race: Bool
    private var results: [Value]
    private var remaining: Int
    private(set) var tokens: [LoomCallToken] = []
    private var finished = false

    init(parent: LoomCallToken, race: Bool, count: Int) {
        self.parent = parent
        self.race = race
        self.remaining = count
        self.results = Array(repeating: .null, count: count)
        for index in 0..<count {
            let token = LoomCallToken { [weak self] result in
                DispatchQueue.main.async { [weak self] in self?.complete(index, with: result) }
            }
            token.timeoutOwner = parent
            tokens.append(token)
        }
        parent.onCancel { self.cancel() }
    }

    private func complete(_ index: Int, with result: Result<Value, LoomCallError>) {
        guard !finished else { return }
        switch result {
        case let .failure(error):
            cancel()
            parent?.fail(error.value)
        case let .success(value) where race:
            cancel()
            parent?.reply(value)
        case let .success(value):
            results[index] = value
            remaining -= 1
            if remaining == 0 {
                finished = true
                parent?.reply(.list(results))
            }
        }
    }

    private func cancel() {
        finished = true
        for token in tokens { token.cancel() }
    }
}
