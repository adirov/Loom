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
        let retire: (LoomLazyRowLifetime) -> Void

        init(key: Value, binding: Binding) {
            lifetime = LoomLazyRowLifetime(key: key)
            retire = binding.retire
        }

        func end() { retire(lifetime) }
    }

    var bindings: [ObjectIdentifier: Binding] = [:]
    var pageRows: [UInt64: Lease] = [:]
    var removals: [ObjectIdentifier: Element] = [:]
    var recycled: [Lease] = []
    var preparing = false
    var retiringBatches = 0

    var awaitsRetirement: Bool { !removals.isEmpty || !recycled.isEmpty }
    var isActive: Bool { !bindings.isEmpty || !pageRows.isEmpty || awaitsRetirement || retiringBatches > 0 }

    func prepare(_ id: UInt64, binding: Binding, key: Value, item: Value) {
        guard pageRows[id] == nil else { return }
        let lease = Lease(key: key, binding: binding)
        pageRows[id] = lease
        preparing = true
        binding.prepare(lease.lifetime, item)
        preparing = false
    }

    func detach(_ root: Element) {
        var bound = sequence(first: root, next: { $0.parent }).contains { bindings[ObjectIdentifier($0)] != nil }
        root.forEachInSubtree { element in
            if element.isLazy, self.bindings.removeValue(forKey: ObjectIdentifier(element)) != nil { bound = true }
        }
        if bound { removals[ObjectIdentifier(root)] = root }
    }

    func takeRetiring(_ removed: [Element]) -> [Lease] {
        var leases: [Lease] = []
        swap(&leases, &recycled)
        for root in removed { removals.removeValue(forKey: ObjectIdentifier(root)) }
        return leases
    }
}

package final class LoomLazyRowRetirement<Request> {
    private var depth = 0
    private var resuming = false
    private var waiting: [Request] = []

    package init() {}

    package var isRetiring: Bool { depth > 0 }

    package func retire(_ removed: [Element], from runtime: LoomRustSession) {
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
