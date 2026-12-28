import Foundation

struct LoomDocumentScan {
    private(set) var hasPagers = false, declinesFocus = false, hasLoadMore = false
    private(set) var hasGeometryBindings = false, hasBlocksPaging = false, hasSwallowsScroll = false
    private(set) var hasDragThresholds = false, hasBusy = false, hasConstantBusy = false
    private(set) var hasTransitions = false, hasOpacity = false, hasAdjustables = false

    init(_ document: Document) {
        for node in document.nodes {
            var hasPager = false
            for p in node.props {
                switch p.key {
                case .pager: hasPager = true
                case .takesFocus: declinesFocus = true
                case .loadMore: hasLoadMore = true
                case .scrollBinding, .geometryBinding: hasGeometryBindings = true
                case .blocksPaging: hasBlocksPaging = true
                case .swallowsScroll: hasSwallowsScroll = true
                case .dragThreshold: hasDragThresholds = true
                case .busy:
                    hasBusy = true
                    if case let .constant(v) = p.value, v.isTruthy { hasConstantBusy = true }
                case .transition: hasTransitions = true
                case .opacity: hasOpacity = true
                case .onAccessibilityAdjust: hasAdjustables = true
                default: break
                }
            }
            if hasPager, node.kind == .hscroll { hasPagers = true }
        }
    }
}

final class LoomPreparedDocument {
    #if !LOOM_NO_SWIFT_ENGINE
    struct Fused {
        var exprs: [Expr] = []
        var state: [UInt8] = []
        var count = 0
        var bytes: Int {
            exprs.reduce(exprs.count * (MemoryLayout<Expr>.stride + 1)) { $0 + $1.exec.capacity * MemoryLayout<Instr>.stride }
        }
    }

    enum CachedKernel {
        case built(Kernel)
        case failed
    }
    #endif

    let scan: LoomDocumentScan
    fileprivate let key: ObjectIdentifier
    fileprivate let exprCount: Int
    #if !LOOM_NO_SWIFT_ENGINE
    fileprivate var speculative: [CachedKernel?] = []
    fileprivate var plain: [Int: CachedKernel] = [:]
    fileprivate var speculativeLoops: [Int: KLoop] = [:], plainLoops: [Int: KLoop] = [:]
    fileprivate var fused = Fused()
    fileprivate var fusedBytes = 0
    fileprivate var costlyCalls: [Int: LoomCostlyCall] = [:]
    fileprivate var results: [LoomCostlyCall.Key: LoomCostlyCall.Result] = [:]
    fileprivate var resultBytes = 0
    #endif
    fileprivate var bytes = 0
    fileprivate var lastUse: UInt64 = 0
    fileprivate var evicted = false

    init(_ document: Document, key: ObjectIdentifier) {
        scan = LoomDocumentScan(document)
        self.key = key
        exprCount = document.exprs.count
        bytes = LoomPreparedDocument.entryBytes
    }

    static let entryBytes = 256

    #if !LOOM_NO_SWIFT_ENGINE
    func speculativeKernels() -> [CachedKernel?] { LoomDocumentCache.registry.withLock { _ in speculative } }

    func knownCostlyCalls() -> [Int: LoomCostlyCall] { LoomDocumentCache.registry.withLock { _ in costlyCalls } }

    func result(of key: LoomCostlyCall.Key) -> LoomCostlyCall.Result? { LoomDocumentCache.registry.result(self, key) }

    func keep(_ text: String, steps: Int, of key: LoomCostlyCall.Key, _ found: LoomCostlyCall?, at index: Int) { LoomDocumentCache.registry.keep(self, LoomCostlyCall.Result(text: text, steps: steps), key, found, index) }

    func noteAdopted() { LoomDocumentCache.registry.withLock { $0.hits += 1 } }

    func cachedKernel(_ index: Int, speculate: Bool) -> CachedKernel? { LoomDocumentCache.registry.cachedKernel(self, index, speculate: speculate) }

    func fusedExprs() -> Fused { LoomDocumentCache.registry.withLock { _ in fused } }

    func publish(_ fused: Fused) { LoomDocumentCache.registry.publish(self, fused) }

    func loop(_ action: Int, _ locals: [Value], speculate: Bool) -> KLoop? { LoomDocumentCache.registry.loop(self, action, locals, speculate: speculate)?.instance() }

    func publish(_ loop: KLoop, at action: Int, speculate: Bool) { LoomDocumentCache.registry.publish(self, loop.template(), at: action, speculate: speculate) }

    func kernel(_ index: Int, _ exprs: [Expr], speculate: Bool) -> Kernel? {
        if let cached = cachedKernel(index, speculate: speculate) {
            if case let .built(template) = cached { return template.instance() }
            return nil
        }
        let built = Kernel.build(index, exprs, speculate: speculate)
        LoomDocumentCache.registry.publish(self, index, speculate: speculate, built.map { .built($0.template()) } ?? .failed)
        return built
    }
    #endif
}

public enum LoomDocumentCache {
    public struct Statistics: Equatable {
        public var documents = 0, kernels = 0, failedKernels = 0, bytes = 0
        public var hits = 0, misses = 0, evictions = 0
    }

