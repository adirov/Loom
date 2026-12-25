import Foundation
import LoomCore
import LoomSIMD

struct SceneView3D {
    var viewProj = M3D.identity
    var eye = F3(0, 0, 0)
    var right = F3(1, 0, 0)
    var up = F3(0, 1, 0)
    var lighting = SceneLighting3D([])
    var linear = false
    var shadows = SceneShadows3D()
    var shadow: SceneShadows3D.Projection?
    var fog: (near: Float, far: Float)?
    var fogColor = F3(0, 0, 0)
    var background: UInt32 = 0
    var vignette: Float = 0
    var triangles = Int.max
    var phases = ScenePhases3D()
    var atmosphere = SceneAtmosphere3D()
    var ascii = false
    var frost: Float = 0, wetness: Float = 0
}

final class SceneRaster3D {
    private static let pixelsPerLane = 32_768
    private static let shadedBands = 12, shadedPixels = 262_144
    static let maxLanes = 6
    static let maxSide = 16_384

    private let vignette = SceneVignette3D.Gains()
    private(set) var frame = RasterFrame3D()
    private var lanes: [RasterLane3D] = []
    private(set) var materials = RasterMaterials3D()
    private(set) var pixels: [UInt8] = []
    private var untouched: [UInt8] = []
    private var rest: Rest?
    var isRough: Bool { rest != nil }
    private(set) var asciiDepth: [Float] = []
    private(set) var asciiInfo: [SIMD4<UInt8>] = []
    private(set) var asciiSets: [F4] = []
    private(set) var asciiTints: [F4] = []

    var materialRunner: ((LoomShaderProgram) -> SceneMaterialRunner3D?)? {
        didSet { materials.points.provider = materialRunner }
    }
    var glyphProvider: SceneDriver3D.GlyphProvider? {
        didSet {
            frame.cards = nil
            frame.glyphs = nil
        }
    }
    var glyphMask: SceneGlyph3D? {
        get { glyphProvider.map { mask in { mask($0, $1, $2, .ascii(bold: $3)) } } }
        set {
            glyphProvider = newValue.map { mask in
                { text, width, height, style in
                    switch style {
                    case let .ascii(bold): return mask(text, width, height, bold)
                    case let .surface(weight): return mask(text, width, height, weight > 0)
                    }
                }
            }
        }
    }
    private struct Rest {
        let detail: [RasterDetail3D]
        let bandsPerDraw: Int
        let time: Double
        var bands: Range<Int>
    }

    var animatesGrass: Bool { frame.cards?.animating == true }
    private(set) var animatesClouds = false
    var width: Int { frame.width }
    var height: Int { frame.height }
    var bytes: Int {
        let ascii = (asciiDepth.capacity + asciiInfo.capacity) * 4 + (asciiSets.capacity + asciiTints.capacity) * 16
        return ascii + vignette.bytes + pixels.capacity + untouched.capacity + lanes.reduce(0) { $0 + $1.bytes } + (frame.light.shadow?.bytes ?? 0)
            + (frame.glyphs?.bytes ?? 0) + (frame.cards?.bytes ?? 0) + materials.bytes
            + frame.vertices.capacity * MemoryLayout<RasterVertex3D>.stride + frame.locals.capacity * MemoryLayout<RasterGlyphs3D.Vertex>.stride
            + frame.partSlots.capacity * MemoryLayout<UInt32>.stride
            + frame.emissions.capacity * MemoryLayout<RasterEmission3D>.stride
            + frame.triangles.capacity * MemoryLayout<RasterTriangle3D>.stride + frame.bands.reduce(0) { $0 + $1.capacity * 4 }
    }

    func release() {
        (frame, lanes, pixels, materials) = (RasterFrame3D(), [], [], RasterMaterials3D())
        materials.points.provider = materialRunner
        animatesClouds = false
        (untouched, rest) = ([], nil)
        vignette.clear()
        releaseAscii()
    }

    private func releaseAscii() {
        (asciiDepth, asciiInfo, asciiSets, asciiTints) = ([], [], [], [])
    }

    @discardableResult
    func draw(_ scene: Scene3DModel, _ view: SceneView3D, width: Int, height: Int, panels: [PanelQuad3D] = [], sprites: [String: SceneSprite3D] = [:], points: SIMD2<Float>? = nil, sharpens: Bool = false) -> Bool {
        var view = view
        if view.shadow != nil && !needsShadows(scene, panels, ambient: view.shadows.ambient, ascii: view.ascii) { view.shadow = nil }
        let cards = frame.cards
        guard begin(view, width: width, height: height) else { return false }
        let still = sharpens ? rest : nil
        frame.time = still?.time ?? scene.time
        if !view.ascii, !view.linear, let glyphProvider, !scene.glyphTable.isEmpty {
            let glyphs = frame.glyphs ?? RasterGlyphs3D()
            glyphs.begin(scene, view, mask: glyphProvider)
            frame.glyphs = glyphs
        } else {
            frame.glyphs = nil
        }
        if view.linear {
            frame.addLinear(scene, view, sprites)
        } else {
            for panel in panels { _ = frame.asciiSets?.index(panel.node) }
            frame.add(scene, view, materials, glyphMask, cards)
            if !panels.isEmpty { frame.addPanels(panels, view) }
        }
        frame.settle(materials, still?.detail)
        animatesClouds = frame.light.clouds != nil && view.phases.cloudsMoving && frame.receivesSun
        if !sprites.isEmpty { frame.addEmitters(scene, view, sprites) }
        if var still {
            if !untouched.isEmpty { pixels = untouched }
            let bands = still.bands.prefix(still.bandsPerDraw)
            finish(bands)
            still.bands = bands.upperBound..<still.bands.upperBound
            rest = still.bands.isEmpty ? nil : still
        } else {
            finish()
            rest = view.ascii ? nil : roughRest()
        }
        untouched = isRough && (view.vignette > 0 || !scene.spriteNodes.isEmpty) ? pixels : []
        if !view.ascii, !scene.spriteNodes.isEmpty { drawSprites(scene, points: points ?? SIMD2(Float(width), Float(height))) }
        if !view.ascii && view.vignette > 0 {
            SceneVignette3D.apply(view.vignette, width: width, height: height, pixels: &pixels, gains: vignette)
        } else if vignette.bytes > 0 {
            vignette.clear()
        }
        return true
    }

