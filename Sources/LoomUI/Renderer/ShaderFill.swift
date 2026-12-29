import CLoomHost
import Foundation
import LoomCore

enum ShaderFill: String {
    case gradient, aurora, meshGradient, blob

    init?(_ shader: Value) {
        let spec = LoomShaderSpec(shader)
        guard spec.fill, spec.instances == .null else { return nil }
        self.init(rawValue: spec.name)
        #if LOOM_ANDROID_DEMO
        if raster != nil { return nil }
        #endif
    }

    fileprivate var raster: UInt32? {
        switch self {
        case .gradient: return 0
        case .aurora: return 1
        case .meshGradient: return 2
        case .blob: return nil
        }
    }
}

#if !LOOM_ANDROID_DEMO
private extension LoomShaderPass {
    func blur() {
        let band = within ?? .zero
        loom_fill_pass(radius, radiusY, blurFlags, band.x, band.y, band.z, band.w, scale, scaleY)
    }
}
#endif

extension Palette {
    func shaderColor(_ value: Value) -> SIMD4<Float> {
        let ink = ink(ColorRef(value), "clear")
        return SIMD4(Float(ink.r), Float(ink.g), Float(ink.b), Float(ink.a))
    }
}

struct ShaderArguments: Blended {
    static let unlimited = LoomShaderArguments.unlimited

    var values = [SIMD4<Float>](repeating: .zero, count: LoomShaderArguments.slotCount)

    init(_ list: [Value], _ palette: Palette, limit: Double = LoomShaderArguments.builtinLimit) {
        values = LoomShaderArguments.pack(list, limit: limit, color: palette.shaderColor)
    }

    init(_ plan: AlphaMorphologyPlan, _ ink: Ink) {
        values[0] = SIMD4(Float(plan.radius), Float(plan.blur), Float(plan.threshold?.gain ?? 1), Float(plan.threshold?.bias ?? 0))
        values[1] = SIMD4(Float(ink.r), Float(ink.g), Float(ink.b), Float(ink.a))
        values[2].x = plan.invert ? 1 : 0
    }

    func blended(_ to: Self, _ t: Double) -> Self {
        var shown = self
        shown.values = LoomShaderArguments.blend(values, to.values, Float(t))
        return shown
    }

    func ink(_ index: Int) -> Ink? {
        let v = values[index]
        return v.w > 0 ? Ink(Double(v.x), Double(v.y), Double(v.z), Double(v.w)) : nil
    }
}

private final class FillMotion {
    private struct Passes: Blended {
        let values: [LoomShaderPass]

        func blended(_ to: Self, _ t: Double) -> Self {
            Passes(values: LoomShaderPass.mix(values, to.values, Float(t)))
        }
    }

    private var link: ElementLink?
    private var turn = 0
    private var shader: String?
    private var arguments: Track<ShaderArguments>
    private var passes: Track<Passes>

    init(_ args: ShaderArguments, _ chain: [LoomShaderPass]) {
        arguments = Track(args)
        passes = Track(Passes(values: chain))
    }

    func sample(_ fill: String, _ e: Element, _ painter: Painter, tween: Bool, args: inout ShaderArguments, chain: inout [LoomShaderPass]) -> Bool {
        let follows = link === e.link && shader == fill && (turn == painter.turn || turn &+ 1 == painter.turn)
        link = e.link
        turn = painter.turn
        shader = fill
        if !follows || painter.reducesMotion {
            arguments = Track(args)
            passes = Track(Passes(values: chain))
            return false
        }
        let now = painter.animations.clock(e, at: painter.time + painter.animations.lag)
        let tail = painter.animations.trail(e, now)
        let curve = painter.animations.curves(e.style).dress
        let matches = LoomShaderPass.sameShape(passes.target.values, chain)
        args = arguments.aim(args, tween ? curve : nil, at: now, tail: tail)
        chain = passes.aim(Passes(values: chain), matches ? curve : nil, at: now, tail: tail).values
        if painter.animations.lag != 0 {
            let delayed = painter.animations.clock(e, at: painter.time)
            args = arguments.value(at: delayed)
            chain = passes.value(at: delayed).values
        }
        return (arguments.running || passes.running) && !painter.animations.stands(e)
    }
}

final class ShaderTime {
    private var last: Double?
    private var configuration = Value.null
    private var spec: LoomShaderClock?
    private var clock: LoomShaderClockState?
    private(set) var seconds = 0.0
    fileprivate var fillMotion: FillMotion?

