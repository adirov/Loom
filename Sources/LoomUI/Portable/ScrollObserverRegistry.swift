import LoomCore

struct LoomScrollObserverRegistry {
    private(set) var nextId = 0
    private(set) var entries: [(id: Int, strips: Bool, observer: (Element) -> Void)] = []
    private(set) var live: [(id: Int, observer: (Element, Bool) -> Void)] = []

    mutating func add(strips: Bool = false, _ observer: @escaping (Element) -> Void) -> Int {
        nextId += 1
        entries.append((nextId, strips, observer))
        return nextId
    }

    mutating func addLive(_ observer: @escaping (Element, Bool) -> Void) -> Int {
        nextId += 1
        live.append((nextId, observer))
        return nextId
    }

    mutating func remove(_ id: Int) { entries.removeAll { $0.id == id } }
    mutating func removeLive(_ id: Int) { live.removeAll { $0.id == id } }
}

extension LoomView {
    @discardableResult
    public func addScrollObserver(strips: Bool = false, _ observer: @escaping (Element) -> Void) -> Int {
        if scrollObservers.entries.isEmpty { prepareScrollObservation() }
        return scrollObservers.add(strips: strips, observer)
    }

    @discardableResult
    public func addLiveScrollObserver(_ observer: @escaping (Element, Bool) -> Void) -> Int {
        scrollObservers.addLive(observer)
    }

    public func removeScrollObserver(_ id: Int) { scrollObservers.remove(id) }
    public func removeLiveScrollObserver(_ id: Int) { scrollObservers.removeLive(id) }

    func notifyScrollObservers(_ element: Element, runtime: LoomRustSession? = nil) {
        guard element.kind == .scroll || element.kind == .hscroll && !element.style.pager else { return }
        for (_, strips, observer) in scrollObservers.entries {
            if let runtime, self.runtime !== runtime { break }
            if element.kind == .scroll || strips { observer(element) }
        }
    }

    func notifyGestureObservers(_ element: Element, started: Bool, gesture: Bool) {
        guard gesture else { return }
        for (_, observer) in scrollObservers.live { observer(element, started) }
    }
}
