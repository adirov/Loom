@testable import Loom3D
import Foundation
import LoomSIMD

final class RasterGlyphs3D {
    struct Vertex {
        var point: F3
        let normal: F3
        var card: UInt32 = 0

        func mixed(_ other: Vertex, _ t: Float) -> Vertex {
            Vertex(point: point + (other.point - point) * t, normal: normal + (other.normal - normal) * t, card: card)
        }
    }

    static func slot(_ g: GlyphGPU, _ index: Int) -> Int { GlyphGPU.slot(g, index) }

    private weak var scene: Scene3DModel?
    private var version = -1
    private var table: [GlyphGPU] = []
    private(set) var sheet: RasterGlyphSheet3D?
    private var texels = [UInt32](repeating: 0, count: RasterGlyph3D.texelCount)
    private var starts = [Int32](repeating: 0, count: 3 * 256)
    private var letters: [Int32] = []
    private var vertices: [Vertex] = []
    private var water = RasterWater3D()

    var bytes: Int {
        vertices.capacity * MemoryLayout<Vertex>.stride + (texels.capacity + starts.capacity + letters.capacity) * 4 + water.bytes
    }

    init() {}

    init(sharing other: RasterGlyphs3D) {
        (table, vertices) = (other.table, other.vertices)
        sheet = other.sheet.map(RasterGlyphSheet3D.init(sharing:))
    }

    func begin(_ model: Scene3DModel, _ view: SceneView3D, mask: SceneDriver3D.GlyphProvider) {
        vertices.removeAll(keepingCapacity: true)
        water.update(model)
        sheet = nil
        defer { sheet = RasterGlyphSheet3D(texels: texels, starts: starts, letters: letters, water: water, time: model.time, view) }
        guard scene !== model || version != model.glyphTableVersion else { return }
        if scene !== model {
            texels.removeSubrange(RasterGlyph3D.texelCount...)
            starts = Array(repeating: 0, count: starts.count)
        }
        scene = model
        version = model.glyphTableVersion
        table = model.glyphTable
        let extended = model.glyphCodes.scalars
        func prepare(_ slot: Int) {
            guard starts[slot] == 0 else { return }
            let code = slot & 255, index = code - GlyphCodes3D.firstExtended
            let value = extended.indices.contains(index) ? extended[index] : UInt32(code)
            guard code > 32, code < 127 || extended.indices.contains(index), let scalar = Unicode.Scalar(value) else { return }
            guard let glyph = RasterGlyph3D(mask(String(scalar), RasterGlyph3D.width, RasterGlyph3D.height, .surface(weight: slot >> 8))) else { return }
            starts[slot] = Int32(texels.count)
            texels += glyph.texels
        }
        letters = Array(repeating: 0, count: table.count * 16)
        for (row, g) in table.enumerated() {
            for i in 0..<Int(g.countSparseInk.x) {
                let slot = Self.slot(g, i)
                prepare(slot)
                letters[row * 16 + i] = starts[slot]
            }
            if g.isWater {
                prepare(g.maskOffset + RasterWater3D.dash)
                prepare(g.maskOffset + RasterWater3D.doubleDash)
            }
        }
    }

    static func hash(_ x: UInt32, _ y: UInt32) -> UInt32 {
        var h = x &* 0x8da6b343 &+ y &* 0xd8163841
        h = (h ^ (h >> 15)) &* 0x2c1b3c6d
        h = (h ^ (h >> 12)) &* 0x297a2d39
        return h ^ (h >> 15)
    }

    @inline(__always)
    static func hash(_ x: SIMD4<Int32>, _ y: SIMD4<Int32>) -> SIMD4<UInt32> {
        if x == SIMD4(repeating: x.x), y == SIMD4(repeating: y.x) {
            return SIMD4(repeating: hash(UInt32(bitPattern: x.x), UInt32(bitPattern: y.x)))
        }
        var h: SIMD4<UInt32> = SIMD4<UInt32>(truncatingIfNeeded: x) &* 0x8da6b343
        h = h &+ SIMD4<UInt32>(truncatingIfNeeded: y) &* 0xd8163841
        h = (h ^ (h &>> 15)) &* 0x2c1b3c6d
        h = (h ^ (h &>> 12)) &* 0x297a2d39
        return h ^ (h &>> 15)
    }

    func append(_ v: Vertex) -> Int {
        vertices.append(v)
        return vertices.count - 1
    }

