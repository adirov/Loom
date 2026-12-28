import CLoomBridge
import Foundation
import LoomBridge

package protocol LoomRustSessionHost: AnyObject {
    var reason: String? { get set }
    var leasedLists: [Int32] { get }
    func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]?
    func finishPageRows() -> Bool
    func captureMoves(_ event: [Value])
    func prepareTail(after old: [Value], spans: [Value])
}

package extension LoomBridgeObject {
    func observe(_ command: [Value]) -> LoomRustReader? {
        let bytes = LoomRustPacket(.list(command)).bytes
        return (try? use { loom_page_observe($0, bytes, bytes.count) }.bytes()).map { LoomRustReader($0) }
    }
}

public final class LoomRule {
    public let document: Document
    public var imageSizes: ((String) -> CGSize?)?
    public var onEmit: ((String, [Value]) -> Void)?
    fileprivate let environment: LoomEnvironment?
    private let functions: [(([Value]) -> Value)?]
    private var session: LoomRustSession?

    public init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust) {
        self.document = document
        self.environment = environment
        functions = libraries?.resolve(document, trust: trust).pure ?? []
        let program = Document(title: document.title, state: document.state, linked: document.exprs, actions: document.actions, nodes: [Node(kind: .spacer)], root: 0,
                               functions: document.functions, handlers: document.handlers, sources: [], meta: [:], vectors: [])
        session = LoomRustSession(program, trust, libraries, initialState: initialState, rule: self)
    }

    fileprivate func answer(_ name: String, _ args: [Value]) -> Value? {
        guard let i = document.functions.firstIndex(of: name), functions.indices.contains(i), let body = functions[i] else { return .null }
        return LoomStandardLibrary.environmentQueries[name]?(args, environment) ?? body(args)
    }

    public func set(_ name: String, _ value: Value) {
        if let slot = document.slot(named: name) { _ = session?.send([.int(0), .int(slot), value]) }
    }

    @discardableResult public func handle(_ name: String, _ args: [Value] = []) -> Bool {
        guard document.handlers.contains(where: { $0.name == name }) else { return false }
        return session?.deliver([.int(1), .string(name), .list(args)]) != nil
    }

    public func value(of name: String) -> Value? { document.slot(named: name).flatMap { session?.read($0) } }
    public func run(_ name: String, _ args: [Value] = [], reading slot: String) -> Value? {
        if onEmit != nil { return handle(name, args) ? value(of: slot) : nil }
        guard let index = document.slot(named: slot), document.handlers.contains(where: { $0.name == name }) else { return nil }
        guard let session, var answer = session.request([.string("rule"), .double(ProcessInfo.processInfo.systemUptime), .string(name), .list(args), .int(index)]),
              let deadline = answer.double() else { return nil }
        session.schedule(deadline)
        return answer.value()
    }
    public func cancelScheduledActions() { session?.control("cancel", nil) }
}

public enum LoomHeadlessPage {
    public static func open(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true,
                            libraries: LoomLibraries? = nil, trust: LoomTrust, defaultAwaitTimeout: Double? = nil) -> LoomRuntime? {
        guard let session = LoomRustSession(document, trust, libraries, initialState: initialState) else { return nil }
        if let defaultAwaitTimeout, session.request([.string("awaitTimeout"), .double(defaultAwaitTimeout)]) == nil { return nil }
        let host = LoomRuntime(document: document, environment: environment, initialState: initialState, lazy: lazy, libraries: libraries, trust: trust, openSession: {
            session.runtime = $0
            return session.deliver([.int(2), .int(0)]) == nil ? nil : session
        })
        return host.pageSession == nil ? nil : host
    }
}