    public static var isEnabled: Bool {
        get { registry.withLock { $0.enabled } }
        set {
            registry.withLock { state in
                state.enabled = newValue
                if !newValue { state.removeAll() }
            }
        }
    }

    public static var documentLimit: Int {
        get { registry.withLock { $0.documentLimit } }
        set {
            registry.withLock { state in
                state.documentLimit = max(1, newValue)
                state.trim(keeping: nil)
            }
        }
    }

    public static var byteLimit: Int {
        get { registry.withLock { $0.byteLimit } }
        set {
            registry.withLock { state in
                state.byteLimit = max(0, newValue)
                state.trim(keeping: nil)
            }
        }
    }

    public static var statistics: Statistics {
        registry.withLock { $0.statistics() }
    }

    public static func purge() {
        registry.withLock { $0.removeAll() }
    }

    static func prepared(_ document: Document) -> LoomPreparedDocument? {
        registry.prepared(document)
    }

    static let registry = Registry()

    final class Registry {
        private let lock = NSLock()
        private var state = State()

        final class Entry {
            var owner: LoomDocumentFacts
            let prepared: LoomPreparedDocument

            init(owner: LoomDocumentFacts, prepared: LoomPreparedDocument) {
                self.owner = owner
                self.prepared = prepared
            }
        }

        struct State {
            var enabled = true
            var documentLimit = 32
            var byteLimit = 4 << 20
            var entries: [ObjectIdentifier: Entry] = [:]
            var clock: UInt64 = 0
            var bytes = 0
            var hits = 0, misses = 0, evictions = 0

            mutating func touch(_ prepared: LoomPreparedDocument) {
                clock &+= 1
                prepared.lastUse = clock
            }

            mutating func trim(keeping kept: ObjectIdentifier?) {
                #if !LOOM_NO_SWIFT_ENGINE
                if let kept, let entry = entries[kept], entry.prepared.bytes > byteLimit { dropFused(entry.prepared) }
                #endif
                if let kept, let entry = entries[kept], entry.prepared.bytes > byteLimit {
                    remove(kept)
                    evictions += 1
                }
                while entries.count > documentLimit || bytes > byteLimit {
                    var victim: ObjectIdentifier?
                    var oldest = UInt64.max
                    for (key, entry) in entries where key != kept && entry.prepared.lastUse < oldest {
                        victim = key
                        oldest = entry.prepared.lastUse
                    }
                    guard let victim else { return }
                    remove(victim)
                    evictions += 1
                }
            }

            mutating func removeReleasedDocuments() {
                var released: [ObjectIdentifier] = []
                for (key, entry) in entries where isKnownUniquelyReferenced(&entry.owner) {
                    released.append(key)
                }
                for key in released { remove(key) }
            }

            #if !LOOM_NO_SWIFT_ENGINE
            mutating func dropFused(_ prepared: LoomPreparedDocument) {
                bytes -= prepared.fusedBytes
                prepared.bytes -= prepared.fusedBytes
                prepared.fused = .init()
                prepared.fusedBytes = 0
            }
            #endif

            mutating func remove(_ key: ObjectIdentifier) {
                guard let entry = entries.removeValue(forKey: key) else { return }
                entry.prepared.evicted = true
                #if !LOOM_NO_SWIFT_ENGINE
                dropFused(entry.prepared)
                entry.prepared.speculative = []
                entry.prepared.plain = [:]
                entry.prepared.speculativeLoops = [:]
                entry.prepared.plainLoops = [:]
                entry.prepared.costlyCalls = [:]
                entry.prepared.results = [:]
                #endif
                bytes -= entry.prepared.bytes
                entry.prepared.bytes = 0
            }

            mutating func removeAll() {
                for key in Array(entries.keys) { remove(key) }
            }

            func statistics() -> Statistics {
                var out = Statistics()
                out.documents = entries.count
                #if !LOOM_NO_SWIFT_ENGINE
                for entry in entries.values {
                    out.kernels += entry.prepared.speculativeLoops.count + entry.prepared.plainLoops.count
                    for cached in entry.prepared.speculative {
                        switch cached {
                        case .built?: out.kernels += 1
                        case .failed?: out.failedKernels += 1
                        case nil: break
                        }
                    }
                    for cached in entry.prepared.plain.values {
                        if case .built = cached { out.kernels += 1 } else { out.failedKernels += 1 }
                    }
                }
                #endif
                out.bytes = bytes
                out.hits = hits
                out.misses = misses
                out.evictions = evictions
                return out
            }
        }

        func withLock<T>(_ body: (inout State) -> T) -> T {
            lock.lock()
            defer { lock.unlock() }
            return body(&state)
        }

        func prepared(_ document: Document) -> LoomPreparedDocument? {
            let owner = document.cacheIdentity
            let key = ObjectIdentifier(owner)
            lock.lock()
            guard state.enabled else {
                lock.unlock()
                return nil
            }
            if let entry = state.entries[key] {
                state.touch(entry.prepared)
                lock.unlock()
                return entry.prepared
            }
            lock.unlock()
            let prepared = LoomPreparedDocument(document, key: key)
            return register(prepared, owner: owner)
        }