    static func of(_ e: Element) -> ShaderTime {
        e.drawn(by: ShaderTime())
    }

    func motion(_ name: String, _ e: Element, _ painter: Painter, tween: Bool, scale: Double, args: inout ShaderArguments, passes: inout [LoomShaderPass]) -> Bool {
        guard tween || !passes.isEmpty else {
            fillMotion = nil
            return false
        }
        let motion = fillMotion ?? FillMotion(args, passes)
        fillMotion = motion
        let running = motion.sample(name, e, painter, tween: tween, args: &args, chain: &passes)
        passes.removeAll { !$0.isVisibleBlur(scale: Float(scale)) }
        return running
    }

    func sample(_ value: Value, running: Bool, in painter: Painter, start: Double = -.infinity, end: Double = .infinity) -> Bool {
        guard running else {
            last = nil
            return false
        }
        if configuration != value {
            configuration = value
            spec = LoomShaderClock(value)
            if spec == nil || spec?.name != clock?.name || spec?.anchor != nil { clock = nil }
        }
        guard let spec else {
            seconds += max(0, painter.time - (last ?? painter.time))
            last = painter.time
            return seconds < end
        }
        last = nil
        if let anchor = spec.anchor {
            seconds = anchor.time(at: painter.media)
            return seconds < end || anchor.hasPendingTransition(at: painter.media)
        }
        let clock = self.clock ?? LoomShaderClockState.make(spec, view: painter)
        self.clock = clock
        seconds = clock.sample(spec, at: painter.time, frame: painter.turn)
        guard spec.speed != 0 else { return false }
        if spec.speed < 0 ? seconds >= start : seconds < end { return true }
        return clock.isBoosting(at: painter.time)
    }
}

struct ShaderBlob {
    let ink: Ink
    private let shape: SIMD4<Float>
    private let stack: SIMD4<Float>

    init(_ arguments: ShaderArguments) {
        ink = arguments.ink(0) ?? Ink(1, 1, 1)
        shape = arguments.values[1]
        stack = arguments.values[2]
    }

    var layers: Int { loom_blob_layers(stack.x) }

    func outlines(in size: CGSize, _ radii: Radii = Radii(), at time: Float) -> [[CGPoint]] {
        loom_shader_argument(shape.x, shape.y, shape.z, shape.w)
        loom_shader_argument(stack.x, stack.y, stack.z, stack.w)
        var points = [Double](repeating: 0, count: 4096)
        let result = loom_blob_outline_copy(size.width, size.height, radii.tl, radii.tr, radii.br, radii.bl, time, &points, points.count)
        guard result.layers <= 4, result.vertices <= 512 else { return [] }
        return (0..<result.layers).map { layer in
            (0..<result.vertices).map { vertex in
                let start = 1024 * layer + 2 * vertex
                return CGPoint(x: points[start], y: points[start + 1])
            }
        }
    }

    func opacity(_ depth: Int, _ opacity: Double) -> Double { loom_blob_opacity(depth, stack.z, ink.a * opacity) }

    func paint(_ c: Canvas, _ bounds: CGRect, _ radii: Radii, at time: Float) {
        c.clipping(bounds, Radii()) { c in
            for (depth, points) in outlines(in: bounds.size, radii, at: time).enumerated() {
                loom_path_begin()
                c.move(Double(points[0].x), Double(points[0].y))
                for p in points.dropFirst() { c.line(Double(p.x), Double(p.y)) }
                loom_path_close()
                loom_path_fill(ink.opaque(opacity(depth, c.alpha)).packed, false)
            }
        }
    }
}

extension Canvas {
    fileprivate func blurFill(_ passes: [LoomShaderPass], whole: Area, shown: Area, corners: Radii, opacity: Double, size: CGSize, _ paint: (Canvas) -> Bool) -> Bool? {
        #if !LOOM_ANDROID_DEMO
        guard !passes.isEmpty, shown.width > 0, shown.height > 0 else { return nil }
        loom_fill_begin(Float(whole.left), Float(whole.top), Float(whole.width), Float(whole.height))
        var source = self
        source.clips = []
        source.alpha = 1
        let ready = paint(source)
        for pass in passes { pass.blur() }
        if loom_fill_end(Float(shown.left), Float(shown.top), Float(shown.width), Float(shown.height),
                         Float(corners.tl), Float(corners.tr), Float(corners.br), Float(corners.bl), Float(opacity),
                         Float(size.width), Float(size.height)) { return ready }
        #endif
        return nil
    }

