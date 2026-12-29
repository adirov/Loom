import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomSIMD

final class Emitter3D {
    static let maxEmitters = 16

    static func budget(_ trust: LoomTrust) -> Int { loom_emitter_budget(trust.rawValue) }

    private var handle: LoomBridgeObject?
    private var state = LoomEmitterState()
    private var buffer: [LoomEmitterInstance] = []
    private(set) var image = ""
    private(set) var facing: F3?
    private(set) var additive = false

    var count: Int { state.count }
    var isActive: Bool { state.active != 0 }
    var texture: Value? {
        image.isEmpty ? nil : .list([.record(LoomRecord(["asset": .string(image), "filter": .string("trilinear")]))])
    }

    init(_ value: Value?) { update(value) }

    func update(_ value: Value?) {
        if handle == nil { handle = try? LoomBridgeObject(loom_emitter_open()) }
        guard let handle else { return }
        let bytes = LoomRustPacket(value ?? .null).bytes
        let info = handle.use { loom_emitter_update($0, bytes, bytes.count) }
        guard let name = try? info.image.bytes() else {
            self.handle = nil
            facing = nil
            additive = false
            state = LoomEmitterState()
            image = ""
            return
        }
        state = info.state
        image = String(decoding: name, as: UTF8.self)
        facing = info.fixed_facing == 0 ? nil : info.facing.vector
        additive = info.additive != 0
    }

    func advance(_ dt: Float, world: M4, budget: Int) {
        guard let handle else { return }
        state = handle.use { loom_emitter_advance($0, dt, LoomRigMatrix(world), budget) }
    }

    func instances() -> [LoomEmitterInstance] {
        guard let handle, count > 0 else { return [] }
        if buffer.count < count {
            buffer.append(contentsOf: repeatElement(LoomEmitterInstance(), count: count - buffer.count))
        } else if buffer.count > count {
            buffer.removeLast(buffer.count - count)
        }
        guard handle.use({ loom_emitter_instances($0, &buffer, count) }) == LOOM_BRIDGE_DONE else { return [] }
        return buffer
    }

    func sample(_ index: Int) -> (position: F3, velocity: F3, age: Float, life: Float)? {
        guard let handle, (0..<count).contains(index) else { return nil }
        let p = handle.use { loom_emitter_sample($0, index, 0) }
        let v = handle.use { loom_emitter_sample($0, index, 1) }
        return (F3(p.x, p.y, p.z), F3(v.x, v.y, v.z), p.w, v.w)
    }
}

enum SceneLight3D {
    static func linear(_ c: Float) -> Float { c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }

    static func linear(_ packed: UInt32) -> F4 {
        let c = Scene3DModel.rgb(packed)
        return F4(linear(c.x), linear(c.y), linear(c.z), Float(packed >> 24) / 255)
    }
}