    func mixed(_ a: Int, _ b: Int, _ t: Float) -> Int {
        append(vertices[a].mixed(vertices[b], t))
    }

    func usesLocalSpace(_ index: Int) -> Bool { table.indices.contains(index) && !table[index].isWater }

    func cutout(_ index: Int) -> Bool { usesLocalSpace(index) && table[index].extra.x > 0 }

    func triangle(_ a: RasterVertex3D, _ b: RasterVertex3D, _ c: RasterVertex3D, _ surface: RasterSurface3D) -> RasterGlyphTriangle3D? {
        guard let sheet, table.indices.contains(surface.glyph) else { return nil }
        let g = table[surface.glyph]
        guard g.isWater || (a.glyph >= 0 && b.glyph >= 0 && c.glyph >= 0) else { return nil }
        func vertex(_ v: RasterVertex3D) -> Vertex {
            g.isWater ? Vertex(point: v.world, normal: .zero) : vertices[v.glyph]
        }
        return RasterGlyphTriangle3D(atlas: sheet, material: surface.glyph, g: g, motion: surface.motion, a: vertex(a), b: vertex(b), c: vertex(c))
    }
}

final class RasterGlyphSheet3D {
    let texels: [UInt32]
    private let starts: [Int32]
    private let letters: [Int32]
    let water: RasterWater3D
    let time: Double
    private let phases: ScenePhases3D
    let frost: Float, wetness: Float

    init(texels: [UInt32], starts: [Int32], letters: [Int32], water: RasterWater3D, time: Double, _ view: SceneView3D) {
        (self.texels, self.starts, self.letters, self.water, self.time) = (texels, starts, letters, water, time)
        (phases, frost, wetness) = (view.phases, view.frost, view.wetness)
    }

    init(sharing other: RasterGlyphSheet3D) {
        (texels, starts, letters, water, time) = (other.texels, other.starts, other.letters, other.water, other.time)
        (phases, frost, wetness) = (other.phases, other.frost, other.wetness)
    }

    func gust(_ world: F4) -> Double {
        let t = Float(time.truncatingRemainder(dividingBy: ScenePhases3D.clockWrap))
        return phases.gustTurns + Double(phases.gustWave(F3(world.x, world.y, world.z), t))
    }

    @inline(__always)
    func picked(_ material: Int, _ count: UInt32, _ hash: SIMD4<UInt32>) -> SIMD4<Int32> {
        let i: SIMD4<UInt32> = ((hash & 65535) &* count) &>> 16, row = material * 16
        return SIMD4(letters[row + Int(i.x)], letters[row + Int(i.y)], letters[row + Int(i.z)], letters[row + Int(i.w)])
    }

    func picked(_ material: Int, _ count: UInt32, _ hash: UInt32) -> Int32 { letters[material * 16 + Int(((hash & 65535) * count) >> 16)] }

    func start(_ slot: Int) -> Int32 { starts[slot] }
}

struct RasterGlyphTriangle3D {
    let atlas: RasterGlyphSheet3D
    let material: Int
    let g: GlyphGPU
    let motion: Float
    let a: RasterGlyphs3D.Vertex, b: RasterGlyphs3D.Vertex, c: RasterGlyphs3D.Vertex

    func covers(_ weights: RasterQuad3D, _ t: RasterTriangle3D, _ frame: RasterFrame3D, seen: SIMDMask<SIMD4<Int32>>) -> SIMDMask<SIMD4<Int32>> {
        let sum = weights.x + weights.y + weights.z, inside = seen .& (sum .> F4.zero)
        guard any(inside) else { return inside }
        let shares = weights / sum
        var world = RasterQuad3D(.zero), normal = world
        if g.live.z > 0 || g.extra.z > 0 {
            let a = frame.vertices[Int(t.a)], b = frame.vertices[Int(t.b)], c = frame.vertices[Int(t.c)]
            world = RasterQuad3D(a.world, b.world, c.world, shares: shares)
            normal = RasterQuad3D(a.normal, b.normal, c.normal, shares: shares)
        }
        let across = RasterQuad3D(F4(t.weightX, 0)) / sum, down = RasterQuad3D(F4(t.weightY, 0)) / sum
        return inside .& (ink(shares, across, down, world: world, normal: normal, light: frame.light, seen: inside) .>= F4(repeating: g.extra.x))
    }

