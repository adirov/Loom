import Foundation
import LoomCompiler
import LoomCore

public final class LoomMockSession {
    @_spi(LoomDesktop) public var delivery: ((Double, @escaping () -> Void) -> () -> Void)?
    @_spi(LoomDesktop) public var missing: ((String) -> Void)?

    @_spi(LoomDesktop) public typealias Call = (name: String, arguments: [Value], answer: Value?, kind: String)

    private struct Delivery {
        let due: Double
        let order: UInt64
        let run: () -> Void
        let timer: TimerHandle?

        func precedes(_ other: Delivery) -> Bool {
            due < other.due || (due == other.due && order < other.order)
        }
    }

    private final class TimerHandle {
        var cancelled = false
    }

    private final class Subscription {
        var cancelled = false
        var cancel: [() -> Void] = []
    }

    private(set) var calls: [Call] = []
    private(set) var errors: [String] = []
    private var cursors: [String: Int] = [:]
    private var pending: [Delivery] = []
    private var nextOrder: UInt64 = 0
    private(set) var time: Double = 0
    private var automatic = false
    private let recordCalls: Bool

    public init(recordCalls: Bool = true) {
        self.recordCalls = recordCalls
    }

    func startLiveDelivery() {
        automatic = true
        let deliveries = pending.sorted { $0.order < $1.order }
        pending.removeAll()
        for delivery in deliveries { schedule(max(0, delivery.due - time), delivery.run) }
    }

    @_spi(LoomDesktop) public func libraries(_ registry: LoomLibraries, document: Document, responses: [String: Value]) -> LoomLibraries {
        let libraries = LoomLibraries().merged(with: registry)
        for name in document.functions {
            let scripted = responses[name]
            let missing = registry.isUnimplemented(name)
            for kind in registry.functions(named: name).map(\.kind) {
                switch kind {
                case .pure where scripted != nil || missing:
                    libraries.implement(name) { [weak self] arguments in
                        self?.response(name, kind, arguments, scripted)?.value ?? .null
                    }
                case .pure where recordCalls:
                    libraries.implement(name) { [weak self] arguments in
                        let result = registry.callPure(name, arguments)
                        self?.record(name, kind, arguments, answer: result)
                        return result
                    }
                case .action where scripted != nil || missing:
                    libraries.implementAction(name) { [weak self] arguments, call in
                        guard let self, let response = self.response(name, kind, arguments, scripted) else { return }
                        for reply in response.replies {
                            guard let handler = reply["handler"]?.asString, !handler.isEmpty,
                                  let delay = self.delay(reply["delayMs"], name) else {
                                self.errors.append("\(name): reply requires a handler and a valid delay")
                                continue
                            }
                            let args = reply["args"]?.asList ?? []
                            self.schedule(delay) { call.send(handler == "$event" ? arguments.first?.text ?? "" : handler, args) }
                        }
                    }
                case .action where recordCalls:
                    libraries.implementAction(name) { [weak self] arguments, call in
                        self?.record(name, kind, arguments)
                        registry.callAction(name, arguments, call)
                    }
                case .source where scripted != nil || missing || (delivery == nil && (name.hasPrefix("time.") || name == "motion.reduced")):
                    libraries.implementSource(name) { [weak self] arguments, _, emit in
                        let subscription = Subscription()
                        guard let self, let response = self.response(name, kind, arguments, scripted) else { return {} }
                        if let value = response.value { emit(value) }
                        for publication in response.publications {
                            guard let value = publication["value"], let delay = self.delay(publication["delayMs"], name) else {
                                self.errors.append("\(name): publication requires a value and a valid delay")
                                continue
                            }
                            subscription.cancel.append(self.schedule(delay) { [weak subscription] in if subscription?.cancelled == false { emit(value) } })
                        }
                        return { subscription.cancelled = true; subscription.cancel.forEach { $0() } }
                    }
                case .async where delivery == nil && scripted == nil && name == "time.sleep":
                    libraries.implementAsync(name) { [weak self] arguments, call in
                        guard let self else { return }
                        self.record(name, kind, arguments)
                        call.onCancel { [weak self] in self?.record("await.cancel", kind, [.string(name)] + arguments) }
                        let milliseconds = arguments.first?.asDouble ?? 0
                        guard milliseconds.isFinite && milliseconds > 0 else { return call.reply(.bool(true)) }
                        self.schedule(min(3_600_000, milliseconds)) { call.reply(.bool(true)) }
                    }
                case .async where scripted != nil || missing:
                    libraries.implementAsync(name) { [weak self] arguments, call in
                        guard let self else { return }
                        let response = self.response(name, kind, arguments, scripted)
                        call.onCancel { [weak self] in self?.record("await.cancel", kind, [.string(name)] + arguments) }
                        self.schedule(self.delay(response?.delay, name) ?? 0) {
                            if let failure = response?.failure { call.fail(failure) } else { call.reply(response?.value ?? .null) }
                        }
                    }
                default:
                    break
                }
            }
        }
        return libraries
    }

    struct Response {
        var value: Value?
        var failure: Value?
        var delay: Value?
        var replies: [[String: Value]] = []
        var publications: [[String: Value]] = []
    }