package final class LoomRustSession: LoomPageSession {
    private struct Host { weak var session: LoomRustSession? }
    private static var hosts: [UInt64: Host] = [:], next: UInt64 = 0
    private static let lock = NSRecursiveLock()
    package static var owners: [LoomRustSessionHost] { lock.withLock { hosts.values.compactMap { $0.session?.owner } } }
    private let id: UInt64
    fileprivate weak var runtime: LoomRuntime?
    private var awaitingReply = false
    private weak var text: TextMeasurer?
    private weak var rule: LoomRule?
    package weak var owner: LoomRustSessionHost?
    package private(set) var handle: LoomBridgeObject?
    private var wake: DispatchWorkItem?, due = Double.infinity
    package var dirty = true, changesFromRender = false
    private var chunks: [UInt8] = [], chunkShapes: [LoomShape] = [], snapshots: [Int: [Value]] = [:], reads: [Int: (revision: Int, value: Value)] = [:], sent: [Int: (revision: Int, rows: [Value])] = [:]
    private static let edited = 16 ... 2_048

    package static func bindings(_ runtime: LoomRuntime) -> Value {
        bindings(runtime.document, runtime.trust, runtime.libraries)
    }

    private static func bindings(_ document: Document, _ trust: LoomTrust, _ libraries: LoomLibraries?) -> Value {
        .list(document.functions.flatMap { name in
            var declared = libraries?.functions(named: name) ?? []
            #if DEBUG
            if declared.isEmpty, trust == .app, let stubs = libraries?.stubs?() { declared = stubs.functions(named: name) }
            #endif
            return declared.filter { trust.allows($0.access) }.map { function in
                Value.list([.string(name), .int(Int(function.kind.rawValue)), .int(Int(function.access.rawValue)), .int(function.arity.lowerBound), .int(function.arity.upperBound)])
            }
        })
    }

    private static func animates(_ ops: [ActionOp]) -> Bool {
        ops.contains { op in
            if case .animate = op { return true }
            return op.blocks.contains(where: animates)
        }
    }

    package convenience init?(_ runtime: LoomRuntime, owner: LoomRustSessionHost? = nil, text: TextMeasurer? = nil, settings: Value? = nil, colors: Value = .record([:]), backdrop: Value = .null, drawsPins: Bool = false) {
        self.init(runtime.document, runtime.trust, runtime.libraries, runtime: runtime, owner: owner, text: text, settings: settings, colors: colors, backdrop: backdrop, drawsPins: drawsPins)
    }

    fileprivate init?(_ document: Document, _ trust: LoomTrust, _ libraries: LoomLibraries?, initialState: [String: Value] = [:], rule: LoomRule? = nil, runtime: LoomRuntime? = nil, owner: LoomRustSessionHost? = nil, text: TextMeasurer? = nil, settings: Value? = nil, colors: Value = .record([:]), backdrop: Value = .null, drawsPins: Bool = false) {
        id = Self.lock.withLock { Self.next += 1; return Self.next }
        self.rule = rule; self.runtime = runtime; self.owner = owner; self.text = text
        let displayOnly = settings != nil
        Self.lock.withLock { Self.hosts[id] = Host(session: self) }
        let bytes = [UInt8]((displayOnly ? document.withoutBehaviour() : document).encoded())
        let settings: Value = settings ?? .list([.int(0), .int(0), .int(0), .int(1), .int(1), .int(0), .null, .int(0)])
        let initial = runtime?.slots.enumerated().map { slot, value -> Value in
            if !drawsPins, case let .list(items) = value, items.count >= 256 { return .list([.int(slot), .null, .int(items.count), .bool(true)]) }
            return .list([.int(slot), value])
        } ?? initialState.compactMap { name, value in document.slot(named: name).map { .list([.int($0), value]) } }
        let mode: [Value] = drawsPins ? [.string("drawsPins"), .bool(document.actions.contains { Self.animates($0.ops) })] : LoomSwiftTrial.rustOnly || runtime == nil ? [.bool(!displayOnly), .string("rawInputs")] : displayOnly ? [] : [.bool(true)]
        let config = LoomRustPacket(.list([settings, Self.bindings(document, trust, libraries), .list(initial), colors, backdrop] + mode), compact: true)
        handle = try? LoomBridgeObject(loom_page_open_hosted(bytes, bytes.count, UInt32(trust.rawValue), config.bytes, config.bytes.count, id, Self.ask))
        chunks = []; chunkShapes = []
        if handle == nil { return nil }
        if !displayOnly, runtime != nil || rule != nil { _ = send([.int(2), .int(0)]) }
    }
    deinit { wake?.cancel(); Self.lock.withLock { Self.hosts[id] = nil } }
    private static let ask: LoomPageAsk = { host, kind, request, length in
        guard let session = lock.withLock({ hosts[host]?.session }) else { return }
        let runtime = session.runtime, environment = runtime?.environment ?? session.rule?.environment
        var bytes = [UInt8](repeating: 0, count: length)
        guard loom_bridge_read(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes), answer: [UInt8]?
        switch kind {
        case 2:
            guard let name = reader.text(), let args = reader.values() else { return }
            answer = (runtime?.answer(function: name, args) ?? session.rule?.answer(name, args) ?? (name == "time.media" ? .double(LoomTraceClock.uptime()) : nil)).map { LoomRustPacket($0).bytes }
        case 3:
            guard let runtime, let code = reader.byte(), let args = reader.values() else { return }
            if LoomSwiftTrial.rustOnly, runtime.trust == .app {
                runtime.document.refused("vm.builtin.\(code)", "answer(builtin:_:)", ""); answer = LoomRustPacket(.null).bytes
            } else { answer = runtime.answer(builtin: code, args).map { LoomRustPacket($0).bytes } }
        case 4:
            let message = String(decoding: bytes, as: UTF8.self)
            if let owner = session.owner { owner.reason = message } else { NSLog("Loom page session %@", message) }
        case 12: answer = environment.map { Array($0.localized(String(decoding: bytes, as: UTF8.self)).utf8) }
        case 16:
            guard let fn = reader.byte().flatMap(Builtin.init(rawValue:)), let args = reader.values(),
                  let fields = LoomLocaleFormatters.nativeFields(fn, arguments: args, environment: environment) else { return }
            answer = LoomRustPacket(.list(fields)).bytes
        case 15: answer = reader.text().map { [(environment?.drawsSymbol($0) ?? LoomSymbolAvailability.isAvailable($0)) ? 1 : 0] }
        case 13: answer = reader.text().flatMap { runtime?.imageSizes?($0) ?? session.rule?.imageSizes?($0) ?? environment?.imageSize($0) }.map(LoomRustPacket.size)
        case 11:
            guard let runtime, let node = reader.count().flatMap(Int32.init(exactly:)), let id = reader.integer(8), let key = reader.value(), let item = reader.value() else { return }
            answer = [runtime.preparePageRow(id, node: node, key: key, item: item) ? 1 : 0]
        case 7, 9:
            guard let runtime, let slot = reader.count(), let start = reader.count(), let count = reader.count(), reader.isAtEnd, runtime.document.state.indices.contains(slot) else { return }
            if kind == 9, count == 0, start == 0 {
                guard case let .list(items) = runtime.slotValue(slot), let data = LoomRustPacket.snapshot(items) else { return }
                session.snapshots[slot] = items; answer = data
            } else if kind == 9, count == 0 {
                guard let items = session.snapshots[slot], LoomRustPacket.column(items, start - 1, into: &session.chunks) else { return }
                _ = loom_page_answer(request, session.chunks, session.chunks.count)
            } else {
                if kind == 7 { session.snapshots[slot] = nil }
                let source = kind == 7 ? runtime.slotValue(slot) : session.snapshots[slot].map(Value.list)
                guard case let .list(items)? = source, start <= items.count, count <= items.count - start else { return }
                let n = LoomRustPacket.encodeChunk(items, range: start ..< start + count, into: &session.chunks, shapes: &session.chunkShapes)
                _ = loom_page_answer(request, session.chunks, n)
                return
            }
        default: answer = session.owner?.answer(kind, reader) ?? session.text?.pageMeasurement(kind, reader)
        }
        if let answer { _ = loom_page_answer(request, answer, answer.count) }
    }
    package func request(_ command: [Value]) -> LoomRustReader? {
        guard let handle else { return nil }
        let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(command), compact: true).bytes
        return (try? handle.use { loom_page_advance($0, packet, packet.count) }.bytes()).map { LoomRustReader($0) }
    }
    package func platformNodes(pins: Bool) -> LoomPlatformNodes? {
        guard var reader = handle?.observe([.string("platformNodes"), .bool(pins)]), let drops = reader.byte(), let count = reader.count() else { return nil }
        var nodes: [LoomPlatformNodes.Node] = []
        for _ in 0..<count {
            guard let node = reader.count(), let parent = reader.count(), let size = reader.count() else { return nil }
            var properties: [(PropKey, Value)] = []
            for _ in 0..<size {
                guard let key = reader.integer(2), let prop = PropKey(rawValue: UInt16(key)), let value = reader.value() else { return nil }
                properties.append((prop, value))
            }
            nodes.append((Int32(truncatingIfNeeded: node), Int32(truncatingIfNeeded: parent), properties))
        }
        return LoomPlatformNodes(nodes: nodes, drops: drops != 0)
    }
    package func snapshot() -> [Value] {
        let count = runtime?.document.state.count ?? 0
        if Thread.isMainThread { return changed(0 ..< count) }
        var reader = request([.string("read"), .null])
        return reader?.values() ?? Array(repeating: .null, count: count)
    }
    private func changed(_ slots: Range<Int>) -> [Value] {
        guard var reader = request([.string("changed"), .int(slots.lowerBound), .list(slots.map { .int(reads[$0]?.revision ?? 0) })]) else { return slots.map { _ in .null } }
        return slots.map { slot in
            guard let tag = reader.byte() else { return .null }
            if tag != 0 {
                guard let revision = reader.integer(8).flatMap(Int.init(exactly:)) else { return .null }
                if tag == 2 {
                    guard var rows = reads.removeValue(forKey: slot)?.value.asList, let start = reader.count(), let end = reader.count(),
                          start <= end, end <= rows.count, let replacement = reader.values() else { return .null }
                    rows.replaceSubrange(start ..< end, with: replacement)
                    reads[slot] = (revision, .list(rows))
                } else { reads[slot] = reader.value(snapshots: snapshots).map { (revision, $0) } }
            }
            return reads[slot]?.value ?? .null
        }
    }
    private func shared(_ command: [Value]) -> Value {
        var reader = request(command)
        return reader?.slot().map(read) ?? reader?.value(snapshots: snapshots) ?? .null
    }
    package func listCount(_ slot: Int) -> Int? { shared([.string("listCount"), .int(slot)]).asInt }
    package func read(_ slot: Int) -> Value { Thread.isMainThread ? changed(slot ..< slot + 1)[0] : shared([.string(snapshots.isEmpty ? "read" : "readShared"), .int(slot)]) }
    package func evaluate(_ expression: Int32, _ locals: [Value]) -> Value { shared([.string("evalShared"), .int(Int(expression)), .list(locals)]) }
    package func send(_ event: [Value]) -> [Int] {
        if event.first == .int(7) { owner?.captureMoves(event) }
        if event.first == .int(0), let slot = event[1].asInt, case let .list(rows) = event[2], Self.edited.contains(rows.count) { return set(slot, rows, event[3...]) }
        return deliver(event) ?? []
    }
    fileprivate func deliver(_ event: [Value], reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        accept([.string("send"), .double(ProcessInfo.processInfo.systemUptime), .list(event)], reply: reply)
    }
    package static func common(_ old: [Value], _ new: [Value]) -> (head: Int, tail: Int) {
        let most = min(old.count, new.count), head = (0 ..< most).first { old[$0] != new[$0] } ?? most
        let rest = most - head, oldEnd = old.count - 1, newEnd = new.count - 1
        let tail = (0 ..< rest).first { old[oldEnd - $0] != new[newEnd - $0] }
        return (head, tail ?? rest)
    }
    private func set(_ slot: Int, _ rows: [Value], _ asked: ArraySlice<Value>) -> [Int] {
        var changed: [Int] = []
        func edit(_ known: Int?, _ head: Int, _ tail: Int) -> Bool {
            var revision = 0
            let items = Value.list(head + tail == 0 ? rows : Array(rows[head ..< rows.count - tail]))
            changed += deliver([.int(12), .int(slot), known.map(Value.int) ?? .null, .int(head), .int(tail), items] + asked) { revision = $0.integer(8).flatMap(Int.init(exactly:)) ?? 0 } ?? []
            if revision != 0, revision != known { sent[slot] = (revision, rows) }
            return revision != 0
        }
        if let (revision, old) = sent[slot] {
            let (head, tail) = Self.common(old, rows)
            if head * 2 > rows.count, head < rows.count, runtime?.trust == .app, Thread.isMainThread { owner?.prepareTail(after: old, spans: rows) }
            if (head + tail) * 2 > rows.count, edit(revision, head, tail) { return changed }
        }
        _ = edit(nil, 0, 0)
        return changed
    }
    package func control(_ name: String, _ id: UInt64?) {
        if name == "bindings", let runtime { _ = request([.string(name), Self.bindings(runtime)]) }
        else if name == "resume" { _ = accept([.string(name)]) }
        else { _ = request([.string(name)] + (id.map { [.int(Int($0))] } ?? [])) }
    }
    private var leasedLists: [Int32] = [], rowMotion: Double?
    package func moveRows(_ duration: Double) { rowMotion = duration; dirty = true }
    package func stopPageRows() {
        guard let runtime, !leasedLists.isEmpty else { return }
        leasedLists = []
        _ = request([.string("leaseLists"), .list([])])
        _ = request([.string("retireRows"), .list([])])
        runtime.releasePageRows()
        finishPageRows(runtime)
    }
    private func finishPageRows(_ runtime: LoomRuntime) { if runtime.hasPendingLazyRowRemovals, owner?.finishPageRows() == nil { runtime.finishLazyRowRemovals([]) } }
    package func retirePageRows() {
        guard let runtime, runtime.hasLazyRowResources, var reply = request([.string("retireRows"), .list(leasedLists.map { .int(Int($0)) })]) else { return }
        while let id = reply.integer(8) { runtime.releasePageRow(id) }
        finishPageRows(runtime)
    }
    package func leasePageRows(_ nodes: [Int32]) -> Bool {
        guard nodes != leasedLists else { return true }
        guard request([.string("leaseLists"), .list(nodes.map { .int(Int($0)) })]) != nil else { return false }
        leasedLists = nodes
        return true
    }
    package func render(_ settings: [Value], _ scrolls: [Value]) -> Bool {
        guard leasePageRows(owner?.leasedLists ?? []) else { return false }
        dirty = false
        var command: [Value] = [.string("render"), .list(settings), .list(scrolls)]
        if let rowMotion { command.append(.double(rowMotion)); self.rowMotion = nil }
        return accept(command) != nil
    }
    package func theme(_ colors: Value, _ wallpaper: Value) -> Bool { accept([.string("theme"), colors, wallpaper]) != nil }
    package func drop(_ contents: LoomDropContents, phase: String, at point: CGPoint) -> Bool {
        var taken = false
        _ = accept([.string("drop"), .string(phase), .double(point.x), .double(point.y), .int(Int(contents.kinds)),
                    .list(contents.files.map(Value.string)), .string(contents.text), .string(contents.board)], reply: { taken = $0.byte() == 1 })
        return taken
    }

    package func accept(_ command: [Value], opening: ((inout LoomRustReader, () -> [Int]?) -> [Int]?)? = nil, reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        let previous = runtime?.observedPageState
        guard runtime != nil || rule != nil, var reader = request(command) else { return nil }
        if let opening, let size = reader.count(), size > 0 {
            guard var anchor = reader.slice(size) else { return nil }
            return opening(&anchor) { deliver(&reader, previous, command, reply) }
        }
        return deliver(&reader, previous, command, reply)
    }

    fileprivate func schedule(_ deadline: Double) {
        if deadline != due {
            wake?.cancel()
            due = deadline
            if deadline.isFinite {
                let item = DispatchWorkItem { [weak self] in self?.due = .infinity; _ = self?.send([.int(2), .int(0)]) }
                wake = item
                DispatchQueue.main.asyncAfter(deadline: .now() + max(0, deadline - ProcessInfo.processInfo.systemUptime), execute: item)
            }
        }
    }

    private func deliver(_ reader: inout LoomRustReader, _ previous: [Value]?, _ command: [Value], _ reply: ((inout LoomRustReader) -> Void)?) -> [Int]? {
        let runtime = runtime
        guard let ms = reader.count(), let deadline = reader.double(), let changed = reader.counts() else { return nil }
        if !changed.isEmpty { dirty = true; changesFromRender = command.first == .string("render") }
        schedule(deadline)
        runtime?.pageChanged(changed, animation: Double(ms) / 1000, previous: previous)
        guard let effects = reader.count() else { return nil }
        for _ in 0 ..< effects {
            guard let kind = reader.byte() else { return nil }
            var request: UInt64 = 0, branch = 0, slot = 0
            if kind <= 1 {
                guard let token = reader.integer(8), let index = reader.byte() else { return nil }
                request = token; branch = Int(index)
                if kind == 1 { runtime?.pageEffect(kind, "", [], request: request, branch: branch); continue }
                guard reader.double() != nil else { return nil }
            } else if kind == 4 {
                guard let index = reader.count(), let generation = reader.integer(8) else { return nil }
                slot = index; request = generation
            }
            guard let name = reader.text(), let args = reader.values() else { return nil }
            if kind == 3 { rule?.onEmit?(name, args) }
            runtime?.pageEffect(kind, name, args, slot: slot, request: request, branch: branch)
        }
        if owner == nil, let runtime, let delegate = runtime.delegate {
            let wasWaiting = awaitingReply
            awaitingReply = runtime.pendingAwaitCount > 0
            if wasWaiting, !awaitingReply, changed.isEmpty { delegate.loomRuntimeNeedsFlush(runtime) }
        }
        reply?(&reader)
        return changed
    }
}
