import CLoomBridge
import Foundation
import LoomBridge

package protocol LoomRustSessionHost: AnyObject {
    var reason: String? { get set }
    var leasedLists: [Int32] { get }
    func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]?
    func finishPageRows() -> Bool
    func captureMoves(_ event: [Value])
    func prepareTail(spans: [Value])
}

package struct LoomPageScope {
    package let generation, revision, presented: UInt64
    package let identity: UInt64?
    package let index: Int?

    fileprivate init(_ bytes: [UInt8], element: Bool) throws {
        var reader = LoomRustReader(bytes)
        guard let page = reader.integer(8), let current = reader.integer(8), let shown = reader.integer(8), page != 0, shown <= current else { throw LoomBridgeError.failed }
        (generation, revision, presented) = (page, current, shown)
        identity = element ? reader.integer(8) : nil
        index = element ? reader.count() : nil
        guard reader.isAtEnd, !element || identity != nil && index != nil else { throw LoomBridgeError.failed }
    }

    fileprivate var version: [Value] { [.int(Int(truncatingIfNeeded: generation)), .int(Int(truncatingIfNeeded: revision))] }
}

package extension LoomBridgeObject {
    func scope(presented: Bool = false) throws -> LoomPageScope { try scoped(presented ? [.bool(true)] : [], element: false) }
    func resolve(_ scope: LoomPageScope, name: String? = nil) throws -> LoomPageScope {
        try scoped(scope.version + [scope.identity.map { .int(Int(truncatingIfNeeded: $0)) } ?? .null, name.map(Value.string) ?? .null], element: true)
    }
    private func scoped(_ arguments: [Value], element: Bool) throws -> LoomPageScope {
        let bytes = LoomRustPacket(.list([.string("scope")] + arguments)).bytes
        return try LoomPageScope(use { loom_page_observe($0, bytes, bytes.count) }.bytes(), element: element)
    }
    func present(_ scope: LoomPageScope, success: Bool) throws -> LoomPageScope {
        let bytes = Array("LPS1".utf8) + LoomRustPacket(.list([.string("present")] + scope.version + [.bool(success)])).bytes
        return try LoomPageScope(use { loom_page_advance($0, bytes, bytes.count) }.bytes(), element: false)
    }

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

    public func set(_ name: String, _ value: Value) { if let slot = document.slot(named: name) { session?.send([.int(0), .int(slot), value]) } }

    @discardableResult public func handle(_ name: String, _ args: [Value] = []) -> Bool {
        document.handlers.contains { $0.name == name } && session?.deliver([.int(1), .string(name), .list(args)]) != nil
    }

    public func value(of name: String) -> Value? { document.slot(named: name).flatMap { session?.read($0) } }
    public func run(_ name: String, _ args: [Value] = [], reading slot: String) -> Value? {
        if onEmit != nil { return handle(name, args) ? value(of: slot) : nil }
        guard let index = document.slot(named: slot), document.handlers.contains(where: { $0.name == name }) else { return nil }
        guard let session, var answer = session.request([.string("rule"), .double(ProcessInfo.processInfo.systemUptime), .string(name), .list(args), .int(index)]),
              let deadline = answer.double(), deadline > -.infinity, let value = answer.value(), answer.isAtEnd else { return nil }
        session.schedule(deadline)
        return value
    }
    public func cancelScheduledActions() { session?.control("cancel", nil) }
}

public enum LoomHeadlessPage {
    public static func open(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true,
                            libraries: LoomLibraries? = nil, trust: LoomTrust, defaultAwaitTimeout: Double? = nil) -> LoomRuntime? {
        if let defaultAwaitTimeout, !defaultAwaitTimeout.isFinite || defaultAwaitTimeout <= 0 { return nil }
        let host = LoomRuntime(document: document, environment: environment, initialState: initialState, lazy: lazy, libraries: libraries, trust: trust,
                               openSession: { LoomRustSession(document, trust, libraries, runtime: $0, rawInputs: true) })
        if let defaultAwaitTimeout { host.defaultAwaitTimeout = defaultAwaitTimeout }
        return host.pageSession == nil ? nil : host
    }
}