    private func drawSprites(_ scene: Scene3DModel, points: SIMD2<Float>) {
        let width = frame.width, height = frame.height, time = Float(scene.time.truncatingRemainder(dividingBy: 3600))
        guard pixels.count == width * height * 4 else { return }
        for front in [false, true] {
            var jobs: [(sprites: Sprites3D, fragment: LoomShaderMachine, placer: LoomShaderMachine)] = []
            for node in scene.spriteNodes where node.shown {
                guard let sprites = node.sprites, sprites.front == front, sprites.count > 0,
                      let fragment = materials.machine(sprites.name, kind: .instance, in: scene),
                      let placer = materials.machine(sprites.place, kind: .place, in: scene) else { continue }
                jobs.append((sprites, fragment, placer))
            }
            guard !jobs.isEmpty else { continue }
            var coverage = LoomPlacedSpriteCoverage(width: width, height: height, size: points)
            let sparse = jobs.allSatisfy { job in
                coverage?.add(placer: job.placer, count: job.sprites.count, time: time, arguments: job.sprites.shown) == true
            }
            if sparse, let layer = LoomPlacedSpriteLayer(width: width, height: height) {
                for (sprites, fragment, placer) in jobs {
                    LoomPlacedSprites.draw(fragment: fragment, placer: placer, count: sprites.count, size: points, width: width, height: height,
                                           time: time, arguments: sprites.shown, into: layer)
                }
                layer.forEachPixel { at, v in
                    let o = at * 4, a = min(v.w, 1)
                    let source = SIMD4(min(v.x, a), min(v.y, a), min(v.z, a), a)
                    let target = SIMD4(Float(pixels[o]), Float(pixels[o + 1]), Float(pixels[o + 2]), Float(pixels[o + 3])) / 255
                    let out = front ? source + target * (1 - source.w) : target + source * (1 - target.w)
                    for c in 0 ..< 4 { pixels[o + c] = UInt8(min(max(out[c], 0), 1) * 255 + 0.5) }
                }
            } else {
                var layer = [SIMD4<Float>](repeating: .zero, count: width * height)
                for (sprites, fragment, placer) in jobs {
                    LoomPlacedSprites.draw(fragment: fragment, placer: placer, count: sprites.count, size: points, width: width, height: height,
                                           time: time, arguments: sprites.shown, into: &layer)
                }
                for (at, v) in layer.enumerated() where v.w > 0 || v.x > 0 || v.y > 0 || v.z > 0 {
                    let o = at * 4, a = min(v.w, 1)
                    let source = SIMD4(min(v.x, a), min(v.y, a), min(v.z, a), a)
                    let target = SIMD4(Float(pixels[o]), Float(pixels[o + 1]), Float(pixels[o + 2]), Float(pixels[o + 3])) / 255
                    let out = front ? source + target * (1 - source.w) : target + source * (1 - target.w)
                    for c in 0 ..< 4 { pixels[o + c] = UInt8(min(max(out[c], 0), 1) * 255 + 0.5) }
                }
            }
        }
    }

    private func needsShadows(_ scene: Scene3DModel, _ panels: [PanelQuad3D], ambient: Float, ascii: Bool) -> Bool {
        var casts = ambient < 1 || panels.contains { $0.node.castShadow }, receives = panels.contains { $0.isLit && $0.node.receiveShadow }
        if casts && receives { return true }
        for n in scene.nodes where n.hasBounds && n.visible && n.shown {
            if n.kind == .grass {
                if n.receiveShadow, glyphProvider != nil { receives = true }
            } else {
                guard n.kind == .model || n.kind == .mesh || n.kind == .voxels else { continue }
                if !ascii, n.material == RasterSurface3D.glyphs, glyphProvider == nil { continue }
                if n.castShadow { casts = true }
                if n.receiveShadow, n.material != RasterSurface3D.unlit { receives = true }
            }
            if casts && receives { return true }
        }
        return false
    }

    func begin(_ view: SceneView3D, width: Int, height: Int) -> Bool {
        let sides = 1...Self.maxSide
        guard sides.contains(width), sides.contains(height) else { return false }
        if (frame.asciiSets != nil) != view.ascii {
            lanes = []
            if !view.ascii { releaseAscii() }
        }
        frame.begin(view, width: width, height: height)
        return true
    }

    func add(_ data: MeshData, _ instance: M4, color: UInt32, _ surface: RasterSurface3D, _ view: SceneView3D) {
        frame.add(data, instance, color: color, surface, view)
    }

    private func roughRest() -> Rest? {
        guard let detail = RasterMaterials3D.sharpened(frame.materials) else { return nil }
        let work = zip(frame.materials, detail).reduce(0) { $0 + $1.0.work(detail: $1.1) }
        var low = Int32.max, high = Int32.min
        for material in frame.materials {
            for t in frame.triangles[material.triangles] { (low, high) = (min(low, t.minY), max(high, t.maxY)) }
        }
        guard low <= high else { return nil }
        let bands = Int(low) / RasterLane3D.bandHeight..<Int(high) / RasterLane3D.bandHeight + 1
        return Rest(detail: detail, bandsPerDraw: max(1, Int(Double(bands.count) * min(1, RasterMaterials3D.work / work))), time: frame.time, bands: bands)
    }

    func finish(_ drawn: Range<Int>? = nil) {
        let drawn = drawn ?? 0..<frame.bands.count
        materials.points.begin()
        guard !frame.materials.isEmpty else { return draw(drawn) }
        let group = max(Self.shadedBands, Self.shadedPixels / (frame.width * RasterLane3D.bandHeight))
        for from in stride(from: drawn.lowerBound, to: drawn.upperBound, by: group) { draw(from..<min(from + group, drawn.upperBound)) }
    }