    fileprivate func softened(by passes: [LoomShaderPass], _ rect: CGRect, _ radii: Radii, _ paint: (Canvas, Radii) -> Void) {
        let whole = t.area(rect), (shown, corners) = shaped(rect, radii)
        if blurFill(passes, whole: whole, shown: shown, corners: corners, opacity: alpha, size: rect.size, { paint($0, Radii()); return true }) != nil { return }
        paint(self, radii)
    }

    fileprivate func shader(_ kind: UInt32?, _ arguments: ShaderArguments, at time: Float, _ rect: CGRect, _ radii: Radii, passes: [LoomShaderPass] = []) -> Bool {
        let whole = t.area(rect), scaled = radii.isZero ? radii : radii.map { $0 * t.magnitude }
        guard whole.width > 0, whole.height > 0 else { return true }
        func paint(_ shown: Area, _ corners: Radii, opacity: Double) -> Bool {
            guard shown.width > 0, shown.height > 0 else { return true }
            if let ready = blurFill(passes, whole: whole, shown: shown, corners: corners, opacity: opacity, size: rect.size, { $0.shader(kind, arguments, at: time, rect, Radii()) }) { return ready }
            guard let kind else {
                ShaderBlob(arguments).paint(self, rect, radii, at: time)
                return true
            }
            for v in arguments.values { loom_shader_argument(v.x, v.y, v.z, v.w) }
            return loom_shader_paint(kind, time, Float(shown.left), Float(shown.top), Float(shown.width), Float(shown.height),
                                     Float(whole.left), Float(whole.top), Float(whole.width), Float(whole.height),
                                     Float(corners.tl), Float(corners.tr), Float(corners.br), Float(corners.bl), Float(opacity))
        }
        guard !clips.isEmpty, kind != nil || !passes.isEmpty else { return paint(whole, scaled, opacity: alpha) }
        let wholePixels = pixels(whole)
        let cut = clips.reduce((rect: wholePixels, radii: scaled.map { $0 * scale }, isExact: true)) { shape, clip in
            let next = clip.quad(shape.rect, shape.radii)
            return (next.rect, next.radii, shape.isExact && next.isExact)
        }
        guard cut.rect.width > 0, cut.rect.height > 0 else { return true }
        if cut.isExact {
            return paint(cut.rect == wholePixels ? whole : points(cut.rect), cut.radii.map { $0 / scale }, opacity: alpha)
        }
        if loom_turn_begin() {
            let painted = paint(whole, scaled, opacity: 1)
            for clip in clips {
                let area = points(clip.rect), r = clip.radii.map { $0 / scale }
                loom_turn_clip(Float(area.left), Float(area.top), Float(area.width), Float(area.height), Float(r.tl), Float(r.tr), Float(r.br), Float(r.bl))
            }
            if loom_turn_end(1, 0, 0, 1, 0, 0, Float(alpha)) { return painted }
        }
        return paint(cut.rect == wholePixels ? whole : points(cut.rect), cut.radii.map { $0 / scale }, opacity: alpha)
    }
}

extension Painter {
    func fillInstances(_ e: Element, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, in visible: Area) -> Bool {
        guard e.style.shader != .null else { return false }
        let spec = LoomShaderSpec(e.style.shader), noMask = e.style.mask.fields?["image"] == nil
        guard spec.instances.asList != nil, spec.place?.isEmpty != false, spec.fill,
              LoomShaderCode.instanced.contains(spec.name) || portableFills.instances(spec.name), noMask else {
            if spec.fill, noMask {
                if spec.instances == .null, portableFills.draws(spec.name) { return portable(spec, e, c, bounds, radii, in: visible) }
                if let place = spec.place, portableFills.places(spec.name, with: place) { return portable(spec, e, c, bounds, radii, in: visible, place: place) }
            }
            if spec.name != "identity", ShaderEffect(e) == nil { Log.note("no drawing for shader \(spec.name)") }
            return false
        }
        guard !c.t.area(bounds).shared(visible).isEmpty else { return false }
        return e.drawn(by: ShaderInstances()).draw(e, spec, self, c, bounds, radii)
    }

