import Foundation

public final class LoomDocumentScope {
    public static let events = LoomLibrary(name: "events", summary: "Messages scoped to one document group.", functions: [
        LoomFunction("send", ["topic", "payload"], kind: .action, summary: "Queues a topic and a value for on message(topic, payload) in the same scope."),
    ])

    public static let journal = LoomLibrary(name: "journal", summary: "A bounded journal for one document group.", functions: [
        LoomFunction("print", ["value"], kind: .action, summary: "Appends the value's text to this scope's journal."),
    ])

    private final class Destination {
        weak var runtime: LoomRustSession?

        init(_ runtime: LoomRustSession) {
            self.runtime = runtime
        }
    }

    private let lock = NSLock()
    private var destinations: [Destination] = []
    private var messages: [(Value, Value)] = []
    private var scheduled = false
    private var entries: [String] = []
    private var available = 64.0
    private var lastRefill = ProcessInfo.processInfo.systemUptime

    public init() {}

    public var journalEntries: [String] {
        lock.lock()
        defer { lock.unlock() }
        return entries
    }

    public func attach(_ runtime: LoomRustSession) -> Bool {
        guard Thread.isMainThread, runtime.documentScope == nil || runtime.documentScope === self else { return false }
        lock.lock()
        defer { lock.unlock() }
        destinations.removeAll { $0.runtime == nil }
        if destinations.contains(where: { $0.runtime === runtime }) { return true }
        guard destinations.count < 16 else { return false }
        destinations.append(Destination(runtime))
        runtime.documentScope = self
        return true
    }

    public func detach(_ runtime: LoomRustSession) {
        guard Thread.isMainThread, runtime.documentScope === self else { return }
        lock.lock()
        defer { lock.unlock() }
        destinations.removeAll { $0.runtime == nil || $0.runtime === runtime }
        runtime.documentScope = nil
    }

    public func libraries(from host: LoomLibraries = .standard, grants: Set<String> = []) -> LoomLibraries {
        let libraries = host.granted(grants.subtracting(["events.send", "journal.print"]))
        libraries.declare(Self.events)
        libraries.declare(Self.journal)
        libraries.implementAction("events.send") { [weak self] args, _ in
            guard args.count == 2, let topic = args[0].asString, !topic.isEmpty, topic.utf8.count <= 128,
                  LoomRuntimeLimits.externalSize(args[1], byteLimit: 16_384) != nil else { return }
            self?.send(topic: args[0], payload: args[1])
        }
        libraries.implementAction("journal.print") { [weak self] args, _ in
            guard let value = args.first, LoomRuntimeLimits.externalSize(value, byteLimit: 4_096) != nil else { return }
            let text = value.text
            var end = text.utf8.index(text.utf8.startIndex, offsetBy: 2_048, limitedBy: text.utf8.endIndex) ?? text.utf8.endIndex
            while end.samePosition(in: text.unicodeScalars) == nil { end = text.utf8.index(before: end) }
            self?.append(String(text.unicodeScalars[..<end]))
        }
        return libraries
    }

    private func takeToken() -> Bool {
        let now = ProcessInfo.processInfo.systemUptime
        available = min(64, available + (now - lastRefill) * 32)
        lastRefill = now
        guard available >= 1 else { return false }
        available -= 1
        return true
    }

    private func append(_ text: String) {
        lock.lock()
        defer { lock.unlock() }
        guard takeToken() else { return }
        if entries.count == 128 { entries.removeFirst() }
        entries.append(text)
    }

    private func send(topic: Value, payload: Value) {
        lock.lock()
        defer { lock.unlock() }
        guard messages.count < 32, takeToken() else { return }
        messages.append((topic, payload))
        guard !scheduled else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in self?.deliver() }
    }

    private func deliver() {
        lock.lock()
        let messages = self.messages
        self.messages.removeAll(keepingCapacity: true)
        scheduled = false
        destinations.removeAll { $0.runtime == nil }
        let destinations = self.destinations
        lock.unlock()
        for (topic, payload) in messages {
            for destination in destinations {
                if let runtime = destination.runtime, runtime.documentScope === self { runtime.handle("message", [topic, payload]) }
            }
        }
    }
}
