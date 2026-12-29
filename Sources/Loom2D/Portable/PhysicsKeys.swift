import LoomCore
import LoomUI

extension LoomPhysicsSimulation {
    public var isRunning: Bool { worlds.contains { $0.stopFrames != nil } }

    var drivesKeys: Bool { game.controllers.contains { $0.keys } }

    public var hearsKeys: Bool { handlers.contains("key") && worlds.contains { $0.containerOnScreen } }

    public func pressKey(_ key: String, name: String, isRepeat: Bool, offer: ([Value]) -> Bool) -> Bool {
        let shown = worlds.filter { $0.containerOnScreen }
        guard !shown.isEmpty else { return false }
        let drivers = name == "escape" ? [] : shown.filter { $0.drivesKeys }
        if !isRepeat {
            if let code = UInt16(key) { _ = host?.runtime.handle?.observe([.string("p2d.keys"), .int(Int(code)), .string(name), .bool(false), .bool(true)]) }
            for w in drivers {
                w.game.heldKeys.insert(name)
                w.startIfNeeded()
            }
        }
        let taken = gameKeys.press(key, name: name, isRepeat: isRepeat, drives: !drivers.isEmpty, offer: offer)
        if !isRepeat, handlers.contains("key") {
            for w in shown { w.startIfNeeded() }
        }
        return taken
    }

    @discardableResult
    public func releaseKey(_ key: String) -> Bool {
        if let code = UInt16(key) { _ = host?.runtime.handle?.observe([.string("p2d.keys"), .int(Int(code))]) }
        guard let host, let released = gameKeys.release(key) else { return false }
        for w in worlds { w.game.heldKeys.remove(released.name) }
        for event in released.events { host.handlePhysics(event.name, event.arguments) }
        for w in worlds { w.startIfNeeded() }
        return true
    }
}
