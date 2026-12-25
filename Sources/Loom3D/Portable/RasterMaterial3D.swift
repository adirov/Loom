import LoomCore
import LoomSIMD

struct RasterDetail3D: Equatable {
    var step = 1
    var isPlain = false
}

struct RasterMaterial3D {
    let node: ObjectIdentifier
    let slot: Int
    let arguments: [SIMD4<Float>]
    var inputs: RasterMaterialInputs3D?
    let model: (F3, F3, F3)
    let eye: F3
    let localEye: F3
    let light: F4
    let viewport: SIMD2<Float>
    let time: Float
    let scale: Float
    let cost: Double
    let plain: RasterSurface3D
    var joins = false
    var triangles = 0..<0
    var vertices = 0..<0
    var blocks = SIMD8<Double>.zero
    var shared = 8
    var detail = RasterDetail3D()

    var step: Int {
        get { detail.step }
        set { detail.step = newValue }
    }
    var isPlain: Bool {
        get { detail.isPlain }
        set { detail.isPlain = newValue }
    }
    var work: Double { work(step: step) }

    func work(detail: RasterDetail3D) -> Double { detail.isPlain ? 0 : work(step: detail.step) }

    func work(step: Int) -> Double { cost * blocks[step.trailingZeroBitCount] }

    static func reset(_ machine: LoomShaderMachine) { machine.sampler = { _, _, _ in .zero } }

    func bind(_ machine: LoomShaderMachine) {
        if let inputs { machine.sampler = inputs.sample } else { Self.reset(machine) }
        let (x, y, z) = model
        machine.set(.camera, SIMD4(eye, 1))
        machine.set(.light, light)
        machine.set(.viewport, SIMD4(viewport.x, viewport.y, 0, 0))
        machine.set(.time, SIMD4(time, 0, 0, 0))
        machine.set(.scale, SIMD4(scale, 0, 0, 0))
        machine.set(.surfaceModel, [x.x, x.y, x.z, y.x, y.y, y.z, z.x, z.y, z.z])
        for i in 0..<8 { machine.setArgument(i, i < arguments.count ? arguments[i] : .zero) }
    }

    func color(_ machine: LoomShaderMachine, world: F3, normal: F3, base: F4, screen: SIMD2<Float>, local: F3, localNormal: F3) -> F4 {
        machine.set(.surfaceWorld, SIMD4(world, 0))
        machine.set(.surfaceNormal, RasterLight3D.unit(F4(normal, 0)))
        machine.set(.surfaceColor, base)
        machine.set(.surfaceView, RasterLight3D.unit(F4(eye - world, 0)))
        machine.set(.surfaceScreen, SIMD4(screen.x, screen.y, 0, 0))
        machine.set(.surfaceLocal, SIMD4(local, 0))
        machine.set(.surfaceLocalNormal, RasterLight3D.unit(F4(localNormal, 0)))
        machine.set(.surfaceLocalView, RasterLight3D.unit(F4(localEye - local, 0)))
        return machine.run()
    }
}

final class RasterMaterials3D {
    static let laneWork = 2e6
    static let work = 1e8
    static let hostSpeed = 16.0
    static let stillWork = work * 60
    static let perRun = 30.0
    static let margin = 0.75

    private var slots: [String: Int?] = [:]
    private(set) var programs: [LoomShaderProgram] = []
    let points = RasterMaterialPoints3D()
    private(set) var machines: [LoomShaderMachine] = []
    private var steps: [ObjectIdentifier: Int] = [:]
    private var plain: Set<ObjectIdentifier> = []
    private var share = work

    var bytes: Int { machines.reduce(0) { $0 + $1.bytes } + points.bytes }
    var runs: Int { points.runs }

    func cost(_ slot: Int) -> Double { machines[slot].cost + Self.perRun }

    func speed(_ slot: Int) -> Double { points.isHosted(slot) ? Self.hostSpeed : 1 }

    func machine(_ name: String, kind: LoomShaderKind, in scene: Scene3DModel) -> LoomShaderMachine? {
        slot(name, kind: kind, in: scene).map { machines[$0] }
    }

    func slot(_ name: String, kind: LoomShaderKind = .material, in scene: Scene3DModel) -> Int? {
        if let known = slots[name] { return known }
        guard let program = scene.portableMaterials[name], program.kind == kind, let machine = try? LoomShaderMachine(program) else {
            slots[name] = .some(nil)
            return nil
        }
        slots[name] = programs.count
        programs.append(program)
        machines.append(machine)
        points.add(program)
        return programs.count - 1
    }

