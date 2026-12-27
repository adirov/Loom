import Foundation

struct P2ParticleInstance {
    var px: Float, py: Float
    var axx: Float, axy: Float
    var ayx: Float, ayy: Float
    var color: UInt32
    var shape: UInt32
}

final class P2Particles {
    private(set) var count = 0
    private(set) var capacity = 0
    var px: [Float] = [], py: [Float] = []
    var vx: [Float] = [], vy: [Float] = []
    var angle: [Float] = [], spin: [Float] = []
    var phase: [Float] = [], flipSpeed: [Float] = []
    var life: [Float] = [], maxLife: [Float] = []
    var halfW: [Float] = [], halfH: [Float] = []
    var color: [UInt32] = [], shape: [UInt32] = []
    let limit: Int

    static let palette: [UInt32] = [0xFF3B30, 0xFF9500, 0xFFCC00, 0x34C759, 0x007AFF, 0xAF52DE, 0xFF2D55, 0x5AC8FA]

    init(limit: Int) {
        self.limit = limit
    }

    private func reserve(_ n: Int) {
        guard n > capacity else { return }
        let c = max(n, capacity * 2, 64)
        let more = repeatElement(Float(0), count: c - capacity)
        px += more
        py += more
        vx += more
        vy += more
        angle += more
        spin += more
        phase += more
        flipSpeed += more
        life += more
        maxLife += more
        halfW += more
        halfH += more
        color += repeatElement(0, count: c - capacity)
        shape += repeatElement(0, count: c - capacity)
        capacity = c
    }

    func spawn(_ n: Int, colors: [UInt32], random: () -> Float, _ make: (Int) -> (x: Float, y: Float, vx: Float, vy: Float)) {
        let n = min(n, limit - count)
        guard n > 0 else { return }
        reserve(count + n)
        let palette = colors.isEmpty ? P2Particles.palette : colors
        for k in 0..<n {
            let i = count + k
            let s = make(k)
            px[i] = s.x; py[i] = s.y
            vx[i] = s.vx; vy[i] = s.vy
            angle[i] = random() * 2 * .pi
            spin[i] = (random() - 0.5) * 16
            phase[i] = random() * 2 * .pi
            flipSpeed[i] = 6 + random() * 10
            let l = 2.4 + random() * 1.6
            life[i] = l; maxLife[i] = l
            let kind = UInt32(random() * 3) % 3
            shape[i] = kind == 2 ? 1 : 0
            let size = 4 + random() * 4
            halfW[i] = kind == 1 ? size * 0.35 : size * 0.6
            halfH[i] = kind == 2 ? size * 0.5 : size
            let rgb = palette[Int(random() * Float(palette.count)) % palette.count]
            color[i] = (rgb >> 16 & 0xFF) | (rgb & 0xFF00) | (rgb & 0xFF) << 16 | 0xFF00_0000
        }
        count += n
    }

    func step(_ dt: Float, gravity: V2, floor: Float?) {
        let drag: Float = 2.6
        let damp = 1 / (1 + drag * dt)
        var i = 0
        while i < count {
            life[i] -= dt
            if life[i] <= 0 {
                remove(i)
                continue
            }
            phase[i] += flipSpeed[i] * dt
            let sway = sin(phase[i] * 0.5) * 120
            vx[i] = (vx[i] + gravity.x * dt) * damp + sway * dt
            vy[i] = (vy[i] + gravity.y * dt) * damp
            px[i] += vx[i] * dt
            py[i] += vy[i] * dt
            angle[i] += spin[i] * dt
            if let f = floor, py[i] > f - halfH[i] {
                py[i] = f - halfH[i]
                vy[i] = -abs(vy[i]) * 0.15
                vx[i] *= 0.5
                spin[i] *= 0.5
                flipSpeed[i] *= 0.6
            }
            i += 1
        }
    }

    private func remove(_ i: Int) {
        let last = count - 1
        if i != last {
            px[i] = px[last]; py[i] = py[last]; vx[i] = vx[last]; vy[i] = vy[last]
            angle[i] = angle[last]; spin[i] = spin[last]; phase[i] = phase[last]; flipSpeed[i] = flipSpeed[last]
            life[i] = life[last]; maxLife[i] = maxLife[last]; halfW[i] = halfW[last]; halfH[i] = halfH[last]
            color[i] = color[last]; shape[i] = shape[last]
        }
        count -= 1
    }

    func clear() { count = 0 }

    @inline(__always) func instance(_ i: Int) -> P2ParticleInstance {
        let c = cos(angle[i]), s = sin(angle[i])
        let flip = cos(phase[i])
        let fade = min(1, life[i] / 0.6)
        let alpha = UInt32(max(0, min(255, fade * 255)))
        let rgb = color[i] & 0x00FF_FFFF
        let r = Float(rgb & 0xFF) * fade, g = Float(rgb >> 8 & 0xFF) * fade, b = Float(rgb >> 16 & 0xFF) * fade
        let premultiplied = UInt32(r) | UInt32(g) << 8 | UInt32(b) << 16 | alpha << 24
        return P2ParticleInstance(px: px[i], py: py[i], axx: c * halfW[i], axy: s * halfW[i], ayx: -s * halfH[i] * flip, ayy: c * halfH[i] * flip, color: premultiplied, shape: shape[i])
    }

    @inline(__always) func sample(_ i: Int) -> P2ParticleSample {
        let c = cos(angle[i]), s = sin(angle[i])
        let flip = cos(phase[i])
        let fade = max(0, min(1, life[i] / 0.6))
        let stored = color[i]
        let rgb = ((stored & 0xFF) << 16) | (stored & 0xFF00) | ((stored >> 16) & 0xFF)
        return P2ParticleSample(px: px[i], py: py[i], axx: c * halfW[i], axy: s * halfW[i],
                                ayx: -s * halfH[i] * flip, ayy: c * halfH[i] * flip,
                                rgb: rgb, alpha: fade, shape: shape[i])
    }
}
