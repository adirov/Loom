@testable import Loom3D
@testable import LoomCore
import LoomSIMD

#if !LOOM_TERRAIN_BRIDGE
private typealias ParticleFlightProbe = ParticleFlight3D
#endif

private let particleCentre = F3(0, 7, 0)
private let particleWind = F3(1.25, 0, -0.5)
private let particleGridCenter = SIMD2<Float>(0.375, -0.625)
private let particleTimes: [Double] = [0, 37.25, 4095.999, 4096, 4096.001, -4096.125]

func writeParticles(_ writer: inout CompareWriter, _ rng: inout CompareRNG) throws {
    let flat = try particleHeights(&writer, relief: false)
    let relief = try particleHeights(&writer, relief: true)
    var specs = [particleFalling(), particleWrapped(), particleStill()]
    for (index, spec) in specs.enumerated() {
        let name = "prepared-\(index)"
        let bounds = spec.bounds(centre: particleCentre, windSpeed: simd_length(particleWind))
        try writer.floats("\(name).bounds.lo", [bounds.lo.x, bounds.lo.y, bounds.lo.z])
        try writer.floats("\(name).bounds.hi", [bounds.hi.x, bounds.hi.y, bounds.hi.z])
        let glyphs = ParticlesGPU.pack(spec.glyphs), splash = ParticlesGPU.pack(spec.splashGlyphs)
        try writer.words("\(name).glyphs", [glyphs.x, glyphs.y, glyphs.z, glyphs.w])
        try writer.words("\(name).splash-glyphs", [splash.x, splash.y, splash.z, splash.w])
    }
    try particleCase(&writer, "empty", [], nil, 0, 20000)
    try particleCase(&writer, "no-grid", specs, nil, particleTimes[1], 20000)
    try particleCase(&writer, "flat", specs, flat, particleTimes[1], 20000)
    for (index, time) in particleTimes.enumerated() {
        try particleCase(&writer, "relief-\(index)", specs, relief, time, 20000)
    }
    try particleCase(&writer, "budget", specs, relief, particleTimes[1], 70)
    specs[0].count = 12345
    specs[1].count = 10000
    try particleCase(&writer, "limit", specs, flat, 4133.25, 20000)

    let heightMaps: [ParticleHeights3D?] = [nil, flat, relief]
    for trial in 0..<12 {
        let specs = (0..<3).map { _ in particleRandom(&rng) }
        let time = Double(rng.unitFloat()) * 14000 - 4096
        try particleCase(&writer, "random-\(trial)", specs, heightMaps[trial % 3], time, 20000)
    }
    try particleGridEdges(&writer)
    try particleAgeEdges(&writer, flat)
}

private func particleObstacle(_ lo: F3, _ hi: F3) -> Node3D {
    let node = Node3D(Element(node: 0, kind: .rect, scope: .empty))
    node.kind = .mesh
    node.hasBounds = true
    node.lo = lo
    node.hi = hi
    return node
}

private func particleGridEdges(_ writer: inout CompareWriter) throws {
    let far: Float = 24, inside = far.nextDown
    let scene = Scene3DModel()
    scene.nodes = [
        particleObstacle(F3(-6, 0, 0), F3(-5, 2, 1)),
        particleObstacle(F3(.nan, 0, 0), F3(1, 9, 1)),
        particleObstacle(F3(1, 0, 0), F3(0, 9, 1)),
        particleObstacle(F3(5, 0, 0), F3(6, 3, 1)),
        particleObstacle(F3(inside, 0, -4), F3(far, 2, -3)),
        particleObstacle(F3(inside.nextDown, 0, -1), F3(far, 3, 0)),
        particleObstacle(F3(4, 0, inside), F3(5, 4, far)),
        particleObstacle(F3(7, 0, inside.nextDown), F3(8, 5, far)),
        particleObstacle(F3(-25, 0, 2), F3(-far, 6, 3)),
        particleObstacle(F3(-25, 0, 5), F3((-far).nextUp, 7, 6)),
        particleObstacle(F3(0.75, 0, 0.25), F3(0.25, 9, 0.75)),
    ]
    let heights = ParticleHeights3D()
    heights.rebuild(scene: scene, center: .zero, cell: 1)
    try writer.floats("grid-edges.origin", [heights.origin.x, heights.origin.y])
    try writer.floats("grid-edges.cell", [heights.cell])
    try writer.floats("grid-edges.samples", heights.heights)
    let probes: [(Float, Float)] = [(inside, -3.5), (inside, -0.5), (4.5, inside), (7.5, inside), (-far, 2.5), (-far, 5.5), (0.5, 0.5)]
    try writer.floats("grid-edges.sampled", probes.map { heights.height($0.0, $0.1) })
}

