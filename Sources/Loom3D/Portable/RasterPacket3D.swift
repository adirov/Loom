import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomSIMD

extension GlyphGPU {
    var isWater: Bool { countSparseInk.w >= 4 }
    var maskOffset: Int { 256 * (Int(countSparseInk.w) & 3) }

    static func slot(_ g: GlyphGPU, _ index: Int) -> Int {
        let code = (g.codes[index >> 2] >> ((index & 3) * 8)) & 255
        return Int(code) + g.maskOffset
    }
}

final class RasterPacket3D {
    private static let maxWords = 64 << 20
    private static let detailWords = 4 << 20
    private var idWords = 0
    private var overflow = false
    var words: [UInt32] = []
    var assets: [LoomBridgeObject] = []
    var sets: AsciiNodeSets?
    var instances = 0
    var custom: [(Node3D, MeshData, SceneMaterialShader, Int, Int)] = []
    var budget = 0
    var glyphs = false
    var particles: SceneParticles3D?
    private var first = 0
    private var linear = false
    private weak var model: Scene3DModel?
    private var glyphVersion = -1
    private var letters: [Int: LoomBridgeObject] = [:]
    private var masks: [Int: LoomBridgeObject] = [:]
    private var absent = Set<Int>()

    var bytes: Int {
        words.capacity * 4 + assets.capacity * 8 + (letters.count + masks.count) * 3411 * 4 + (particles?.bytes ?? 0)
    }

    func resetMasks() {
        letters.removeAll()
        masks.removeAll()
        absent.removeAll()
    }

    func word(_ value: UInt32) {
        guard words.count < Self.maxWords else { overflow = true; return }
        words.append(value)
    }

    func fits(_ joints: Int = 0) -> Bool {
        instances < 20_000 && joints <= 256 && words.count + 64 + joints * 16 <= Self.maxWords - Self.detailWords - idWords
    }
    func count(_ n: Int) { word(UInt32(clamping: n)) }
    func float(_ x: Float) { word(x.bitPattern) }
    func long(_ x: UInt64) { word(UInt32(truncatingIfNeeded: x)); word(UInt32(x >> 32)) }
    func vector(_ v: SIMD2<Float>) { float(v.x); float(v.y) }
    func vector(_ v: F3) { float(v.x); float(v.y); float(v.z) }
    func vector(_ v: F4) { float(v.x); float(v.y); float(v.z); float(v.w) }
    func matrix(_ m: M4) {
        let (a, b, c, d) = m.columns
        vector(a); vector(b); vector(c); vector(d)
    }
    func handle(_ asset: LoomBridgeObject?) {
        if let asset { assets.append(asset) }
        long(asset?.id ?? 0)
    }
    func bytes(_ a: UInt8, _ b: UInt8 = 0, _ c: UInt8 = 0, _ d: UInt8 = 0) {
        word(UInt32(a) | UInt32(b) << 8 | UInt32(c) << 16 | UInt32(d) << 24)
    }

    func begin(_ v: SceneView3D, width: Int, height: Int, scene: Scene3DModel? = nil) {
        words.removeAll(keepingCapacity: linear == v.linear)
        linear = v.linear
        assets.removeAll(keepingCapacity: true)
        sets = v.ascii ? AsciiNodeSets() : nil
        instances = 0
        overflow = false
        idWords = 0
        custom.removeAll(keepingCapacity: true)
        budget = min(4_000_000, max(0, v.triangles))
        if model !== scene { resetMasks(); model = scene; particles = nil }
        if let scene, glyphVersion != scene.glyphTableVersion {
            letters.removeAll(keepingCapacity: true)
            glyphVersion = scene.glyphTableVersion
        }
        count(width); count(height); count(0)
        var flags: UInt32 = v.ascii ? 1 : 0
        if v.linear { flags |= 2 }
        if v.phases.cloudsMoving { flags |= 4 }
        if v.fog != nil { flags |= 8 }
        if v.atmosphere.casts { flags |= 16 }
        if v.shadow != nil { flags |= 32 }
        word(flags); word(v.background); count(budget); float(v.vignette)
        matrix(v.viewProj); vector(v.eye); vector(v.right); vector(v.up)
        let light = v.lighting
        if v.linear, let scene {
            let l = SceneLights3D(scene.authoredNodes)
            vector(l.sun); vector(l.ambient); vector(-l.direction); count(l.points.count)
            for p in l.points { vector(p.place); vector(p.color) }
        } else {
            vector(light.color); vector(light.ambient); vector(-light.direction); count(light.points)
            let p = light.pointPos, c = light.pointColor
            func point(_ place: F4, _ color: F4) { vector(place); vector(F3(color.x, color.y, color.z)) }
            if light.points > 0 { point(p.0, c.0) }
            if light.points > 1 { point(p.1, c.1) }
            if light.points > 2 { point(p.2, c.2) }
            if light.points > 3 { point(p.3, c.3) }
        }
        count(light.contacts.count)
        if light.contacts.count > 0 {
            let values = light.contacts.packed
            for i in 0..<light.contacts.count { for k in 0..<7 { float(values[8 * i + k]) } }
        }
        vector(v.fogColor); float(v.atmosphere.mist)
        if let fog = v.fog { float(fog.near); float(fog.far) }
        if v.atmosphere.casts { vector(v.atmosphere.clouds); vector(SIMD2<Float>(v.phases.clouds)) }
        if let shadow = v.shadow {
            float(v.shadows.strength); float(v.shadows.ambient); matrix(shadow.matrix); float(shadow.texel); float(shadow.bias)
        }
        first = words.count
        count(0)
    }

