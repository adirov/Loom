public final class LoomLazyRowLifetime: Hashable {
    public let key: Value

    init(key: Value) {
        self.key = key
    }

    public static func == (lhs: LoomLazyRowLifetime, rhs: LoomLazyRowLifetime) -> Bool {
        lhs === rhs
    }

    public func hash(into hasher: inout Hasher) {
        hasher.combine(ObjectIdentifier(self))
    }
}

final class LazyRowResources {
    struct Binding {
        let prepare: (LoomLazyRowLifetime, Value) -> Void
        let retire: (LoomLazyRowLifetime) -> Void
    }

    final class Lease {
        let lifetime: LoomLazyRowLifetime
        let list: ObjectIdentifier
        let retire: (LoomLazyRowLifetime) -> Void
        var owners = 1

        init(_ list: ObjectIdentifier, key: Value, binding: Binding) {
            self.list = list; lifetime = LoomLazyRowLifetime(key: key); retire = binding.retire
        }

        func end() { owners -= 1; if owners == 0 { retire(lifetime) } }
    }

    struct Removal {
        let root: Element
        let leases: [Lease]
    }

    var bindings: [ObjectIdentifier: Binding] = [:]
    var live: [ObjectIdentifier: Lease] = [:], pageRows: [UInt64: Lease] = [:]

    func prepare<Peer: Sequence>(_ binding: Binding, list: ObjectIdentifier, key: Value, item: Value, peers: Peer, store: (Lease) -> Void) where Peer.Element == Lease {
        if let lease = peers.first(where: { $0.list == list && $0.lifetime.key == key }) {
            lease.owners += 1; store(lease); return
        }
        let lease = Lease(list, key: key, binding: binding)
        store(lease)
        preparing = true
        binding.prepare(lease.lifetime, item)
        preparing = false
    }
    var removals: [ObjectIdentifier: Removal] = [:]
    var ending: [Lease] = []
    var recycled: [Lease] = []
    var preparing = false
    var retiringBatches = 0

    var awaitsRetirement: Bool { !removals.isEmpty || !recycled.isEmpty }

    var isActive: Bool {
        !bindings.isEmpty || !live.isEmpty || !pageRows.isEmpty || awaitsRetirement || retiringBatches > 0
    }

    func recycle(_ row: Element) {
        guard let removal = removals.removeValue(forKey: ObjectIdentifier(row)) else { return }
        recycled += removal.leases
    }

    func takeRetiring(_ removed: [Element]) -> [Lease] {
        var leases: [Lease] = []
        swap(&leases, &recycled)
        for root in removed {
            guard let removal = removals.removeValue(forKey: ObjectIdentifier(root)) else { continue }
            leases += removal.leases
        }
        return leases
    }

    func unregister(_ element: Element) {
        let id = ObjectIdentifier(element)
        if let lease = live.removeValue(forKey: id) { ending.append(lease) }
        if element.isLazy { bindings[id] = nil }
    }

    func removed(_ root: Element) {
        if ending.isEmpty {
            guard !live.isEmpty else { return }
            var ancestor = root.parent
            while let element = ancestor, live[ObjectIdentifier(element)] == nil {
                ancestor = element.parent
            }
            guard ancestor != nil else { return }
        }
        removals[ObjectIdentifier(root)] = Removal(root: root, leases: ending)
        ending = []
    }
}

package final class LoomLazyRowRetirement<Request> {
    private var depth = 0
    private var resuming = false
    private var waiting: [Request] = []

    package init() {}

    package var isRetiring: Bool { depth > 0 }

    package func retire(_ removed: [Element], from runtime: LoomRuntime) {
        depth += 1
        runtime.finishLazyRowRemovals(removed)
        depth -= 1
    }

    package func holds(_ request: Request) -> Bool {
        guard isRetiring else { return false }
        waiting.append(request)
        return true
    }

    package func resume(_ perform: (Request) -> Void) {
        guard !isRetiring, !resuming, !waiting.isEmpty else { return }
        resuming = true
        defer { resuming = false }
        while !waiting.isEmpty {
            let requests = waiting
            waiting = []
            requests.forEach(perform)
        }
    }
}