    private func record(_ name: String, _ kind: LoomFunction.Kind, _ arguments: [Value], answer: Value? = nil) {
        if recordCalls { calls.append((name, arguments, answer, kind.name)) }
    }

    private func response(_ name: String, _ kind: LoomFunction.Kind, _ arguments: [Value], _ script: Value?) -> Response? {
        var selected = script
        defer { record(name, kind, arguments, answer: selected) }
        guard var value = script else { missing?(name); return nil }
        if case let .record(record) = value, let sequence = record["sequence"] {
            let index = cursors[name, default: 0]
            guard let replies = sequence.asList, index < replies.count else {
                if delivery != nil { return sequence.asList?.last.map(Self.parse) }
                errors.append("\(name): mock responses exhausted at call \(index + 1)")
                return nil
            }
            value = replies[index]
            selected = value
            cursors[name] = index + 1
        } else if let table = value.fixtureFields?["byArgument"]?.fixtureFields {
            selected = table[arguments.first?.text ?? ""]
            return selected.map(Self.parse)
        }
        return Self.parse(value)
    }

    static func parse(_ value: Value) -> Response {
        guard case let .record(fields) = value else { return Response(value: value) }
        let failure = fields["error"]
        let result = fields["value"]
        let reply = fields["reply"]
        let replyList = fields["replies"]
        let publish = fields["publish"]
        guard result != nil || reply != nil || replyList != nil || publish != nil else {
            return Response(value: value, failure: failure, delay: failure == nil ? nil : fields["delayMs"])
        }
        var replies = replyList?.asList?.compactMap(\.fixtureFields) ?? []
        if let reply = reply?.fixtureFields { replies.insert(reply, at: 0) }
        return Response(value: result, failure: failure, delay: fields["delayMs"], replies: replies, publications: publish?.asList?.compactMap(\.fixtureFields) ?? [])
    }

    private func delay(_ value: Value?, _ name: String) -> Double? {
        let delay = value.map { $0.asDouble ?? .nan } ?? 0
        guard (0...3_600_000).contains(delay) else {
            errors.append("\(name): delayMs is out of range")
            return nil
        }
        return delay
    }

    @discardableResult
    private func schedule(_ delay: Double, _ work: @escaping () -> Void) -> () -> Void {
        if let delivery { return delivery(delay, work) }
        if automatic {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay / 1000, execute: work)
        } else {
            enqueue(delay, run: work)
        }
        return {}
    }

    func scheduleTimer(_ kind: LoomTimerKind, seconds: Double, fire: @escaping () -> Void) -> (() -> Void)? {
        guard !automatic else { return nil }
        let handle = TimerHandle()
        armTimer(handle, interval: (seconds * 1e9).rounded() / 1e6, repeats: kind == .every, fire: fire)
        return { [weak self] in
            handle.cancelled = true
            if let self, let index = self.pending.firstIndex(where: { $0.timer === handle }) {
                _ = self.removeDelivery(at: index)
            }
        }
    }

    private func armTimer(_ handle: TimerHandle, interval: Double, repeats: Bool, fire: @escaping () -> Void) {
        let run: () -> Void = { [weak self] in
            guard !handle.cancelled else { return }
            if repeats { self?.armTimer(handle, interval: interval, repeats: true, fire: fire) }
            fire()
        }
        if automatic {
            DispatchQueue.main.asyncAfter(deadline: .now() + interval / 1000, execute: run)
        } else {
            enqueue(interval, timer: handle, run: run)
        }
    }

    private func enqueue(_ delay: Double, timer: TimerHandle? = nil, run: @escaping () -> Void) {
        pending.append(Delivery(due: time + delay, order: nextOrder, run: run, timer: timer))
        nextOrder += 1
        siftUp(from: pending.count - 1)
    }

    private func siftUp(from index: Int) {
        var index = index
        while index > 0 {
            let parent = (index - 1) / 2
            guard pending[index].precedes(pending[parent]) else { return }
            pending.swapAt(index, parent)
            index = parent
        }
    }

    private func removeDelivery(at index: Int) -> Delivery {
        pending.swapAt(index, pending.count - 1)
        let removed = pending.removeLast()
        guard index < pending.count else { return removed }
        if index > 0, pending[index].precedes(pending[(index - 1) / 2]) {
            siftUp(from: index)
            return removed
        }
        var parent = index
        while parent < pending.count / 2 {
            let left = parent * 2 + 1
            let right = left + 1
            let child = right < pending.count && pending[right].precedes(pending[left]) ? right : left
            guard pending[child].precedes(pending[parent]) else { break }
            pending.swapAt(parent, child)
            parent = child
        }
        return removed
    }

    func advance(_ milliseconds: Double, settle: () -> Void) throws {
        guard (0...3_600_000).contains(milliseconds) else { throw LoomToolError("advance requires milliseconds between 0 and 3600000") }
        let end = time + milliseconds
        var remaining = 10_000
        while let next = pending.first, next.due <= end {
            guard remaining > 0 else { throw LoomToolError("mock delivery limit exceeded: more than 10000 replies and timer firings in one advance; advance in smaller steps or slow the every(…) timer") }
            remaining -= 1
            let delivery = removeDelivery(at: 0)
            time = delivery.due
            delivery.run()
            settle()
        }
        time = end
    }
}