    func instance(_ mesh: LoomBridgeObject, _ transform: M4, _ color: UInt32, _ surface: RasterSurface3D,
                  bones: [M4]? = nil, maps: Bool = false, finish: Bool = false) -> Int {
        instances += 1
        handle(mesh); matrix(transform); word(color)
        var flags: UInt8 = surface.culls ? 1 : 0
        if surface.flipsBack { flags |= 2 }
        if surface.casts { flags |= 4 }
        if surface.receives { flags |= 8 }
        if bones != nil { flags |= 16 }
        if maps { flags |= 32 }
        if finish { flags |= 64 }
        bytes(surface.kind, surface.roughnessByte, surface.metalnessByte, flags)
        let slot = words.count
        bytes(surface.asciiStyle, surface.asciiSet, UInt8(clamping: surface.glyph + 1))
        if surface.glyph >= 0 { float(surface.motion) }
        if let bones { count(bones.count); for bone in bones { matrix(bone) } }
        return slot
    }

    func bind(_ n: Node3D, _ surface: inout RasterSurface3D, material: Int = -1) {
        surface.casts = n.castShadow
        surface.receives = n.receiveShadow
        surface.asciiStyle = n.asciiStyle & 7
        guard sets == nil, surface.kind == RasterSurface3D.glyphs else { return }
        let slot = n.glyphMaterialSlots.indices.contains(material) ? n.glyphMaterialSlots[material] : n.glyphIndex
        guard glyphs, slot >= 0 else { surface.kind = 1; return }
        surface.glyph = slot
        surface.motion = min(255, max(0, (n.livePhase * 8).rounded(.down))) / 8
    }

    func add(_ scene: Scene3DModel, _ view: SceneView3D, panels: [PanelQuad3D], sprites: [String: SceneSprite3D],
             provider: SceneDriver3D.GlyphProvider?, materials: RasterMaterials3D) throws {
        let planes = M3D.frustumPlanes(view.viewProj)
        var fringe: [Node3D] = [], fields: [(Node3D, GlyphGrass3D)] = [], models: [(Node3D, [Int])] = []
        var blades = GlyphGrass3D.cardBudget(scene.trust)
        glyphs = !view.ascii && !view.linear && provider != nil && !scene.glyphTable.isEmpty
        for panel in panels { _ = sets?.index(panel.node) }
        func submit(_ n: Node3D) throws {
            guard fits() else { return }
            if !view.ascii && !view.linear && n.material == RasterSurface3D.glyphs && !glyphs { return }
            if n.kind == .model {
                let slots = try addModel(n, view, sprites, scene.time)
                if view.ascii && !slots.isEmpty { models.append((n, slots)) }
            } else if n.kind == .mesh || n.kind == .voxels, let mesh = n.deformedMesh ?? n.mesh, mesh.triangles <= budget,
                      !view.linear || mesh.geometry == .ordinary, let made = try mesh.rasterMesh() {
                var surface = RasterSurface3D(material: n.material, roughness: n.roughness, metalness: n.metalness, ascii: view.ascii)
                bind(n, &surface)
                surface.asciiSet = sets?.index(n) ?? 0
                let look = view.linear ? n.gloss ?? .plain(n) : nil
                if let look {
                    guard available(look, sprites) else { return }
                    surface.kind = look.lit || !look.texture.isEmpty || !look.emissive.isEmpty ? 2 : 0
                }
                if !view.ascii, !view.linear, n.material == SceneMaterialShader.kind, let shader = n.materialShader,
                   let data = mesh.rasterData, let index = materials.slot(shader.name, in: scene) {
                    let space = min(8_000_000, idWords + 6 * mesh.triangles)
                    guard words.count + 64 <= Self.maxWords - Self.detailWords - space else { return }
                    idWords = space
                    let at = instance(made, n.instance, n.color, surface)
                    custom.append((n, data, shader, index, at))
                    count(0); count(0)
                } else {
                    _ = instance(made, n.instance, n.color, surface)
                }
                budget -= mesh.triangles
                if let look { try gloss(look, sprites, scene.time, nil) }
            }
        }
        for n in scene.nodes where n.hasBounds && n.visible && n.shown && n.lo.x <= n.hi.x {
            if M3D.boxVisible(planes, n.lo, n.hi, margin: 0) {
                if let field = n.grass, !view.linear {
                    guard provider != nil, field.cards.count <= blades else { continue }
                    blades -= field.cards.count
                    fields.append((n, field))
                } else { try submit(n) }
            } else if !view.linear, view.shadow != nil, n.castShadow, M3D.boxVisible(planes, n.lo, n.hi, margin: 2) {
                fringe.append(n)
            }
        }
        for n in fringe where budget > 0 { try submit(n) }
        for (n, slots) in models {
            let set = UInt32(sets?.index(n) ?? 0) << 8
            for slot in slots { words[slot] |= set }
        }
        try details(scene, view, fields, view.linear ? [] : panels, sprites, provider)
    }