    private func draw(_ drawn: Range<Int>) {
        let bands = drawn.count, most = min(ProcessInfo.processInfo.activeProcessorCount, Self.maxLanes)
        let count = max(1, min(bands, most, frame.width * frame.height / Self.pixelsPerLane))
        while lanes.count < count { lanes.append(RasterLane3D()) }
        if lanes.count > count { lanes.removeLast(lanes.count - count) }
        let ascii = frame.asciiSets != nil, lanes = lanes, points = materials.points
        for (i, lane) in lanes.enumerated() { lane.resize(width: frame.width, bands: (bands - i + count - 1) / count, ascii: ascii) }
        func each(_ run: (Int) -> Void) {
            if count == 1 { run(0) } else { DispatchQueue.concurrentPerform(iterations: count, execute: run) }
        }
        func own(_ lane: Int) -> StrideTo<Int> { stride(from: drawn.lowerBound + lane, to: drawn.upperBound, by: count) }
        var frames = Array(repeating: frame, count: count)
        if !frame.materials.isEmpty {
            let shading = points.lanes(count)
            for i in 0..<count { frames[i].shading = shading[i] }
            let found = RasterParts3D(count), seen = frames
            each { found.put(lanes[$0].collect(seen[$0], bands: own($0), into: shading[$0]), $0) }
            points.shade(frame, found.parts.flatMap { $0 }, lanes: most)
        }
        let drawnFrames = frames
        each { lanes[$0].draw(drawnFrames[$0], bands: own($0)) }
        let size = frame.width * frame.height, block = frame.width * RasterLane3D.bandHeight
        if pixels.count != size * 4 { pixels = Array(repeating: 0, count: size * 4) }
        if ascii {
            frame.asciiSets?.pad()
            asciiSets = frame.asciiSets?.sets ?? []
            asciiTints = frame.asciiSets?.tints ?? []
            if asciiDepth.count != size {
                asciiDepth = Array(repeating: 1, count: size)
                asciiInfo = Array(repeating: AsciiBuffer3D.clear, count: size)
            }
        }
        for band in drawn {
            let at = band - drawn.lowerBound, lane = lanes[at % count], from = at / count * block, to = band * block
            let length = min(block, size - to)
            pixels.replaceSubrange(to * 4..<(to + length) * 4, with: lane.pixels[from * 4..<(from + length) * 4])
            if ascii {
                asciiDepth.replaceSubrange(to..<to + length, with: lane.ascii.depth[from..<from + length])
                asciiInfo.replaceSubrange(to..<to + length, with: lane.ascii.info[from..<from + length])
            }
        }
    }
}

extension RasterFrame3D {
    fileprivate var receivesSun: Bool {
        guard light.sun != .zero else { return false }
        let sun = light.towardsSun
        if sun.y > 0, (cards?.count ?? 0) > 0 { return true }
        return triangles.contains { triangle in
            let surface = surfaces[Int(triangle.surface)]
            guard surface.kind != RasterSurface3D.unlit, surface.kind != 2 || surface.metalness < 1 else { return false }
            func facesSun(_ index: Int32) -> Bool {
                let normal = vertices[Int(index)].normal
                let facing = RasterLight3D.dot(F4(normal, 0), sun)
                guard triangle.turned else { return facing > 0 }
                return facing < 0 || facing > 0 && glyphs?.drivenByLight(surface.glyph) == true
            }
            return facesSun(triangle.a) || facesSun(triangle.b) || facesSun(triangle.c)
        }
    }

    mutating func begin(_ view: SceneView3D, width: Int, height: Int) {
        (self.width, self.height) = (width, height)
        half = SIMD2(Float(width), Float(height)) / 2
        drawnTriangles = 0
        firstBlend = .max
        blended.removeAll(keepingCapacity: true)
        finishes.removeAll(keepingCapacity: true)
        cards = nil
        asciiSets = view.ascii ? AsciiNodeSets() : nil
        vertices.removeAll(keepingCapacity: true)
        triangles.removeAll(keepingCapacity: true)
        surfaces.removeAll(keepingCapacity: true)
        textures.removeAll(keepingCapacity: true)
        materials.removeAll(keepingCapacity: true)
        locals.removeAll(keepingCapacity: true)
        firstPanel = .max
        panels.removeAll(keepingCapacity: true)
        firstEmission = .max
        emissions.removeAll(keepingCapacity: true)
        let count = (height + RasterLane3D.bandHeight - 1) / RasterLane3D.bandHeight
        if bands.count != count { bands = Array(repeating: [], count: count) }
        for band in bands.indices { bands[band].removeAll(keepingCapacity: true) }
        let background = ScenePluginPolicy.premultipliedClearRGBA(packedBGRA: view.background)
        func byte(_ part: Double) -> UInt8 { UInt8((part * 255).rounded()) }
        clear = SIMD4(byte(background.r), byte(background.g), byte(background.b), view.ascii ? 255 : byte(background.a))
        var light = RasterLight3D()
        if view.lighting.ambient != .zero || view.lighting.points > 0 { light.contacts = view.lighting.contacts }
        light.eye = F4(view.eye, 0)
        light.towardsSun = F4(-view.lighting.direction, 0)
        light.sun = F4(view.lighting.color, 0)
        light.ambient = F4(view.lighting.ambient, 0)
        let positions = view.lighting.pointPos, colors = view.lighting.pointColor
        for (position, color) in [(positions.0, colors.0), (positions.1, colors.1), (positions.2, colors.2), (positions.3, colors.3)].prefix(view.lighting.points) {
            light.points.append((F4(position.x, position.y, position.z, 0), position.w, F4(color.x, color.y, color.z, 0)))
        }
        light.fogColor = F4(view.fogColor, 0)
        light.mist = view.atmosphere.mist
        if view.atmosphere.casts { light.clouds = RasterClouds3D(view.atmosphere.clouds, drift: view.phases.clouds) }
        if let fog = view.fog {
            light.fogStart = fog.near
            light.fogDepth = max(fog.far - fog.near, 1e-3)
        }
        if let projection = view.shadow {
            let map = self.light.shadow ?? RasterShadow3D()
            map.begin(projection)
            light.shadow = map
            light.shadows = view.shadows
        }
        self.light = light
        gloss = nil
    }

    mutating func add(_ scene: Scene3DModel, _ view: SceneView3D, _ materials: RasterMaterials3D, _ mask: SceneGlyph3D?, _ cached: RasterCards3D?) {
        let planes = M3D.frustumPlanes(view.viewProj)
        var fringe: [Node3D] = []
        var models: [(Node3D, Range<Int>)] = []
        func style(_ node: Node3D, _ range: Range<Int>) {
            let set = asciiSets?.index(node) ?? 0
            for i in range {
                surfaces[i].asciiStyle = node.asciiStyle & 7
                surfaces[i].asciiSet = set
            }
        }
        func submit(_ node: Node3D) {
            let first = surfaces.count
            add(node, view, scene, materials)
            guard view.ascii, first < surfaces.count else { return }
            let range = first..<surfaces.count
            if node.kind == .model {
                models.append((node, range))
            } else {
                style(node, range)
            }
        }
        var fields: [(Node3D, GlyphGrass3D)] = []
        var blades = 0
        for node in scene.nodes where node.hasBounds && node.visible && node.shown && node.lo.x <= node.hi.x {
            if M3D.boxVisible(planes, node.lo, node.hi, margin: 0) {
                if let field = node.grass {
                    guard mask != nil, field.cards.count <= GlyphGrass3D.cardBudget(scene.trust) - blades else { continue }
                    fields.append((node, field))
                    blades += field.cards.count
                } else {
                    submit(node)
                }
            } else if view.shadow != nil, node.castShadow, M3D.boxVisible(planes, node.lo, node.hi, margin: 2) {
                fringe.append(node)
            }
        }
        for node in fringe where drawnTriangles < view.triangles { submit(node) }
        for (node, range) in models { style(node, range) }
        addBlended()
        if let mask, !fields.isEmpty || scene.particlesActive {
            let pass = cached ?? RasterCards3D()
            pass.begin(self)
            pass.addGrass(fields, scene, view, &self, mask: mask)
            pass.addParticles(scene, view, self, mask: mask)
            cards = pass
        }
    }

