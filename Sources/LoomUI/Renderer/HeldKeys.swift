import LoomCore

#if !LOOM_ANDROID_DEMO
import Loom2D
#endif

extension Screen {
    public func keyUp(_ name: String) { releaseKey(Self.documented[name] ?? name.lowercased()) }

    #if !LOOM_ANDROID_DEMO
    public var playsGame: Bool { (runtime.pageSession.map { $0.handle?.observe([.string("gameRunning")])?.firstFlag == true } ?? (physicsSimulation?.isRunning == true || scenes?.isRunning == true)) || nestedScreens.contains(where: \.playsGame) }

    func playKey(_ name: String, modifiers: UInt32) -> Bool? {
        if let session = runtime.pageSession {
            guard document.uses(.physics, .scene3d), var reply = session.handle?.observe([.string("gameKey"), .string(name), .int(Int(modifiers))]), let taken = reply.byte() else { return nil }
            if taken == 1 { session.dirty = true }
            guard reply.byte() == 1 else { return taken == 1 }
            if offers("key", [.string(name), .bool(true)]) || taken == 1 { return true }
            _ = session.handle?.observe([.string("gameKey"), .string(name), .bool(false)])
            return false
        }
        let isRepeat = modifiers & 32 != 0, scene = scenes?.isShown == true ? scenes : nil
        if isRepeat || modifiers & 30 == 0 {
            func offer(_ args: [Value]) -> Bool { offers("key", args) }
            if physicsSimulation?.pressKey(name, name: name, isRepeat: isRepeat, offer: offer) == true || scene?.gameKeys.press(name, name: name, isRepeat: isRepeat, offer: offer) == true { return true }
        }
        return physicsSimulation?.hearsKeys == true || scene != nil && runtime.hasHandler("key") ? false : nil
    }

    @discardableResult func releaseKey(_ name: String?) -> Bool {
        var taken = false
        if document.uses(.physics, .scene3d), var reply = runtime.pageSession?.handle?.observe([.string("gameKey"), name.map(Value.string) ?? .null]) {
            taken = reply.byte() == 1
            while let event = reply.text(), let args = reply.values() { _ = runtime.handle(event, args) }
        } else if runtime.pageSession == nil {
            for key in name.map({ [$0] }) ?? physicsSimulation?.gameKeys.pressed ?? [] { taken = physicsSimulation?.releaseKey(key) == true || taken }
            for key in name.map({ [$0] }) ?? scenes?.gameKeys.pressed ?? [] {
                guard let released = scenes?.gameKeys.release(key) else { continue }
                taken = true
                for event in released.events { _ = runtime.handle(event.name, event.arguments) }
            }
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
