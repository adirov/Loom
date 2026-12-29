import CLoomHost
import Foundation
import LoomCore

struct InstanceImage: Hashable {
    let id: UInt32
    let stamp: UInt32

    init(_ id: UInt32) {
        self.id = id
        stamp = loom_image_keep(id, 0)
    }

    var area: Int? {
        let w = Int(loom_image_width(id)), h = Int(loom_image_height(id))
        return InstanceTexture.accepts(width: w, height: h) ? w * h : nil
    }

    func pixels() -> InstancePixels? {
        guard let area else { return nil }
        var pixels = [UInt8](repeating: 0, count: area * 4)
        guard loom_image_copy(id, &pixels, pixels.count) else { return nil }
        return InstancePixels(width: Int(loom_image_width(id)), height: Int(loom_image_height(id)), bgra: pixels)
    }
}

final class ShaderInstances {
    private var link: ElementLink?
    private var turn = 0
    private var stamp: UInt32?
    private var trusted = false
    private var own = false
    private var targets: [LoomShaderInstanceSpec] = []
    private var glyphs: LoomGlyphAtlasSpec?
    private var asset: LoomShaderTextureSpec?
    private lazy var clock = ShaderTime()
    private var names = Set<String>()
    private var previous = 0.0
    private var springEnd = Double.infinity
    private let motion = LoomInstanceMotion()

    private func instances(_ spec: LoomShaderSpec) -> [LoomShaderInstanceSpec] {
        glyphs = nil
        asset = nil
        names.removeAll()
        let name = own ? nil : spec.name
        if spec.textures != .null {
            guard trusted, let inputs = spec.textures.asList, inputs.count <= (own ? 2 : 1) else { return [] }
            if own {
                if case let .record(input)? = inputs.first {
                    if input["glyphs"] == nil { asset = Self.asset(input) } else { glyphs = Self.glyphs(input) }
                }
            } else if let value = inputs.first {
                guard name != "quad", case let .record(input) = value else { return [] }
                if name == "atlas", input["glyphs"] != nil {
                    guard let spec = Self.glyphs(input) else { return [] }
                    glyphs = spec
                    names = Set(spec.glyphs)
                } else {
                    guard let image = Self.asset(input) else { return [] }
                    asset = image
                }
            }
        }
        if name == "atlas", asset == nil, glyphs == nil { return [] }
        return LoomShaderInstanceSpec.list(spec.instances, limit: LoomShaderArguments.instanceLimit(trusted: trusted)) ?? []
    }

    static func asset(_ fields: LoomRecord) -> LoomShaderTextureSpec? {
        guard let spec = LoomShaderTextureSpec(.record(fields)), spec.asset != nil, spec.wrap == .clamp, !spec.mipmapped else { return nil }
        return spec
    }

    private static func glyphs(_ input: LoomRecord) -> LoomGlyphAtlasSpec? {
        guard let spec = LoomShaderTextureSpec(.record(input)), spec.wrap == .clamp, spec.filter == .linear,
              case let .glyphs(atlas) = spec.source else { return nil }
        return atlas
    }

    private func update(_ e: Element, _ spec: LoomShaderSpec, _ painter: Painter) {
        let now = painter.animations.clock(e, at: painter.time + painter.animations.lag)
        let follows = link === e.link && (turn == painter.turn || turn &+ 1 == painter.turn)
        turn = painter.turn
        let changed = !follows || trusted != painter.trusted
        let reset = changed || painter.reducesMotion
        if !reset, motion.isMoving, now > previous {
            if now >= springEnd { motion.retarget(old: [], new: targets, curve: nil) }
            else { motion.step(now - previous) }
            previous = now
        }
        guard stamp != e.styleStamp || changed || reset && motion.isMoving else { return }
        link = e.link
        stamp = e.styleStamp
        trusted = painter.trusted
        own = painter.portableFills.instances(spec.name)
        let items = instances(spec)
        guard items != targets || reset && motion.isMoving else { return }
        var curve = reset ? nil : painter.animations.curves(e.style).dress
        previous = now
        springEnd = .infinity
        if let timing = curve, case .spring = timing.kind {
            previous += timing.delay
            springEnd = previous + timing.duration
            curve?.delay = 0
        }
        motion.retarget(old: targets, new: items, curve: curve)
        targets = items
    }