    func covers(_ origin: F3, _ dx: F3, _ dy: F3, steps: F4, seen: SIMDMask<SIMD4<Int32>>) -> SIMDMask<SIMD4<Int32>> {
        let across = RasterQuad3D(F4(dx, 0)), shares = RasterQuad3D(F4(origin, 0)) + across * steps
        let nowhere = RasterQuad3D(.zero)
        return seen .& (ink(shares, across, RasterQuad3D(F4(dy, 0)), world: nowhere, normal: nowhere, light: nil, seen: seen) .>= F4(repeating: g.extra.x))
    }

    @inline(never)
    func color(_ marks: (ink: F4, grain: F4), _ light: RasterLight3D, _ surface: RasterSurface3D, base: RasterQuad3D, occlusion: F4,
               world: RasterQuad3D, normal: RasterQuad3D, turned: Bool, seen: SIMDMask<SIMD4<Int32>>) -> RasterQuad3D {
        let stroke = base * marks.grain, fill = g.cellFillGrain.z
        var albedo = stroke * (fill + (g.countSparseInk.z - fill) * marks.ink)
        if atlas.frost > 0 || atlas.wetness > 0 {
            let up = RasterLight3D.share(normal.unit.y * 1.5 - 0.3)
            albedo = albedo + (RasterQuad3D(F4(repeating: 0.92)) - albedo) * (atlas.frost * up * marks.ink)
            albedo = albedo * (1 - 0.28 * atlas.wetness * (0.4 + 0.6 * up))
        }
        let lit = light.color(surface, base: albedo, occlusion: occlusion, world: world, normal: turned ? -normal : normal, seen: seen)
        var result = light.fogged(lit, at: world)
        if atlas.wetness > 0 {
            let n = normal.unit, view = (RasterQuad3D(light.eye) - world).unit
            let reflected = n * (2 * n.dot(view)) - view, facing = reflected.dot(RasterQuad3D(light.towardsSun))
            var spec = F4.zero
            for i in 0..<4 where seen[i] { spec[i] = pow(max(0, facing[i]), 40) }
            let sheen = RasterQuad3D(light.sun) * (spec * 0.3 * atlas.wetness * pointwiseMax(F4.zero, n.y))
            let capped = sheen.lower(result * F4(repeating: 0.3)), room = RasterQuad3D(F4.zero).higher(RasterQuad3D(F4(repeating: 1)) - result)
            let sum = (room + capped).higher(RasterQuad3D(F4(repeating: 1e-3)))
            result = result + RasterQuad3D(capped.x * room.x / sum.x, capped.y * room.y / sum.y, capped.z * room.z / sum.z)
        }
        if g.extra.y > 0 {
            let glow = result.higher(light.distanceFogged(stroke * F4(repeating: g.extra.y), at: world) * marks.ink), inked = marks.ink .> 0
            result = RasterQuad3D(result.x.replacing(with: glow.x, where: inked), result.y.replacing(with: glow.y, where: inked),
                                  result.z.replacing(with: glow.z, where: inked))
        }
        return result
    }

    static func pick(_ hash: UInt32, _ slot: UInt32) -> UInt32 {
        var x = hash ^ (slot &* 0x9e3779b9)
        x = (x ^ (x >> 16)) &* 0x7feb352d
        return x ^ (x >> 15)
    }

    private func turned(_ hash: UInt32, _ world: F3, _ normal: F3, _ light: RasterLight3D) -> (slot: UInt32, share: Float)? {
        let idle = atlas.time * Double(g.live.x) + Double((hash >> 8) & 255) / 255
        var driven = Double((hash >> 12) & 255) / 255 + Double(motion * g.live.y)
        if g.live.z > 0 { driven += atlas.gust(F4(world, 0)) * Double(g.live.z) }
        if g.extra.z > 0 { driven += Double(light.glyphLevel(F4(world, 0), F4(normal, 0)) * g.extra.z) }
        guard let rests = Int64(exactly: floor(idle)), let turns = Int64(exactly: floor(driven)) else { return nil }
        let slot = UInt32(truncatingIfNeeded: rests) &+ UInt32(truncatingIfNeeded: turns) &* 7919
        let fade = min(g.live.x * 0.06, 0.5), t = Float(idle - floor(idle))
        return (slot, t < fade ? t / fade : 1)
    }

