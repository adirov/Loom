import CLoomBridge
import LoomGeometry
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
        (identity, index) = element ? (reader.integer(8), reader.count()) : (nil, nil)
        guard reader.isAtEnd, !element || identity != nil && index != nil else { throw LoomBridgeError.failed }
    }

    fileprivate var version: [Value] { [.int(Int(truncatingIfNeeded: generation)), .int(Int(truncatingIfNeeded: revision))] }
}

package extension LoomBridgeObject {
    func scope(presented: Bool = false) throws -> LoomPageScope { try LoomPageScope(observation(presented ? [.string("scope"), .bool(true)] : [.string("scope")]), element: false) }
    func resolve(_ scope: LoomPageScope, name: String? = nil) throws -> LoomPageScope {
        let parent = scope.identity.map { Value.int(Int(truncatingIfNeeded: $0)) } ?? .null
        return try LoomPageScope(observation([.string("scope")] + scope.version + [parent, name.map(Value.string) ?? .null]), element: true)
    }
    func present(_ scope: LoomPageScope, success: Bool) throws -> LoomPageScope {
        let bytes = Array("LPS1".utf8) + LoomRustPacket(.list([.string("present")] + scope.version + [.bool(success)])).bytes
        return try LoomPageScope(use { loom_page_advance($0, bytes, bytes.count) }.bytes(), element: false)
    }

    func observe(_ command: [Value]) -> LoomRustReader? { try? LoomRustReader(observation(command)) }
    func observation(_ command: [Value]) throws -> [UInt8] {
        let bytes = LoomRustPacket(.list(command)).bytes
        return try use { loom_page_observe($0, bytes, bytes.count) }.bytes()
    }
}

public class LoomRule {
    public let document: Document
    public var imageSizes: ((String) -> CGSize?)?
    public var onEmit: ((String, [Value]) -> Void)?
    fileprivate let environment: LoomEnvironment?
    private let functions: [(([Value]) -> Value)?]
    package private(set) var pageSession: LoomRustSession?

    public convenience init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust) {
        let program = Document(title: document.title, state: document.state, linked: document.exprs, actions: document.actions, nodes: [Node(kind: .spacer)], root: 0,
                               functions: document.functions, handlers: document.handlers, sources: [], meta: [:], vectors: [])
        self.init(document, program, environment, initialState, libraries, trust, libraries?.resolve(document, trust: trust))
    }

    fileprivate init(_ document: Document, _ program: Document, _ environment: LoomEnvironment?, _ initialState: [String: Value], _ libraries: LoomLibraries?, _ trust: LoomTrust, _ bindings: LoomLibraries.Bindings?) {
        self.document = document
        self.environment = environment
        functions = bindings?.pure ?? []
        pageSession = LoomRustSession(program, trust, libraries, initialState: initialState, rule: self)
    }

    fileprivate func answer(_ name: String, _ args: [Value]) -> Value? {
        guard let i = document.functions.firstIndex(of: name), functions.indices.contains(i), let body = functions[i] else { return .null }
        if let page = self as? LoomTestPage, let query = LoomStandardLibrary.scopedPluginQueries[name] { return query(args, page.origin) }
        return LoomStandardLibrary.environmentQueries[name]?(args, environment) ?? body(args)
    }

    public func set(_ name: String, _ value: Value) { if let slot = document.slot(named: name) { pageSession?.send([.int(0), .int(slot), value]) } }

    @discardableResult public func handle(_ name: String, _ args: [Value] = []) -> Bool {
        document.handlers.contains { $0.name == name } && pageSession?.deliver([.int(1), .string(name), .list(args)]) != nil
    }

    public func value(of name: String) -> Value? { document.slot(named: name).flatMap { pageSession?.read($0) } }
    public func run(_ name: String, _ args: [Value] = [], reading slot: String) -> Value? {
        if onEmit != nil { return handle(name, args) ? value(of: slot) : nil }
        guard let index = document.slot(named: slot), document.handlers.contains(where: { $0.name == name }) else { return nil }
        guard let session = pageSession, var answer = session.request([.string("rule"), .double(ProcessInfo.processInfo.systemUptime), .string(name), .list(args), .int(index)]),
              let deadline = answer.double(), deadline > -.infinity, let value = answer.value(), answer.isAtEnd else { return nil }
        session.schedule(deadline)
        return value
    }
    public func cancelScheduledActions() { pageSession?.control("cancel", nil) }
}

public final class LoomTestPage: LoomRule {
    public let libraries: LoomLibraries?
    public let trust: LoomTrust
    fileprivate let bindings: LoomLibraries.Bindings?
    public weak var origin: AnyObject?
    public var onNeedsFlush: (() -> Void)?
    public fileprivate(set) var exceeded: String?
    private var tree: Element?, refusedState: [Value]?
    public private(set) var evaluations: UInt64 = 0
    public private(set) var lists: [(element: Element, count: Int)] = []
    public var hasPendingChanges: Bool { pageSession?.dirty == true }
    package var scrolls: [LoomRustScroll] {
        (try? pageSession?.handle?.use { loom_page_motion($0) }.bytes()).flatMap(LoomRustScroll.read)?.scrolls ?? []
    }
    public init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted) {
        self.trust = trust
        self.libraries = libraries
        bindings = libraries?.resolve(document, trust: trust)
        let state = document.state.reduce(into: initialState) { if $0[$1.name] == nil { $0[$1.name] = $1.initial } }
        super.init(document, document, environment, state, libraries, trust, bindings)
        if pageSession == nil { refusedState = document.state.map { state[$0.name] ?? $0.initial } }
    }

    public override func value(of name: String) -> Value? {
        guard let refusedState else { return super.value(of: name) }
        return document.slot(named: name).map { refusedState[$0] }
    }

    public var root: Element! {
        if tree == nil || pageSession?.dirty == true { flush() }
        return tree
    }

    public func element(_ id: String) -> Element? {
        guard let root else { return nil }
        return root.style.id == id ? root : root.descendant(id: id)
    }

    public func flush() {
        pageSession?.flushWatches()
        guard let pageSession, pageSession.readElements() else { tree = nil; exceeded = "unable to read page"; return }
        tree = pageSession.root
        lists = pageSession.lazyForEaches.map { ($0, $0.rowCount) }
        evaluations = UInt64(pageSession.stats.evaluations)
        pageSession.dirty = false
    }

    @discardableResult public func step(by seconds: Double = 0, in size: CGSize? = nil, scale: CGFloat = 1) -> Bool {
        guard let session = pageSession, seconds.isFinite, seconds >= 0 else { return false }
        if session.windowClock == nil { session.schedule(.infinity) }
        let now = session.clock + seconds
        session.windowClock = ({ now }, { now })
        guard session.deliver([.int(2), .int(0)]) != nil else { return false }
        if let size, !session.render([.double(size.width), .double(size.height), .double(now), .int(1), .double(scale), .int(0), .null, .int(0)], []) { return false }
        flush()
        return tree != nil
    }

    public func frame(_ id: String) -> CGRect? { element(id)?.frame }

    public func showRows(_ rows: Range<Int>, in list: Element) {
        let window: Value = .list([.int(Int(list.node)), .int(rows.lowerBound), .int(rows.upperBound)])
        if let id = list.scrollInstance, pageSession?.accept([.string("projectChanges"), .list([window]), .int(Int(truncatingIfNeeded: id))]) != nil { flush() }
    }

    public func perform(action: Int32, on element: Element?, arguments: [Value] = [], directInput: Bool = false) {
        pageSession?.send([.int(9), .int(Int(action)), .list(element?.actionLocals(action, arguments) ?? arguments), .string("")] + (directInput ? [.bool(true)] : []))
    }

    @discardableResult public func handle(_ name: String, _ arguments: [Value] = [], directInput: Bool) -> Bool {
        guard directInput else { return handle(name, arguments) }
        guard let handler = document.handlers.first(where: { $0.name == name }) else { return false }
        let args = handler.arguments(arguments)
        return pageSession?.deliver([.int(9), .int(Int(handler.action)), .list(args), .string(""), .bool(true)]) != nil
    }
    public var activeSubscriptions: Int { pageSession?.activeSubscriptions ?? 0 }
    public var pendingAwaitCount: Int { pageSession?.pendingAwaitCount ?? 0 }
    public var actionTimerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)?
    public func activateSources() { pageSession?.activateSources() }
    public func stopSources() { pageSession?.stopSources() }
    public func cancelPendingAwaits() { pageSession?.control("cancelAwaits", nil); pageSession?.cancelPageCalls() }
    public var slots: [Value] { pageSession?.snapshot() ?? refusedState ?? [] }
    @discardableResult public func set(slot: Int, _ value: Value) -> Bool { pageSession?.send([.int(0), .int(slot), value]).contains(slot) == true }
    public func writeBinding(_ element: Element, _ value: Value, newValue: Value? = nil) {
        guard let slot = element.style.binding else { return }
        set(slot: Int(slot), value)
        if let action = element.style.onChange { perform(action: action, on: element, arguments: [newValue ?? value]) }
    }
}

public enum LoomHeadlessPage {
    public static func start(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil,
                             trust: LoomTrust, defaultAwaitTimeout: Double? = nil) -> LoomTestPage? {
        let page = LoomTestPage(document: document, environment: environment, initialState: initialState, libraries: libraries, trust: trust)
        guard let session = page.pageSession else { return nil }
        if let timeout = defaultAwaitTimeout, !timeout.isFinite || timeout <= 0 || !session.setAwaitTimeout(timeout) { return nil }
        return page
    }

    public static func open(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true,
                            libraries: LoomLibraries? = nil, trust: LoomTrust, defaultAwaitTimeout: Double? = nil) -> LoomRustSession? {
        if let defaultAwaitTimeout, !defaultAwaitTimeout.isFinite || defaultAwaitTimeout <= 0 { return nil }
        let host = LoomRustSession(document: document, environment: environment, initialState: initialState, lazy: lazy, libraries: libraries, trust: trust)
        if let defaultAwaitTimeout { host.defaultAwaitTimeout = defaultAwaitTimeout }
        return host.pageSession == nil ? nil : host
    }
}

