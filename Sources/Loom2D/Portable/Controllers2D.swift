import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomGame

private extension LoomPlatformerInput {
    var control: LoomControllerInput { .init(walk: move, jump: jump, down: down) }
}

extension LoomControllerState {
    var mode: LoomPlatformerMode { LoomPlatformerMode(rawValue: motion) ?? .fall }
}

struct P2Controller {
    let body: Int32
    let id: String
    private let object: LoomBridgeObject?
    private(set) var state = LoomControllerState()
    var input = LoomPlatformerInput()
    var keys: Bool

    init(body: Int32, id: String, spec r: LoomRecord, size: CGSize, scale s: Float, position: V2, category: UInt32, mask: UInt32) {
        self.body = body
        self.id = id
        let setup = LoomControllerSetup(width: size.width, height: size.height, x: position.x, y: position.y,
                                        scale: s, body: body, category: category, mask: mask)
        let packet = LoomRustPacket(.record(r)).bytes
        let opened = loom_controller_open(setup, packet, packet.count)
        object = try? LoomBridgeObject(opened.handle)
        state = opened.state
        keys = opened.keys
    }

    static func input(held keys: Set<String>) -> LoomPlatformerInput {
        let packet = LoomRustPacket(.list(keys.map(Value.string))).bytes
        let held = loom_controller_keys(packet, packet.count)
        return LoomPlatformerInput(move: held.walk, jump: held.jump, down: held.down)
    }

    mutating func step(_ h: Float, held: LoomPlatformerInput, in world: P2World) {
        guard let object else { return }
        state = world.control(body) { worldID in
            object.use { loom_controller_step($0, worldID, h, keys, input.control, held.control) }
        }
    }

    mutating func velocity(_ x: Float, _ y: Float, scale: Float, add: Bool) {
        guard let object else { return }
        state = object.use { loom_controller_velocity($0, x, y, scale, add) }
    }

    func record(in world: P2World, scale: Float) -> Value {
        guard let object else { return .null }
        let p = world.position(body)
        let r = object.use { loom_controller_record($0, p.x, p.y, scale) }
        return .record(LoomRecord(pairs: [
            ("x", .double(r.x)), ("y", .double(r.y)), ("vx", .double(r.vx)), ("vy", .double(r.vy)), ("grounded", .bool(r.grounded)),
            ("state", .string(state.mode.name)), ("facing", .int(Int(r.facing))), ("wall", .int(Int(r.wall))), ("coyote", .double(r.coyote)),
        ]))
    }
}