    private func liveInk(_ hash: SIMD4<UInt32>, _ uv: RasterPoint3D, _ dx: RasterPoint3D, _ dy: RasterPoint3D, _ world: RasterQuad3D, _ normal: RasterQuad3D,
                         _ light: RasterLight3D, _ count: UInt32, seen: SIMDMask<SIMD4<Int32>>) -> F4 {
        var now = hash, before = hash, share = F4(repeating: 1), steady = seen
        for i in 0..<4 where seen[i] {
            if let letter = turned(hash[i], world[i], normal[i], light) {
                (now[i], before[i], share[i]) = (Self.pick(hash[i], letter.slot), Self.pick(hash[i], letter.slot &- 1), letter.share)
            } else {
                steady[i] = false
            }
        }
        let ink = RasterGlyph3D.ink(atlas.texels, atlas.picked(material, count, now), uv, dx, dy, seen: steady), fading = steady .& (share .< F4(repeating: 1))
        guard any(fading) else { return ink }
        let old = RasterGlyph3D.ink(atlas.texels, atlas.picked(material, count, before), uv, dx, dy, seen: fading)
        return ink.replacing(with: old + (ink - old) * share, where: fading)
    }

    @inline(never)
    func sample(_ shares: RasterQuad3D, _ t: RasterTriangle3D, _ sum: F4, world: RasterQuad3D, normal: RasterQuad3D, light: RasterLight3D,
                seen: SIMDMask<SIMD4<Int32>>) -> (ink: F4, grain: F4) {
        if let i = seen.only {
            let inverse: Float = sum[i] > 0 ? 1 / sum[i] : 0
            var marks = (ink: F4.zero, grain: F4.zero)
            (marks.ink[i], marks.grain[i]) = one(shares[i], t.weightX * inverse, t.weightY * inverse, world[i], normal[i], light)
            return marks
        }
        let inverse = F4.zero.replacing(with: 1 / sum, where: sum .> 0)
        return four(shares, RasterQuad3D(F4(t.weightX, 0)) * inverse, RasterQuad3D(F4(t.weightY, 0)) * inverse, world, normal, light, seen: seen)
    }

    private func ink(_ shares: RasterQuad3D, _ dx: RasterQuad3D, _ dy: RasterQuad3D, world: RasterQuad3D, normal: RasterQuad3D, light: RasterLight3D?,
                     seen: SIMDMask<SIMD4<Int32>>) -> F4 {
        guard let i = seen.only else { return four(shares, dx, dy, world, normal, light, seen: seen).ink }
        var ink = F4.zero
        ink[i] = one(shares[i], dx[i], dy[i], world[i], normal[i], light).ink
        return ink
    }

    @inline(never)
    private func one(_ share: F3, _ dx: F3, _ dy: F3, _ world: F3, _ normal: F3, _ light: RasterLight3D?) -> (ink: Float, grain: Float) {
        let point = a.point * share.x + b.point * share.y + c.point * share.z
        let n = a.normal * share.x + b.normal * share.y + c.normal * share.z
        let cell = SIMD2(g.cellFillGrain.x, g.cellFillGrain.y)
        func plane(_ v: F3) -> SIMD2<Float> {
            if a.card != 0 { return SIMD2(v.x, v.y) }
            if abs(n.y) >= abs(n.x), abs(n.y) >= abs(n.z) { return SIMD2(v.x, n.y >= 0 ? v.z : -v.z) / cell }
            if abs(n.x) >= abs(n.z) { return SIMD2(n.x >= 0 ? -v.z : v.z, -v.y) / cell }
            return SIMD2(n.z >= 0 ? v.x : -v.x, -v.y) / cell
        }
        func gradient(_ d: F3) -> SIMD2<Float> {
            plane(a.point * d.x + b.point * d.y + c.point * d.z - point * d.sum())
        }
        var uv = plane(point), hash = a.card
        if hash == 0 {
            let corner = uv.rounded(.down)
            guard let x = Int32(exactly: corner.x), let y = Int32(exactly: corner.y) else { return (0, 1) }
            hash = RasterGlyphs3D.hash(UInt32(bitPattern: x), UInt32(bitPattern: y))
            uv -= corner
        }
        let grain = 1 + (Float(hash >> 24) / 255 - 0.5) * g.cellFillGrain.w
        if a.card == 0, Float((hash >> 16) & 255) / 255 < g.countSparseInk.y { return (0, grain) }
        let x = gradient(dx), y = gradient(dy), count = UInt32(g.countSparseInk.x)
        func ink(_ hash: UInt32) -> Float { RasterGlyph3D.ink(atlas.texels, atlas.picked(material, count, hash), uv, x, y) }
        guard g.live.w > 0, a.card == 0, let light else { return (ink(hash), grain) }
        guard let letter = turned(hash, world, normal, light) else { return (0, grain) }
        let now = ink(Self.pick(hash, letter.slot))
        guard letter.share < 1 else { return (now, grain) }
        let old = ink(Self.pick(hash, letter.slot &- 1))
        return (old + (now - old) * letter.share, grain)
    }

