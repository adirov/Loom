import Foundation

public final class LoomDocumentValue<Result> {
    private enum Phase {
        case idle
        case queued
        case running
        case done(Result)
    }

    private let make: () -> Result
    private let condition = NSCondition()
    private var phase = Phase.idle

    public init(document: @escaping () -> Document?, handler: String, value name: String, trust: LoomTrust = .app, _ transform: @escaping (Value?) -> Result) {
        make = {
            guard let document = document() else { return transform(nil) }
            let runtime = LoomRuntime(document: document, trust: trust, openSession: { $0.trust == .app ? LoomRustSession($0) : nil })
            runtime.handle(handler)
            return transform(runtime.value(of: name))
        }
    }

    public func prefetch() {
        condition.lock()
        guard case .idle = phase else {
            condition.unlock()
            return
        }
        phase = .queued
        condition.unlock()
        loomDocumentValueQueue.async { self.runIfQueued() }
    }

    private func runIfQueued() {
        condition.lock()
        guard case .queued = phase else {
            condition.unlock()
            return
        }
        phase = .running
        condition.unlock()
        land(make())
    }

    public var isReady: Bool {
        condition.lock()
        defer { condition.unlock() }
        if case .done = phase { return true }
        return false
    }

    public var value: Result {
        condition.lock()
        while true {
            switch phase {
            case let .done(result):
                condition.unlock()
                return result
            case .running:
                condition.wait()
            case .idle, .queued:
                phase = .running
                condition.unlock()
                let result = make()
                land(result)
                return result
            }
        }
    }

    private func land(_ result: Result) {
        condition.lock()
        phase = .done(result)
        condition.broadcast()
        condition.unlock()
    }
}

private let loomDocumentValueQueue = DispatchQueue(label: "loom.documentValue", qos: .userInitiated)

public final class LoomDocumentEvaluator {
    private struct Query: Hashable {
        let handler: String
        let arguments: [Value]
        let slot: String
    }

    private final class Session {
        weak var owner: LoomDocumentEvaluator?
        let runtime: LoomRuntime
        var results: [Query: Value] = [:]

        init(_ owner: LoomDocumentEvaluator, document: Document) {
            self.owner = owner
            runtime = LoomRuntime(document: document, environment: owner.environment(), libraries: owner.libraries, trust: owner.trust, openSession: { $0.trust == .app ? LoomRustSession($0) : nil })
        }
    }

    private let key: String
    private let document: Document?
    private let environment: () -> LoomEnvironment?
    private let libraries: LoomLibraries?
    private let trust: LoomTrust
    private let capacity: Int

    public init(id: String, document: Document?, environment: @escaping () -> LoomEnvironment? = { nil },
                libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, memoizePureResults: Int = 0) {
        key = "LoomDocumentEvaluator.\(id)"
        self.document = document
        self.environment = environment
        self.libraries = libraries
        self.trust = trust
        capacity = max(0, memoizePureResults)
    }

    public func value(_ handler: String, _ arguments: [Value], slot: String) -> Value? {
        guard let document else { return nil }
        let thread = Thread.current.threadDictionary
        let session: Session
        if let existing = thread[key] as? Session, existing.owner === self {
            session = existing
        } else {
            session = Session(self, document: document)
            thread[key] = session
        }
        let query = Query(handler: handler, arguments: arguments, slot: slot)
        if capacity > 0, let cached = session.results[query] { return cached }
        guard session.runtime.handle(handler, arguments) else { return nil }
        let result = session.runtime.value(of: slot)
        if capacity > 0, let result {
            if session.results.count >= capacity { session.results.removeAll(keepingCapacity: true) }
            session.results[query] = result
        }
        return result
    }
}