public final class LoomRustSession {
    public let document: Document
    #if DEBUG || LOOM_DIAGNOSTICS
    public private(set) var diagnostics = LoomDiagnostics.current
    #endif
    public let hasPagers, declinesFocus, hasLoadMore, hasGeometryBindings: Bool
    public let hasBlocksPaging, hasSwallowsScroll, hasDragThresholds, hasBusy: Bool
    package let hasTransitions, hasOpacity: Bool
    public private(set) var busyGeneration = 0
    public private(set) var changeCount = 0
    public private(set) var childGeneration = 0
    public private(set) var hasBeenBusy: Bool
    public let hasAdjustables: Bool
    package private(set) var hierarchyGeneration = 0
    package private(set) var scrollTargetGeneration = 0, realizedTooltipCount = 0
    package private(set) var pointerCensus: PointerCensus = []
    package var traceInput: ((String, String, [Value]) -> Void)?
    private var openingSlots: [Value]
    package var pageSession: LoomRustSession? { handle == nil ? nil : self }
    package var rustOnly: Bool { LoomSwiftTrial.rustOnly && pageSession != nil }
    public var slots: [Value] { pageSession?.snapshot() ?? openingSlots }
    package func slotValue(_ slot: Int) -> Value { pageSession?.read(slot) ?? openingSlots[slot] }
    package var observedPageState: [Value]? {
        #if DEBUG || LOOM_DIAGNOSTICS
        if diagnostics?.onEntry != nil { return slots }
        #endif
        return nil
    }
    package func pageChanged(_ changed: [Int], animation: Double, previous: [Value]?) {
        if animation != (pendingAnimation * 1000).rounded() / 1000 { animateNextFlush(animation) }
        guard !changed.isEmpty else { return }
        changeCount &+= 1
        let clean = changedSlots.isEmpty
        for slot in changed {
            #if DEBUG || LOOM_DIAGNOSTICS
            if let previous { observeState(slot, slotValue(slot), replacing: previous[slot]) }
            #endif
            changedSlots.insert(slot)
        }
        if clean { delegate?.loomRuntimeNeedsFlush(self) }
    }
    func pageEvent(_ kind: UInt8, _ name: String, _ args: [Value]) {
        #if DEBUG || LOOM_DIAGNOSTICS
        if kind == 3 || kind == 7 { observeEvent(name, args, handled: kind == 7) }
        #endif
        if kind == 3 { delegate?.loomRuntime(self, emitted: name, args: args) }
        if kind == 8 { lastActionError = name }
    }
    private var pageRefused = false
    public private(set) var root: Element!
    public weak var delegate: LoomRuntimeDelegate?
    weak var documentScope: LoomDocumentScope?
    public var environment: LoomEnvironment?
    public var libraries: LoomLibraries? { didSet { resolveHost() } }
    private var storedTrust: LoomTrust = .untrusted
    public var trust: LoomTrust {
        get { storedTrust }
        set {
            let oldValue = storedTrust
            if oldValue != newValue, let session = pageSession {
                openingSlots = session.snapshot()
                pageSession?.cancelPageCalls()
                pageSession?.stopSources()
                handle = nil
            }
            storedTrust = newValue
            if newValue == .app { exceeded = nil }
            else if oldValue == .app { resetSlotLimits() }
            resolveHost()
            if oldValue != newValue {
                openHost()
                if sourcesStarted { pageSession?.activateSources() }
            }
        }
    }
    public internal(set) var exceeded: String? {
        didSet {
            guard let exceeded, exceeded != oldValue else { return }
            profiler?.record(LoomRuntimeFault(message: exceeded, frames: []))
            #if DEBUG || LOOM_DIAGNOSTICS
            diagnostics?.record("error", exceeded)
            #endif
        }
    }
    public private(set) var lastActionError: String?
    private let spanTextLayout: LoomSpanTextLayout?
    public var imageSizes: ((String) -> CGSize?)?
    package func imageSizeValue(_ name: String) -> Value { VM.imageSizeValue(imageSizes?(name)) }

    package func answer(function name: String, _ args: [Value]) -> Value? {
        document.functions.firstIndex(of: name).map { bindings?.pure[$0]?(args) ?? .null }
    }

    package func answer(builtin code: UInt8, _ args: [Value]) -> Value? {
        guard let fn = Builtin(rawValue: code) else { return nil }
        if fn == .imageSize, let name = args.first?.asString, !name.isEmpty, let size = imageSizes?(name) {
            return VM.imageSizeValue(size)
        }
        return VM.hostValue(fn, ValueBuffer(args), environment)
    }

    public private(set) lazy var readsImageSizes: Bool = document.exprs.contains { expr in
        expr.code.contains { if case .call(.imageSize, _) = $0 { return true } else { return false } }
    }
    private var lastActionID = 0
    var bindings: LoomLibraries.Bindings?
    private var sourcesStarted = false

    public var defaultAwaitTimeout = LoomRuntimeLimits.defaultAwaitTimeout {
        didSet { if pageSession?.setAwaitTimeout(defaultAwaitTimeout) == false { defaultAwaitTimeout = oldValue } }
    }

    public func cancelPendingAwaits() {
        pageSession?.control("cancelAwaits", nil)
        pageSession?.cancelPageCalls()
        #if DEBUG || LOOM_DIAGNOSTICS
        diagnostics?.actionDebugger?.reset()
        #endif
    }

    @_spi(LoomTools) public func developerSources() -> [(name: String, slot: String, arguments: [Value], value: Value, connected: Bool)] {
        let redactor = redactor()
        return document.sources.enumerated().compactMap { index, source in
            let function = Int(source.function), slot = Int(source.slot)
            guard document.functions.indices.contains(function), document.state.indices.contains(slot) else { return nil }
            let name = document.state[slot].name
            let entry = pageSession?.subscription(index)
            let args = entry?.args ?? []
            return (document.functions[function], name, args.map(redactor.value), redactor.slot(name, slotValue(slot)), entry?.cancel != nil)
        }
    }

    @_spi(LoomTools) public func developerCall(function index: Int32, arguments: [Value]) -> Value? {
        guard document.exprs.indices.contains(Int(index)), arguments.count <= Int(UInt8.max) else { return nil }
        return pageSession?.evaluate(index, arguments)
    }

    @_spi(LoomTools) public var developerTimers: [(id: String, kind: LoomTimerKind?, key: String?)] {
        guard var reader = pageSession?.request([.string("timers")]), let count = reader.count() else { return [] }
        return (0 ..< count).compactMap { _ in
            guard let id = reader.integer(8), let kind = reader.byte().flatMap(LoomTimerKind.init(rawValue:)), let keyed = reader.byte() else { return nil }
            return ("loom-timer:" + String(id), keyed == 0 ? nil : kind, keyed == 0 ? nil : reader.text())
        }.sorted { $0.0 < $1.0 }
    }