    private mutating func add(_ node: Node3D, _ view: SceneView3D, _ scene: Scene3DModel, _ materials: RasterMaterials3D) {
        if !view.ascii, node.material == RasterSurface3D.glyphs, !view.linear, glyphs == nil { return }
        if node.kind == .model {
            addModel(node, view)
        } else if node.kind == .mesh || node.kind == .voxels,
                  let mesh = node.deformedMesh ?? node.mesh, mesh.triangles <= view.triangles - drawnTriangles, let data = mesh.rasterData {
            drawnTriangles += mesh.triangles
            if !view.ascii, node.material == SceneMaterialShader.kind, let shader = node.materialShader, let slot = materials.slot(shader.name, in: scene) {
                addShaded(data, node, shader, slot, materials, view, scene)
            } else {
                add(data, node, view)
            }
        }
    }

    private mutating func addShaded(_ data: MeshData, _ node: Node3D, _ shader: SceneMaterialShader, _ slot: Int, _ programs: RasterMaterials3D, _ view: SceneView3D, _ scene: Scene3DModel) {
        let machine = programs.machines[slot], instance = node.instance, base = vertices.count, whole = view.viewProj * instance, tint = Self.unpacked(node.color), turn = Self.normals(instance)
        let (c0, c1, c2, c3) = whole.columns, (m0, m1, m2, m3) = instance.columns
        for v in data.vertices {
            let clip: F4 = c0 * v.x + c1 * v.y + c2 * v.z + c3
            let world: F4 = m0 * v.x + m1 * v.y + m2 * v.z + m3
            let packed = MeshEntry.unpackedNormal(v.normal)
            var color = Self.unpacked(v.color)
            color = F4(color.x * tint.x, color.y * tint.y, color.z * tint.z, color.w)
            var vertex = RasterVertex3D(clip: clip, world: F3(world.x, world.y, world.z), normal: turn.0 * packed.x + turn.1 * packed.y + turn.2 * packed.z,
                                        color: color, half: half)
            vertex.glyph = locals.count
            locals.append(.init(point: F3(v.x, v.y, v.z), normal: packed))
            vertices.append(vertex)
        }
        let model = (F3(m0.x, m0.y, m0.z), F3(m1.x, m1.y, m1.z), F3(m2.x, m2.y, m2.z)), back = RasterMaterials3D.inverse(model)
        let offset = view.eye - F3(m3.x, m3.y, m3.z), start = triangles.count
        var plain = RasterSurface3D(material: node.material, roughness: node.roughness, metalness: node.metalness), surface = plain
        (plain.casts, plain.receives) = (node.castShadow, node.receiveShadow)
        (surface.kind, surface.casts, surface.receives, surface.shader) = (RasterSurface3D.unlit, node.castShadow, false, materials.count)
        add(data.indices[...], base: base, surface)
        let (blocks, shared) = blocks(start..<triangles.count, flat: RasterMaterials3D.isFlat(machine), joins: machine.readsNeighbors, flatRuns: programs.speed(slot))
        materials.append(RasterMaterial3D(node: ObjectIdentifier(node), slot: slot, arguments: RasterMaterials3D.arguments(shader.args),
                                          inputs: node.materialInputs as? RasterMaterialInputs3D, model: model, eye: view.eye,
                                          localEye: back.0 * offset.x + back.1 * offset.y + back.2 * offset.z, light: F4(-view.lighting.direction, view.shadows.active(view.lighting, linear: view.linear) ? 1 : 0),
                                          viewport: half * 2, time: Float(time.truncatingRemainder(dividingBy: 3600)), scale: scene.scale,
                                          cost: programs.cost(slot) / programs.speed(slot), plain: plain, joins: machine.readsNeighbors, triangles: start..<triangles.count, vertices: base..<vertices.count,
                                          blocks: blocks, shared: shared))
    }

    private func blocks(_ range: Range<Int>, flat: Bool, joins: Bool, flatRuns: Double) -> (count: SIMD8<Double>, shared: Int) {
        var sum = SIMD8<Double>.zero, flats = 0.0, shared = 8, low = SIMD2(repeating: Int32.max), high = SIMD2(repeating: Int32.min)
        for t in triangles[range] {
            if flat, isFlat(t) {
                flats += flatRuns
                continue
            }
            (low, high) = (pointwiseMin(low, SIMD2(t.minX, t.minY)), pointwiseMax(high, SIMD2(t.maxX, t.maxY)))
            let a = vertices[Int(t.a)].screen, b = vertices[Int(t.b)].screen, c = vertices[Int(t.c)].screen
            let right = SIMD2<Double>(Double(b.x - a.x), Double(b.y - a.y)), left = SIMD2<Double>(Double(c.x - a.x), Double(c.y - a.y))
            let area: Double = abs(right.x * left.y - right.y * left.x) / 2
            for i in 0..<(joins ? 6 : 5) {
                let columns = Double(t.maxX >> i - t.minX >> i + 1), rows = Double(t.maxY >> i - t.minY >> i + 1)
                sum[i] += min(columns * rows, area / Double(1 << (2 * i)) + 2 * (columns + rows))
            }
        }
        if joins {
            for i in 0..<5 { sum[i] = 4 * sum[i + 1] + (i > 0 ? sum[i] : 0) }
            sum[5] = 0
        }
        for i in 1..<5 where low.x <= high.x {
            let columns: Int32 = (high.x >> i) - (low.x >> i) + 1, rows: Int32 = (high.y >> i) - (low.y >> i) + 1
            let all = Double(columns) * Double(rows) * (joins ? 4 : 1)
            guard shared < i || sum[i] > 2 * all else { continue }
            sum[i] = min(sum[i], all)
            shared = min(shared, i)
        }
        return (sum + flats, shared)
    }