    private func available(_ look: Gloss3D, _ sprites: [String: SceneSprite3D]) -> Bool {
        func found(_ m: GlossMap3D) -> Bool { m.isEmpty || m.picture?.asset.flatMap { sprites[$0] } != nil }
        return found(look.texture) && found(look.emissive)
    }

    private func gloss(_ look: Gloss3D, _ sprites: [String: SceneSprite3D], _ time: Double, _ own: LoomBridgeObject?) throws {
        func map(_ m: GlossMap3D, _ fallback: LoomBridgeObject?) throws {
            if let spec = m.picture, let name = spec.asset, let sprite = sprites[name] {
                handle(try sprite.rasterTexture()); word(spec.wrap.rawIndex)
                count(spec.filter == .nearest ? 1 : spec.mipmapped ? 2 : 0)
                vector(m.transform(at: time))
            } else {
                handle(fallback)
                if fallback != nil { count(1); count(0); vector(GlossMap3D.ownPicture) }
            }
        }
        try map(look.texture, own); try map(look.emissive, nil)
        float(look.emission); float(look.metalness); float(look.roughness); float(look.clearcoat)
        float(look.coatRoughness); float(look.fill); count(look.lit ? 1 : 0)
    }

    private func addModel(_ n: Node3D, _ view: SceneView3D, _ sprites: [String: SceneSprite3D], _ time: Double) throws -> [Int] {
        guard let asset = n.modelAsset, n.partName.isEmpty || n.modelPart != nil else { return [] }
        let part = n.partName.isEmpty ? nil : n.modelPart
        var bones: [M4] = [], slots: [Int] = [], sent = false
        if !view.linear {
            let cost = part?.triangles ?? asset.totalTriangles
            guard cost <= budget else { return [] }
            budget -= cost
            if let joints = asset.skeleton?.joints.count, joints > 0 {
                n.ensurePoseEvaluated()
                if let skin = n.animPlayer?.skinMatrices, skin.count == joints { bones = skin }
            }
        }
        func piece(_ index: Int, _ range: Range<Int>) throws {
            let sub = asset.submeshes[index], k = sub.materialIndex, paint = asset.material(at: k)
            guard !n.hiddenSubmeshes.contains(ObjectIdentifier(sub)), !range.isEmpty, range.lowerBound >= 0, range.upperBound <= sub.indices.count else { return }
            let pose: [M4]? = sub.isSkinned && !bones.isEmpty ? (sent ? [] : bones) : nil
            guard fits(pose?.count ?? 0) else { return }
            let look = view.linear ? Gloss3D.surface(n, paint) : nil
            if let look {
                guard available(look, sprites), range.count / 3 <= budget else { return }
                budget -= range.count / 3
            }
            var s = RasterSurface3D(material: n.hasMaterialOverride ? n.material : paint.materialKind,
                                    roughness: n.hasMaterialOverride ? n.roughness : paint.roughness,
                                    metalness: n.hasMaterialOverride ? n.metalness : paint.metalness, ascii: view.ascii)
            bind(n, &s, material: k)
            s.culls = !paint.isDoubleSided && (view.linear || !sub.hasCards)
            s.flipsBack = paint.isDoubleSided
            let tint = n.materialTints.indices.contains(k) ? n.materialTints[k] : .none
            let override = n.hasColorOverride ? n.color : nil
            let color: UInt32
            if let look {
                color = SceneColor3D.multiplied(paint.packedColor, n.color)
                s.kind = look.lit || !look.texture.isEmpty || !look.emissive.isEmpty || paint.textureIndex >= 0 ? 2 : 0
            } else if tint.flags & MaterialTint3D.overrides != 0 {
                color = tint.packed(material: paint.packedColor, node: override)
            } else {
                color = override.map { SceneColor3D.multiplied(paint.packedColor, $0) } ?? paint.packedColor
            }
            let mesh = try sub.rasterMesh(range, n.animPlayer?.morphed(submesh: index))
            let useColor = view.linear || tint.flags & MaterialTint3D.dropsTexture == 0
            let texture = useColor ? try asset.texture(at: paint.textureIndex)?.rasterTexture() : nil
            let lit = look?.lit ?? (s.kind != 0 && s.glyph < 0)
            let normal = lit && paint.normalScale != 0 ? try asset.texture(at: paint.normalIndex)?.rasterTexture() : nil
            let finish = lit && !n.hasMaterialOverride && (!view.linear || n.gloss == nil) ? try asset.texture(at: paint.finishIndex)?.rasterTexture() : nil
            let maps = (!view.linear && texture != nil) || normal != nil || finish != nil
            let extra = !view.linear && !view.ascii && s.glyph < 0 && !paint.isPlain
            let slot = instance(mesh, n.instance, color, s, bones: pose, maps: maps, finish: extra)
            if pose != nil { sent = true }
            if view.ascii { slots.append(slot) }
            if maps { handle(view.linear ? nil : texture); handle(normal); float(paint.normalScale); handle(finish) }
            if extra {
                word(paint.wrap.u.rawValue); word(paint.wrap.v.rawValue)
                let glow = paint.emission
                let map = try asset.texture(at: Int(glow.texture))?.rasterTexture()
                vector(glow.texture < 0 || map != nil ? glow.color : F3.zero)
                handle(map); word(glow.wrap.u.rawValue); word(glow.wrap.v.rawValue)
                switch paint.coverage {
                case .opaque: word(0)
                case let .mask(cutoff): word(1); float(cutoff)
                case .blend: word(2)
                }
            }
            if let look { try gloss(look, sprites, time, texture) }
        }
        if let part {
            for p in part.pieces where asset.submeshes.indices.contains(p.submesh) { try piece(p.submesh, p.indexStart..<p.indexStart + p.indexCount) }
        } else {
            for (index, sub) in asset.submeshes.enumerated() { try piece(index, sub.indices.indices) }
        }
        return slots
    }

