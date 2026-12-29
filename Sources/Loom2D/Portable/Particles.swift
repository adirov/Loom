import CLoomBridge
import LoomBridge

final class P2Particles {
    let limit: Int
    private let handle = try? LoomBridgeObject(loom_confetti_open())
    private var state = LoomConfettiBatch()
    private var buffer: [LoomConfettiInstance] = []
    var count: Int { state.count }
    var capacity: Int { state.capacity }

    init(limit: Int) {
        self.limit = limit
    }

    func emit(_ n: Int, colors: [UInt32], start: LoomConfettiEmission, seed: inout UInt64) {
        guard let handle, n > 0 else { return }
        state = handle.use { loom_confetti_emit($0, n, limit, colors, colors.count, start, seed) }
        seed = state.seed
    }

    func spawn(_ n: Int, colors: [UInt32], random: () -> Float, _ make: (Int) -> (x: Float, y: Float, vx: Float, vy: Float)) {
        let n = min(n, limit - count)
        guard let handle, n > 0 else { return }
        let seeds = (0..<n).map { i in
            let p = make(i)
            return LoomConfettiSeed(px: p.x, py: p.y, vx: p.vx, vy: p.vy,
                                    draws: (random(), random(), random(), random(), random(), random(), random(), random()))
        }
        state = handle.use { loom_confetti_spawn($0, limit, colors, colors.count, seeds, seeds.count) }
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

    func samples() -> [P2ParticleSample] {
        guard let handle, count > 0 else { return [] }
        var samples = [LoomConfettiSample](repeating: LoomConfettiSample(), count: count)
        guard handle.use({ loom_confetti_samples($0, &samples, count) }) == LOOM_BRIDGE_DONE else { return [] }
        return samples.map { P2ParticleSample(px: $0.px, py: $0.py, axx: $0.axx, axy: $0.axy, ayx: $0.ayx, ayy: $0.ayy,
                                              rgb: $0.rgb, alpha: $0.alpha, shape: $0.shape) }
    }
}