    private func isFlat(_ t: RasterTriangle3D) -> Bool {
        let a = vertices[Int(t.a)], b = vertices[Int(t.b)], c = vertices[Int(t.c)], normal = locals[a.glyph].normal
        return a.normal == b.normal && a.normal == c.normal && a.color == b.color && a.color == c.color
            && normal == locals[b.glyph].normal && normal == locals[c.glyph].normal
    }

    private func color(at v: RasterVertex3D, _ material: RasterMaterial3D, _ machine: LoomShaderMachine) -> F4 {
        let local = locals[v.glyph], w: Float = v.clip.w != 0 ? v.clip.w : 1
        let screen = SIMD2<Float>(v.clip.x, -v.clip.y) / w * 0.5 + 0.5
        let made = material.color(machine, world: v.world, normal: v.normal, base: v.color, screen: screen, local: local.point, localNormal: local.normal)
        return F4(made.x.isFinite ? made.x : 0, made.y.isFinite ? made.y : 0, made.z.isFinite ? made.z : 0, 1)
    }

    mutating func settle(_ shaders: RasterMaterials3D, _ still: [RasterDetail3D]? = nil) {
        if let still, still.count == materials.count {
            shaders.dropInputs()
            for (i, detail) in still.enumerated() { materials[i].detail = detail }
        } else {
            shaders.settle(&materials)
        }
        var left = RasterMaterials3D.work
        for material in materials where !material.triangles.isEmpty {
            let machine = shaders.machines[material.slot]
            if material.isPlain {
                let surface = Int(triangles[material.triangles.lowerBound].surface), work = shaders.cost(material.slot) * Double(material.vertices.count)
                if work <= left {
                    left -= work
                    material.bind(machine)
                    for i in material.vertices { vertices[i].color = color(at: vertices[i], material, machine) }
                    surfaces[surface].shader = RasterSurface3D.shadedAtVertices
                } else {
                    surfaces[surface] = material.plain
                }
            } else if RasterMaterials3D.isFlat(machine) {
                material.bind(machine)
                for i in material.triangles where isFlat(triangles[i]) {
                    let v = vertices[Int(triangles[i].a)], local = locals[v.glyph]
                    triangles[i].isEven = true
                    triangles[i].even = material.color(machine, world: v.world, normal: v.normal, base: v.color, screen: .zero, local: local.point, localNormal: local.normal)
                }
            }
        }
    }

    private static func unpacked(_ color: UInt32) -> F4 {
        F4(Float(color & 255), Float((color >> 8) & 255), Float((color >> 16) & 255), Float(color >> 24)) / 255
    }

    private static func painted(_ tint: F4, _ color: UInt32, readsAlpha: Bool) -> F4 {
        let own = unpacked(color)
        return F4(tint.x * own.x, tint.y * own.y, tint.z * own.z, readsAlpha ? tint.w * own.w : tint.w)
    }

    static func normals(_ m: M4) -> (F3, F3, F3) {
        let x = F3(m.columns.0.x, m.columns.0.y, m.columns.0.z), y = F3(m.columns.1.x, m.columns.1.y, m.columns.1.z), z = F3(m.columns.2.x, m.columns.2.y, m.columns.2.z)
        return (x / max((x * x).sum(), 1e-8), y / max((y * y).sum(), 1e-8), z / max((z * z).sum(), 1e-8))
    }

    private func bind(_ node: Node3D, _ surface: inout RasterSurface3D, material: Int = -1) {
        guard surface.kind == RasterSurface3D.glyphs else { return }
        let index = node.glyphMaterialSlots.indices.contains(material) ? node.glyphMaterialSlots[material] : node.glyphIndex
        guard let glyphs, index >= 0 else {
            surface.kind = 1
            return
        }
        surface.glyph = index
        surface.cutout = glyphs.cutout(index)
        surface.motion = min(255, max(0, (node.livePhase * 8).rounded(.down))) / 8
    }

    private static func scale(_ instance: M4) -> F3 {
        func length(_ v: F4) -> Float { simd_length(F3(v.x, v.y, v.z)) }
        return F3(length(instance.columns.0), length(instance.columns.1), length(instance.columns.2))
    }

    mutating func add(_ data: MeshData, _ node: Node3D, _ view: SceneView3D) {
        var surface = RasterSurface3D(material: node.material, roughness: node.roughness, metalness: node.metalness, ascii: view.ascii)
        surface.casts = node.castShadow
        surface.receives = node.receiveShadow
        if !view.ascii { bind(node, &surface) }
        add(data, node.instance, color: node.color, surface, view)
    }

    mutating func add(_ data: MeshData, _ instance: M4, color: UInt32, _ surface: RasterSurface3D, _ view: SceneView3D) {
        let base = vertices.count, whole = view.viewProj * instance, tint = Self.unpacked(color), turn = Self.normals(instance)
        let scale = surface.glyph >= 0 && glyphs?.usesLocalSpace(surface.glyph) == true ? Self.scale(instance) : nil
        let (c0, c1, c2, c3) = whole.columns, (m0, m1, m2, m3) = instance.columns
        var lastNormal: UInt32?, lastColor: UInt32?, packed = F3.zero, normal = F3.zero, color = F4.zero
        for v in data.vertices {
            let clip = c0 * v.x + c1 * v.y + c2 * v.z + c3, world = m0 * v.x + m1 * v.y + m2 * v.z + m3
            if lastNormal != v.normal {
                lastNormal = v.normal
                packed = MeshEntry.unpackedNormal(v.normal)
                normal = turn.0 * packed.x + turn.1 * packed.y + turn.2 * packed.z
            }
            if lastColor != v.color {
                lastColor = v.color
                let own = Self.unpacked(v.color)
                color = F4(own.x * tint.x, own.y * tint.y, own.z * tint.z, own.w)
            }
            var vertex = RasterVertex3D(clip: clip, world: F3(world.x, world.y, world.z), normal: normal, color: color, half: half)
            if let scale, let glyphs {
                vertex.glyph = glyphs.append(.init(point: F3(v.x, v.y, v.z) * scale, normal: packed))
            }
            vertices.append(vertex)
        }
        add(data.indices[...], base: base, surface)
    }

    private mutating func addModel(_ node: Node3D, _ view: SceneView3D) {
        guard let asset = node.modelAsset else { return }
        let part = node.partName.isEmpty ? nil : node.modelPart
        guard node.partName.isEmpty || part != nil else { return }
        let count = part?.triangles ?? asset.totalTriangles
        guard count <= view.triangles - drawnTriangles else { return }
        drawnTriangles += count
        var bones: [M4] = []
        if let joints = asset.skeleton?.joints.count, joints > 0 {
            node.ensurePoseEvaluated()
            if let skin = node.animPlayer?.skinMatrices, skin.count == joints { bones = skin }
        }
        if let part {
            for piece in part.pieces where asset.submeshes.indices.contains(piece.submesh) {
                add(piece.submesh, piece.indexStart..<piece.indexStart + piece.indexCount, asset, node, bones, view)
            }
        } else {
            for (i, submesh) in asset.submeshes.enumerated() { add(i, submesh.indices.indices, asset, node, bones, view) }
        }
    }

