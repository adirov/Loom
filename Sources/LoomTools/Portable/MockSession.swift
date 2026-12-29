import CLoomBridge
import LoomBridge
import Foundation
import LoomCompiler
import LoomCore

public final class LoomMockSession {
    @_spi(LoomDesktop) public var delivery: ((Double, @escaping () -> Void) -> () -> Void)?
    @_spi(LoomDesktop) public var missing: ((String) -> Void)?

    @_spi(LoomDesktop) public typealias Call = (name: String, arguments: [Value], answer: Value?, kind: String)

    private final class TimerHandle {
        var token: UInt64 = 0
        var cancelled = false
    }

    private final class Subscription {
        var cancelled = false
        var cancel: [() -> Void] = []
    }

    private(set) var calls: [Call] = []
    private(set) var errors: [String] = []
    private lazy var clock = try? LoomBridgeObject(loom_mock_open())
    private var pending: [UInt64: () -> Void] = [:]
    private(set) var time: Double = 0
    private var automatic = false
    private let recordCalls: Bool

    public init(recordCalls: Bool = true) {
        self.recordCalls = recordCalls
    }

    func startLiveDelivery() {
        automatic = true
        guard let clock else { return }
        while !pending.isEmpty {
            let next = loom_mock_live(clock.id)
            guard let work = pending.removeValue(forKey: next.token) else { break }
            schedule(max(0, next.time - time), work)
        }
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
            let replies = sequence.asList ?? []
            let next = clock.map { loom_mock_pick($0.id, name, name.utf8.count, replies.count, delivery == nil ? 0 : 1) } ?? 0
            guard next > 0 else {
                if delivery == nil { errors.append("\(name): mock responses exhausted at call \(replies.count + 1)") }
                return nil
            }
            value = replies[next - 1]
            selected = value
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
        guard loom_mock_end(0, delay).isFinite else {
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
            if let self, let clock = self.clock {
                loom_mock_cancel(clock.id, handle.token)
                self.pending[handle.token] = nil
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
        guard let clock else { return }
        let token = loom_mock_schedule(clock.id, time + delay)
        pending[token] = run
        timer?.token = token
    }

    func advance(_ milliseconds: Double, settle: () -> Void) throws {
        let end = loom_mock_end(time, milliseconds)
        guard end.isFinite else { throw LoomToolError("advance requires milliseconds between 0 and 3600000") }
        var delivered = 0
        while !pending.isEmpty, let clock {
            let next = loom_mock_next(clock.id, end, delivered)
            if next.token == 0 { break }
            guard let run = pending.removeValue(forKey: next.token) else {
                throw LoomToolError("mock delivery limit exceeded: more than 10000 replies and timer firings in one advance; advance in smaller steps or slow the every(…) timer")
            }
            delivered += 1
            time = next.time
            run()
            settle()
        }
        time = end
    }
}