    func draw(_ e: Element, _ spec: LoomShaderSpec, _ painter: Painter, _ c: Canvas, _ bounds: CGRect, _ radii: Radii) -> Bool {
        update(e, spec, painter)
        guard !targets.isEmpty, !spec.name.isEmpty else { return false }
        let name = spec.name, wanted = spec.passes
        var passes = painter.passes(wanted)
        guard wanted == .null || wanted.asList?.count == passes.count, passes.isEmpty || own && !painter.losesBlend(e, c) else { return false }
        var arguments = ShaderArguments(spec.args, painter.palette, limit: LoomShaderArguments.limit(trusted: painter.trusted, unlimited: own))
        let transitioning = clock.motion(name, e, painter, tween: spec.animatesArgs, scale: c.scale, args: &arguments, passes: &passes)
        painter.tilts.aim(&arguments, of: e)
        painter.tilts.aim(&passes, of: e)
        if own || name != "quad" && glyphs?.outline != false {
            let running = own && !painter.reducesMotion && spec.animated
            let ticking = clock.sample(spec.clock, running: running, in: painter)
            let seconds = LoomShaderSpec.seconds(from: clock.seconds, still: spec.still, moving: own && spec.animated || transitioning)
            let host = asset?.asset.flatMap { painter.images.host?($0, bounds.size) }
            if let next = host?.next { painter.pace(next) }
            let atlas = glyphs.flatMap { painter.portableFills.atlases.atlas($0, scale: CGFloat(c.scale), in: painter) }
            let image = host?.id ?? asset?.asset.flatMap { painter.images.picture($0) }
            let textures = painter.portableFills.textures, count = spec.textures.asList?.count ?? 0
            let inputs = own && count > (asset == nil && glyphs == nil ? 0 : 1) ? textures.bind(spec.textures, for: e, size: bounds.size, magnitude: Double(c.t.magnitude * c.scale), scale: c.scale, in: painter) : []
            let drawn = painter.portableFills.records(name, targets: targets, positions: motion.shown, asset: asset, image: image.map(InstanceImage.init), atlas: atlas, inputs: inputs, passes: passes,
                                                      for: e, size: bounds.size, magnitude: Double(c.t.magnitude * c.scale), arguments: arguments,
                                                      time: seconds, moving: ticking || transitioning || painter.tilts.movesShader(of: e) || motion.isMoving || host?.next != nil || !inputs.isEmpty && textures.movesPictures, turn: turn)
            if let picture = drawn.picture { c.pixels(picture.bgra, width: picture.width, bounds, picture: bounds, radii) }
            return drawn.waits || ticking || transitioning || motion.isMoving && !painter.animations.stands(e)
        }
        let ink = arguments.ink(0) ?? Ink(1, 1, 1)
        let face = glyphs.map { painter.palette.face($0.font) }
        var lines: [String: TextBlock] = [:]
        c.clipping(bounds, radii) { clipped in
            for (i, instance) in targets.enumerated() {
                let v = motion.shown[i]
                let scale = Double(v[4]), opacity = Double(max(0, min(1, v[6])))
                guard opacity > 0, scale != 0, v.prefix(7).allSatisfy({ abs($0) <= LoomShaderInstanceSpec.limit }) else { continue }
                let x = Double(bounds.minX) + Double(v[0]), y = Double(bounds.minY) + Double(v[1])
                var canvas = clipped.moved(x, y, opacity: opacity)
                if let glyphs, let face {
                    guard v[2] == 0, v[3] == 0, v[5] == 0, scale == 1 else { continue }
                    let name: String
                    if let glyph = instance.glyph {
                        guard names.contains(glyph) else { continue }
                        name = glyph
                    } else {
                        guard glyphs.glyphs.indices.contains(instance.cell) else { continue }
                        name = glyphs.glyphs[instance.cell]
                    }
                    let line = lines[name] ?? painter.type.line(name, face, ink)
                    lines[name] = line
                    guard let baseline = line.baselines.first, let width = line.widths.first else { continue }
                    canvas.text(line, x: 0, y: -baseline, width: width, align: .start, tint: ink)
                } else {
                    let width = abs(Double(v[2]) * scale), height = abs(Double(v[3]) * scale)
                    guard width > 0, height > 0, max(width, height) <= LoomRuntimeLimits.coordinate else { continue }
                    if v[5] != 0 { canvas.t = Affine.rotation(Double(v[5]) * .pi / 180).then(canvas.t) }
                    canvas.fill(CGRect(x: -width / 2, y: -height / 2, width: width, height: height), ink)
                }
            }
        }
        return transitioning || motion.isMoving && !painter.animations.stands(e)
    }
}
