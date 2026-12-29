import LoomCore

extension Screen {
    public func keyUp(_ name: String) { releaseKey(Self.documented[name] ?? name.lowercased()) }

    #if !LOOM_ANDROID_DEMO
    public var playsGame: Bool {
        runtime.pageSession?.handle?.observe([.string("gameRunning")])?.firstFlag == true || nestedScreens.contains(where: \.playsGame)
    }

    func playKey(_ name: String, modifiers: UInt32) -> Bool? {
        guard document.uses(.physics, .scene3d), let session = runtime.pageSession,
              var reply = session.handle?.observe([.string("gameKey"), .string(name), .int(Int(modifiers))]),
              let taken = reply.byte() else { return nil }
        if taken == 1 { session.dirty = true }
        guard reply.byte() == 1 else { return taken == 1 }
        if offers("key", [.string(name), .bool(true)]) || taken == 1 { return true }
        _ = session.handle?.observe([.string("gameKey"), .string(name), .bool(false)])
        return false
    }

    @discardableResult func releaseKey(_ name: String?) -> Bool {
        var taken = false
        if document.uses(.physics, .scene3d), var reply = runtime.pageSession?.handle?.observe([.string("gameKey"), name.map(Value.string) ?? .null]) {
            taken = reply.byte() == 1
            while let event = reply.text(), let args = reply.values() { _ = runtime.handle(event, args) }
        }
        return nestedScreens.reduce(taken) { $1.releaseKey(name) || $0 }
    }

    func releaseKeys() { releaseKey(nil) }
    #else
    public var playsGame: Bool { false }
    func playKey(_ name: String, modifiers: UInt32) -> Bool? { nil }
    @discardableResult func releaseKey(_ name: String) -> Bool { false }
    func releaseKeys() {}
    #endif
}
