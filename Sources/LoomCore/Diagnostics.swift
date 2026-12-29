import Foundation

public final class LoomDiagnostics {
    public struct Entry {
        public let kind: String
        public let name: String
        public let arguments: [Value]?
        public let value: Value?
        public let previous: Value?
        public let durationMs: Double?
    }

    public var onEntry: ((Entry) -> Void)?
    public var onEvaluation: ((String, Int) -> Void)?
    public var onDirty: ((String, Dirty) -> Void)?
    public var onRender: ((String) -> Void)?
    public var actionDebugger: LoomActionDebugger?

    public init() {}

    private static let key = "LoomDiagnostics.current"

    static var current: LoomDiagnostics? { Thread.current.threadDictionary[key] as? LoomDiagnostics }

    public static var isAvailable: Bool {
        #if DEBUG || LOOM_DIAGNOSTICS
        return true
        #else
        return false
        #endif
    }

    public func withRecording<T>(_ body: () throws -> T) rethrows -> T {
        let dictionary = Thread.current.threadDictionary
        let previous = dictionary[Self.key]
        dictionary[Self.key] = self
        defer { dictionary[Self.key] = previous }
        return try body()
    }

    public func record(_ kind: String, _ name: String, arguments: [Value]? = nil, value: Value? = nil, previous: Value? = nil, started: UInt64? = nil) {
        onEntry?(Entry(kind: kind, name: name, arguments: arguments, value: value, previous: previous,
                       durationMs: started.map { Double(DispatchTime.now().uptimeNanoseconds - $0) / 1_000_000 }))
    }

    public static func label(_ element: Element) -> String {
        element.storedStyle.id.isEmpty ? "\(element.kind)#\(element.node)" : element.storedStyle.id
    }
}

public final class LoomActionDebugger {
    public var breakpoints: Set<Int32> = []
    public var onPause: ((Int32?) -> Void)?
    public private(set) var pausedAction: Int32?
    private var pauseNext = false
    private var resume: (() -> Void)?

    public init() {}

    public func step() {
        pauseNext = true
        resumePaused()
    }

    public func continueExecution() {
        pauseNext = false
        resumePaused()
    }

    public func reset() {
        pauseNext = false
        resume = nil
        pausedAction = nil
        onPause?(nil)
    }

    func intercept(_ action: Int32, resume: @escaping () -> Void) -> Bool {
        guard pausedAction == nil, pauseNext || breakpoints.contains(action) else { return false }
        pauseNext = false
        pausedAction = action
        self.resume = resume
        onPause?(action)
        return true
    }

    private func resumePaused() {
        let continuation = resume
        resume = nil
        pausedAction = nil
        onPause?(nil)
        continuation?()
    }
}

#if DEBUG || LOOM_DIAGNOSTICS
extension LoomRustSession {
    func observeState(_ slot: Int, _ value: Value, replacing old: Value) {
        guard let diagnostics, diagnostics.onEntry != nil else { return }
        let name = document.state[slot].name
        let redactor = redactor()
        diagnostics.record("state", name, value: redactor.slot(name, value), previous: redactor.slot(name, old))
    }

    func observeEvent(_ name: String, _ values: [Value], handled: Bool) {
        guard let diagnostics, diagnostics.onEntry != nil else { return }
        let redactor = redactor()
        diagnostics.record(handled ? "handled" : "event", name, arguments: values.map(redactor.value))
    }

    func observedPure(_ body: @escaping ([Value]) -> Value, name: String, diagnostics: LoomDiagnostics) -> ([Value]) -> Value {
        { [weak self, weak diagnostics] args in
            guard let diagnostics, diagnostics.onEntry != nil else { return body(args) }
            let started = DispatchTime.now().uptimeNanoseconds
            let value = body(args)
            let redactor = self?.redactor() ?? LoomRedactor(slots: [], secrets: [])
            diagnostics.record("call", name, arguments: args.map(redactor.value), value: redactor.value(value), started: started)
            return value
        }
    }

    func observedAction(_ body: @escaping ([Value], LoomCall) -> Void, name: String, diagnostics: LoomDiagnostics) -> ([Value], LoomCall) -> Void {
        { [weak self, weak diagnostics] args, call in
            guard let diagnostics, diagnostics.onEntry != nil else { body(args, call); return }
            let redactor = self?.redactor() ?? LoomRedactor(slots: [], secrets: [])
            let started = DispatchTime.now().uptimeNanoseconds
            let observed = LoomCall(origin: call.renderer, current: call.current, previous: call.previous, trust: call.trust, cancelAwaits: call.cancelPendingAwaits) { [weak diagnostics] handler, values in
                diagnostics?.record("reply", name, arguments: values.map(redactor.value), value: .string(handler), started: started)
                call.send(handler, values)
            }
            body(args, observed)
            diagnostics.record("call", name, arguments: args.map(redactor.value), started: started)
        }
    }

    func observedSource(_ body: @escaping ([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void, name: String, diagnostics: LoomDiagnostics) -> ([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void {
        { [weak self, weak diagnostics] args, call, emit in
            guard let diagnostics, diagnostics.onEntry != nil else { return body(args, call, emit) }
            let redactor = self?.redactor() ?? LoomRedactor(slots: [], secrets: [])
            let started = DispatchTime.now().uptimeNanoseconds
            diagnostics.record("source", name, arguments: args.map(redactor.value))
            return body(args, call) { [weak diagnostics] value in
                diagnostics?.record("result", name, value: redactor.value(value), started: started)
                emit(value)
            }
        }
    }
}
#endif
