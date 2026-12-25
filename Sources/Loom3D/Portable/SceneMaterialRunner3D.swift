import LoomCore
import LoomSIMD

public struct SceneMaterialTexture3D {
    public let spec: LoomShaderTextureSpec
    public let numbers: [Float]
    public let levels: [(width: Int, height: Int, texels: [SIMD4<UInt8>])]
}

public protocol SceneMaterialRunner3D: AnyObject, Sendable {
    func bind(_ textures: [SceneMaterialTexture3D?]) -> Bool
    func colors(_ batch: SceneMaterialBatch3D) -> [SIMD3<Float>]
}

public struct SceneMaterialBatch3D {
    public static let fields = 25
    public static let group = 16

    public private(set) var settings: [Float] = []
    public private(set) var values: [Float] = []
    public private(set) var count = 0
    public private(set) var lanes = 0

    init() {}

    mutating func fill(_ frame: RasterFrame3D, _ material: RasterMaterial3D, _ points: ArraySlice<RasterSpot3D>, settings: [Float]) {
        let lanes = (points.count + Self.group - 1) / Self.group * Self.group, size = lanes * Self.fields
        if values.count != size { values = Array(repeating: 0, count: size) }
        (self.settings, count, self.lanes) = (settings, points.count, lanes)
        for lane in 0..<lanes { put(frame, material, points[points.startIndex + min(lane, points.count - 1)], lane) }
    }

    private mutating func put(_ frame: RasterFrame3D, _ material: RasterMaterial3D, _ point: RasterSpot3D, _ lane: Int) {
        let t = frame.triangles[Int(point.triangle)], weight = t.weight + t.weightX * Float(point.x - t.minX) + t.weightY * Float(point.y - t.minY), sum = weight.sum()
        let s = sum > 0 ? weight / sum : F3(repeating: 1 / 3)
        let a = frame.vertices[Int(t.a)], b = frame.vertices[Int(t.b)], c = frame.vertices[Int(t.c)]
        let p = frame.locals[a.glyph], q = frame.locals[b.glyph], r = frame.locals[c.glyph]
        func mixed(_ a: F3, _ b: F3, _ c: F3) -> F3 { a + (b - a) * s.y + (c - a) * s.z }
        func unit(_ v: F3) -> F3 {
            let made = RasterLight3D.unit(F4(v, 0))
            return F3(made.x, made.y, made.z)
        }
        let world = mixed(a.world, b.world, c.world), local = mixed(p.point, q.point, r.point), color = a.color + (b.color - a.color) * s.y + (c.color - a.color) * s.z
        put(world, 0, lane)
        put(unit(mixed(a.normal, b.normal, c.normal)), 3, lane)
        put(F3(color.x, color.y, color.z), 6, lane)
        values[9 * lanes + lane] = color.w
        put(unit(material.eye - world), 10, lane)
        values[13 * lanes + lane] = (Float(point.x) + 0.5) / material.viewport.x
        values[14 * lanes + lane] = (Float(point.y) + 0.5) / material.viewport.y
        put(local, 15, lane)
        put(unit(mixed(p.normal, q.normal, r.normal)), 18, lane)
        put(unit(material.localEye - local), 21, lane)
        values[24 * lanes + lane] = point.spread
    }

    @inline(__always)
    private mutating func put(_ v: F3, _ field: Int, _ lane: Int) {
        values[field * lanes + lane] = v.x
        values[(field + 1) * lanes + lane] = v.y
        values[(field + 2) * lanes + lane] = v.z
    }
}

extension RasterMaterial3D {
    var settings: [Float] {
        let (x, y, z) = model
        var out: [Float] = []
        for i in 0..<8 {
            let v = i < arguments.count ? arguments[i] : .zero
            out += [v.x, v.y, v.z, v.w]
        }
        return out + [time, scale, eye.x, eye.y, eye.z, 1, light.x, light.y, light.z, light.w, viewport.x, viewport.y, x.x, x.y, x.z, y.x, y.y, y.z, z.x, z.y, z.z]
    }
}

final class RasterMachineRunner3D {
    private let machine: LoomShaderMachine
    var inputs: RasterMaterialInputs3D?
    var bytes: Int { machine.bytes }

    init?(_ program: LoomShaderProgram) {
        guard let machine = try? LoomShaderMachine(program) else { return nil }
        self.machine = machine
    }

    func drop() {
        inputs = nil
        RasterMaterial3D.reset(machine)
    }

    func colors(_ batch: SceneMaterialBatch3D) -> [SIMD3<Float>] {
        if let inputs { machine.sampler = inputs.sample } else { RasterMaterial3D.reset(machine) }
        let settings = batch.settings
        func four(_ at: Int) -> F4 { F4(settings[at], settings[at + 1], settings[at + 2], settings[at + 3]) }
        for i in 0..<8 { machine.setArgument(i, four(i * 4)) }
        machine.set(.time, F4(settings[32], 0, 0, 0))
        machine.set(.scale, F4(settings[33], 0, 0, 0))
        machine.set(.camera, four(34))
        machine.set(.light, four(38))
        machine.set(.viewport, F4(settings[42], settings[43], 0, 0))
        machine.set(.surfaceModel, Array(settings[44..<53]))
        var out: [SIMD3<Float>] = []
        out.reserveCapacity(batch.lanes)
        for lane in stride(from: 0, to: batch.count, by: 4) {
            func at(_ field: Int) -> F4 {
                let from = field * batch.lanes + lane
                return F4(batch.values[from], batch.values[from + 1], batch.values[from + 2], batch.values[from + 3])
            }
            machine.set(.surfaceWorld, lanes: at(0), at(1), at(2))
            machine.set(.surfaceNormal, lanes: at(3), at(4), at(5))
            machine.set(.surfaceColor, lanes: at(6), at(7), at(8), at(9))
            machine.set(.surfaceView, lanes: at(10), at(11), at(12))
            machine.set(.surfaceScreen, lanes: at(13), at(14))
            machine.set(.surfaceLocal, lanes: at(15), at(16), at(17))
            machine.set(.surfaceLocalNormal, lanes: at(18), at(19), at(20))
            machine.set(.surfaceLocalView, lanes: at(21), at(22), at(23))
            let color = machine.run(SIMDMask(repeating: true), spread: at(24))
            for i in 0..<4 { out.append(SIMD3(color.x[i], color.y[i], color.z[i])) }
        }
        return out
    }
}