        func register(_ prepared: LoomPreparedDocument, owner: LoomDocumentFacts) -> LoomPreparedDocument? {
            let key = prepared.key
            lock.lock()
            defer { lock.unlock() }
            guard state.enabled else { return nil }
            if let entry = state.entries[key] {
                state.touch(entry.prepared)
                return entry.prepared
            }
            state.removeReleasedDocuments()
            state.entries[key] = Entry(owner: owner, prepared: prepared)
            state.bytes += prepared.bytes
            state.touch(prepared)
            state.trim(keeping: key)
            return prepared
        }

        #if !LOOM_NO_SWIFT_ENGINE
        func cachedKernel(_ prepared: LoomPreparedDocument, _ index: Int, speculate: Bool) -> LoomPreparedDocument.CachedKernel? {
            lock.lock()
            defer { lock.unlock() }
            let found = speculate ? (index < prepared.speculative.count ? prepared.speculative[index] : nil) : prepared.plain[index]
            if found != nil {
                state.hits += 1
                state.touch(prepared)
            }
            return found
        }

        func loop(_ prepared: LoomPreparedDocument, _ action: Int, _ locals: [Value], speculate: Bool) -> KLoop? {
            lock.lock()
            defer { lock.unlock() }
            guard let found = speculate ? prepared.speculativeLoops[action] : prepared.plainLoops[action], found.fits(locals) else { return nil }
            state.hits += 1
            state.touch(prepared)
            return found
        }

        func publish(_ prepared: LoomPreparedDocument, _ fused: LoomPreparedDocument.Fused) {
            let size = fused.bytes
            var replaced = fused
            withLock { state in
                let added = size - prepared.fusedBytes
                guard !prepared.evicted, fused.count > prepared.fused.count, state.bytes + added <= state.byteLimit else { return }
                swap(&replaced, &prepared.fused)
                prepared.fusedBytes = size
                prepared.bytes += added
                state.bytes += added
            }
        }

        func publish(_ prepared: LoomPreparedDocument, _ loop: KLoop, at action: Int, speculate: Bool) {
            lock.lock()
            defer { lock.unlock() }
            state.misses += 1
            guard !prepared.evicted, (speculate ? prepared.speculativeLoops[action] : prepared.plainLoops[action]) == nil else { return }
            if speculate { prepared.speculativeLoops[action] = loop } else { prepared.plainLoops[action] = loop }
            prepared.bytes += loop.retainedBytes
            state.bytes += loop.retainedBytes
            state.touch(prepared)
            state.trim(keeping: prepared.key)
        }

        func result(_ prepared: LoomPreparedDocument, _ key: LoomCostlyCall.Key) -> LoomCostlyCall.Result? {
            lock.lock()
            defer { lock.unlock() }
            guard let result = prepared.results[key], key.steps + result.steps <= LoomRuntimeLimits.appExpressionSteps else { return nil }
            state.touch(prepared)
            return result
        }

        func keep(_ prepared: LoomPreparedDocument, _ result: LoomCostlyCall.Result, _ key: LoomCostlyCall.Key, _ found: LoomCostlyCall?, _ index: Int) {
            lock.lock()
            defer { lock.unlock() }
            guard !prepared.evicted else { return }
            if let found { prepared.costlyCalls[index] = found }
            let size = result.text.utf8.count + 256
            guard size <= LoomCostlyCall.byteLimit / 8 else { return }
            if prepared.resultBytes + size > LoomCostlyCall.byteLimit {
                prepared.results.removeAll()
                prepared.bytes -= prepared.resultBytes
                state.bytes -= prepared.resultBytes
                prepared.resultBytes = 0
            }
            guard prepared.results.updateValue(result, forKey: key) == nil else { return }
            prepared.resultBytes += size
            prepared.bytes += size
            state.bytes += size
            state.touch(prepared)
            state.trim(keeping: prepared.key)
        }

        func publish(_ prepared: LoomPreparedDocument, _ index: Int, speculate: Bool, _ kernel: LoomPreparedDocument.CachedKernel) {
            lock.lock()
            defer { lock.unlock() }
            state.misses += 1
            guard !prepared.evicted else { return }
            var size = 0
            if speculate {
                guard index >= 0, index < prepared.exprCount else { return }
                if prepared.speculative.isEmpty {
                    prepared.speculative = [LoomPreparedDocument.CachedKernel?](repeating: nil, count: prepared.exprCount)
                    size += 32 + prepared.exprCount * MemoryLayout<LoomPreparedDocument.CachedKernel?>.stride
                }
                guard prepared.speculative[index] == nil else { return }
                prepared.speculative[index] = kernel
            } else {
                guard prepared.plain[index] == nil else { return }
                prepared.plain[index] = kernel
                size += 48
            }
            if case let .built(template) = kernel { size += template.retainedBytes }
            prepared.bytes += size
            state.bytes += size
            state.touch(prepared)
            state.trim(keeping: prepared.key)
        }
        #endif
    }
}