    private func prepareFill(_ spec: LoomShaderSpec, name: String, _ e: Element, scale: Double, animated: Bool, unlimited: Bool, passes: inout [LoomShaderPass]) -> (arguments: ShaderArguments, seconds: Float, moving: Bool, transitioning: Bool) {
        let time = ShaderTime.of(e)
        let moving = time.sample(spec.clock, running: animated, in: self)
        var arguments = ShaderArguments(spec.args, palette, limit: LoomShaderArguments.limit(trusted: trusted, unlimited: unlimited))
        let transitioning = time.motion(name, e, self, tween: spec.animatesArgs, scale: scale, args: &arguments, passes: &passes)
        tilts.aim(&arguments, of: e)
        tilts.aim(&passes, of: e)
        return (arguments, LoomShaderSpec.seconds(from: time.seconds, still: spec.still, moving: spec.animated || transitioning), moving, transitioning)
    }

    func fill(_ shader: ShaderFill, _ e: Element, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, in visible: Area) -> Bool {
        guard e.style.shader != .null, !c.t.area(bounds).shared(visible).isEmpty else { return false }
        let spec = LoomShaderSpec(e.style.shader)
        if spec.instances == .null, portableFills.draws(spec.name) { return portable(spec, e, c, bounds, radii, in: visible) }
        var passes = ShaderEffect.passes(of: spec.passes) ?? []
        let state = prepareFill(spec, name: shader.rawValue, e, scale: c.scale, animated: shader != .gradient && !reducesMotion && spec.animated, unlimited: false, passes: &passes)
        return !c.shader(shader.raster, state.arguments, at: state.seconds, bounds, radii, passes: passes) || state.moving || state.transitioning
    }

    private func portable(_ spec: LoomShaderSpec, _ e: Element, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, in visible: Area, place: String? = nil) -> Bool {
        guard !c.t.area(bounds).shared(visible).isEmpty else { return false }
        let animated = !reducesMotion && spec.animated
        var passes = place == nil ? passes(spec.passes) : []
        if passes.contains(where: { $0.name != nil }), losesBlend(e, c) { passes = [] }
        let state = prepareFill(spec, name: spec.name, e, scale: c.scale, animated: animated, unlimited: true, passes: &passes)
        let size = bounds.size, magnitude = Double(c.t.magnitude * c.scale), turns = animated || state.transitioning || tilts.movesShader(of: e)
        if let place {
            let count = LoomShaderArguments.clampInstanceCount(spec.instances.asDouble ?? 0, trusted: trusted)
            guard let picture = portableFills.placed(spec.name, place: place, count: count, for: e, size: size, magnitude: magnitude, arguments: state.arguments, time: state.seconds, moving: turns, turn: turn) else { return false }
            c.pixels(picture.bgra, width: picture.width, bounds, picture: bounds, radii)
            return state.moving || state.transitioning
        }
        let own = passes.lastIndex { $0.name != nil }.map { $0 + 1 } ?? 0
        let inputs = spec.textures == .null ? [] : portableFills.textures.bind(spec.textures, for: e, size: size, magnitude: magnitude, scale: c.scale, in: self)
        let bgra: [UInt8], width: Int
        if own > 0 {
            portableFills.drawsOneFrame = GlassHost.capturing
            guard let made = portableFills.chain(spec.name, Array(passes[..<own]), for: e, size: size, magnitude: magnitude, arguments: state.arguments, inputs: inputs, time: state.seconds, moving: turns || portableFills.textures.movesPictures, loading: portableFills.textures.isLoading, now: self.time, turn: turn) else { return false }
            (bgra, width) = (made.bgra, made.width)
            if let wait = made.wait { again(wait) }
        } else {
            guard let made = portableFills.picture(spec.name, for: e, size: size, magnitude: magnitude, arguments: state.arguments, inputs: inputs, time: state.seconds, moving: turns || !inputs.isEmpty && portableFills.textures.movesPictures, turn: turn) else { return false }
            (bgra, width) = made
        }
        c.softened(by: Array(passes[own...]), bounds, radii) { c, radii in c.pixels(bgra, width: width, bounds, picture: bounds, radii) }
        return state.moving || state.transitioning
    }

    func passes(_ value: Value) -> [LoomShaderPass] {
        guard value != .null else { return [] }
        let list = LoomShaderPass.list(value, trusted: trusted) {
            LoomShaderArguments.packScalars($0, limit: ShaderArguments.unlimited, color: palette.shaderColor)
        }
        return (list ?? []).filter { pass in
            guard let name = pass.name else { return true }
            return portableFills.shaders[name].map { $0.isEffect || $0.kind == .fill } ?? false
        }
    }

    func losesBlend(_ e: Element, _ c: Canvas) -> Bool {
        var node: Element? = e
        while let x = node, Blend(x.style.blend) == nil { node = x.parent }
        return node != nil && c.mixing !== node
    }
}