    func seal() throws {
        guard !overflow else { throw LoomBridgeError.refused }
        words[first] = UInt32(instances)
    }
}

extension RasterPacket3D {
    func details(_ scene: Scene3DModel, _ view: SceneView3D, _ fields: [(Node3D, GlyphGrass3D)], _ panels: [PanelQuad3D],
                 _ sprites: [String: SceneSprite3D], _ provider: SceneDriver3D.GlyphProvider?) throws {
        let showsParticles = !view.linear && provider != nil && scene.particlesActive
        if !showsParticles { particles = nil }
        if !glyphs { letters.removeAll() }
        if fields.isEmpty && !showsParticles { masks.removeAll(); absent.removeAll() }
        guard glyphs || !fields.isEmpty || showsParticles || !panels.isEmpty || !sprites.isEmpty && !scene.emitterNodes.isEmpty else {
            count(0)
            return
        }
        count(1)
        switch scene.trust {
        case .untrusted: count(0)
        case .user: count(1)
        case .app: count(2)
        }
        let phases = view.phases
        long(scene.time.bitPattern); long(phases.gust.bitPattern); long(phases.wind.bitPattern)
        long(phases.gustTurns.bitPattern); long(phases.sway.bitPattern); vector(phases.direction)
        float(view.frost); float(view.wetness)
        var rain: Float = 0
        if scene.hasWater { for n in scene.particleNodes where n.shown { rain = max(rain, n.particles?.rings ?? 0) } }
        float(rain)
        let rings = words.count
        count(0)
        for id in scene.rippleIds where scene.hasWater && words[rings] < 4 {
            guard let n = scene.node(id), n.shown else { continue }
            float(n.worldPosition.x); float(n.worldPosition.z); words[rings] += 1
        }
        let pushes = words.count
        count(0)
        for p in scene.grassPushers where words[pushes] < 4 {
            guard let n = scene.node(p.id), n.shown else { continue }
            float(n.worldPosition.x); float(n.worldPosition.z); float(p.radius); words[pushes] += 1
        }
        func prepare(_ slot: Int, surface: Bool) {
            if surface ? letters[slot] != nil : masks[slot] != nil || absent.contains(slot) { return }
            let code = slot & 255, index = code - GlyphCodes3D.firstExtended, extended = scene.glyphCodes.scalars
            let value = extended.indices.contains(index) ? extended[index] : UInt32(code)
            let weight = slot >> 8
            let style: SceneDriver3D.GlyphStyle = surface ? .surface(weight: weight) : .ascii(bold: weight > 0)
            guard code > 32, !surface || code < 127 || extended.indices.contains(index),
                  code < GlyphCodes3D.firstExtended || extended.indices.contains(index), let scalar = Unicode.Scalar(value),
                  let pixels = provider?(String(scalar), 40, 64, style), pixels.count == 2560,
                  let made = try? RasterAsset3D.image(surface ? 2 : weight == 2 ? 4 : 3, 40, 64, pixels) else {
                if !surface { absent.insert(slot) }
                return
            }
            if surface { letters[slot] = made } else { masks[slot] = made }
        }
        count(glyphs ? scene.glyphTable.count : 0)
        if glyphs {
            for g in scene.glyphTable {
                vector(g.cellFillGrain); vector(g.countSparseInk)
                for i in 0..<4 { word(g.codes[i]) }
                vector(g.extra); vector(g.live)
                for i in 0..<Int(g.countSparseInk.x) { prepare(GlyphGPU.slot(g, i), surface: true) }
                if g.isWater {
                    prepare(g.maskOffset + Int(UInt8(ascii: "-")), surface: true)
                    prepare(g.maskOffset + Int(UInt8(ascii: "=")), surface: true)
                }
            }
        }
        count(fields.count)
        for (n, field) in fields {
            matrix(n.instance); word(n.color)
            bytes(UInt8(field.weight), n.receiveShadow ? 1 : 0, n.asciiStyle & 7, sets?.index(n) ?? 0)
            float(field.sway); vector(field.live.gpu); count(field.cards.count)
            for card in field.cards {
                prepare(Int(card.glyph & 255) + field.weight * 256, surface: false)
                float(card.x); float(card.y); float(card.z); float(card.height); word(card.color); word(card.glyph)
            }
        }
        guard words.count < Self.maxWords else { throw LoomBridgeError.refused }
        let cards = words.count
        count(0)
        if showsParticles {
            let shown = particles ?? SceneParticles3D()
            particles = shown
            shown.forEachCard(scene, view) { card, lit in
                prepare(Int(card.code), surface: false)
                vector(card.centre); vector(card.across); vector(card.along); vector(card.color)
                bytes(UInt8(card.code), lit ? 1 : 0, card.isNarrow ? 1 : 0)
                words[cards] += 1
            }
        }
        count(panels.count)
        for panel in panels {
            let n = panel.node
            handle(try panel.picture.rasterTexture()); vector(panel.picture.extent)
            matrix(panel.world); word(n.color); float(panel.bevel); float(n.panelShade)
            var flags: UInt8 = panel.isLit ? 1 : 0
            if n.castShadow { flags |= 2 }
            if n.receiveShadow { flags |= 4 }
            bytes(flags, n.asciiStyle & 7, sets?.index(n) ?? 0)
        }
        guard words.count < Self.maxWords else { throw LoomBridgeError.refused }
        let countAt = words.count
        count(0)
        for n in scene.emitterNodes where n.shown {
            guard let emitter = n.emitter, let sprite = sprites[emitter.image] else { continue }
            let texture = try sprite.rasterTexture()
            for instance in emitter.instances() where instance.color.w > 0 && instance.place.w > 0 {
                handle(texture)
                count((emitter.additive ? 1 : 0) + (emitter.facing != nil ? 2 : 0))
                if let facing = emitter.facing { vector(facing) }
                vector(instance.place.vector)
                vector(instance.motion.vector)
                vector(instance.color.vector)
                vector(instance.extra.vector)
                words[countAt] += 1
            }
        }
        for atlas in [letters, masks] {
            count(atlas.count)
            for (slot, image) in atlas { count(slot); handle(image) }
        }
    }
}