    private mutating func add(_ index: Int, _ range: Range<Int>, _ asset: Model3DAsset, _ node: Node3D, _ bones: [M4], _ view: SceneView3D) {
        let submesh = asset.submeshes[index]
        let material = asset.material(at: submesh.materialIndex)
        let kind = node.hasMaterialOverride ? node.material : material.materialKind
        guard !node.hiddenSubmeshes.contains(ObjectIdentifier(submesh)), submesh.indices.indices.contains(range.lowerBound), range.upperBound <= submesh.indices.count else { return }
        var surface = RasterSurface3D(material: kind, roughness: node.hasMaterialOverride ? node.roughness : material.roughness,
                                      metalness: node.hasMaterialOverride ? node.metalness : material.metalness, ascii: view.ascii)
        if !view.ascii { bind(node, &surface, material: submesh.materialIndex) }
        let scale = surface.glyph >= 0 && glyphs?.usesLocalSpace(surface.glyph) == true ? Self.scale(node.instance) : nil
        surface.culls = !material.isDoubleSided && !submesh.hasCards
        surface.flipsBack = material.isDoubleSided
        surface.casts = node.castShadow
        surface.receives = node.receiveShadow
        let own = node.materialTints.indices.contains(submesh.materialIndex) ? node.materialTints[submesh.materialIndex] : .none
        if own.flags & MaterialTint3D.dropsTexture == 0, asset.textures.indices.contains(material.textureIndex), let texture = RasterTexture3D.of(asset.textures[material.textureIndex]) {
            surface.texture = textures.count
            textures.append(texture)
        }
        if surface.kind != RasterSurface3D.unlit, surface.glyph < 0 {
            if material.normalScale != 0, asset.textures.indices.contains(material.normalIndex), let map = RasterTexture3D.of(asset.textures[material.normalIndex]) {
                surface.normalMap = textures.count
                surface.normalScale = material.normalScale
                textures.append(map)
            }
            if !node.hasMaterialOverride, asset.textures.indices.contains(material.finishIndex), let map = RasterTexture3D.of(asset.textures[material.finishIndex]) {
                surface.finishMap = textures.count
                textures.append(map)
            }
        }
        let override = node.hasColorOverride ? node.color : nil
        let color = own.flags & MaterialTint3D.overrides != 0 ? own.packed(material: material.packedColor, node: override) : override.map { SceneColor3D.multiplied(material.packedColor, $0) } ?? material.packedColor
        let paint = Self.unpacked(color)
        var finish: RasterFinish3D?
        if !view.ascii, !view.linear, surface.glyph < 0, !material.isPlain { finish = self.finish(material, asset, submesh, surface, opacity: paint.w) }
        let readsAlpha = finish?.readsAlpha == true
        if let finish {
            surface.finish = finishes.count
            finishes.append(finish)
        }
        let tint = F4(paint.x, paint.y, paint.z, readsAlpha ? paint.w : 1)
        let base = vertices.count, instance = node.instance, turn = Self.normals(instance), skins = submesh.isSkinned && !bones.isEmpty
        let (m0, m1, m2, m3) = instance.columns, (v0, v1, v2, v3) = view.viewProj.columns
        let cardScale = simd_length(F3(m0.x, m0.y, m0.z)) / 1024
        let axes = submesh.hasCards && surface.casts && view.shadow != nil ? RasterShadow3D.cardAxes(view.lighting.direction) : nil
        var casters: [F3] = []
        let shape = node.animPlayer?.morphed(submesh: index)?.vertices ?? submesh.vertices
        func appendVertex(_ v: ModelVertex3D) {
            var place = F4(v.px, v.py, v.pz, 1), normal = F3(v.nx, v.ny, v.nz)
            if skins {
                var x = F4.zero, y = F4.zero, z = F4.zero, w = F4.zero
                for (joint, weight) in [(v.j0, v.w0), (v.j1, v.w1), (v.j2, v.w2), (v.j3, v.w3)] where weight != 0 {
                    let bone = bones[min(Int(joint), bones.count - 1)].columns
                    x += bone.0 * weight
                    y += bone.1 * weight
                    z += bone.2 * weight
                    w += bone.3 * weight
                }
                place = x * v.px + y * v.py + z * v.pz + w
                let turned = x * v.nx + y * v.ny + z * v.nz
                normal = F3(turned.x, turned.y, turned.z)
            }
            let at = m0 * place.x + m1 * place.y + m2 * place.z + m3
            var world = F3(at.x, at.y, at.z)
            if v.pad0 != 0 || axes != nil {
                let x = Float(Int16(truncatingIfNeeded: v.pad0)) * cardScale, y = Float(Int16(truncatingIfNeeded: v.pad0 >> 16)) * cardScale
                if let axes { casters.append(world + axes.right * x + axes.up * y) }
                world += view.right * x + view.up * y
            }
            let clip = v0 * world.x + v1 * world.y + v2 * world.z + v3
            var vertex = RasterVertex3D(clip: clip, world: world, normal: turn.0 * normal.x + turn.1 * normal.y + turn.2 * normal.z,
                                        color: v.pad1 == 0 ? tint : Self.painted(tint, ~v.pad1, readsAlpha: readsAlpha), uv: SIMD2(v.u, 1 - v.v), half: half)
            if let scale, let glyphs {
                var local = RasterGlyphs3D.Vertex(point: F3(v.px, v.py, v.pz) * scale, normal: F3(v.nx, v.ny, v.nz))
                if v.pad0 != 0 {
                    local.point = F3(Int16(truncatingIfNeeded: v.pad0) > 0 ? 1 : 0, Int16(truncatingIfNeeded: v.pad0 >> 16) > 0 ? 0 : 1, 0)
                    local.card = RasterGlyphs3D.hash(v.px.bitPattern, v.pz.bitPattern ^ v.py.bitPattern) | 1
                }
                vertex.glyph = glyphs.append(local)
            }
            vertices.append(vertex)
        }
        let indices = submesh.indices[range]
        if range.count <= submesh.indices.count / 2, range.count <= 2 * shape.count {
            if partSlots.count < shape.count {
                partSlots = [UInt32](repeating: .max, count: shape.count)
            }
            var local: [UInt32] = []
            local.reserveCapacity(indices.count)
            for index in indices {
                let i = Int(index)
                if partSlots[i] == .max {
                    partSlots[i] = UInt32(vertices.count - base)
                    appendVertex(shape[i])
                }
                local.append(partSlots[i])
            }
            for index in indices { partSlots[Int(index)] = .max }
            addSurface(local[...], base: base, surface, finish, opacity: paint.w, view, casters: casters)
        } else {
            if axes != nil { casters.reserveCapacity(shape.count) }
            for vertex in shape { appendVertex(vertex) }
            addSurface(indices, base: base, surface, finish, opacity: paint.w, view, casters: casters)
        }
    }