private func particleAgeEdges(_ writer: inout CompareWriter, _ flat: ParticleHeights3D) throws {
    let life: Float = 1
    var spec = ParticlesSpec3D(nil)
    spec.count = 1
    spec.seed = 0
    spec.area = F3(repeating: 0.1)
    spec.life = SIMD2(repeating: life)
    spec.cycle = SIMD2(repeating: 2)
    let phaseOffset = 2 * Double(ParticleFlightProbe.random(ParticleFlightProbe.hash(0, spec.seed), 3))
    for (name, age) in [
        ("age-before-life-end", life.nextDown),
        ("age-at-life-end", life),
        ("age-after-life-end", life.nextUp),
    ] {
        try particleCase(&writer, name, [spec], nil, Double(age) - phaseOffset, 1)
    }
    spec.collide = true
    spec.velocityLow = F3(0, -8, 0)
    spec.velocityHigh = spec.velocityLow
    spec.splashGlyphs = Array(".".utf8)
    spec.splashCount = 1
    spec.splashLife = 0.125
    let landing: Float = 0.875
    for (name, age) in [
        ("age-before-landing", landing.nextDown),
        ("age-at-landing", landing),
        ("age-after-landing", landing.nextUp),
        ("age-at-splash-end", life),
        ("age-after-splash-end", life.nextUp),
    ] {
        try particleCase(&writer, name, [spec], flat, Double(age) - phaseOffset, 1)
    }
}

private func particleHeights(_ writer: inout CompareWriter, relief: Bool) throws -> ParticleHeights3D {
    let name = relief ? "grid-relief" : "grid-flat"
    let scene = Scene3DModel()
    if relief {
        let rows: [Value] = (-16...16).map { z in
            .list((-16...16).map { x in .double(1.5 + Double(x) * 0.0625 + Double(z) * 0.03125) })
        }
        let record = LoomRecord(["height": .record(LoomRecord(["case": .string("grid"), "_0": .list(rows)]))])
        let terrain = TerrainInstance(TerrainAsset(.record(record), record, trust: .app))
        terrain.grid.useHeights(terrain.grid.makeHeights())
        let terrainNode = Node3D(Element(node: 0, kind: .rect, scope: .empty))
        terrainNode.kind = .terrain
        terrainNode.terrain = terrain
        scene.terrains = [terrainNode]
        let boxes: [(F3, F3)] = [
            (F3(-6, -0.5, -12), F3(-2, 2.5, 6)),
            (F3(-3, 0.5, -3), F3(1.5, 3.75, 4)),
            (F3(2, -3, 0), F3(12, 1.125, 6)),
            (F3(-30, -1, 10), F3(-15, 1.75, 24)),
            (F3(-1, 6, 0), F3(10, 9, 11)),
            (F3(-1, 0, 1), F3(3, 30, 4)),
            (F3(28, -1, 10), F3(30, 5, 14)),
        ]
        scene.nodes = boxes.map { particleObstacle($0.0, $0.1) }
    }
    let heights = ParticleHeights3D()
    let update: [(Double, SIMD2<Float>, Float)] = [
        (0, particleGridCenter, 18),
        (0.125, particleGridCenter, 18),
        (0.25, particleGridCenter, 18),
        (0.2501, particleGridCenter, 18),
        (0.255, SIMD2(1.875, -0.625), 18),
        (0.255, SIMD2(2, -0.625), 18),
        (0.125, SIMD2(2, -0.625), 18),
        (0.125, SIMD2(2, -0.625), 19),
        (0.125, particleGridCenter, 18),
    ]
    for (index, (time, center, extent)) in update.enumerated() {
        scene.time = time
        let updated = heights.update(scene: scene, center: center, extent: extent)
        try writer.word("\(name).update-\(index)", updated ? 1 : 0)
    }
    try writer.floats("\(name).origin", [heights.origin.x, heights.origin.y])
    try writer.floats("\(name).cell", [heights.cell])
    try writer.floats("\(name).samples", heights.heights)
    let samples: [(Float, Float)] = [(-100, 100), (-4, -10), (-2, 0), (5, 3), (-1, -20), (-24, 20)]
    try writer.floats("\(name).sampled", samples.map { heights.height($0.0, $0.1) })
    return heights
}

