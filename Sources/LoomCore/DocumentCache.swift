import Foundation

struct LoomDocumentScan {
    private(set) var hasPagers = false, declinesFocus = false, hasLoadMore = false, hasValueChanges = false
    private(set) var hover = false, scrub = false, press = false, drops = false
    private(set) var pinch = false, scroll = false, look = false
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
                case .changeOf: hasValueChanges = true
                case .onHover: hover = true
                case .onScrub: scrub = true
                case .onPress: press = true
                case .onDrop, .onDropHover: drops = true
                case .onMagnify, .onRotate: pinch = true
                case .onScroll: scroll = true
                case .onLook: look = true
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
    let scan: LoomDocumentScan
    fileprivate let key: ObjectIdentifier
    fileprivate var bytes = 0
    fileprivate var lastUse: UInt64 = 0

    init(_ document: Document, key: ObjectIdentifier) {
        scan = LoomDocumentScan(document)
        self.key = key
        bytes = LoomPreparedDocument.entryBytes
    }

    static let entryBytes = 256
}

public enum LoomDocumentCache {
    public struct Statistics: Equatable {
        public var documents = 0, bytes = 0
        public var evictions = 0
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
            var evictions = 0

            mutating func touch(_ prepared: LoomPreparedDocument) {
                clock &+= 1
                prepared.lastUse = clock
            }

            mutating func trim(keeping kept: ObjectIdentifier?) {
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

            mutating func remove(_ key: ObjectIdentifier) {
                guard let entry = entries.removeValue(forKey: key) else { return }
                bytes -= entry.prepared.bytes
                entry.prepared.bytes = 0
            }

            mutating func removeAll() {
                for key in Array(entries.keys) { remove(key) }
            }

            func statistics() -> Statistics {
                var out = Statistics()
                out.documents = entries.count
                out.bytes = bytes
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
    }
}