    private mutating func addSurface(_ indices: ArraySlice<UInt32>, base: Int, _ surface: RasterSurface3D, _ finish: RasterFinish3D?,
                                     opacity: Float, _ view: SceneView3D, casters: [F3]) {
        guard var finish, finish.blends else { return add(indices, base: base, surface, casters: casters) }
        if finish.hasSolid {
            var solid = surface
            (finish.blends, finish.cutoff, solid.finish) = (false, RasterFinish3D.solid + 0.001, finishes.count)
            finishes.append(finish)
            add(indices, base: base, solid, casters: casters)
        }
        var clear = surface
        clear.casts = false
        blended.append(RasterBlend3D(self, indices, base: base, clear, opacity: opacity, eye: view.eye))
    }

    private mutating func finish(_ material: ModelMaterial3D, _ asset: Model3DAsset, _ submesh: ModelSubmesh3D, _ surface: RasterSurface3D, opacity: Float) -> RasterFinish3D {
        var finish = RasterFinish3D()
        let glow = material.emission
        finish.wrap = material.wrap
        if glow.texture < 0 {
            finish.emission = F4(glow.color, 0)
        } else if asset.textures.indices.contains(Int(glow.texture)), let texture = RasterTexture3D.of(asset.textures[Int(glow.texture)]) {
            (finish.emission, finish.emissionTexture, finish.emissionWrap) = (F4(glow.color, 0), textures.count, glow.wrap)
            textures.append(texture)
        }
        switch material.coverage {
        case .opaque: break
        case let .mask(cutoff): finish.cutoff = cutoff
        case .blend:
            finish.blends = opacity < RasterFinish3D.solid || surface.texture >= 0 && !textures[surface.texture].isOpaque || submesh.vertices.contains { $0.pad1 >> 24 != 0 }
            finish.hasSolid = opacity >= RasterFinish3D.solid && (surface.texture < 0 || textures[surface.texture].hasOpaque)
        }
        return finish
    }

    mutating func add(_ indices: ArraySlice<UInt32>, base: Int, _ surface: RasterSurface3D, casters: [F3] = []) {
        let count = vertices.count, index = surfaces.count, uniform = asciiSets == nil && light.isUniform(surface)
        surfaces.append(surface)
        let hasHoles = surface.cutout && glyphs != nil || surface.finish >= 0 && finishes[surface.finish].readsAlpha
        if surface.casts, !hasHoles { light.shadow?.castPlain(indices, base: base, vertices, casters, culls: surface.culls) }
        let shadow = surface.casts && hasHoles ? light.shadow : nil
        var i = indices.startIndex
        while i + 2 < indices.endIndex {
            let a = base + Int(indices[i]), b = base + Int(indices[i + 1]), c = base + Int(indices[i + 2])
            i += 3
            guard a < count, b < count, c < count else { continue }
            if let shadow {
                let cutout = surface.cutout ? glyphTriangle(a, b, c, surface) : nil
                if casters.isEmpty {
                    shadow.cast(vertices[a].world, vertices[b].world, vertices[c].world, culls: surface.culls, cutout: cutout, opacity: surface.finish >= 0 ? RasterOpacity3D(self, a, b, c, surface) : nil)
                } else {
                    shadow.cast(casters[a - base], casters[b - base], casters[c - base], culls: surface.culls, cutout: cutout)
                }
            }
            submit(a, b, c, surface, index, uniform)
        }
    }

    private mutating func submit(_ a: Int, _ b: Int, _ c: Int, _ surface: RasterSurface3D, _ index: Int, _ uniform: Bool) {
        let codes = (vertices[a].code, vertices[b].code, vertices[c].code)
        let any = codes.0 | codes.1 | codes.2
        if any & RasterVertex3D.invalid != 0 || codes.0 & codes.1 & codes.2 & RasterVertex3D.outside != 0 { return }
        if any & (RasterVertex3D.near | RasterVertex3D.wide) == 0 {
            add(a, b, c, surface, index, uniform)
        } else {
            clip(a, b, c, surface, index, uniform)
        }
    }

    private func spriteArea(_ base: Int) -> Int {
        let size = half * 2
        var low = size, high = SIMD2<Float>.zero
        for v in vertices[base...] {
            if v.code & RasterVertex3D.invalid != 0 { return 0 }
            if v.code & (RasterVertex3D.near | RasterVertex3D.wide) != 0 { return width * height }
            let p = SIMD2(v.screen.x, v.screen.y)
            low = pointwiseMin(low, p)
            high = pointwiseMax(high, p)
        }
        let span = pointwiseMin(size, high) - pointwiseMax(.zero, low)
        guard span.x > 0, span.y > 0 else { return 0 }
        return (Int(span.x) + 2) * (Int(span.y) + 2)
    }

    mutating func addEmitters(_ scene: Scene3DModel, _ view: SceneView3D, _ sprites: [String: SceneSprite3D]) {
        firstEmission = UInt32(triangles.count)
        var surface = RasterSurface3D(material: RasterSurface3D.unlit, roughness: 0, metalness: 0)
        surface.culls = false
        let projection = view.viewProj, half = self.half
        var available = max(65_536, width * height * 4)
        func vertex(_ point: F3, _ u: Float, _ v: Float) -> RasterVertex3D {
            RasterVertex3D(clip: projection * F4(point, 1), world: point, normal: .zero, color: .zero, uv: SIMD2(u, v), half: half)
        }
        for node in scene.emitterNodes where node.shown {
            guard let emitter = node.emitter, let sprite = sprites[emitter.spec.image] else { continue }
            let spec = emitter.spec
            for particle in emitter.particles {
                let instance = spec.instance(particle)
                guard instance.color.w > 0, instance.place.w > 0 else { continue }
                let base = vertices.count, index = emissions.count
                let (a, b, c, d) = instance.corners(in: view, facing: spec.facing)
                vertices.append(vertex(a, 0, 1))
                vertices.append(vertex(b, 1, 1))
                vertices.append(vertex(c, 0, 0))
                vertices.append(vertex(d, 1, 0))
                let area = spriteArea(base)
                guard area > 0, area <= available else {
                    vertices.removeLast(4)
                    continue
                }
                let start = triangles.count
                submit(base, base + 1, base + 2, surface, index, false)
                submit(base + 2, base + 1, base + 3, surface, index, false)
                guard triangles.count > start else {
                    vertices.removeLast(vertices.count - base)
                    continue
                }
                available -= area
                emissions.append(RasterEmission3D(sprite: sprite, extra: instance.extra, color: instance.color,
                                                        additive: spec.blend == .additive, linear: view.linear))
            }
        }
    }

