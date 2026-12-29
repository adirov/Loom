@testable import Loom3D
import Foundation
import LoomModelPayload
import LoomSIMD

struct RasterPolish3D {
    var metalness: F4
    var gloss: F4
    var shininess: F4
    var highlightEdge: F4

    @inline(__always)
    init(_ surface: RasterSurface3D) {
        metalness = F4(repeating: surface.metalness)
        gloss = F4(repeating: surface.gloss)
        shininess = F4(repeating: surface.shininess)
        highlightEdge = F4(repeating: surface.highlightEdge)
    }

    init(_ surface: RasterSurface3D, roughness: F4, metalness: F4) {
        self.init(surface)
        self.metalness = metalness * surface.metalness
        gloss = 1 - roughness * (1 - surface.gloss)
        for i in 0..<4 {
            shininess[i] = exp2(10 * gloss[i] + 1)
            highlightEdge[i] = exp2(RasterSurface3D.faintestHighlight / shininess[i])
        }
    }
}

struct RasterRelief3D {
    private var alongU: F3
    private var alongV: F3

    init(_ a: RasterVertex3D, _ b: RasterVertex3D, _ c: RasterVertex3D, isUpsideDown: Bool = false) {
        let p1 = b.world - a.world, p2 = c.world - a.world, t1 = b.uv - a.uv, t2 = c.uv - a.uv
        alongU = p1 * t2.x - p2 * t1.x
        alongV = p2 * t1.y - p1 * t2.y
        if isUpsideDown { alongV = -alongV }
        let out = simd_cross(p1, p2)
        if simd_dot(out, a.normal + b.normal + c.normal) < 0 { (alongU, alongV) = (-alongU, -alongV) }
    }

    func normal(_ plain: RasterQuad3D, _ texel: RasterQuad3D, scale: Float) -> RasterQuad3D {
        let up = plain.unit, right = up.cross(RasterQuad3D(F4(alongU, 0))), above = up.cross(RasterQuad3D(F4(alongV, 0)))
        let longest = pointwiseMax(right.dot(right), above.dot(above)).squareRoot()
        let usable = longest .> 0
        let share = F4.zero.replacing(with: scale / longest, where: usable)
        let across: F4 = (texel.x * 2 - 1) * share, along: F4 = (texel.y * 2 - 1) * share
        let outwards: F4 = F4(repeating: 1).replacing(with: texel.z * 2 - 1, where: usable)
        let tilted: RasterQuad3D = right * across + above * along
        return tilted + up * outwards
    }
}

struct RasterLight3D {
    static let skyShare: Float = 0.8
    static let slopeShare: Float = 0.2
    static let occludedSunShare: Float = 0.75
    static let plasticReflectance: Float = 0.04
    static let rimShare: Float = 0.5
    static let ambientReflection: Float = 0.5

    var eye = F4.zero
    var towardsSun = F4(0, 1, 0, 0)
    var sun = F4.zero
    var ambient = F4.zero
    var points: [(position: F4, range: Float, color: F4)] = []
    var shadow: RasterShadow3D?
    var contacts = ContactShadows3D()
    var shadows = SceneShadows3D()
    var mist: Float = 0
    var fogs: Bool { fogDepth > 0 || mist > 0 }
    var fogStart: Float = 0
    var fogDepth: Float = 0
    var fogColor = F4.zero

    @inline(__always)
    static func dot(_ a: F4, _ b: F4) -> Float { RasterMath3D.dot(a, b) }

    static func unit(_ v: F4) -> F4 { RasterMath3D.unit(v) }

    func glyphLevel(_ world: F4, _ normal: F4) -> Float {
        let n = Self.unit(normal), facing = max(0, Self.dot(n, towardsSun))
        var visibility: Float = 1
        if let shadow, facing > 0 { visibility = shadow.visibility(F3(world.x, world.y, world.z), F3(n.x, n.y, n.z)) }
        let weights = F4(0.3, 0.5, 0.2, 0)
        return 8 * facing * visibility * min(Self.dot(sun, weights), 2) + 2 * Self.dot(ambient, weights)
    }

    func isUniform(_ surface: RasterSurface3D) -> Bool {
        guard surface.texture < 0, surface.normalMap < 0, surface.finishMap < 0, surface.finish < 0, surface.shader < 0 else { return false }
        if surface.kind == RasterSurface3D.unlit { return true }
        return surface.kind == 1 && points.isEmpty && contacts.count == 0 && (shadow == nil || !surface.receives)
    }

    @inline(__always)
    func color(_ surface: RasterSurface3D, base: F4, occlusion: Float, world: F4, normal: F4) -> F4 {
        guard surface.kind != RasterSurface3D.unlit else { return base }
        return lit(surface, RasterPolish3D(surface), base: RasterQuad3D(base), occlusion: F4(repeating: occlusion), world: RasterQuad3D(world),
                   normal: RasterQuad3D(Self.unit(normal)), seen: SIMD4(0, 1, 2, 3) .< Int32(1)).first
    }