package final class LoomRustSession {
    private struct Host { weak var session: LoomRustSession? }
    private static var hosts: [UInt64: Host] = [:], next: UInt64 = 0
    private static let lock = NSRecursiveLock()
    package static var owners: [LoomRustSessionHost] { lock.withLock { hosts.values.compactMap { $0.session?.owner } } }
    private let id: UInt64
    fileprivate weak var runtime: LoomRuntime?
    private(set) var directInput = false
    private var awaitingReply = false
    weak var text: TextMeasurer?
    var measuring: [Element]?
    var measuringLeaf = false
    private var projection: (environment: LoomEnvironment, text: TextMeasurer?)?
    package func searchRow(_ list: Element, _ index: Int, width: CGFloat?, limit: Int, environment: LoomEnvironment, text: TextMeasurer?, leaves: Bool = false) -> LoomRustReader? {
        guard projection == nil else { return nil }
        projection = (environment, text)
        defer { projection = nil }
        return handle?.observe([.string(leaves ? "findRow" : "findRowTree"), .int(Int(list.node)), .int(index), width.map { .double($0) } ?? .null, .int(limit)])
    }
    private let measurementEnvironment: LoomEnvironment?
    private let thread = ObjectIdentifier(Thread.current)
    private weak var rule: LoomRule?
    package weak var owner: LoomRustSessionHost?
    package private(set) var handle: LoomBridgeObject?
    private var cancelWake: (() -> Void)?, due = Double.infinity, clock = 0.0
    package var windowClock: (now: () -> Double, media: () -> Double)?
    private var timers: LoomActionTimers?
    var actionError: String? {
        switch failure as? LoomPageFailure {
        case .timerLimit: return "timer limit"
        case .actionLimit: return "action instruction limit"
        case .expressionLimit: return "expression instruction limit"
        case .arenaLimit: return "value arena"
        case .stateLimit: return "state memory limit"
        case .elementLimit: return runtime?.exceeded
        default: return nil
        }
    }
    package var dirty = true, changesFromRender = false
    private var chunks: [UInt8] = [], chunkShapes: [LoomShape] = []
    package static let initialSurface: Value = .list([.int(0), .int(0), .int(0), .int(1), .int(1), .int(0), .null, .int(0)])

    package func measure(_ limit: CGSize, text: TextMeasurer, resources: Int, scale: Double) -> CGSize? {
        guard thread == ObjectIdentifier(Thread.current) else { return nil }
        if self.text == nil, owner == nil { self.text = text }
        guard var reply = handle?.observe([.string("measure"), .double(limit.width.isFinite ? Double(limit.width) : -1), .double(limit.height.isFinite ? Double(limit.height) : -1), .int(resources), .double(scale)]),
              let size = reply.size(), reply.isAtEnd else { return nil }
        return size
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

    package convenience init?(_ runtime: LoomRuntime, text: TextMeasurer? = nil, settings: Value? = nil, drawsPins: Bool = false) {
        self.init(runtime.document, runtime.trust, runtime.libraries, runtime: runtime, text: text, settings: settings, drawsPins: drawsPins)
    }

    package init?(_ document: Document, _ trust: LoomTrust, _ libraries: LoomLibraries?, measurementEnvironment: LoomEnvironment? = nil, initialState: [String: Value] = [:], rule: LoomRule? = nil, runtime: LoomRuntime? = nil, text: TextMeasurer? = nil, settings: Value? = nil, drawsPins: Bool = false, rawInputs: Bool = false) {
        id = Self.lock.withLock { Self.next += 1; return Self.next }
        self.measurementEnvironment = measurementEnvironment
        self.rule = rule; self.runtime = runtime; self.text = text
        let displayOnly = settings != nil
        Self.lock.withLock { Self.hosts[id] = Host(session: self) }
        let bytes = displayOnly ? document.memoized("offscreenBytes") { [UInt8](document.withoutBehaviour().encoded()) } : [UInt8](document.encoded())
        let settings = settings ?? Self.initialSurface
        let initial = runtime?.slots.enumerated().map { slot, value -> Value in
            if case let .list(items) = value, items.count >= 256 { return .list([.int(slot), .null, .int(items.count)]) }
            return .list([.int(slot), value])
        } ?? initialState.compactMap { name, value in document.slot(named: name).map { .list([.int($0), value]) } }
        var mode: [Value] = drawsPins ? [.bool(true), .string("drawsPins")] : rawInputs || measurementEnvironment != nil || LoomSwiftTrial.rustOnly || runtime == nil ? [.bool(!displayOnly || measurementEnvironment != nil), .string("rawInputs")] : displayOnly ? [] : [.bool(true)]
        if let runtime, trust < .app, runtime.maximumElements < LoomRuntimeLimits.elements { mode += [.string("elementLimit"), .int(runtime.maximumElements)] }
        let config = LoomRustPacket(.list([settings, Self.bindings(document, trust, libraries), .list(initial), .record([:]), .null] + mode), compact: true)
        let opened = loom_page_open_hosted(bytes, bytes.count, UInt32(trust.rawValue), config.bytes, config.bytes.count, id, Self.ask)
        chunks = []; chunkShapes = []
        do { handle = try LoomBridgeObject(opened) }
        catch LoomPageFailure.frameLimit { runtime?.exceeded = "frame instruction limit"; return nil }
        catch LoomPageFailure.elementLimit { runtime?.exceeded = "more than \(runtime?.maximumElements ?? LoomRuntimeLimits.elements) elements"; return nil }
        catch LoomPageFailure.timeLimit { runtime?.exceeded = "evaluation ran longer than \(LoomRuntimeLimits.evaluationSeconds) s"; return nil }
        catch { return nil }
        if let runtime, runtime.defaultAwaitTimeout != LoomRuntimeLimits.defaultAwaitTimeout, !setAwaitTimeout(runtime.defaultAwaitTimeout) { return nil }
        if !displayOnly, runtime != nil || rule != nil, deliver([.int(2), .int(0)]) == nil { return nil }
    }
    deinit { cancelWake?(); Self.lock.withLock { Self.hosts[id] = nil } }
    package private(set) var measuringMedia: UInt64?
    private static let ask: LoomPageAsk = { host, kind, request, length in
        guard let session = lock.withLock({ hosts[host]?.session }) else { return }
        let runtime = session.runtime, environment = session.projection?.environment ?? session.measurementEnvironment ?? runtime?.environment ?? session.rule?.environment
        var bytes = [UInt8](repeating: 0, count: length)
        guard loom_bridge_read(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes), answer: [UInt8]?
        if session.projection != nil && ![0, 1, 2, 6, 10, 12, 13, 15, 16, 21].contains(kind) { return }
        switch kind {
        case 2:
            guard let name = reader.text(), let args = reader.values(), reader.isAtEnd else { return }
            if let projection = session.projection {
                guard let fn = runtime?.document.functions.firstIndex(of: name) else { return }
                answer = LoomRustPacket(projection.environment.host(Int32(fn), args)).bytes
            } else { answer = (runtime?.answer(function: name, args) ?? session.rule?.answer(name, args) ?? LoomStandardLibrary.environmentQueries[name]?(args, environment) ?? (name == "time.media" ? .double(session.windowClock?.media() ?? LoomTraceClock.uptime()) : nil)).map { LoomRustPacket($0).bytes } }
        case 3:
            guard let runtime, let code = reader.byte(), let args = reader.values(), reader.isAtEnd else { return }
            if LoomSwiftTrial.rustOnly, runtime.trust == .app {
                runtime.document.refused("vm.builtin.\(code)", "answer(builtin:_:)", ""); answer = LoomRustPacket(.null).bytes
            } else { answer = runtime.answer(builtin: code, args).map { LoomRustPacket($0).bytes } }
        case 4:
            let message = String(decoding: bytes, as: UTF8.self)
            if let owner = session.owner { owner.reason = message } else { NSLog("Loom page session %@", message) }
        case 12: answer = environment.map { Array($0.localized(String(decoding: bytes, as: UTF8.self)).utf8) }
        case 23:
            guard let runtime, let measurer = session.text, !(measurer is LoomRustMeasurer),
                  let index = reader.count(), let node = reader.count(), let row = reader.count(), let operation = reader.byte(),
                  let frame = reader.rect(), let width = reader.double(), reader.isAtEnd else { return }
            if session.measuring == nil {
                var all: [Element] = []
                runtime.root.forEachInSubtree { all.append($0) }
                session.measuring = all
            }
            guard let all = session.measuring, all.indices.contains(index), Int(all[index].node) == node else { return }
            let element = all[index]
            if row != Int(UInt32.max) {
                guard let item = sequence(first: element, next: { $0.parent }).first(where: { $0.parent?.kind == .forEach }),
                      item.locals.last?.asInt == row else { return }
            }
            if element.frame != frame {
                element.touchToRoot()
                element.dirty.insert(.moved)
            }
            element.frame = frame
            session.measuringLeaf = true
            defer { session.measuringLeaf = false }
            if operation == 0 {
                var out = LoomRustPacket.size(measurer.measureText(element, maxWidth: width))
                out[5] = 3
                out.append(measurer.textBrokeLines(element).map { $0 ? 2 : 1 } ?? 0)
                answer = out
            } else if operation == 1 {
                answer = LoomRustPacket.size(measurer.imageSize(element))
            } else {
                measurer.imagePlaced(element)
                answer = LoomRustPacket.size(.zero)
            }
        case 21:
            guard let key = reader.text(), let args = reader.values(), reader.isAtEnd else { return }
            answer = environment?.formatted(key, args).map { Array($0.utf8) }
        case 16:
            guard let fn = reader.byte().flatMap(Builtin.init(rawValue:)), let args = reader.values(),
                  reader.isAtEnd, let fields = LoomLocaleFormatters.nativeFields(fn, arguments: args, environment: environment) else { return }
            answer = LoomRustPacket(.list(fields)).bytes
        case 15: answer = reader.text().map { [(environment?.drawsSymbol($0) ?? LoomSymbolAvailability.isAvailable($0)) ? 1 : 0] }
        case 13 where session.projection != nil: answer = reader.text().flatMap { environment?.imageSize($0) }.map(LoomRustPacket.size)
        case 13: answer = reader.text().flatMap { runtime?.imageSizes?($0) ?? session.rule?.imageSizes?($0) ?? environment?.imageSize($0) }.map(LoomRustPacket.size)
        case 11:
            guard let runtime, let node = reader.count().flatMap(Int32.init(exactly:)), let id = reader.integer(8), let key = reader.value(), let item = reader.value(), reader.isAtEnd else { return }
            answer = [runtime.preparePageRow(id, node: node, key: key, item: item) ? 1 : 0]
        case 7:
            guard let runtime, let slot = reader.count(), let start = reader.count(), let count = reader.count(), reader.isAtEnd,
                  runtime.document.state.indices.contains(slot), case let .list(items) = runtime.slotValue(slot),
                  start <= items.count, count <= items.count - start else { return }
            let n = LoomRustPacket.encodeChunk(items, range: start ..< start + count, into: &session.chunks, shapes: &session.chunkShapes)
            _ = loom_page_answer(request, session.chunks, n)
            return
        case _ where session.projection != nil: answer = session.projection?.text?.pageMeasurement(kind, reader)
        default:
            if kind == 5 { var media = reader; session.measuringMedia = media.slice(16).flatMap { _ in media.integer(8) } }
            answer = session.owner?.answer(kind, reader) ?? session.text?.pageMeasurement(kind, reader)
            session.measuringMedia = nil
        }
        if let answer { _ = loom_page_answer(request, answer, answer.count) }
    }
    package private(set) var failure: Error?
    package func request(_ command: [Value]) -> LoomRustReader? {
        guard let handle else { return nil }
        let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(command), compact: true).bytes
        failure = nil
        let call = command.first == .string("focusKey") || command.first?.asString?.hasPrefix("pointer") == true ? loom_page_input : loom_page_advance
        do { return try LoomRustReader(handle.use { call($0, packet, packet.count) }.bytes()) }
        catch LoomPageFailure.elementLimit { failure = LoomPageFailure.elementLimit; runtime?.exceeded = "more than \(runtime?.maximumElements ?? LoomRuntimeLimits.elements) elements"; return nil }
        catch { failure = error; return nil }
    }
    package func platformNodes(pins: Bool) -> LoomPlatformNodes? {
        guard var reader = handle?.observe([.string("platformNodes"), .bool(pins)]), let drops = reader.byte(), drops <= 1,
              let nodes: [LoomPlatformNodes.Node] = reader.items(minimum: 12, { input in
                  guard let node = input.count().flatMap(Int32.init(exactly:)), let parent = input.count(), let props = input.properties() else { return nil }
                  return (node, Int32(truncatingIfNeeded: parent), props)
              }), reader.isAtEnd else { return nil }
        return LoomPlatformNodes(nodes: nodes, drops: drops != 0)
    }
    package func snapshot() -> [Value] {
        let count = runtime?.document.state.count ?? 0
        var reader = request([.string("read"), .null])
        guard let values = reader?.values(), values.count == count, reader?.isAtEnd == true else { return Array(repeating: .null, count: count) }
        return values
    }
    private func value(_ command: [Value]) -> Value {
        guard var reader = request(command), let value = reader.value(), reader.isAtEnd else { return .null }
        return value
    }
    package func listCount(_ slot: Int) -> Int? { value([.string("listCount"), .int(slot)]).asInt }
    package func read(_ slot: Int) -> Value { value([.string("read"), .int(slot)]) }
    package func evaluate(_ expression: Int32, _ locals: [Value]) -> Value { value([.string("eval"), .int(Int(expression)), .list(locals)]) }
    @discardableResult package func send(_ event: [Value]) -> [Int] {
        if event.first == .int(10) { dirty = true }
        if event.first == .int(0), event.count >= 3, case let .list(rows) = event[2], runtime?.trust == .app, Thread.isMainThread { owner?.prepareTail(spans: rows) }
        return deliver(event) ?? []
    }
    package func deliver(_ event: [Value], reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        if event.first == .int(7) { owner?.captureMoves(event) }
        clock = max(clock, runtime?.keepsTimers == true ? ProcessInfo.processInfo.systemUptime : windowClock?.now() ?? ProcessInfo.processInfo.systemUptime)
        if timers == nil, windowClock == nil, owner == nil, let runtime, runtime.actionTimerClock != nil || LoomActionTimers.scheduleFactory != nil {
            timers = LoomActionTimers(clock: runtime.actionTimerClock)
        }
        return accept([.string("send"), .double(clock), .list(event), .bool(timers != nil)], reply: reply)
    }
    package static func common(_ old: [Value], _ new: [Value]) -> (head: Int, tail: Int) {
        let most = min(old.count, new.count), head = (0 ..< most).first { old[$0] != new[$0] } ?? most
        let rest = most - head, oldEnd = old.count - 1, newEnd = new.count - 1
        let tail = (0 ..< rest).first { old[oldEnd - $0] != new[newEnd - $0] }
        return (head, tail ?? rest)
    }
    func setAwaitTimeout(_ seconds: Double) -> Bool { request([.string("awaitTimeout"), .double(seconds)]) != nil }
    package func control(_ name: String, _ id: UInt64?) {
        if name == "cancel" { _ = request([.string(name)]); timers?.cancelAll() }
        else if name == "bindings", let runtime { _ = request([.string(name), Self.bindings(runtime.document, runtime.trust, runtime.libraries)]) }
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
    package func render(_ settings: [Value], _ scrolls: [Value], theme: (Value, Value)? = nil) -> Bool {
        if let owner, !leasePageRows(owner.leasedLists) { return false }
        dirty = false
        var command: [Value] = [.string("render"), .list(settings), .list(scrolls)]
        if let theme { command.append(.list([theme.0, theme.1])) }
        if let rowMotion { command.append(.double(rowMotion)); self.rowMotion = nil }
        guard accept(command) != nil else { dirty = true; return false }
        return true
    }
    package func drop(_ contents: LoomDropContents, phase: String, at point: CGPoint) -> Bool {
        var taken = false
        _ = accept([.string("drop"), .string(phase), .double(point.x), .double(point.y), .int(Int(contents.kinds)),
                    .list(contents.files.map(Value.string)), .string(contents.text), .string(contents.board)], reply: { taken = $0.byte() == 1 })
        return taken
    }

    package func accept(_ command: [Value], opening: ((inout LoomRustReader, () -> [Int]?) -> [Int]?)? = nil, reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        let previous = runtime?.observedPageState
        guard runtime != nil || rule != nil, var reader = request(previous != nil && command.first == .string("send") ? command + [.bool(true)] : command) else { return nil }
        guard let opening else { return deliver(&reader, previous, command, reply) }
        guard let size = reader.count(), var anchor = reader.slice(size) else { return nil }
        return size == 0 ? deliver(&reader, previous, command, reply) : opening(&anchor) { deliver(&reader, previous, command, reply) }
    }

    fileprivate func schedule(_ deadline: Double) {
        guard deadline != due else { return }
        let cancel = cancelWake
        (due, cancelWake) = (deadline, nil)
        cancel?()
        guard deadline.isFinite else { return }
        let item = DispatchWorkItem { [weak self] in
            guard let self, self.due == deadline else { return }
            self.clock = max(self.clock, deadline)
            self.schedule(.infinity)
            if self.send([.int(2), .int(0)]).isEmpty, let runtime = self.runtime, runtime.awaitsFlush { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
        }
        if timers == nil, let runtime, let cancel = runtime.actionTimerClock?(.after, max(0, deadline - clock), item.perform) {
            cancelWake = cancel
            runtime.delegate?.loomRuntimeWillScheduleActions(runtime)
        } else {
            cancelWake = item.cancel
            DispatchQueue.main.asyncAfter(deadline: .now() + max(0, deadline - ProcessInfo.processInfo.systemUptime), execute: item)
        }
    }

    package func acceptInput(_ bytes: inout [UInt8], events: [[Value]]) -> Bool {
        var tail = LoomRustReader(bytes, start: bytes.count - 4)
        guard let end = tail.count(), end >= 4, end <= bytes.count - 4 else { return false }
        defer { bytes.removeLast(bytes.count - end) }
        if end == bytes.count - 4 { return true }
        var result = LoomRustReader(bytes, start: end, count: bytes.count - 4)
        return deliver(&result, nil, [.string("input"), .list(events.first ?? [])], nil) != nil
    }

    func deliver(_ reader: inout LoomRustReader, _ previous: [Value]?, _ command: [Value], _ reply: ((inout LoomRustReader) -> Void)?) -> [Int]? {
        failure = LoomPageFailure.invalid
        let slots = runtime?.document.state.count ?? rule?.document.state.count ?? 0
        guard let ms = reader.count(), let deadline = reader.double(), deadline > -.infinity, let changed = reader.counts(),
              (changed.last ?? -1) < slots, zip(changed, changed.dropFirst()).allSatisfy(<), let effects = reader.count() else { return nil }
        var actions: [() -> Void] = []
        var activated = false
        for _ in 0 ..< effects {
            guard let tag = reader.byte(), tag <= 8 || tag == 128 || tag == 130 || tag == 131 else { return nil }
            let kind = tag & 127
            activated = activated || tag >= 128
            if kind == 5 || kind == 6 {
                guard let id = reader.integer(8), id <= Int.max, let timers else { return nil }
                if kind == 6 { actions.append { timers.cancel(id) }; continue }
                guard let type = reader.byte().flatMap(LoomTimerKind.init(rawValue:)), let seconds = reader.double(), (0...3600).contains(seconds) else { return nil }
                actions.append { timers.host(id, type, seconds) { [weak self] in _ = self?.accept([.string("tick"), .int(Int(id))]) } }
                continue
            }
            var request: UInt64 = 0, branch = 0, slot = 0
            if kind <= 1 {
                guard let token = reader.integer(8), token <= Int.max, let index = reader.byte() else { return nil }
                request = token; branch = Int(index)
                if kind == 1 { actions.append { self.runtime?.pageEffect(kind, "", [], request: token, branch: Int(index)) }; continue }
                guard let timeout = reader.double(), timeout > -.infinity else { return nil }
            } else if kind == 4 {
                guard let index = reader.count(), index < slots, let generation = reader.integer(8), generation <= Int.max else { return nil }
                slot = index; request = generation
            }
            guard let name = reader.text(), let args = reader.values() else { return nil }
            actions.append { [request, branch, slot] in
                if kind == 0, self.request([.string("awaiting"), .int(Int(request)), .int(branch)]) == nil { return }
                let outer = self.directInput
                self.directInput = tag >= 128
                defer { self.directInput = outer }
                if kind == 2, name.hasPrefix("p2d."), let runtime = self.runtime, !self.dirty {
                    self.dirty = true
                    runtime.delegate?.loomRuntimeNeedsFlush(runtime)
                }
                if kind == 3 { self.rule?.onEmit?(name, args) }
                self.runtime?.pageEffect(kind, name, args, slot: slot, request: request, branch: branch)
            }
        }
        var fields: [String]?
        if command.count >= 3, command.first == .string("send"), case let .list(event) = command[2],
           event.count >= 4, event[0] == .int(0), event[3] == .bool(true) {
            guard let keys = reader.items(minimum: 4, { $0.text() }) else { return nil }
            if !keys.isEmpty, changed.first == event[1].asInt { fields = keys }
        }
        guard reply != nil || reader.isAtEnd else { return nil }
        failure = nil
        if command.first != .string("send"), activated || !changed.isEmpty && command.dropFirst().first?.asList?.first?.asInt.map({ $0 == 0 || $0 == 1 }) == true { runtime?.countUserAction() }
        if !changed.isEmpty { dirty = true; changesFromRender = command.first == .string("render") }
        schedule(deadline)
        runtime?.pageChanged(changed, fields: fields, animation: Double(ms) / 1000, previous: previous)
        for action in actions { action() }
        if owner == nil, let runtime, let delegate = runtime.delegate {
            let wasWaiting = awaitingReply
            awaitingReply = runtime.pendingAwaitCount > 0
            if wasWaiting, !awaitingReply, changed.isEmpty { delegate.loomRuntimeNeedsFlush(runtime) }
        }
        reply?(&reader)
        return changed
    }
}