    private static func reach(_ v: F4, _ plane: Int) -> Float {
        switch plane {
        case 0: return v.z
        case 1: return v.w * RasterVertex3D.guardBand - v.x
        case 2: return v.w * RasterVertex3D.guardBand + v.x
        case 3: return v.w * RasterVertex3D.guardBand - v.y
        default: return v.w * RasterVertex3D.guardBand + v.y
        }
    }

    private mutating func mixed(_ a: RasterVertex3D, _ b: RasterVertex3D, _ t: Float, _ surface: RasterSurface3D) -> RasterVertex3D {
        var v = a.mixed(b, t)
        if surface.shader >= 0 {
            v.glyph = locals.count
            locals.append(locals[a.glyph].mixed(locals[b.glyph], t))
        } else if surface.glyph >= 0, a.glyph >= 0, let glyphs {
            v.glyph = glyphs.mixed(a.glyph, b.glyph, t)
        }
        return v
    }

    private mutating func clip(_ a: Int, _ b: Int, _ c: Int, _ surface: RasterSurface3D, _ index: Int, _ uniform: Bool) {
        polygon.removeAll(keepingCapacity: true)
        for i in [a, b, c] { polygon.append(vertices[i]) }
        for plane in 0..<5 {
            clipped.removeAll(keepingCapacity: true)
            for i in polygon.indices {
                let v = polygon[i], next = polygon[i + 1 < polygon.count ? i + 1 : 0]
                let here = Self.reach(v.clip, plane), there = Self.reach(next.clip, plane)
                if here >= 0 { clipped.append(v) }
                if here >= 0, there < 0 { clipped.append(mixed(v, next, here / (here - there), surface)) }
                if here < 0, there >= 0 { clipped.append(mixed(next, v, there / (there - here), surface)) }
            }
            swap(&polygon, &clipped)
            guard polygon.count >= 3 else { return }
        }
        let first = vertices.count
        for var v in polygon {
            v.code = 0
            v.project(half)
            guard v.code == 0 else {
                vertices.removeLast(vertices.count - first)
                return
            }
            vertices.append(v)
        }
        for i in 1..<polygon.count - 1 { add(first, first + i, first + i + 1, surface, index, uniform) }
    }

    private func evenColor(_ first: Int, _ second: Int, _ third: Int, _ surface: RasterSurface3D, turned: Bool) -> F4? {
        let color = vertices[first].color, normal = vertices[first].normal
        guard color == vertices[second].color, color == vertices[third].color,
              surface.kind == RasterSurface3D.unlit || normal == vertices[second].normal && normal == vertices[third].normal else { return nil }
        return light.color(surface, base: color, occlusion: color.w, world: F4(vertices[first].world, 0), normal: F4(turned ? -normal : normal, 0))
    }

    private mutating func add(_ first: Int, _ second: Int, _ third: Int, _ surface: RasterSurface3D, _ index: Int, _ uniform: Bool) {
        let a = vertices[first].screen, p = SIMD2(Double(a.x), Double(a.y))
        var (last, other) = (second, third)
        func corner(_ i: Int) -> SIMD2<Double> { SIMD2(Double(vertices[i].screen.x), Double(vertices[i].screen.y)) }
        var q = corner(last), r = corner(other)
        var area = (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x)
        let front = area < 0
        guard area.isFinite, area != 0, front || !surface.culls, surface.side == .both || front == (surface.side == .front) else { return }
        if front {
            swap(&last, &other)
            swap(&q, &r)
            area = -area
        }
        let lastX = Double(width - 1), lastY = Double(height - 1)
        let lowX = min(p.x, min(q.x, r.x)) - 0.875, highX = max(p.x, max(q.x, r.x)) - 0.125
        let lowY = min(p.y, min(q.y, r.y)) - 0.875, highY = max(p.y, max(q.y, r.y)) - 0.125
        guard lowX <= lastX, highX >= 0, lowY <= lastY, highY >= 0 else { return }
        let left = RasterEdge3D.whole(max(0, lowX)), right = Int(min(lastX, highX))
        let top = RasterEdge3D.whole(max(0, lowY)), bottom = Int(min(lastY, highY))
        guard left <= right, top <= bottom else { return }
        let minX = Double(left), minY = Double(top)
        let b = vertices[last].screen, c = vertices[other].screen
        let across = SIMD3(q.y - r.y, r.y - p.y, p.y - q.y) / area, down = SIMD3(r.x - q.x, p.x - r.x, q.x - p.x) / area
        let offset = SIMD3(q.x * r.y - r.x * q.y, r.x * p.y - p.x * r.y, p.x * q.y - q.x * p.y) / area
        let start = across * minX + down * minY + offset
        let z = SIMD3(Double(a.z), Double(b.z), Double(c.z)), inverse = SIMD3(Double(a.w), Double(b.w), Double(c.w))
        let turned = surface.flipsBack && !front
        let even = uniform ? evenColor(first, last, other, surface, turned: turned) : nil
        let id = UInt32(triangles.count)
        triangles.append(RasterTriangle3D(
            a: Int32(first), b: Int32(last), c: Int32(other), surface: Int32(index), turned: turned, isEven: even != nil, even: even ?? .zero,
            minX: Int32(left), maxX: Int32(right), minY: Int32(top), maxY: Int32(bottom),
            edges: (RasterEdge3D(q, r), RasterEdge3D(r, p), RasterEdge3D(p, q)),
            depth: SIMD3<Float>(Float((start * z).sum()), Float((across * z).sum()), Float((down * z).sum())),
            weight: F3((start + (across + down) * 0.5) * inverse), weightX: F3(across * inverse), weightY: F3(down * inverse)))
        for band in top / RasterLane3D.bandHeight...bottom / RasterLane3D.bandHeight { bands[band].append(id) }
    }
}