    @inline(__always)
    func distanceFogged(_ color: F4, at world: F4) -> F4 {
        fogDepth > 0 ? distanceFogged(RasterQuad3D(color), at: RasterQuad3D(world)).first : color
    }

    @inline(__always)
    func fogged(_ color: F4, at world: F4) -> F4 {
        fogs ? fogged(RasterQuad3D(color), at: RasterQuad3D(world)).first : color
    }

    @inline(__always)
    func color(_ surface: RasterSurface3D, base: RasterQuad3D, occlusion: F4, world: RasterQuad3D, normal: RasterQuad3D,
               seen: SIMDMask<SIMD4<Int32>>) -> RasterQuad3D {
        color(surface, RasterPolish3D(surface), base: base, occlusion: occlusion, world: world, normal: normal, seen: seen)
    }

    @inline(__always)
    func color(_ surface: RasterSurface3D, _ finish: RasterPolish3D, base: RasterQuad3D, occlusion: F4, world: RasterQuad3D, normal: RasterQuad3D,
               seen: SIMDMask<SIMD4<Int32>>) -> RasterQuad3D {
        surface.kind == RasterSurface3D.unlit ? base : lit(surface, finish, base: base, occlusion: occlusion, world: world, normal: normal.unit, seen: seen)
    }

    @inline(__always)
    func fogged(_ color: RasterQuad3D, at world: RasterQuad3D) -> RasterQuad3D {
        var result = distanceFogged(color, at: world)
        if mist > 0 {
            var amount = F4.zero
            for i in 0..<4 { amount[i] = mist * 0.4 * exp(-max(world.y[i], 0) * 1.2) }
            result = result + (RasterQuad3D(fogColor) - result) * amount
        }
        return result
    }

    @inline(__always)
    func distanceFogged(_ color: RasterQuad3D, at world: RasterQuad3D) -> RasterQuad3D {
        guard fogDepth > 0 else { return color }
        let offset = RasterQuad3D(eye) - world
        let share = Self.share((offset.dot(offset).squareRoot() - fogStart) / fogDepth)
        return color + (RasterQuad3D(fogColor) - color) * share
    }

    @inline(__always)
    private static func positive(_ v: F4) -> F4 { v.replacing(with: 0, where: v .<= 0) }

    @inline(__always)
    static func share(_ v: F4) -> F4 { RasterMath3D.share(v) }

    @inline(__always)
    private func lit(_ surface: RasterSurface3D, _ finish: RasterPolish3D, base: RasterQuad3D, occlusion: F4, world: RasterQuad3D, normal: RasterQuad3D,
                     seen: SIMDMask<SIMD4<Int32>>) -> RasterQuad3D {
        let towardsSun = RasterQuad3D(towardsSun), sun = RasterQuad3D(sun), ambient = RasterQuad3D(ambient)
        let facing = Self.positive(normal.dot(towardsSun))
        var visibility = F4(repeating: 1), ambientKeep = visibility, sunKeep = visibility
        if let shadow, surface.receives {
            for i in 0..<4 where seen[i] && facing[i] > 0 { visibility[i] = shadow.visibility(world[i], normal[i]) }
            let steep = facing * 5
            let t = F4(repeating: 1).replacing(with: steep, where: steep .< 1)
            ambientKeep = shadows.ambient + (1 - shadows.ambient) * visibility * t * t * (3 - 2 * t)
            sunKeep = 1 - shadows.strength * (1 - visibility)
        }
        var contact = F4(repeating: 1)
        if contacts.count > 0 {
            for i in 0..<4 where seen[i] { contact[i] = contacts.ambient(at: F4(world[i], 0), normal: F4(normal[i], 0)) }
        }
        var light = ambient * ((Self.skyShare + Self.slopeShare * normal.y) * occlusion * ambientKeep * contact)
        light = light + sun * (facing * (Self.occludedSunShare + (1 - Self.occludedSunShare) * occlusion) * sunKeep)
        for point in points {
            let offset = RasterQuad3D(point.position) - world
            let distance = offset.dot(offset).squareRoot()
            let fade = Self.share(1 - distance / point.range)
            let reach = distance.replacing(with: 1e-4, where: distance .<= 1e-4)
            var diffuse = Self.positive(normal.dot(offset) / reach) * fade * fade
            if contacts.count > 0, surface.receives {
                let direction = offset / reach
                for i in 0..<4 where seen[i] && diffuse[i] > 0 {
                    diffuse[i] *= contacts.visibility(at: F4(world[i], 0), direction: F4(direction[i], 0), distance: distance[i]) * contact[i]
                }
            }
            light = light + RasterQuad3D(point.color) * diffuse
        }
        guard surface.kind == 2 else { return base * light }
        let towardsEye = (RasterQuad3D(eye) - world).unit
        let mirrored = normal.dot((towardsEye + towardsSun).unit)
        var highlight = F4.zero
        for i in 0..<4 where seen[i] && facing[i] > 0 && mirrored[i] > finish.highlightEdge[i] {
            highlight[i] = pow(mirrored[i], finish.shininess[i]) * (finish.shininess[i] + 8) / 25 * facing[i]
        }
        let plastic = RasterQuad3D(F4(repeating: Self.plasticReflectance))
        let mirror = plastic + (base - plastic) * finish.metalness
        let graze = 1 - Self.positive(normal.dot(towardsEye))
        let squared = graze * graze
        let reflected = mirror + (RasterQuad3D(F4(repeating: 1)) - mirror) * (squared * squared * graze * finish.gloss * Self.rimShare)
        return base * light * (1 - finish.metalness) + reflected * (sun * (highlight * visibility) + ambient * (Self.ambientReflection * occlusion))
    }
}