private struct ParticleProbe {
    let particle: ParticleFlightProbe.Particle
    let positionAtAge: F3
    let velocityAtAge: F3
}

private func particleCase(_ writer: inout CompareWriter, _ name: String, _ specs: [ParticlesSpec3D],
                          _ heights: ParticleHeights3D?, _ time: Double, _ budget: Int) throws {
    var states: [ParticleProbe] = []
    var cards: [ParticleCard3D] = []
    var lit: [UInt32] = []
    var remaining = budget
    #if LOOM_TERRAIN_BRIDGE
    let step = ParticleFlight3D()
    step.begin(time: time, eye: F3(0, 9, 18), right: F3(1, 0, 0), up: F3(0, 1, 0))
    #endif
    for spec in specs {
        let count = min(spec.count, remaining)
        remaining -= count
        let system = ParticlesGPU(spec, count: count, centre: particleCentre, windVelocity: particleWind, heights: spec.collide ? heights : nil)
        #if LOOM_TERRAIN_BRIDGE
        step.append(system)
        #endif
        let flight = ParticleFlightProbe(system, heights: heights, time: time, eye: F3(0, 9, 18), right: F3(1, 0, 0), up: F3(0, 1, 0))
        for index in 0..<flight.count {
            var particle = flight.particle(index)
            particle.landing = flight.landing(particle)
            states.append(ParticleProbe(particle: particle, positionAtAge: flight.position(particle, at: particle.age),
                                        velocityAtAge: flight.velocity(particle, at: particle.age)))
            #if !LOOM_TERRAIN_BRIDGE
            flight.forEachCard(index) { card in
                cards.append(card)
                lit.append(spec.lit ? 1 : 0)
            }
            #endif
        }
    }
    #if LOOM_TERRAIN_BRIDGE
    step.forEachCard(heights: heights) { card, isLit in
        cards.append(card)
        lit.append(isLit ? 1 : 0)
    }
    #endif
    try writer.word("\(name).count", UInt32(states.count))
    try writer.words("\(name).hash", states.lazy.map(\.particle.hash))
    try writer.floats("\(name).life", states.lazy.map(\.particle.life))
    try writer.floats("\(name).age", states.lazy.map(\.particle.age))
    try writer.floats("\(name).phase", states.lazy.map(\.particle.phase))
    try writer.floats("\(name).landing", states.lazy.map { $0.particle.landing ?? -1 })
    try particleVectors(&writer, "\(name).start", states, \.particle.start)
    try particleVectors(&writer, "\(name).velocity", states, \.particle.velocity)
    try particleVectors(&writer, "\(name).position-at-age", states, \.positionAtAge)
    try particleVectors(&writer, "\(name).velocity-at-age", states, \.velocityAtAge)
    try writer.word("\(name).cards.count", UInt32(cards.count))
    try particleVectors(&writer, "\(name).cards.centre", cards, \.centre)
    try particleVectors(&writer, "\(name).cards.across", cards, \.across)
    try particleVectors(&writer, "\(name).cards.along", cards, \.along)
    try particleVectors(&writer, "\(name).cards.color", cards, \.color)
    try writer.words("\(name).cards.code", cards.lazy.map { UInt32($0.code) })
    try writer.words("\(name).cards.narrow", cards.lazy.map { $0.isNarrow ? 1 : 0 })
    try writer.words("\(name).cards.lit", lit)
}

private func particleVectors<T>(_ writer: inout CompareWriter, _ name: String, _ values: [T], _ vector: KeyPath<T, F3>) throws {
    for (axis, coordinate) in ["x", "y", "z"].enumerated() {
        try writer.floats("\(name).\(coordinate)", values.lazy.map { $0[keyPath: vector][axis] })
    }
}

