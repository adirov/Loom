public final class LoomDisplaySettings {
    public static let motionSlot = "env.reduceMotion"
    public static let transparencySlot = "env.reduceTransparency"

    public var reduceMotion: () -> Bool
    public var reduceTransparency: () -> Bool
    private var runtimes = LoomWeakSet<LoomRustSession>()

    public init(reduceMotion: @escaping () -> Bool, reduceTransparency: @escaping () -> Bool) {
        self.reduceMotion = reduceMotion
        self.reduceTransparency = reduceTransparency
    }

    private var slots: [(name: String, read: () -> Bool)] {
        [(Self.motionSlot, reduceMotion), (Self.transparencySlot, reduceTransparency)]
    }

    public func seeded(_ state: [String: Value], for document: Document) -> [String: Value] {
        var state = state
        for slot in slots where state[slot.name] == nil && document.slot(named: slot.name) != nil {
            state[slot.name] = .bool(slot.read())
        }
        return state
    }

    public func adopt(_ runtime: LoomRustSession) -> Bool {
        guard slots.contains(where: { runtime.value(of: $0.name) != nil }) else { return false }
        runtimes.insert(runtime)
        sync(runtime)
        return true
    }

    public func refresh() {
        for runtime in runtimes.live { sync(runtime) }
    }

    private func sync(_ runtime: LoomRustSession) {
        for slot in slots {
            guard let current = runtime.value(of: slot.name) else { continue }
            let value = Value.bool(slot.read())
            if current != value { runtime.set(slot.name, value) }
        }
    }
}
