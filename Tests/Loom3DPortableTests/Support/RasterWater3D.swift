@testable import Loom3D
import Foundation
import LoomSIMD

struct RasterWater3D {
    static let dash = Int(UInt8(ascii: "-")), doubleDash = Int(UInt8(ascii: "="))
    private static let cycle = Float(2 * Double.pi / ScenePhases3D.clockWrap)
    private var time: Float = 0
    private(set) var drift = SIMD2<Float>.zero
    private var ripples: [SIMD2<Float>] = []
    private var rain: Float = 0

    var bytes: Int { ripples.capacity * MemoryLayout<SIMD2<Float>>.stride }

    mutating func update(_ scene: Scene3DModel) {
        ripples.removeAll(keepingCapacity: true)
        rain = 0
        guard scene.hasWater else { return }
        time = Float(scene.time.truncatingRemainder(dividingBy: ScenePhases3D.clockWrap))
        drift.x = Float(scene.time * 0.12)
        for id in scene.rippleIds {
            guard let n = scene.node(id), n.shown else { continue }
            let p = n.worldPosition
            ripples.append(SIMD2(p.x, p.z))
        }
        for n in scene.particleNodes where n.shown { rain = max(rain, n.particles?.rings ?? 0) }
    }

    private static func length(_ d: SIMD2<Float>) -> Float {
        (d.x * d.x + d.y * d.y).squareRoot()
    }

    private func drop(_ p: SIMD2<Float>) -> Float {
        let cell = (p / 0.7).rounded(.down)
        guard let x = Int32(exactly: cell.x), let y = Int32(exactly: cell.y) else { return 0 }
        let h = RasterGlyphs3D.hash(UInt32(bitPattern: x) &+ 9001, UInt32(bitPattern: y) &+ 77)
        guard Float((h >> 8) & 255) / 255 < rain else { return 0 }
        let phase = time * (5325 / Float(ScenePhases3D.clockWrap)) + Float(h & 65535) / 65535
        let life = phase - floor(phase)
        let offset = SIMD2(Float((h >> 16) & 255), Float(h >> 24)) / 510
        let gap = abs(Self.length(p - (cell + 0.25 + offset) * 0.7) - life * 0.3)
        return max(0, 1 - gap / 0.025) * (1 - life)
    }

    func waves(_ p: SIMD2<Float>, _ ink: Float, _ shadow: Float) -> Float {
        let phase = time * Self.cycle
        let wave = sin(p.y * 14 + sin(p.x * 3 + phase * 652) * 1.2 + phase * 717)
        let glint = pow(max(0, wave), 28) * 0.5 * shadow
        let marks: Float = sin(p.y * 3 + p.x * 0.9 + phase * 196) >= 0.65 ? 0.25 * ink : 0
        var rings: Float = 0
        for ripple in ripples {
            let distance = Self.length(p - ripple)
            let crest = sin(distance * 20 - phase * 2282)
            if crest > 0 { rings += pow(crest, 22) * exp(-distance * 0.65) }
        }
        if rain > 0 { rings += drop(p) }
        return marks + glint + min(1, rings) * 0.9
    }

    private static func streak(_ r: F4, _ l: F4, _ jitter: Float) -> Float {
        let rr = r.x * r.x + r.z * r.z, ll = l.x * l.x + l.z * l.z
        guard rr > 1e-6, ll > 1e-6 else { return 0 }
        let lateral = 1 - (r.x * l.x + r.z * l.z) / (rr * ll).squareRoot()
        let vertical = r.y - l.y + jitter
        return exp(-lateral / 0.0012 - vertical * vertical / 0.05)
    }

    static func reflection(_ centre: F4, _ hash: UInt32, _ light: RasterLight3D, _ shadow: Float) -> F4 {
        let v = RasterLight3D.unit(light.eye - centre)
        let r = F4(-v.x, v.y, -v.z, 0), jitter = (Float(hash >> 24) / 255 - 0.5) * 0.06
        var glow = light.sun * (streak(r, light.towardsSun, jitter) * shadow)
        for point in light.points {
            let d = point.position - centre
            let distance = RasterLight3D.dot(d, d).squareRoot()
            let falloff = 1 - distance / (point.range * 2.5)
            if falloff > 0 { glow += point.color * (streak(r, d / max(distance, 1e-4), jitter) * falloff) }
        }
        return glow
    }
}