private func particleFalling() -> ParticlesSpec3D {
    var spec = ParticlesSpec3D(nil)
    spec.count = 61
    spec.seed = 0x5326a80d
    spec.area = F3(24, 4, 24)
    spec.velocityLow = F3(-1, -8, -0.75)
    spec.velocityHigh = F3(1, -4, 0.75)
    spec.gravity = F3(0, -9.81, 0)
    spec.wind = 0.6
    spec.drag = 0.35
    spec.wander = 0.2
    spec.life = SIMD2(1.75, 2.5)
    spec.cycle = SIMD2(2.5, 3.25)
    spec.size = SIMD2(0.08, 0.03)
    spec.stretch = 0.12
    spec.colorStart = 0xfff0d7b0
    spec.colorEnd = 0xffae8050
    spec.glyphs = Array("|!i".utf8)
    spec.spin = SIMD2(-0.2, 0.2)
    spec.farFade = 0.7
    spec.collide = true
    spec.bounce = 0.25
    spec.splashGlyphs = Array(".,'".utf8)
    spec.splashCount = 3
    spec.splashSize = 0.09
    spec.splashLife = 0.35
    return spec
}

private func particleWrapped() -> ParticlesSpec3D {
    var spec = ParticlesSpec3D(nil)
    spec.count = 37
    spec.seed = 0xfffffffe
    spec.followCamera = true
    spec.area = F3(5, 2, 9)
    spec.velocityLow = F3(-20, -20, -11)
    spec.velocityHigh = F3(15, -11, 3)
    spec.gravity = F3(4, -13, 2)
    spec.drag = 0.001
    spec.life = SIMD2(0.02, 0.75)
    spec.cycle = SIMD2(0.5, 1.5)
    spec.size = SIMD2(0.2, 0)
    spec.colorStart = 0x0052e5f9
    spec.colorEnd = 0xffe60e15
    spec.glyphs = Array("abcdefghijklmnopqrs".utf8)
    spec.spin = SIMD2(-5, 4)
    spec.farFade = 1
    spec.collide = true
    spec.splashGlyphs = Array("xyz".utf8)
    spec.splashCount = 1
    spec.lit = false
    return spec
}

private func particleStill() -> ParticlesSpec3D {
    var spec = ParticlesSpec3D(nil)
    spec.count = 9
    spec.seed = 0
    spec.area = F3(repeating: 0.1)
    spec.glyphs = []
    spec.cycle = .zero
    spec.stretch = 1
    return spec
}

private func particleRandom(_ rng: inout CompareRNG) -> ParticlesSpec3D {
    var spec = ParticlesSpec3D(nil)
    spec.seed = rng.nextUInt32()
    spec.count = 11 + Int(rng.nextUInt32() % 41)
    let flags = rng.nextUInt32()
    spec.area = F3(0.1 + rng.unitFloat() * 14, 0.1 + rng.unitFloat() * 14, 0.1 + rng.unitFloat() * 14)
    let vx = rng.unitFloat() * 6
    let vy = rng.unitFloat() * 4
    let vz = rng.unitFloat() * 4
    spec.drag = rng.unitFloat() * 1.75
    spec.wander = rng.unitFloat()
    spec.wind = rng.unitFloat()
    let life = 0.5 + rng.unitFloat() * 1.5
    spec.stretch = rng.unitFloat()
    spec.bounce = rng.unitFloat()
    spec.farFade = rng.unitFloat()
    spec.colorStart = rng.nextUInt32()
    spec.colorEnd = rng.nextUInt32()
    spec.followCamera = flags & 1 != 0
    spec.lit = flags & 2 != 0
    spec.collide = flags & 4 != 0
    spec.splashCount = Int(flags >> 3 & 3)
    spec.velocityLow = F3(-vx, -8 - vy, -vz)
    spec.velocityHigh = F3(vx, -8 + vy, vz)
    spec.gravity = F3(-3.5, -9, 1.5)
    spec.life = SIMD2(life, life + 0.7)
    spec.cycle = SIMD2(life + 0.1, life + 1.4)
    spec.spin = SIMD2(-0.75, 0.6)
    spec.splashGlyphs = Array(".+".utf8)
    return spec
}