final class RasterTexture3D {
    let isOpaque: Bool
    let hasOpaque: Bool
    let width: Int
    let height: Int
    let texels: [SIMD4<UInt8>]

    init?(_ texture: ModelTexture3D) {
        width = texture.width
        height = texture.height
        guard width > 0, height > 0, width <= Int.max / 4 / height, texture.pixels.count == width * height * 4 else { return nil }
        let bytes = [UInt8](texture.pixels)
        texels = (0..<width * height).map { SIMD4(bytes[$0 * 4], bytes[$0 * 4 + 1], bytes[$0 * 4 + 2], bytes[$0 * 4 + 3]) }
        var least = UInt8.max, most = UInt8.min
        for at in stride(from: 3, to: bytes.count, by: 4) { (least, most) = (min(least, bytes[at]), max(most, bytes[at])) }
        (isOpaque, hasOpaque) = (least == .max, most == .max)
    }

    init(sharing other: RasterTexture3D) {
        (width, height, texels) = (other.width, other.height, other.texels)
        (isOpaque, hasOpaque) = (other.isOpaque, other.hasOpaque)
    }

    static func of(_ texture: ModelTexture3D) -> RasterTexture3D? {
        if let known = texture.gpuStorage as? RasterTexture3D { return known }
        let made = RasterTexture3D(texture)
        texture.gpuStorage = made
        return made
    }

    private func texel(_ x: Int, _ y: Int) -> F4 {
        let texel = texels[y * width + x]
        return F4(Float(texel.x), Float(texel.y), Float(texel.z), Float(texel.w))
    }

    func color(_ uv: SIMD2<Float>, _ wrap: ModelPreviewPayload.Wrap) -> F4 {
        let texel = sample(uv, wrap)
        guard texel.w > 0 else { return .zero }
        return F4(texel.x / texel.w, texel.y / texel.w, texel.z / texel.w, texel.w)
    }

    func sample(_ uv: SIMD2<Float>, _ wrap: ModelPreviewPayload.Wrap) -> F4 {
        guard wrap != .init() else { return sample(uv) }
        guard uv.x.isFinite, uv.y.isFinite else { return F4(repeating: 1) }
        let x = Self.place(uv.x, width, wrap.u), y = Self.place(uv.y, height, wrap.v)
        let upper = texel(x.first, y.first) * (1 - x.share) + texel(x.second, y.first) * x.share
        let lower = texel(x.first, y.second) * (1 - x.share) + texel(x.second, y.second) * x.share
        return (upper * (1 - y.share) + lower * y.share) / 255
    }

    private static func place(_ part: Float, _ size: Int, _ mode: ModelPreviewPayload.Wrap.Mode) -> (first: Int, second: Int, share: Float) {
        var folded = part
        switch mode {
        case .repeat: folded -= part.rounded(.down)
        case .clamp: folded = min(max(part, 0), 1)
        case .mirror:
            folded -= 2 * (part / 2).rounded(.down)
            if folded > 1 { folded = 2 - folded }
        }
        let at = folded * Float(size) - 0.5, left = at.rounded(.down), first = Int(left)
        guard mode == .repeat else { return (max(first, 0), min(first + 1, size - 1), at - left) }
        let start = (first + size) % size
        return (start, (start + 1) % size, at - left)
    }

    func sample(_ u: F4, _ v: F4, _ seen: SIMDMask<SIMD4<Int32>>, _ wrap: ModelPreviewPayload.Wrap = .init()) -> RasterQuad3D {
        var texels = RasterQuad3D(F4(repeating: 1))
        for i in 0..<4 where seen[i] {
            let texel = sample(SIMD2(u[i], v[i]), wrap)
            (texels.x[i], texels.y[i], texels.z[i]) = (texel.x, texel.y, texel.z)
        }
        return texels
    }

    func sample(_ uv: SIMD2<Float>) -> F4 {
        guard uv.x.isFinite, uv.y.isFinite else { return F4(repeating: 1) }
        let x = (uv.x - uv.x.rounded(.down)) * Float(width) - 0.5, y = (uv.y - uv.y.rounded(.down)) * Float(height) - 0.5
        let left = x.rounded(.down), top = y.rounded(.down)
        let x0 = (Int(left) + width) % width, y0 = (Int(top) + height) % height
        let x1 = (x0 + 1) % width, y1 = (y0 + 1) % height
        let across = x - left, down = y - top
        let upper = texel(x0, y0) * (1 - across) + texel(x1, y0) * across
        let lower = texel(x0, y1) * (1 - across) + texel(x1, y1) * across
        return (upper * (1 - down) + lower * down) / 255
    }
}
