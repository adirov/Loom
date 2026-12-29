import CLoomBridge
import LoomBridge

final class P2Particles {
    let limit: Int
    private let handle = try? LoomBridgeObject(loom_confetti_open())
    private var state = LoomConfettiBatch()
    private var buffer: [LoomConfettiInstance] = []
    var count: Int { state.count }

    init(limit: Int) {
        self.limit = limit
    }

    func emit(_ n: Int, colors: [UInt32], start: LoomConfettiEmission, seed: inout UInt64) {
        guard let handle, n > 0 else { return }
        state = handle.use { loom_confetti_emit($0, n, limit, colors, colors.count, start, seed) }
        seed = state.seed
    }

    func step(_ dt: Float, gravity: V2, floor: Float?) {
        guard let handle else { return }
        state = handle.use { loom_confetti_step($0, dt, gravity.x, gravity.y, floor ?? .nan) }
    }

    func clear() {
        guard let handle else { return }
        state = handle.use { loom_confetti_clear($0) }
    }

    subscript(_ i: Int) -> LoomConfettiParticle {
        handle?.use { loom_confetti_particle($0, i) } ?? LoomConfettiParticle()
    }

    func instances(limit: Int = .max) -> [LoomConfettiInstance] {
        let n = min(count, limit)
        guard let handle, n > 0 else { return [] }
        if buffer.count < n {
            buffer.append(contentsOf: repeatElement(LoomConfettiInstance(), count: n - buffer.count))
        } else if buffer.count > n {
            buffer.removeLast(buffer.count - n)
        }
        guard handle.use({ loom_confetti_instances($0, &buffer, n) }) == LOOM_BRIDGE_DONE else { return [] }
        return buffer
    }
}
