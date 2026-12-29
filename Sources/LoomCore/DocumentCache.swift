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
    fileprivate var owner: LoomDocumentFacts
    fileprivate var lastUse: UInt64 = 0

    init(_ document: Document) {
        scan = LoomDocumentScan(document)
        owner = document.cacheIdentity
    }
}

public enum LoomDocumentCache {
    public struct Statistics: Equatable {
        public var documents = 0, bytes = 0
        public var evictions = 0
    }

    private static let lock = NSLock()
    private static let entryBytes = 256
    private static var enabled = true
    private static var maxDocuments = 32
    private static var maxBytes = 4 << 20
    private static var entries: [ObjectIdentifier: LoomPreparedDocument] = [:]
    private static var clock: UInt64 = 0
    private static var evictions = 0

    public static var isEnabled: Bool {
        get { lock.withLock { enabled } }
        set {
            lock.withLock {
                enabled = newValue
                if !enabled { entries.removeAll() }
            }
        }
    }

    public static var documentLimit: Int {
        get { lock.withLock { maxDocuments } }
        set {
            lock.withLock {
                maxDocuments = max(1, newValue)
                trim()
            }
        }
    }

    public static var byteLimit: Int {
        get { lock.withLock { maxBytes } }
        set {
            lock.withLock {
                maxBytes = max(0, newValue)
                trim()
            }
        }
    }

    public static var statistics: Statistics {
        lock.withLock {
            Statistics(documents: entries.count, bytes: entries.count * entryBytes, evictions: evictions)
        }
    }

    public static func purge() {
        lock.withLock { entries.removeAll() }
    }

    private static func trim() {
        let limit = min(maxDocuments, maxBytes / entryBytes)
        while entries.count > limit, let oldest = entries.min(by: { $0.value.lastUse < $1.value.lastUse }) {
            entries.removeValue(forKey: oldest.key)
            evictions += 1
        }
    }

    private static func touch(_ entry: LoomPreparedDocument) -> LoomPreparedDocument {
        clock &+= 1
        entry.lastUse = clock
        return entry
    }

    static func prepared(_ document: Document) -> LoomPreparedDocument? {
        lock.lock()
        guard enabled else {
            lock.unlock()
            return nil
        }
        if let entry = entries[ObjectIdentifier(document.cacheIdentity)] {
            let hit = touch(entry)
            lock.unlock()
            return hit
        }
        lock.unlock()
        return register(LoomPreparedDocument(document))
    }

    static func register(_ prepared: LoomPreparedDocument) -> LoomPreparedDocument? {
        lock.withLock {
            guard enabled else { return nil }
            let key = ObjectIdentifier(prepared.owner)
            if let entry = entries[key] { return touch(entry) }
            var released: [ObjectIdentifier] = []
            for (key, entry) in entries where isKnownUniquelyReferenced(&entry.owner) {
                released.append(key)
            }
            for key in released { entries.removeValue(forKey: key) }
            entries[key] = touch(prepared)
            trim()
            return prepared
        }
    }
}