    @inline(never)
    private func four(_ shares: RasterQuad3D, _ dx: RasterQuad3D, _ dy: RasterQuad3D, _ world: RasterQuad3D, _ normal: RasterQuad3D, _ light: RasterLight3D?,
                      seen: SIMDMask<SIMD4<Int32>>) -> (ink: F4, grain: F4) {
        let point = RasterQuad3D(a.point, b.point, c.point, shares: shares), n = RasterQuad3D(a.normal, b.normal, c.normal, shares: shares)
        let isCard = a.card != 0, size = n.magnitude
        let isFlat: SIMDMask<SIMD4<Int32>> = (size.y .>= size.x) .& (size.y .>= size.z), isSide: SIMDMask<SIMD4<Int32>> = .!isFlat .& (size.x .>= size.z)
        let isFront: SIMDMask<SIMD4<Int32>> = .!(isFlat .| isSide), isPast: SIMDMask<SIMD4<Int32>> = .!(n.z .>= F4.zero)
        let turnsX: SIMDMask<SIMD4<Int32>> = (isSide .& (n.x .>= F4.zero)) .| (isFront .& isPast), keepsY = isFlat .& (n.y .>= F4.zero)
        @inline(__always)
        func plane(_ v: RasterQuad3D) -> RasterPoint3D {
            if isCard { return RasterPoint3D(v.x, v.y) }
            let x = v.x.replacing(with: v.z, where: isSide), y = v.y.replacing(with: v.z, where: isFlat)
            return RasterPoint3D(x.replacing(with: -x, where: turnsX) / g.cellFillGrain.x, (-y).replacing(with: y, where: keepsY) / g.cellFillGrain.y)
        }
        @inline(__always)
        func gradient(_ d: RasterQuad3D) -> RasterPoint3D {
            plane(RasterQuad3D(a.point, b.point, c.point, shares: d) - point * (d.x + d.y + d.z))
        }
        var uv = plane(point), hash = SIMD4(repeating: a.card), seen = seen, shown = seen
        if !isCard {
            let corner: RasterPoint3D
            let reach = F4(repeating: 4_000_000), isNearX = (uv.x .> -reach) .& (uv.x .< reach), isNearY = (uv.y .> -reach) .& (uv.y .< reach)
            if all(isNearX .& isNearY) {
                corner = RasterPoint3D(uv.x.wholeBelow, uv.y.wholeBelow)
                hash = RasterGlyphs3D.hash(corner.x.smallInteger, corner.y.smallInteger)
            } else {
                var far = RasterPoint3D(.zero, .zero)
                for i in 0..<4 {
                    let at = uv[i].rounded(.down)
                    guard let x = Int32(exactly: at.x), let y = Int32(exactly: at.y) else {
                        seen[i] = false
                        continue
                    }
                    (far.x[i], far.y[i]) = (at.x, at.y)
                    hash[i] = RasterGlyphs3D.hash(UInt32(bitPattern: x), UInt32(bitPattern: y))
                }
                corner = far
            }
            uv = RasterPoint3D(uv.x - corner.x, uv.y - corner.y)
            let chance: F4 = F4(small: (hash &>> 16) & 255) / 255
            shown = seen .& .!(chance .< F4(repeating: g.countSparseInk.y))
        }
        let shade: F4 = F4(small: hash &>> 24) / 255 - 0.5
        let grain = F4(repeating: 1).replacing(with: 1 + shade * g.cellFillGrain.w, where: seen)
        guard any(shown) else { return (.zero, grain) }
        let x = gradient(dx), y = gradient(dy), count = UInt32(g.countSparseInk.x)
        if g.live.w > 0, !isCard, let light { return (liveInk(hash, uv, x, y, world, normal, light, count, seen: shown), grain) }
        return (RasterGlyph3D.ink(atlas.texels, atlas.picked(material, count, hash), uv, x, y, seen: shown), grain)
    }
}