    func dropInputs() {
        machines.forEach(RasterMaterial3D.reset)
        points.dropInputs()
    }

    func settle(_ materials: inout [RasterMaterial3D]) {
        dropInputs()
        let before = share, order = materials.indices.map { (at: $0, least: materials[$0].work(step: RasterLane3D.bandHeight)) }.sorted { $0.least > $1.least }
        for (at, least) in order { materials[at].isPlain = !(least <= Self.work) || plain.contains(materials[at].node) }
        var sum = order.reduce(0) { materials[$1.at].isPlain ? $0 : $0 + $1.least }
        for (at, least) in order where sum > Self.work && !materials[at].isPlain {
            materials[at].isPlain = true
            sum -= least
        }
        for (at, least) in order.reversed() where materials[at].isPlain && sum + least <= Self.work * Self.margin {
            materials[at].isPlain = false
            sum += least
        }
        share = Self.work
        while share > 1, share > before && fit(&materials, remembering: false) > Self.work * Self.margin || fit(&materials, remembering: true) > Self.work { share /= 2 }
        plain = Set(materials.lazy.filter(\.isPlain).map(\.node))
        steps = Dictionary(materials.lazy.filter { $0.step > 1 }.map { ($0.node, $0.step) }, uniquingKeysWith: max)
    }

    static func sharpened(_ materials: [RasterMaterial3D]) -> [RasterDetail3D]? {
        var detail = materials.map(\.detail), left = stillWork - materials.reduce(0) { $0 + $1.work(detail: $1.detail) }
        for i in materials.indices.sorted(by: { materials[$0].work(step: 1) < materials[$1].work(step: 1) }) {
            let held = materials[i].work(detail: detail[i])
            var finer = RasterDetail3D(step: 1, isPlain: false)
            while finer.step <= RasterLane3D.bandHeight, !(materials[i].work(step: finer.step) - held <= left) { finer.step *= 2 }
            guard finer.step < (detail[i].isPlain ? RasterLane3D.bandHeight + 1 : detail[i].step) else { continue }
            left -= materials[i].work(step: finer.step) - held
            detail[i] = finer
        }
        return zip(detail, materials).contains { $0 != $1.detail } ? detail : nil
    }

    private func fit(_ materials: inout [RasterMaterial3D], remembering: Bool) -> Double {
        let largest = RasterLane3D.bandHeight
        var sum = 0.0
        for i in materials.indices where !materials[i].isPlain {
            let known = remembering ? steps[materials[i].node] ?? 1 : 1
            materials[i].step = 1
            while materials[i].step < largest, materials[i].work > share * (materials[i].step < known ? Self.margin : 1) { materials[i].step *= 2 }
            sum += materials[i].work
        }
        return sum
    }

    static func isFlat(_ machine: LoomShaderMachine) -> Bool {
        ![LoomShaderInput.surfaceWorld, .surfaceView, .surfaceScreen, .surfaceLocal, .surfaceLocalView].contains { machine.uses($0) }
    }

    static func arguments(_ values: [Value]) -> [SIMD4<Float>] {
        func number(_ v: Value) -> Float { Float(max(-1e6, min(1e6, v.asDouble ?? 0))) }
        return values.prefix(8).map { value in
            switch value {
            case .int, .double, .bool: return SIMD4(number(value), 0, 0, 0)
            case let .list(items):
                var out = SIMD4<Float>(0, 0, 0, 0)
                for (i, item) in items.prefix(4).enumerated() { out[i] = number(item) }
                return out
            case .string:
                let c = SceneColor3D.packed(value, 0)
                return SIMD4(Float(c & 255), Float((c >> 8) & 255), Float((c >> 16) & 255), Float(c >> 24)) / 255
            default: return SIMD4(0, 0, 0, 0)
            }
        }
    }

    static func inverse(_ m: (F3, F3, F3)) -> (F3, F3, F3) {
        let (a, b, c) = m
        let r0 = simd_cross(b, c), r1 = simd_cross(c, a), r2 = simd_cross(a, b)
        let d = (a * r0).sum()
        let k: Float = abs(d) > 1e-12 ? 1 / d : 0
        let x = r0 * k, y = r1 * k, z = r2 * k
        return (F3(x.x, y.x, z.x), F3(x.y, y.y, z.y), F3(x.z, y.z, z.z))
    }
}