    public var actionTimerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)?

    @_spi(LoomTools) public var developerTimerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)? { get { actionTimerClock } set { actionTimerClock = newValue } }

    @_spi(LoomTools) public var developerAwaitClock: ((Double, @escaping () -> Void) -> (() -> Void)?)?

    @_spi(LoomTools) public var developerAwaits: [(id: UInt64, exclusive: Bool, timed: Bool)] { suspendedActions.map { ($0.id, $0.exclusive, $0.timed) } }

    private var suspendedActions: [(id: UInt64, exclusive: Bool, timed: Bool, target: String)] {
        guard pendingAwaitCount != 0, var reader = pageSession?.request([.string("awaits")]), let count = reader.count() else { return [] }
        return (0 ..< count).compactMap { _ in
            guard let id = reader.integer(8), let exclusive = reader.byte(), let timed = reader.byte(),
                  let target = reader.text() else { return nil }
            return (id, exclusive != 0, timed != 0, target)
        }.sorted { $0.0 < $1.0 }
    }

    public func suspendSources() {
        guard sourcesStarted else { return }
        sourcesStarted = false
        pageSession?.stopSources(suspending: true)
    }

    public func adopt(libraries new: LoomLibraries?) {
        guard new !== libraries else { return }
        guard let new, let current = libraries, !document.functions.isEmpty else { libraries = new; return }
        let hasAsync = document.hasAsyncActions
        let a = current.resolve(document, trust: trust), b = new.resolve(document, trust: trust)
        let same = a.pure.map { $0 != nil } == b.pure.map { $0 != nil } && a.actions.map { $0 != nil } == b.actions.map { $0 != nil } && a.sources.map { $0 != nil } == b.sources.map { $0 != nil } && (!hasAsync || (a.asyncActions.map { $0 != nil } == b.asyncActions.map { $0 != nil } && a.asyncAllowed == b.asyncAllowed))
        if !same { libraries = new }
    }

    package private(set) var layoutRevision = 1
    public func invalidateAllLayout() {
        layoutRevision &+= 1
        root.forEachInSubtree { e in
            e.measuredFor = nil
            e.needsLayout = true
            e.subtreeNeedsLayout = true
            e.touched = true
            e.textLayout = nil
            if e.isLazy { e.offsetsValid = false }
        }
        pending.needsLayout = true
    }

    func invalidate(where isOutdated: (Element) -> Bool) {
        var index = 0, stale: [Value] = []
        root.forEachInSubtree { element in
            if isOutdated(element) {
                if element.kind == .text { stale.append(.int(index)) }
                element.textLayout = nil
                element.dirty.formUnion([.paint, .layout])
                pending.needsLayout = true
            }
            if element.kind == .text { index += 1 }
        }
        if !stale.isEmpty { _ = pageSession?.handle?.observe([.string("staleText"), .list(stale)]) }
    }

    public func refreshEnvironment() {
        pageSession?.send([.int(10)] + (askedCurve?.event ?? []))
        needsTree = true
        pending.needsLayout = true
        delegate?.loomRuntimeNeedsFlush(self)
    }

    private func resolveHost() {
        guard !document.functions.isEmpty else { return }
        let count = document.functions.count
        let emptyActions = [(([Value], LoomCall) -> Void)?](repeating: nil, count: count)
        var bindings = libraries?.resolve(document, trust: trust) ?? (pure: .init(repeating: nil, count: count), actions: emptyActions, asyncActions: emptyActions, asyncAllowed: .init(repeating: false, count: count), sources: .init(repeating: nil, count: count))
        #if DEBUG
        if let libraries { bindings = libraries.fillingStubs(bindings, document: document, trust: trust) }
        #endif
        if !LoomStandardLibrary.scopedPluginQueries.isEmpty {
            for (index, name) in document.functions.enumerated() where bindings.pure[index] != nil {
                guard let query = LoomStandardLibrary.scopedPluginQueries[name] else { continue }
                bindings.pure[index] = { [weak self] args in query(args, self?.delegate) }
            }
        }
        for (index, name) in document.functions.enumerated() where bindings.pure[index] != nil {
            guard let query = LoomStandardLibrary.environmentQueries[name] else { continue }
            bindings.pure[index] = { [weak self] args in query(args, self?.environment) }
        }
        for (index, name) in document.functions.enumerated() where name == "text.measure" || name == "text.size" || name == "text.drawingSize" {
            let asksEnvironment = LoomStandardLibrary.environmentQueries[name] == nil
            guard let fallback = bindings.pure[index], spanTextLayout != nil || asksEnvironment else { continue }
            bindings.pure[index] = { [weak self, given = spanTextLayout] args in
                let layout = given ?? (asksEnvironment ? self?.environment as? LoomSpanTextLayout : nil)
                return layout.flatMap { LoomTextMeasure.hostMeasurement(name, args, layout: $0) } ?? fallback(args)
            }
        }
        #if DEBUG || LOOM_DIAGNOSTICS
        var resolved = bindings
        if let diagnostics, diagnostics.onEntry != nil {
            let names = document.functions
            for i in names.indices {
                if let body = resolved.pure[i] { resolved.pure[i] = observedPure(body, name: names[i], diagnostics: diagnostics) }
                if let body = resolved.actions[i] { resolved.actions[i] = observedAction(body, name: names[i], diagnostics: diagnostics) }
                if let body = resolved.sources[i] { resolved.sources[i] = observedSource(body, name: names[i], diagnostics: diagnostics) }
            }
        }
        #else
        let resolved = bindings
        #endif
        self.bindings = resolved
        pageSession?.control("bindings", nil)
        if sourcesStarted { pageSession?.activateSources() }
    }
    public var profiler: LoomProfiler?
    public private(set) var stats = Stats(), liveElements = 0
    public private(set) var hoverHandlers = false, scrubHandlers = false, pressHandlers = false, pinchHandlers = false, scrollHandlers = false, lookHandlers = false
    public package(set) var dropTargets = false

    public struct Stats {
        public var elements = 0, evaluations = 0, flushes = 0, rowUpdates = 0
    }

    private var rustCurve: LoomCurve?
    public weak var replacement: LoomRustSession? {
        didSet {
            guard replacement != nil else { return }
            pageSession?.cancelPageCalls()
            cancelScheduledActions()
        }
    }

    public func cancelScheduledActions() { pageSession?.control("cancel", nil) }

    private var successor: LoomRustSession? {
        var next = replacement
        while let later = next?.replacement { next = later }
        return next
    }

    public var lazyAllowed = true
    public var rowHeightHint: ((_ list: Element, _ item: Value) -> CGFloat?)? {
        didSet { if oldValue != nil && rowHeightHint == nil { pending.needsLayout = true } }
    }
    private var lazyRowResources: LazyRowResources?
    public private(set) var lazyForEaches: [Element] = []
    public private(set) var lazyListGeneration = 0
    package var hasLazyRowResources: Bool { lazyRowResources?.isActive == true }
    package func hasLazyRowResources(for list: Element) -> Bool { lazyRowResources?.bindings[ObjectIdentifier(list)] != nil }
    package var hasPendingLazyRowRemovals: Bool { lazyRowResources?.awaitsRetirement == true }
    package var pageResourceLists: [Int32]? {
        guard let resources = lazyRowResources else { return [] }
        let bound = lazyForEaches.filter { resources.bindings[ObjectIdentifier($0)] != nil }
        let nodes = bound.map(\.node)
        let wanted = Set(nodes)
        return wanted.count == resources.bindings.count && lazyForEaches.lazy.filter { wanted.contains($0.node) }.count == wanted.count ? nodes : nil
    }
    package func preparePageRow(_ id: UInt64, node: Int32, key: Value, item: Value) -> Bool {
        guard let resources = lazyRowResources, !resources.preparing, let list = lazyForEaches.first(where: { $0.node == node }),
              let binding = resources.bindings[ObjectIdentifier(list)] else { return false }
        resources.prepare(id, binding: binding, key: key, item: item)
        return true
    }
    package func releasePageRows() {
        guard let resources = lazyRowResources, !resources.pageRows.isEmpty else { return }
        resources.recycled.append(contentsOf: resources.pageRows.values)
        resources.pageRows.removeAll()
    }
    package func releasePageRow(_ id: UInt64) {
        guard let resources = lazyRowResources, let lease = resources.pageRows.removeValue(forKey: id) else { return }
        resources.recycled.append(lease)
    }

    package var isPreparingLazyRowResource: Bool { lazyRowResources?.preparing == true }

    package func bindLazyRowResources(to list: Element, prepare: @escaping (LoomLazyRowLifetime, Value) -> Void,
                                      retire: @escaping (LoomLazyRowLifetime) -> Void) -> Bool {
        precondition(Thread.isMainThread)
        guard !isPreparingLazyRowResource, trust == .app, lazyAllowed, list.isLazy, list.children.isEmpty,
              lazyForEaches.contains(where: { $0 === list }) else { return false }
        let node = document.nodes[Int(list.node)]
        guard supportsLazyRowResourceKey(node) else { return false }
        let resources = lazyRowResources ?? LazyRowResources()
        let id = ObjectIdentifier(list)
        guard resources.bindings[id] == nil else { return false }
        resources.bindings[id] = LazyRowResources.Binding(prepare: prepare, retire: retire)
        lazyRowResources = resources
        guard let nodes = pageResourceLists, leasePageRows(nodes) else {
            resources.bindings[id] = nil
            return false
        }
        return true
    }

    private func supportsLazyRowResourceKey(_ node: Node) -> Bool {
        guard let key = node.prop(.key) else { return true }
        switch key {
        case .constant: return true
        case let .expr(index):
            let item = Int32(node.locals)
            return document.exprs[Int(index)].code.allSatisfy { instruction in
                switch instruction {
                case let .local(slot): return slot == item
                case .slot, .call, .host, .apply, .each: return false
                default: return true
                }
            }
        default: return false
        }
    }

    package func tracksLazyRowRemoval(_ root: Element) -> Bool { lazyRowResources?.removals[ObjectIdentifier(root)] != nil }

    @discardableResult
    package func mergeLazyRowRemovals(into removed: inout [Element]) -> Bool {
        guard let resources = lazyRowResources, !resources.removals.isEmpty else { return false }
        let count = removed.count
        let present = Set(removed.map { ObjectIdentifier($0) })
        for (id, removal) in resources.removals where !present.contains(id) { removed.append(removal) }
        return removed.count != count
    }

    package func finishLazyRowRemovals(_ removed: [Element]) {
        guard let resources = lazyRowResources, resources.awaitsRetirement else { return }
        precondition(Thread.isMainThread)
        let retiring = resources.takeRetiring(removed)
        guard !retiring.isEmpty else { return }
        resources.retiringBatches += 1
        defer {
            resources.retiringBatches -= 1
            if lazyRowResources === resources, !resources.isActive { lazyRowResources = nil }
        }
        for lease in retiring { lease.end() }
    }

    @discardableResult
    package func endLazyRowResources(detach: (Element) -> Void) -> Bool {
        guard let resources = lazyRowResources, resources.isActive, !resources.preparing else { return false }
        precondition(Thread.isMainThread)
        lazyRowResources = nil
        detach(root)
        for removal in resources.removals.values { detach(removal) }
        for lease in resources.takeRetiring(Array(resources.removals.values)) { lease.end() }
        for lease in resources.pageRows.values { lease.end() }
        return true
    }

    private var pending = UpdateResult()
    private var unusedElements: [Int32: [Element]] = [:]

    private func takeStorage(_ node: Int, kind: NodeKind) -> Element? {
        let index = Int32(node)
        if document.nodes[node].kind == .forEach, kind == .group, pending.removed.last?.node == index, pending.removed.last?.kind == kind,
           var row = pending.removed.popLast() {
            if isKnownUniquelyReferenced(&row), row.canReleaseStorage {
                row.releaseStorage(into: &unusedElements)
            } else {
                pending.removed.append(row)
            }
        }
        guard unusedElements[index]?.last?.kind == kind else { return nil }
        return unusedElements[index]?.popLast()
    }
    public var willChange: ((Element) -> Void)?
    private var pendingAnimation: Double = 0
    private var pendingAnimationCurve: LoomCurve?
    let maximumElements: Int
    var permitsPageSession: Bool { trust == .app || exceeded == nil }
    private func resetSlotLimits() {
        var remaining = LoomRuntimeLimits.stateBytes
        for i in openingSlots.indices {
            guard let size = LoomRuntimeLimits.externalSize(openingSlots[i], byteLimit: remaining) else {
                openingSlots[i] = .null
                exceeded = "state memory limit"
                continue
            }
            remaining -= size
        }
    }

    public func value(of name: String) -> Value? { document.slot(named: name).map(slotValue) }
    public func listCount(of name: String) -> Int? { document.slot(named: name).flatMap { listCount($0) } }

    public func set(_ name: String, _ value: Value) { if let s = document.slot(named: name) { set(slot: s, value) } }

    public func set(_ name: String, _ value: Value, animation: Double) {
        guard let s = document.slot(named: name) else { return }
        let requested = pendingAnimation
        if animation > 0 { pendingAnimation = max(requested, animation) }
        if !set(slot: s, value) { pendingAnimation = requested }
    }

    public func animateNextFlush(_ duration: Double, curve: LoomCurve? = nil) {
        guard duration.isFinite, duration > 0 else { return }
        pendingAnimation = max(pendingAnimation, duration)
        if let curve { pendingAnimationCurve = curve }
    }

    public func publish(_ name: String, _ value: Value) { if let s = document.slot(named: name) { publish(slot: s, value) } }

    public func publish(slot: Int, _ value: Value) {
        guard document.state.indices.contains(slot) else { return }
        let send: () -> Void = { [self] in
            if let successor { successor.set(document.state[slot].name, value) }
            else { set(slot: slot, value) }
        }
        if Thread.isMainThread { send() } else { DispatchQueue.main.async(execute: send) }
    }

    @discardableResult
    public func set(slot: Int, _ value: Value) -> Bool {
        guard !pageRefused, !isPreparingLazyRowResource, document.state.indices.contains(slot) else { return false }
        guard let pageSession = pageSession else { return false }
        let event: [Value] = [.int(0), .int(slot), value]
        return pageSession.send(event + (askedCurve?.event ?? [])).contains(slot)
    }

    @discardableResult
    public func applyListOps(_ slotName: String, _ ops: [LoomListOp]) -> Bool {
        document.slot(named: slotName).map { applyListOps(slot: $0, ops) } ?? false
    }

    @discardableResult
    public func applyListOps(_ slotName: String, field: String, _ ops: [LoomListOp]) -> Bool {
        document.slot(named: slotName).map { applyListOps(slot: $0, field: field, ops) } ?? false
    }

    func applyListOps(slot: Int, field: String? = nil, _ ops: [LoomListOp], request: UInt64? = nil) -> Bool {
        guard !pageRefused, !isPreparingLazyRowResource, document.state.indices.contains(slot), !ops.isEmpty else { return false }
        guard let pageSession = pageSession else { return false }
        if collectingHeights {
            for list in lazyForEaches where document.nodes[Int(list.node)].prop(.rowHeight) != nil {
                list.lazyState.readFacts()
            }
        }
        let moves = captureMoves(slot: slot, field: field, ops)
        guard pageSession.send(Self.listEvent(slot, field, ops, request) + (askedCurve?.event ?? [])).contains(slot) else { return false }
        pending.lazyRowMoves += moves
        return true
    }

    private func captureMoves(slot: Int, field: String?, _ ops: [LoomListOp]) -> [LoomLazyRowMove] {
        guard !usesPlatformNodes, !lazyForEaches.isEmpty, ops.contains(where: { if case .move = $0 { return true }; return false }),
              var lists = handle?.observe([.string("boundLists"), .int(slot), field.map(Value.string) ?? .null]) else { return [] }
        var moves: [LoomLazyRowMove] = []
        while let id = lists.integer(8), let list = instances[id] {
            for case let .move(key, _, from) in ops {
                guard let i = lazyIndex(of: key, in: list, hint: from), let rows = list.lazyRows, rows.indices.contains(i) else { continue }
                let offset = list.rowOffsets.indices.contains(i) ? list.rowOffsets[i] : 0
                moves.append(LoomLazyRowMove(list: list, key: key, row: rows[i], oldOffset: offset, oldIndex: i))
            }
        }
        return moves
    }

    private lazy var handlerNames = Set(document.handlers.map(\.name))

    public func hasHandler(_ name: String) -> Bool { handlerNames.contains(name) }

    @discardableResult
    public func handle(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        guard !pageRefused, !isPreparingLazyRowResource, let h = document.handlers.first(where: { $0.name == name }) else { return false }
        #if DEBUG || LOOM_DIAGNOSTICS
        observeEvent(name, arguments, handled: true)
        #endif
        let args = h.arguments(arguments)
        perform(action: h.action, on: nil, arguments: args, directInput: directInput)
        return true
    }

    public var isHandlingDirectInput: Bool { pageSession?.directInput == true }
    public private(set) var userActions: UInt64 = 0
    public private(set) var userActionUptime: Double = 0

    func countUserAction() {
        userActions &+= 1
        userActionUptime = ProcessInfo.processInfo.systemUptime
    }

    public func perform(action: Int32, on element: Element?, arguments: [Value] = [], directInput: Bool = false) {
        guard !pageRefused, !isPreparingLazyRowResource, document.actions.indices.contains(Int(action)) else { return }
        #if DEBUG || LOOM_DIAGNOSTICS
        if let debugger = diagnostics?.actionDebugger {
            guard debugger.pausedAction == nil else { return }
            let hasElement = element != nil
            if debugger.intercept(action, resume: { [weak self, weak element] in
                guard !hasElement || element != nil else { return }
                self?.performNow(action: action, on: element, arguments: arguments)
            }) { return }
        }
        #endif
        traceInput?("input", String(action), [.string(element?.style.id ?? "")] + arguments)
        if directInput { countUserAction() }
        performNow(action: action, on: element, arguments: arguments, directInput: directInput)
    }

    private func performNow(action: Int32, on element: Element?, arguments: [Value], directInput: Bool = false) {
        dispatchAction(action, on: element, locals: element?.actionLocals(action, arguments) ?? arguments, directInput: directInput)
    }

    private func dispatchAction(_ action: Int32, on element: Element?, locals: [Value], directInput: Bool = false) {
        guard let pageSession = pageSession else { lastActionError = "unable to open page"; return }
        var owner = ""
        if let element, document.actions[Int(action)].exclusive {
            let link = element.link
            if link.actionID == nil {
                lastActionID += 1
                link.actionID = lastActionID
            }
            owner = String(link.actionID ?? 0)
        }
        lastActionError = nil
        pageSession.send([.int(9), .int(Int(action)), .list(locals), .string(owner)] + (directInput ? [.bool(true)] : []) + (askedCurve?.event ?? []))
        if let error = pageSession.actionError { lastActionError = error }
    }

    public func writeBinding(_ element: Element, _ value: Value, newValue: Value? = nil) {
        guard let slot = element.storedStyle.binding else { return }
        set(slot: Int(slot), value)
        if let a = element.storedStyle.onChange { perform(action: a, on: element, arguments: [newValue ?? value]) }
    }

    @discardableResult
    public func writeToggle(_ element: Element, to on: Bool, allowsChange: Bool = true, directInput: Bool = false) -> Bool {
        switch LoomToggleDrag.write(to: element, side: on, allowsChange: allowsChange) {
        case let .binding(value): writeBinding(element, .bool(value)); return true
        case let .change(value):
            if let a = element.storedStyle.onChange { perform(action: a, on: element, arguments: [.bool(value)], directInput: directInput) }
            return false
        case .tap: return true
        }
    }

    @discardableResult
    public func openLink(_ target: String, from element: Element, directInput: Bool = false) -> Bool {
        var current: Element? = element
        while let node = current {
            if let action = node.style.onLink {
                perform(action: action, on: node, arguments: [.string(target)], directInput: directInput)
                return true
            }
            current = node.parent
        }
        return handle("link", [.string(target)])
    }

    public func writeChartRange(_ element: Element, _ range: ClosedRange<Double>) {
        let value: Value = .list([.double(range.lowerBound), .double(range.upperBound)])
        if let slot = element.storedStyle.chartRangeBinding { set(slot: Int(slot), value) }
        if let a = element.storedStyle.onChange { perform(action: a, on: element, arguments: [value]) }
    }

    public func writeChartVisible(_ element: Element, _ ids: [String]) {
        let value: Value = .list(ids.map { .string($0) })
        if let slot = element.storedStyle.chartVisibleBinding { set(slot: Int(slot), value) }
        if let a = element.storedStyle.onChange { perform(action: a, on: element, arguments: [value]) }
    }

    public func performChartZoom(_ element: Element, x: Double, index: Int) {
        guard let a = element.storedStyle.onZoom else { return }
        perform(action: a, on: element, arguments: [.double(x), .int(index)])
    }

    public func performChartZoomOut(_ element: Element) {
        guard let a = element.storedStyle.onZoomOut else { return }
        perform(action: a, on: element, arguments: [])
    }

    package var awaitsFlush: Bool { trust < .app || pendingAnimation > 0 || hasPendingChanges }
    public var hasPendingChanges: Bool { !changedSlots.isEmpty || pending.needsLayout || !pending.changed.isEmpty }
    package func takeRustCurve() -> LoomCurve? { defer { rustCurve = nil }; return rustCurve }
    private var askedCurve: LoomCurve? {
        guard pendingAnimation > 0 else { return nil }
        var curve = LoomUpdateChange.curve(pendingAnimationCurve, duration: pendingAnimation)
        curve.duration = pendingAnimation
        return curve
    }

    private func takeAnimation() -> (duration: Double, curve: LoomCurve?) {
        defer { (pendingAnimation, pendingAnimationCurve) = (0, nil) }
        guard let curve = askedCurve else { return (0, nil) }
        if pageSession != nil, curve.duration > rustCurve?.duration ?? 0 { rustCurve = curve }
        return (curve.duration, pendingAnimationCurve == nil ? nil : curve)
    }

    public func protectFromCapture(_ e: Element, _ isProtected: Bool) {
        guard e.storedStyle.preventsCapture != isProtected else { return }
        e.storedStyle.preventsCapture = isProtected
        e.dirty.insert(.paint)
        pending.changed.append(e)
        delegate?.loomRuntimeNeedsFlush(self)
    }
    public func performMove(_ e: Element, from: Int, to: Int) {
        guard !isPreparingLazyRowResource, e.kind == .forEach, let a = e.storedStyle.onMove, Int(a) < document.actions.count else { return }
        let base = Int(document.nodes[Int(e.node)].locals)
        var locals = Array(e.locals.prefix(base))
        while locals.count < base { locals.append(.null) }
        locals += [.int(from), .int(to)]
        dispatchAction(a, on: e, locals: locals)
    }


    private let hasWatches: Bool
    private var projectsChanges = false
    private var collectingHeights = false

    fileprivate func flushWatches() {
        if projectsChanges, !changedSlots.isEmpty || page != nil && dirty {
            _ = accept([.string("projectChanges"), .list([])])
        }
    }

    private var changedSlots = SlotSet()
    private var treeRevision: UInt64?
    private var instances: [UInt64: Element] = [:]
    private var needsTree = false
    package private(set) var usesPlatformNodes = false
    package private(set) var hasDeferredRust = false
    package var hasPendingTreeChanges: Bool { pending.needsLayout || !pending.changed.isEmpty }

    package func deferFlushForRust() {
        _ = takeAnimation()
        if !changedSlots.isEmpty || needsTree { hasDeferredRust = true }
        needsTree = false
        changedSlots = SlotSet()
    }

    package func restoreDeferredFlush() {
        if hasDeferredRust { readElements() }
    }

    public private(set) var geometryTargets: [LoomGeometryTarget] = []

    public func pruneGeometryTargets() { geometryTargets.removeAll { $0.element == nil } }

    public func rowKeys(_ list: Element) -> [Value] {
        guard let id = list.scrollInstance else { return [] }
        var reply = handle?.observe([.string("listKeys"), .int(Int(truncatingIfNeeded: id))])
        return reply?.values() ?? []
    }

    public func rowKey(of row: Element) -> Value? { row.parent?.isLazy == true ? row.key : nil }

    public func lazyIndex(of key: Value, in list: Element, hint: Int? = nil) -> Int? {
        if trust < .app {
            let keys = rowKeys(list)
            if let hint, keys.indices.contains(hint), keys[hint] == key { return hint }
            return keys.firstIndex(of: key)
        }
        guard let id = list.scrollInstance else { return nil }
        var reply = handle?.observe([.string("listIndex"), .int(Int(truncatingIfNeeded: id)), key, hint.flatMap(UInt32.init(exactly:)).map { .int(Int($0)) } ?? .null])
        return reply?.count()
    }

    public func realizeRow(withId name: String, in only: Element? = nil) -> Element? {
        guard !isPreparingLazyRowResource else { return nil }
        let lists = only.map { scope in
            scope.isLazy ? [scope] : lazyForEaches.filter { sequence(first: $0, next: { $0.parent }).contains { $0 === scope } }
        } ?? lazyForEaches
        for inactive in [false, true] {
            for list in lists where list.rowCount > 0 && list.isInactiveAlternative == inactive {
                guard let id = list.scrollInstance else { continue }
                var reply = handle?.observe([.string("listRow"), .int(Int(truncatingIfNeeded: id)), .string(name)])
                if let count = reply?.integer(8) { stats.evaluations = Int(clamping: count) }
                if let index = reply?.count(), !list.isLazyRowRealized(index), let row = realize(list, row: index) { return row }
            }
        }
        return nil
    }

    func show(_ list: Element, _ indices: [Int]? = nil) {
        guard !isPreparingLazyRowResource else { return }
        let node = Value.int(Int(list.node))
        let rows: Value = indices.map { .list([node, .list($0.map(Value.int))]) } ?? .list([node, .int(0), .int(list.rowCount)])
        if let id = list.scrollInstance, accept([.string("projectChanges"), .list([rows]), .int(Int(truncatingIfNeeded: id))]) != nil {
            projectsChanges = hasWatches
            readElements(projectingRows: true)
            retirePageRows(afterProjection: true)
        }
    }

    @discardableResult
    public func realize(_ list: Element, row i: Int) -> Element? {
        guard i >= 0, i < list.rowCount else { return nil }
        if let row = list.lazyRows?[i] { return row }
        let moved = pending.lazyRowMoves.first { $0.list === list && $0.oldIndex == i }
        let index = moved.flatMap { lazyIndex(of: $0.key, in: list) } ?? i
        var indices = list.children.compactMap { $0.locals.last?.asInt }
        if !indices.contains(index) { indices.append(index) }
        if index != i { indices.append(i) }
        show(list, indices.sorted())
        guard let rows = list.lazyRows, rows.indices.contains(index) else { return nil }
        return rows[index]
    }

    public func unrealize(_ list: Element, row i: Int) {
        guard i >= 0, i < list.rowCount, list.lazyRows?[i] != nil else { return }
        show(list, list.children.compactMap { $0.locals.last?.asInt }.filter { $0 != i })
    }

    public func moveRow(_ list: Element, from: Int, to: Int, tellsPage: Bool = true) -> Bool {
        moveRow(list, from: from, to: to, holding: false, tellsPage: tellsPage)
    }

    func moveRow(_ list: Element, from: Int, to: Int, holding: Bool, tellsPage: Bool) -> Bool {
        guard !isPreparingLazyRowResource, let id = list.scrollInstance, from != to else { return false }
        if !tellsPage { return readElements() && instances[id] === list }
        if !changedSlots.isEmpty {
            func item(at index: Int) -> Element? {
                if let rows = list.lazyRows { return rows.indices.contains(index) ? rows[index] : nil }
                return list.children.indices.contains(index) ? list.children[index] : nil
            }
            let row = item(at: from), next = item(at: from < to ? from + 1 : from - 1)
            let count = list.rowCount
            guard readElements(), instances[id] === list else { return false }
            if let row, row.parent === list, list.reorderIndex(of: row) == to, count == list.rowCount,
               next == nil || next === item(at: from) { return true }
        }
        guard var result = handle?.observe([.string("moveDisplayRow"), .int(Int(truncatingIfNeeded: id)), .int(from), .int(to), .bool(holding), .bool(profiler != nil)]),
              result.byte() == 1 else { return false }
        profiler?.probe.read(&result)
        dirty = true
        guard readElements() else { return false }
        if let hint = rowHeightHint, !collectingHeights {
            collectingHeights = true
            defer { collectingHeights = false }
            if let heights = hostHeights(list, hint) { list.rowHeights = heights }
        }
        return true
    }

    @discardableResult
    func readElements(projectingRows: Bool = false) -> Bool {
        let since = runtime === self ? treeRevision : nil
        guard var reader = handle?.observe([.string("elements"), since.map { .int(Int(truncatingIfNeeded: $0)) } ?? .null]),
              let evaluations = reader.integer(8), let updates = reader.integer(8), let revision = reader.integer(8) else { return false }
        stats.evaluations = Int(clamping: evaluations)
        stats.rowUpdates = Int(clamping: updates)
        if revision == since, reader.isAtEnd { needsTree = false; hasDeferredRust = false; return true }
        var previous: [UInt64: UInt64] = [:]
        guard let update = reader.byte(),
              let ids: [(UInt64, Int, Value, UInt8, [Int]?)] = reader.items(minimum: 13, { cursor in
                  guard let id = cursor.integer(8), let rows = cursor.count(), let flags = cursor.byte() else { return nil }
                  if flags & 16 != 0 {
                      guard let origin = cursor.integer(8) else { return nil }
                      previous[id] = origin
                  }
                  guard let key = flags & 1 == 0 ? Value.null : cursor.value() else { return nil }
                  let order: [Int]?
                  if flags & 4 != 0 {
                      guard let indices: [Int] = cursor.items(minimum: 4, { $0.count() }) else { return nil }
                      order = indices
                  } else { order = nil }
                  return (id, rows, key, flags, order)
              }) else { return false }
        let structural = update == 1, layout = update != 2
        let hosting = runtime === self
        var pointers: PointerCensus = [], tooltips = 0
        var changed: [Element] = []
        let old = instances
        let prior = ids.map { old[previous[$0.0] ?? $0.0] }
        if hosting, pendingAnimation > 0, let willChange {
            for (info, element) in zip(ids, prior) where info.3 & 2 != 0 {
                if let element { willChange(element) }
            }
        }
        var removed: [Element] = []
        var former: [(Element, [Element])] = []
        if structural, !old.isEmpty {
            let retained = Set(ids.map { previous[$0.0] ?? $0.0 })
            let gone = old.compactMap { retained.contains($0.key) ? nil : $0.value }
            let retired = Set(gone.map(ObjectIdentifier.init))
            var parents = Set<ObjectIdentifier>()
            for item in gone {
                if let parent = item.parent {
                    let id = ObjectIdentifier(parent)
                    if retired.contains(id) { continue }
                    if hosting, !projectingRows || !parent.isLazy, parents.insert(id).inserted { former.append((parent, parent.children)) }
                }
                removed.append(item)
            }
        }
        var measured: [ObjectIdentifier: CGFloat] = [:]
        if structural && !projectingRows {
            for list in lazyForEaches where !list.lazyState.rowHeights.isEmpty {
                for row in list.children {
                    if let i = row.locals.last?.asInt, list.lazyState.rowHeights.indices.contains(i) {
                        measured[ObjectIdentifier(row)] = list.lazyState.rowHeights[i]
                    }
                }
            }
        }
        var current: [UInt64: Element] = [:], lists: [Element] = []
        var index = 0
        var recycled = false
        let recycle: ((Int, NodeKind) -> Element?)? = projectingRows && pendingAnimation == 0 ? { [self] node, kind in
            let element = takeStorage(node, kind: kind)
            recycled = element != nil
            return element
        } : nil
        guard let tree = reader.readTree(document, reusing: prior, keepingFrames: hosting, keepingChildren: !structural, recycling: recycle, visit: { element in
            guard ids.indices.contains(index) else { return }
            let (id, rows, key, flags, order) = ids[index]
            if element !== prior[index], !recycled { self.stats.elements &+= 1 }
            recycled = false
            if element.kind == .forEach { element.displayOrder = order }
            if hosting {
                pointers.formUnion(PointerCensus(of: element))
                if !element.storedStyle.tooltip.isEmpty { tooltips += 1 }
                if element.storedStyle.busy { self.hasBeenBusy = true }
                if flags & 2 != 0 {
                    if !projectingRows, prior[index] != nil, self.pending.changed.isEmpty { element.dirty.subtract([.created, .inserted]) }
                    if structural { element.invalidateLayout() }
                    else {
                        if layout {
                            element.measuredFor = nil
                            element.needsLayout = true
                            element.subtreeNeedsLayout = true
                            sequence(first: element, next: { $0.parent }).first { $0.parent?.isLazy == true }?.subtreeNeedsLayout = true
                        }
                        element.touchToRoot()
                    }
                    let fresh = prior[index] == nil
                    let report = fresh ? element.parent?.isLazy != true : !structural || element.dirty.isSubset(of: .moved)
                    element.dirty.formUnion(structural && !fresh ? [.paint, .layout, .children] : layout ? [.paint, .layout] : [.paint])
                    if report { changed.append(element) }
                }
            }
            element.key = key
            if element.kind == .forEach || element.kind.isScroll { element.scrollInstance = id }
            current[id] = element
            if rows != UInt32.max {
                if element.isLazy {
                    element.lazyRows?.removeAll(keepingCapacity: true)
                    element.lazyRows?.append(contentsOf: repeatElement(nil, count: rows))
                } else {
                    element.lazyRows = Array(repeating: nil, count: rows)
                }
                if !element.lazyState.rowHeights.isEmpty, element.lazyState.rowHeights.count != rows {
                    element.lazyState.rowHeights.removeAll(keepingCapacity: true)
                    element.lazyState.rowHeights.append(contentsOf: repeatElement(0, count: rows))
                }
                element.lazyState.factsPage = self
                lists.append(element)
            }
            index += 1
        }), index == ids.count else { return false }
        for item in removed {
            if owner != nil { lazyRowResources?.detach(item) }
            item.parent = nil
        }
        if hasGeometryBindings {
            let active = ids.compactMap { current[$0.0] }.filter { $0.style.scrollBinding != nil || $0.style.geometryBinding != nil }
            var additions = Set(active.map(ObjectIdentifier.init))
            geometryTargets.removeAll { target in
                guard let item = target.element else { return true }
                return additions.remove(ObjectIdentifier(item)) == nil
            }
            for item in active where additions.contains(ObjectIdentifier(item)) { geometryTargets.append(LoomGeometryTarget(item)) }
        }
        if hosting {
            pointerCensus = pointers
            realizedTooltipCount = tooltips
            if hasBusy { busyGeneration &+= 1 }
            if structural {
                childGeneration &+= 1
                hierarchyGeneration &+= 1
            }
            scrollTargetGeneration &+= 1
            if root != nil {
                if structural {
                    pending.removed += removed
                    pending.formerChildren += former
                    for entry in ids where old[previous[entry.0] ?? entry.0] == nil {
                        guard let row = current[entry.0], let parent = row.parent, parent.isLazy else { continue }
                        if entry.3 & 8 != 0 || !projectingRows && parent.scrollInstance.flatMap({ old[$0] }) != nil { row.dirty.insert(.inserted) }
                        pending.realizedRows.append(row)
                    }
                    pending.changesChildren = true
                }
                if pending.changed.isEmpty { pending.changed = changed }
                else {
                    let noted = Set(pending.changed.map(ObjectIdentifier.init))
                    pending.changed += changed.filter { !noted.contains(ObjectIdentifier($0)) }
                }
                pending.needsLayout = pending.needsLayout || layout && (structural || !changed.isEmpty)
            }
        }
        treeRevision = revision
        hasDeferredRust = false
        usesPlatformNodes = false
        root = tree
        instances = current
        liveElements = current.count
        if lists.count > 1 { lists.sort { ($0.scrollInstance ?? 0) < ($1.scrollInstance ?? 0) } }
        if !lazyForEaches.elementsEqual(lists, by: { $0 === $1 }) { lazyListGeneration &+= 1 }
        lazyForEaches = lists
        for list in lists {
            if layout, !projectingRows, list.isLazyGrid, let id = list.scrollInstance, old[id] != nil,
               let scroll = sequence(first: list, next: { $0.layoutParent }).first(where: { $0.kind.isScroll }) {
                _ = handle?.observe([.string("gridEdit"), .int(Int(truncatingIfNeeded: id)), .double(scroll.scrollOffset.y)])
            }
            for child in list.children {
                guard let i = child.locals.last?.asInt, list.lazyRows?.indices.contains(i) == true else { continue }
                list.lazyRows?[i] = child
                if !measured.isEmpty, let height = measured[ObjectIdentifier(child)], list.lazyState.rowHeights.indices.contains(i) {
                    list.lazyState.rowHeights[i] = height
                }
            }
        }
        needsTree = false
        return true
    }

    @discardableResult
    public func flush() -> UpdateResult {
        guard !isPreparingLazyRowResource else { return UpdateResult() }
        stats.flushes &+= 1
        flushWatches()
        if !changedSlots.isEmpty || needsTree {
            changedSlots = SlotSet()
            readElements()
            if let hint = rowHeightHint, !collectingHeights {
                collectingHeights = true
                defer { collectingHeights = false }
                for list in lazyForEaches {
                    guard let heights = hostHeights(list, hint) else { continue }
                    if !list.lazyState.rowHeights.elementsEqual(heights, by: { $0.bitPattern == $1.bitPattern }) {
                        pending.needsLayout = true
                        list.rowHeights = heights
                    }
                }
            }
        }
        var result = UpdateResult()
        swap(&result, &pending)
        unusedElements.removeAll(keepingCapacity: true)
        (result.animation, result.animationCurve) = takeAnimation()
        return result
    }


    private struct Host { weak var session: LoomRustSession? }
    private static var hosts: [UInt64: Host] = [:], next: UInt64 = 0
    private static let lock = NSRecursiveLock()
    package static var owners: [LoomRustSessionHost] { lock.withLock { hosts.values.compactMap { $0.session?.owner } } }
    private let id: UInt64
    fileprivate weak var runtime: LoomRustSession?
    private(set) var directInput = false
    private struct PageCallKey: Hashable { let request: UInt64, branch: Int }
    private var pageCalls: [PageCallKey: LoomCallToken] = [:]
    final class Subscription {
        let id: UInt64, args: [Value]
        var cancel: (() -> Void)?
        init(_ id: UInt64, _ args: [Value]) { self.id = id; self.args = args }
        func stop() {
            let body = cancel
            cancel = nil
            body?()
        }
    }
    private var subscriptions: [Subscription?] = []
    private var suspended: [[Value]] = []
    private var generation = 0
    private var page: LoomTestPage? { rule as? LoomTestPage }
    private var currentBindings: LoomLibraries.Bindings? { runtime?.bindings ?? page?.bindings }
    private var origin: AnyObject? { (runtime?.delegate as AnyObject?) ?? page?.origin }
    private var timerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)? { runtime?.actionTimerClock ?? page?.actionTimerClock }
    public var pendingAwaitCount: Int { pageCalls.count }
    public var activeSubscriptions: Int { subscriptions.reduce(0) { $0 + ($1?.cancel == nil ? 0 : 1) } }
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
    package var gradientSpaces: (revision: (Int, Int), color: (String) -> ((CGFloat) -> LoomColor)?)?
    package private(set) var handle: LoomBridgeObject?
    package func setStructuralAnimation(_ seconds: Double) { _ = handle?.observe([.string("structuralAnimation"), .double(seconds)]) }
    private var cancelWake: (() -> Void)?, due = Double.infinity
    package private(set) var clock = 0.0
    package var onAnimation: ((Double) -> Void)?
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

    package convenience init?(_ runtime: LoomRustSession, text: TextMeasurer? = nil, settings: Value? = nil, drawsPins: Bool = false) {
        self.init(runtime.document, runtime.trust, runtime.libraries, runtime: runtime, text: text, settings: settings, drawsPins: drawsPins)
    }

    package convenience init?(_ document: Document, _ trust: LoomTrust, _ libraries: LoomLibraries?, measurementEnvironment: LoomEnvironment? = nil, initialState: [String: Value] = [:], rule: LoomRule? = nil, runtime: LoomRustSession? = nil, text: TextMeasurer? = nil, settings: Value? = nil, drawsPins: Bool = false, rawInputs: Bool = false) {
        self.init(document: document, environment: measurementEnvironment, initialState: initialState, libraries: libraries, trust: trust, text: text, drawsPins: drawsPins, mode: .borrowed)
        self.rule = rule
        self.runtime = runtime
        guard open(settings, initialState, drawsPins, rawInputs) else { return nil }
        if hasWatches, rule is LoomTestPage {
            projectsChanges = request([.string("projectChanges"), .list([])]) != nil
        }
        openingSlots = []
    }

    package enum Opening { case borrowed, hosted, platform }
    private let opening: Opening
    private let drawsPins: Bool

    public convenience init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true, libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, profiler: LoomProfiler? = nil, spanTextLayout: LoomSpanTextLayout? = nil, imageSizes: ((String) -> CGSize?)? = nil, text: TextMeasurer? = nil, drawsPins: Bool = false) {
        self.init(document: document, environment: environment, initialState: initialState, lazy: lazy, libraries: libraries, trust: trust, maximumElements: maximumElements, profiler: profiler, spanTextLayout: spanTextLayout, imageSizes: imageSizes, text: text, drawsPins: drawsPins, mode: .hosted)
    }

    package init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true, libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, profiler: LoomProfiler? = nil, spanTextLayout: LoomSpanTextLayout? = nil, imageSizes: ((String) -> CGSize?)? = nil, text: TextMeasurer? = nil, drawsPins: Bool = false, mode: Opening) {
        id = Self.lock.withLock { Self.next += 1; return Self.next }
        self.measurementEnvironment = mode == .borrowed ? environment : nil
        self.text = text
        let prepared = LoomDocumentCache.prepared(document)
        self.maximumElements = min(max(1, maximumElements), LoomRuntimeLimits.elements)
        self.profiler = profiler
        self.document = document
        self.libraries = libraries
        storedTrust = trust
        self.lazyAllowed = lazy
        self.opening = mode
        self.drawsPins = drawsPins
        let scan = prepared?.scan ?? LoomDocumentScan(document)
        hasWatches = scan.hasValueChanges
        (hasPagers, declinesFocus, hasLoadMore) = (scan.hasPagers, scan.declinesFocus, scan.hasLoadMore)
        (hasGeometryBindings, hasBlocksPaging, hasSwallowsScroll) = (scan.hasGeometryBindings, scan.hasBlocksPaging, scan.hasSwallowsScroll)
        (hasDragThresholds, hasBusy, hasBeenBusy) = (scan.hasDragThresholds, scan.hasBusy, scan.hasConstantBusy)
        (hasTransitions, hasOpacity, hasAdjustables) = (scan.hasTransitions, scan.hasOpacity, scan.hasAdjustables)
        self.environment = environment
        self.imageSizes = imageSizes
        self.spanTextLayout = spanTextLayout
        self.openingSlots = document.state.map { initialState[$0.name] ?? $0.initial }
        guard mode != .borrowed else { return }
        (hoverHandlers, scrubHandlers, pressHandlers, dropTargets) = (scan.hover, scan.scrub, scan.press, scan.drops)
        (pinchHandlers, scrollHandlers, lookHandlers) = (scan.pinch, scan.scroll, scan.look)
        runtime = self
        if trust < .app { resetSlotLimits() }
        resolveHost()
        openHost()
    }

    private func openHost() {
        let platform = opening == .platform
        guard permitsPageSession, open(nil, [:], drawsPins, true) else {
            handle = nil
            pageRefused = true
            root = Element(node: document.root, kind: .spacer)
            return
        }
        pageRefused = false
        projectsChanges = !platform && hasWatches && request([.string("projectChanges"), .list([])]) != nil
        openingSlots = []
        treeRevision = nil
        if platform, lazyAllowed, !hasGeometryBindings, readPlatformNodes() {
            usesPlatformNodes = true
            hasDeferredRust = true
        } else if !readElements() {
            root = Element(node: document.root, kind: .spacer)
        }
        pending.needsLayout = true
    }

    private func open(_ settings: Value?, _ initialState: [String: Value], _ drawsPins: Bool, _ rawInputs: Bool) -> Bool {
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
        if runtime?.lazyAllowed == false { mode.append(.string("eagerRows")) }
        if profiler != nil { mode.append(.string("profile")) }
        let config = LoomRustPacket(.list([settings, Self.bindings(document, trust, libraries), .list(initial), .record([:]), .null] + mode), compact: true)
        let opened = loom_page_open_hosted(bytes, bytes.count, UInt32(trust.rawValue), config.bytes, config.bytes.count, id, Self.ask)
        chunks = []; chunkShapes = []
        do { handle = try LoomBridgeObject(opened) }
        catch LoomPageFailure.frameLimit { runtime?.exceeded = "frame instruction limit"; return false }
        catch LoomPageFailure.elementLimit { runtime?.exceeded = "more than \(runtime?.maximumElements ?? LoomRuntimeLimits.elements) elements"; return false }
        catch LoomPageFailure.timeLimit { runtime?.exceeded = "evaluation ran longer than \(LoomRuntimeLimits.evaluationSeconds) s"; return false }
        catch { return false }
        if let profiler, var reply = request([.string("openingProfile")]) { profiler.probe.read(&reply) }
        if let runtime, runtime.defaultAwaitTimeout != LoomRuntimeLimits.defaultAwaitTimeout, !setAwaitTimeout(runtime.defaultAwaitTimeout) { return false }
        if !displayOnly, runtime != nil || rule != nil, deliver([.int(2), .int(0)]) == nil { return false }
        return true
    }
    deinit { stopSources(); cancelPageCalls(); cancelWake?(); Self.lock.withLock { Self.hosts[id] = nil } }
    package private(set) var measuringMedia: UInt64?
    private static let ask: LoomPageAsk = { LoomRustSession.handleAsk($0, $1, $2, $3) }

    private static func handleAsk(_ host: UInt64, _ kind: UInt32, _ request: UInt64, _ length: Int) {
        guard let session = lock.withLock({ hosts[host]?.session }) else { return }
        let runtime = session.runtime
        let environment: LoomEnvironment? = session.projection?.environment ?? session.measurementEnvironment ?? runtime?.environment ?? session.rule?.environment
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
            } else {
                var value: Value? = runtime?.answer(function: name, args) ?? session.rule?.answer(name, args)
                if value == nil { value = LoomStandardLibrary.environmentQueries[name]?(args, environment) }
                if value == nil, name == "time.media" { value = .double(session.windowClock?.media() ?? LoomTraceClock.uptime()) }
                answer = value.map { LoomRustPacket($0).bytes }
            }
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
        case 24:
            guard let name = reader.text(), let color = session.gradientSpaces?.color(name) else { return }
            var colors: [Value] = []
            while let y = reader.double() {
                guard let c = color(CGFloat(y)).srgbComponents else { return }
                colors.append(.list([c.x, c.y, c.z, c.w].map(Value.double)))
            }
            answer = LoomRustPacket(.list(colors)).bytes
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
    package private(set) var failure: Error? {
        didSet { if let error = failure as? LoomPageFailure, error.isLimit { page?.exceeded = actionError ?? String(describing: error) } }
    }
    package func access(_ page: UInt64, revision: UInt64, part: UInt32, command: UInt32, arguments: [Value], reply: ((inout LoomRustReader) -> Void)? = nil) -> Bool {
        guard let handle, handle.id == page else { return false }
        let previous = runtime?.observedPageState, bytes = LoomRustPacket(.list(arguments)).bytes
        do {
            var reader = try LoomRustReader(handle.use { loom_page_accessibility_action($0, revision, part, command, bytes, bytes.count) }.bytes())
            return deliver(&reader, previous, [], reply) != nil
        } catch { failure = error; return false }
    }

    package func request(_ command: [Value], observing: Bool = false) -> LoomRustReader? {
        guard let handle else { failure = LoomPageFailure.stale; return nil }
        failure = nil
        do {
            if observing { return try LoomRustReader(handle.observation(command)) }
            let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(command), compact: true).bytes
            let call = command.first == .string("focusKey") || command.first?.asString?.hasPrefix("pointer") == true ? loom_page_input : loom_page_advance
            return try LoomRustReader(handle.use { call($0, packet, packet.count) }.bytes())
        } catch LoomPageFailure.elementLimit { failure = LoomPageFailure.elementLimit; runtime?.exceeded = "more than \(runtime?.maximumElements ?? LoomRuntimeLimits.elements) elements"; return nil }
        catch { failure = error; return nil }
    }
    private func readPlatformNodes() -> Bool {
        guard var reader = handle?.observe([.string("platformNodes"), .bool(document.hasRowPins)]),
              let drops = reader.byte(), let count = reader.count() else { return false }
        var nodes: [Int32: Element] = [:], current: [UInt64: Element] = [:], lists: [Element] = []
        for _ in 0..<count {
            guard let id = reader.integer(8), let index = reader.count(), document.nodes.indices.contains(index),
                  let parent = reader.count(), let props = reader.properties() else { return false }
            let item = Element(node: Int32(index), kind: document.nodes[index].kind)
            item.updateStyle { style in for (key, value) in props { style.apply(key, value) } }
            if parent != UInt32.max {
                guard let owner = nodes[Int32(truncatingIfNeeded: parent)] else { return false }
                item.attach(to: owner)
            }
            if item.kind.isScroll || item.kind == .forEach { item.scrollInstance = id }
            if item.kind == .forEach { item.lazyRows = []; lists.append(item) }
            nodes[item.node] = item
            current[id] = item
        }
        guard let tree = nodes[document.root], reader.isAtEnd else { return false }
        dropTargets = drops != 0
        lazyForEaches = lists
        instances = current
        root = tree
        liveElements = current.count
        stats.elements &+= current.count
        return true
    }
    package func snapshot() -> [Value] {
        let count = document.state.count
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
    package var beforeRowChange: (() -> Void)?
    package func deliver(_ event: [Value], reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        if event.first == .int(7) { owner?.captureMoves(event) }
        beforeRowChange?()
        clock = max(clock, runtime?.keepsTimers == true ? ProcessInfo.processInfo.systemUptime : windowClock?.now() ?? ProcessInfo.processInfo.systemUptime)
        if timers == nil, windowClock == nil, owner == nil, timerClock != nil || runtime != nil && LoomActionTimers.scheduleFactory != nil {
            timers = LoomActionTimers(clock: timerClock)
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
    private var leasedLists: [Int32] = [], rowMotion: Double?, usesHeightHints = false
    package func moveRows(_ duration: Double) { rowMotion = duration; dirty = true }
    package func stopPageRows() {
        guard let runtime, !leasedLists.isEmpty else { return }
        leasedLists = []
        _ = request([.string("leaseLists"), .list([])])
        _ = request([.string("retireRows"), .list([])])
        runtime.releasePageRows()
        finishPageRows(runtime)
    }
    private func finishPageRows(_ runtime: LoomRustSession) { if runtime.hasPendingLazyRowRemovals, owner?.finishPageRows() == nil { runtime.finishLazyRowRemovals([]) } }
    package func retirePageRows(afterProjection: Bool = false) {
        guard let runtime, runtime.hasLazyRowResources, var reply = request([.string("retireRows"), .list(leasedLists.map { .int(Int($0)) })]) else { return }
        while let id = reply.integer(8) { runtime.releasePageRow(id) }
        if !afterProjection { finishPageRows(runtime) }
    }
    package func leasePageRows(_ nodes: [Int32]) -> Bool {
        guard nodes != leasedLists else { return true }
        guard request([.string("leaseLists"), .list(nodes.map { .int(Int($0)) })]) != nil else { return false }
        leasedLists = nodes
        return true
    }
    private func hostHeights(_ list: Element, _ hint: (Element, Value) -> CGFloat?) -> [CGFloat]? {
        guard document.nodes[Int(list.node)].prop(.rowHeight) == nil,
              case let .list(items) = value([.string("rowItems"), .int(Int(list.node))]) else { return nil }
        return items.map { item in hint(list, item).flatMap { $0.isFinite && $0 >= 0 ? LoomRowGeometry.stored($0) : nil } ?? 0 }
    }

    package func render(_ settings: [Value], _ scrolls: [Value], theme: (Value, Value)? = nil) -> Bool {
        if let owner, !leasePageRows(owner.leasedLists) { return false }
        if let runtime, usesHeightHints != (runtime.rowHeightHint != nil) || dirty && usesHeightHints {
            let hints = runtime.lazyForEaches.compactMap { list -> Value? in
                let node = Value.int(Int(list.node))
                guard let hint = runtime.rowHeightHint, let heights = hostHeights(list, hint) else { return nil }
                return .list([node, .list(heights.map { .double(Double($0)) })])
            }
            guard request([.string("rowHeights"), .list(hints)]) != nil else { return false }
            usesHeightHints = runtime.rowHeightHint != nil
        }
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
        let sending = command.first == .string("send")
        var packet = command
        if sending, previous != nil { packet.append(.bool(true)) }
        let probe = sending ? profiler?.probe : nil
        if probe != nil { packet.append(.string("profile")) }
        guard runtime != nil || rule != nil, var reader = request(packet) else { return nil }
        if let probe, let size = reader.count(), var profile = reader.slice(size) { probe.read(&profile) }
        guard let opening else { return deliver(&reader, previous, command, reply) }
        guard let size = reader.count(), var anchor = reader.slice(size) else { return nil }
        return size == 0 ? deliver(&reader, previous, command, reply) : opening(&anchor) { deliver(&reader, previous, command, reply) }
    }

    fileprivate func schedule(_ deadline: Double) {
        guard deadline != due else { return }
        let cancel = cancelWake
        (due, cancelWake) = (deadline, nil)
        cancel?()
        guard deadline.isFinite, page == nil || windowClock == nil else { return }
        let item = DispatchWorkItem { [weak self] in
            guard let self, self.due == deadline else { return }
            self.clock = max(self.clock, deadline)
            self.schedule(.infinity)
            if self.send([.int(2), .int(0)]).isEmpty, let runtime = self.runtime, runtime.awaitsFlush { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
        }
        if timers == nil, let cancel = timerClock?(.after, max(0, deadline - clock), item.perform) {
            cancelWake = cancel
            if let runtime { runtime.delegate?.loomRuntimeWillScheduleActions(runtime) }
        } else {
            cancelWake = item.cancel
            DispatchQueue.main.asyncAfter(deadline: .now() + max(0, deadline - ProcessInfo.processInfo.systemUptime), execute: item)
        }
    }

    package func acceptInput(_ bytes: inout [UInt8], events: [[Value]]) -> Bool {
        var tail = LoomRustReader(bytes, start: bytes.count - 4)
        guard let end = tail.count(), end >= 4, end <= bytes.count - 4 else { failure = LoomPageFailure.invalid; return false }
        var result = LoomRustReader(bytes, start: end, count: bytes.count - 4)
        guard result.isAtEnd || deliver(&result, nil, [.string("input"), .list(events.first ?? [])], nil) != nil else { return false }
        bytes.removeLast(bytes.count - end)
        return true
    }

    func deliver(_ reader: inout LoomRustReader, _ previous: [Value]?, _ command: [Value], _ reply: ((inout LoomRustReader) -> Void)?) -> [Int]? {
        failure = LoomPageFailure.invalid
        let slots = document.state.count
        guard let ms = reader.count(), let deadline = reader.double(), deadline > -.infinity, let changed = reader.counts(),
              (changed.last ?? -1) < slots, zip(changed, changed.dropFirst()).allSatisfy(<), let effects = reader.count() else { return nil }
        var actions: [() -> Void] = []
        var activated = false, ranAction = false
        for _ in 0 ..< effects {
            guard let tag = reader.byte(), tag <= 8 || tag == 128 || tag == 130 || tag == 131 else { return nil }
            let kind = tag & 127
            activated = activated || tag >= 128
            ranAction = ranAction || kind == 2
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
                if kind == 1 { actions.append { self.pageCalls.removeValue(forKey: PageCallKey(request: token, branch: Int(index)))?.cancel() }; continue }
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
                self.effect(kind, name, args, slot, request, branch)
            }
        }
        guard reply != nil || reader.isAtEnd else { return nil }
        failure = nil
        if command.first != .string("send"), activated || !changed.isEmpty && command.dropFirst().first?.asList?.first?.asInt.map({ $0 == 0 || $0 == 1 }) == true { runtime?.countUserAction() }
        if !changed.isEmpty { dirty = true; changesFromRender = command.first == .string("render") }
        if ms > 0 { onAnimation?(Double(ms) / 1000) }
        schedule(deadline)
        runtime?.pageChanged(changed, animation: Double(ms) / 1000, previous: previous)
        for action in actions { action() }
        if ranAction, command.first == .string("projectChanges"), currentBindings?.pure.contains(where: { $0 != nil }) == true {
            send([.int(10)])
        }
        if owner == nil, runtime?.delegate != nil || page?.onNeedsFlush != nil {
            let settled = awaitingReply && pendingAwaitCount == 0
            awaitingReply = pendingAwaitCount > 0
            if settled, changed.isEmpty, let runtime { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
            if settled || !changed.isEmpty { page?.onNeedsFlush?() }
        }
        reply?(&reader)
        return changed
    }
}

extension LoomRustSession {
    static func listEvent(_ slot: Int, _ field: String?, _ ops: [LoomListOp], _ request: UInt64? = nil) -> [Value] {
        let changes = ops.map { op -> Value in
            switch op {
            case let .insert(at, value): return .list([.int(0), .int(at), value])
            case let .update(key, value, at): return .list([.int(1), key, value, at.map(Value.int) ?? .null])
            case let .patch(key, fields, at): return .list([.int(2), key, .record(fields), at.map(Value.int) ?? .null])
            case let .remove(key, at): return .list([.int(3), key, at.map(Value.int) ?? .null])
            case let .move(key, to, from): return .list([.int(4), key, .int(to), from.map(Value.int) ?? .null])
            }
        }
        return [.int(7), .int(slot), field.map(Value.string) ?? .null, request.map { .int(Int($0)) } ?? .null, .list(changes)]
    }

    func cancelPageCalls() {
        let calls = pageCalls.values
        pageCalls.removeAll()
        for token in calls { token.cancel() }
    }

    func subscription(_ index: Int) -> Subscription? {
        guard subscriptions.indices.contains(index), document.sources.indices.contains(index) else { return nil }
        let source = document.sources[index]
        if let entry = subscriptions[index], entry.cancel != nil { return entry }
        return Subscription(0, source.args.map { evaluate($0, []) })
    }

    public func stopSources() { if !isPreparingLazyRowResource { stopSources(suspending: false) } }

    private func stopSources(suspending: Bool) {
        generation &+= 1
        guard !subscriptions.isEmpty else { return }
        if suspending { suspended = subscriptions.map { $0?.args ?? [] } }
        control("suspend", nil)
        let old = subscriptions
        subscriptions = []
        for entry in old { entry?.stop() }
    }

    public func activateSources() {
        guard !isPreparingLazyRowResource else { return }
        sourcesStarted = true
        let next = generation &+ 1
        stopSources()
        guard next == generation, !document.sources.isEmpty else { return }
        subscriptions = Array(repeating: nil, count: document.sources.count)
        control("resume", nil)
        if generation == next { suspended.removeAll() }
    }

    private func sendHandler(_ name: String, _ args: [Value]) {
        if let runtime { runtime.handle(name, args) } else { page?.handle(name, args) }
    }

    private func effect(_ kind: UInt8, _ name: String, _ args: [Value], _ slot: Int, _ request: UInt64, _ branch: Int) {
        switch kind {
        case 0:
            let key = PageCallKey(request: request, branch: branch)
            let token = LoomCallToken { [weak self] result in
                DispatchQueue.main.async {
                    guard let self, self.runtime?.replacement == nil, self.pageCalls.removeValue(forKey: key) != nil else { return }
                    let answer: [Value] = switch result {
                    case let .success(value): [.bool(true), value]
                    case let .failure(error): [.bool(false), error.value]
                    }
                    self.send([.int(5), .int(Int(request)), .int(branch)] + answer)
                }
            }
            pageCalls[key] = token
            guard let index = document.functions.firstIndex(of: name), let bindings = currentBindings, bindings.asyncActions.indices.contains(index), let body = bindings.asyncActions[index] else { return token.fail(.string("unimplemented")) }
            body(args, LoomCall(id: request, origin: origin, trust: trust, token: token) { [weak self] name, values in
                DispatchQueue.main.async { if !token.isCancelled { self?.sendHandler(name, values) } }
            })
            if token.waivesTimeout { control("waive", request) }
        case 2:
            guard let index = document.functions.firstIndex(of: name), let body = currentBindings?.actions[index] else { return }
            body(args, LoomCall(origin: origin, trust: trust) { [weak self] name, values in
                DispatchQueue.main.async { self?.sendHandler(name, values) }
            })
        case 4:
            guard let i = document.sources.firstIndex(where: { Int($0.slot) == slot }), subscriptions.indices.contains(i),
                  request > (subscriptions[i]?.id ?? 0) else { return }
            let old = subscriptions[i], entry = Subscription(request, args)
            let previous = old?.args ?? (suspended.indices.contains(i) ? suspended[i] : nil)
            subscriptions[i] = entry
            old?.stop()
            guard live(i, entry), let subscribe = currentBindings?.sources[Int(document.sources[i].function)] else { return }
            let slotName = document.state[slot].name
            let call = LoomCall(origin: origin, current: read(slot), previous: previous, trust: trust, listOps: { [weak self] field, ops in
                guard Thread.isMainThread, let self, self.live(i, entry), !ops.isEmpty else { return false }
                return self.runtime?.applyListOps(slot: slot, field: field, ops, request: request)
                    ?? self.send(Self.listEvent(slot, field, ops, request)).contains(slot)
            }, send: { [weak self] name, values in
                DispatchQueue.main.async { if let self, self.live(i, entry) { self.sendHandler(name, values) } }
            })
            let cancel = subscribe(args, call) { [weak self] value in
                let send = { [weak self] in
                    guard let self, self.live(i, entry) else { return }
                    self.runtime?.traceInput?("source", slotName, [value])
                    self.send([.int(4), .int(slot), .int(Int(request)), value])
                }
                if Thread.isMainThread { send() } else { DispatchQueue.main.async(execute: send) }
            }
            if live(i, entry) { entry.cancel = cancel } else { cancel() }
        default:
            if kind == 3 { rule?.onEmit?(name, args) }
            runtime?.pageEvent(kind, name, args)
        }
    }

    private func live(_ index: Int, _ entry: Subscription) -> Bool {
        subscriptions.indices.contains(index) && subscriptions[index] === entry
    }
}
