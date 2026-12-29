import CLoomBridge
import Foundation
import LoomBridge

struct GlassProgramWords {
    private(set) var words: [UInt64] = []
    private var pixels: [UInt8] = []
    private var list = 5
    private(set) var isSound = true

    init() {}

    init(frame: GlassProgramFrame) {
        words.reserveCapacity(384)
        flag(true)
        integers(frame.originPixels)
        integers(frame.size)
        word(0)
    }

    var isEmpty: Bool { words[5] == 0 }

    func build(inspect: Bool = false) -> [UInt8]? {
        let words = inspect ? [2] + self.words : self.words
        let spare: [UInt8] = [0]
        return try? loom_glass_program(words, words.count, pixels.isEmpty ? spare : pixels, pixels.count).bytes()
    }

    mutating func command(_ tag: UInt64) {
        words[list] += 1
        word(tag)
    }

    mutating func openList() -> Int {
        let outer = list
        list = words.count
        word(0)
        return outer
    }

    mutating func closeList(_ outer: Int) { list = outer }

    mutating func word(_ v: UInt64) { words.append(v) }
    mutating func integer(_ v: Int) { word(UInt64(bitPattern: Int64(v))) }
    mutating func integers(_ v: [Int]) { for x in v { integer(x) } }
    mutating func flag(_ v: Bool) { word(v ? 1 : 0) }
    mutating func number(_ v: Double) { word(v.bitPattern) }
    mutating func numbers(_ v: [Double]) { for x in v { number(x) } }
    mutating func point(_ p: CGPoint) { number(Double(p.x)); number(Double(p.y)) }
    mutating func size(_ s: CGSize) { number(Double(s.width)); number(Double(s.height)) }
    mutating func rect(_ r: CGRect) { numbers([Double(r.origin.x), Double(r.origin.y), Double(r.size.width), Double(r.size.height)]) }

    mutating func optional<T>(_ value: T?, _ write: (inout GlassProgramWords, T) -> Void) {
        flag(value != nil)
        if let value { write(&self, value) }
    }

    private var packingUniforms = false

    init(uniformCapacity: Int) {
        packingUniforms = true
        words.reserveCapacity(uniformCapacity)
    }

    func uniforms(_ kind: UInt32, count: Int) -> [Float] {
        var values = [Float](repeating: 0, count: count)
        guard loom_glass_uniforms(kind, words, words.count, &values, count) == LOOM_BRIDGE_DONE else {
            return [Float](repeating: 0, count: count)
        }
        return values
    }

    mutating func components(_ values: [Double], _ count: Int, repeatLast: Bool = false) {
        if !packingUniforms || values.count == count {
            numbers(values)
        } else {
            let pad = repeatLast ? (values.last ?? 0) : 0
            for k in 0..<count { number(k < values.count ? values[k] : pad) }
        }
    }

    private mutating func vector(_ values: [Double]?, _ count: Int) {
        guard let values, !packingUniforms || values.count >= count else { return flag(false) }
        flag(true)
        components(values, count)
    }

    mutating func element(_ e: MetalGlassElement) {
        components(e.frame, 4)
        number(e.cornerRadius)
        flag(e.continuous)
        number(e.gradientOvalization)
        size(e.stretch)
    }

    mutating func inputs(_ i: MetalGlassInputs) {
        let at = words.count
        word(0)
        word(0)
        for n in MetalGlassNumber.allCases {
            guard let v = i.numbers[n] else { continue }
            words[at + n.rawValue / 64] |= 1 << UInt64(n.rawValue % 64)
            number(v)
        }
        vector(i.color("ShadowColorMatrixFillColor"), 4)
        vector(i.color("FaceColorMatrixFillColor"), 4)
        vector(i.color("BleedColorMatrixFillColor"), 4)
        vector(i.shadowOffset, 2)
    }

    mutating func rim(_ r: MetalGlassRim) {
        numbers([r.keyAngle, r.fillAngle, r.keySpread, r.fillSpread, r.keyHeight, r.fillHeight, r.keyAmount, r.fillAmount, r.curvature,
                 r.diffuseAmountScale, r.diffuseHeightScale, r.diffuseSpreadScale])
        components(r.keyColor, 4)
        components(r.fillColor, 4)
        number(r.opacity)
        components(r.matrix, 20)
        number(r.clamp)
    }

    mutating func tint(_ t: MetalGlassTint) {
        components(t.matrix, 20)
        number(t.clamp)
        components(t.distances, 3, repeatLast: true)
        components(t.alphas, 3, repeatLast: true)
        number(t.fillOffset)
        components(t.bezier, 4)
    }

    mutating func foreground(_ f: MetalGlassForeground) {
        numbers([f.refractionAmount, f.refractionHeight, f.refractionOffset, f.refractionAngle, f.aberrationAmount, f.aberrationHeight,
                 f.aberrationOffset, f.aberrationAngle, f.edgeStart, f.edgeEnd, f.edgeOpacityStart, f.edgeOpacityEnd])
    }

    mutating func options(_ o: MetalGlassOptions) {
        let snap = o.captureSnap
        word(snap == "none" ? 0 : snap == "nearest" ? 1 : 2)
        number(snap.hasPrefix("down") ? Double(snap.dropFirst(4)) ?? 1 : 1)
        number(o.pyramidApronK)
        integer(o.pyramidEdgeMode)
        number(o.pyramidReach)
        number(o.pyramidExtraOutset)
        flag(o.pyramidCoversStretch)
        flag(o.pyramidYUp)
        word(o.pyramidCaptureFormat == "8" ? 1 : o.pyramidCaptureFormat == "16f" ? 2 : 0)
        integer(o.pyramidNoBaseMip)
        flag(o.pyramidLossy)
        flag(o.captureLossy)
        flag(o.compressionRule)
        flag(o.drawRim)
        flag(o.drawGlass)
        number(o.headroom)
        number(o.targetGamma)
    }

    mutating func scene(_ s: MetalGlassScene) {
        numbers(s.canvas)
        number(s.scale)
        number(s.backdropScale)
        number(s.marginWidth)
        number(s.smoothness)
        numbers(s.originPx)
        integer(s.elements.count)
        for e in s.elements { element(e) }
        inputs(s.inputs)
        optional(s.rim) { $0.rim($1) }
        optional(s.tint) { $0.tint($1) }
        optional(s.foreground) { $0.foreground($1) }
        optional(s.contentFill) { $0.tint($1) }
        options(s.renderOptions)
        optional(s.shapeTransform) { $0.numbers($1) }
    }

    mutating func glass(_ g: GlassProgramGlass) {
        plan(g.plan)
        let scale = g.plan.root.scale
        switch g.shape {
        case .analytic: word(0)
        case let .path(path, dark):
            word(1)
            flag(dark)
            outline(path, size: path.rect.count == 4 ? MetalGlassPathSDF.pixelSize(width: path.rect[2], height: path.rect[3], scale: scale) : nil)
        case let .group(members, box, smoothness, clamp):
            word(2)
            let shapes = members.map { (rect: CGRect(glassBox: four($0.rect)), shape: CGSize(width: four($0.box)[2], height: four($0.box)[3])) }
            let union = MetalGlassFieldUnion(shapes, rect: CGRect(glassBox: four(box)), smoothness: smoothness, clamp: clamp, scale: scale)
            integer(members.count)
            for (i, member) in members.enumerated() {
                switch member {
                case let .rounded(e, box):
                    word(0)
                    element(e)
                    numbers(box)
                case let .path(path):
                    word(1)
                    outline(path, size: union.map { ($0.parts[i].width, $0.parts[i].height) })
                }
            }
            numbers(box)
            number(smoothness)
            number(clamp)
        }
        optional(g.content) {
            if $1.width <= 0 || $1.height <= 0 || $1.rgba.count != $1.width * $1.height * 4 { $0.isSound = false }
            $0.integer($1.width)
            $0.integer($1.height)
            $0.numbers($1.rect)
            $0.pixels += $1.rgba
        }
        optional(g.foregroundAspect) { $0.number($1) }
        optional(g.opacity) { $0.number($1) }
        integer(g.press.count)
        for p in g.press { press(p) }
        word(UInt64(g.parts.rawValue))
        number(g.outlineBlur)
        optional(g.lit) {
            $0.integer($1.count)
            $0.integers($1)
        }
    }

    private func four(_ box: [Double]) -> [Double] { box.count == 4 ? box : [0, 0, 0, 0] }

    mutating func plan(_ plan: MetalGlassPlan) {
        scene(plan.root)
        numbers(plan.canvas)
        integers(plan.originPixels)
        integers(plan.rootPixels)
        integer(plan.width)
        integer(plan.height)
    }

    private mutating func vertex(_ p: [Double]) {
        guard p.count >= 2 else { number(.nan); number(.nan); return }
        number(p[0])
        number(p[1])
    }

    mutating func path(_ steps: [MetalGlassPathSDF.Step]) {
        words.reserveCapacity(words.count + 1 + steps.count * 3)
        integer(steps.count)
        for step in steps {
            switch step {
            case let .move(a): word(0); vertex(a)
            case let .line(a): word(1); vertex(a)
            case let .quad(a, b): word(2); vertex(a); vertex(b)
            case let .cubic(a, b, c): word(3); vertex(a); vertex(b); vertex(c)
            case .close: word(4)
            }
        }
    }

    mutating func outline(_ o: GlassProgramOutline, size: (width: Int, height: Int)?) {
        path(o.steps)
        numbers(four(o.box))
        numbers(four(o.rect))
        guard let size, MetalGlassPathSDF.needsFlood(o.localSteps, width: size.width, height: size.height),
              let coverage = o.coverage?(size.width, size.height), coverage.count == size.width * size.height else { return flag(false) }
        flag(true)
        integer(size.width)
        integer(size.height)
        pixels += coverage
    }

    mutating func vibrant(_ v: MetalGlassVibrant) {
        for value in v.matrix.prefix(20) { number(value) }
        number(v.clamp)
        number(v.opacity)
        optional(v.shape) { $0.rect($1.0); $0.number($1.1) }
        optional(v.mask) { $0.rect($1) }
        optional(v.clip) { $0.rect($1.0); $0.number($1.1) }
        optional(v.knock) { $0.rect($1.0); $0.number($1.1) }
        optional(v.boxShadow) { $0.point($1.0); $0.number($1.1) }
        optional(v.shadowBaseSide) { $0.number($1) }
        flag(v.offscreen8)
        flag(v.glow)
        flag(v.direct)
        flag(v.floors)
        optional(v.stretch) { $0.size($1) }
    }

    mutating func state(_ s: MetalGlassPress.State) {
        number(s.scale)
        point(s.glowCenter)
        numbers([s.glowSize, s.glowBaseSize, s.glowLimit])
        flag(s.glowIsWhite)
        numbers([s.glowOpacity, s.bigGlowOpacity])
        flag(s.active)
    }

    mutating func press(_ p: GlassProgramPress) {
        state(p.state)
        rect(p.frame)
        number(p.radius)
        flag(p.dark)
        optional(p.highlight) { $0.vibrant($1) }
        optional(p.origin) { $0.point($1) }
        optional(p.stretch) { $0.size($1) }
    }

    mutating func mask(_ mask: GlassProgramMask?) {
        optional(mask) {
            if $1.width <= 0 || $1.height <= 0 || $1.coverage.count != $1.width * $1.height { $0.isSound = false }
            $0.rect($1.rect)
            $0.integer($1.width)
            $0.integer($1.height)
            $0.pixels += $1.coverage
        }
    }

    mutating func canvas(_ canvas: CGSize, scale: Double, gamma: Double) {
        size(canvas)
        number(scale)
        number(gamma)
    }

    mutating func lensState(_ s: MetalGlassSegmentedLens.State) {
        rect(s.rect)
        number(s.p)
        flag(s.lifted)
        integer(s.selected)
        state(s.platter)
        flag(s.animating)
        integer(s.pillLayers)
        flag(s.clonesGrouped)
        size(s.lensScale)
    }
}

extension GlassProgramWords {
    private func model() -> [UInt8]? {
        try? loom_glass_model(words, words.count, pixels.isEmpty ? [0] : pixels, pixels.count).bytes()
    }

    static func model(_ tag: UInt64, _ value: UInt32) -> [UInt8] {
        var w = GlassProgramWords()
        w.word(tag)
        w.word(UInt64(value))
        return w.model() ?? []
    }

    static func model(_ program: GlassProgram, _ tag: UInt64) -> [UInt8]? {
        var w = GlassProgramWords()
        w.word(tag)
        w.floats(program.bounds)
        w.integer(program.textures.count)
        for t in program.textures { w.texture(t) }
        w.integer(program.images.count)
        for image in program.images {
            w.word(image.id)
            w.texture(image.texture)
            switch image.content {
            case let .pixels(data):
                w.flag(false)
                w.integer(data.count)
                w.pixels += data
            case let .steps(textures, steps):
                w.flag(true)
                w.integer(textures.count)
                for t in textures { w.texture(t) }
                w.passes(steps)
            }
        }
        w.passes(program.steps)
        return w.model()
    }

    private mutating func texture(_ texture: GlassProgramTexture) {
        integer(texture.width); integer(texture.height); word(UInt64(texture.format.rawValue)); integer(texture.mips)
    }

    private mutating func floats(_ values: [Float]) {
        integer(values.count)
        for value in values { word(UInt64(value.bitPattern)) }
    }

    private mutating func passes(_ steps: [GlassProgramStep]) {
        integer(steps.count)
        for step in steps {
            word(UInt64(step.shader.rawValue)); word(UInt64(step.entry.rawValue))
            switch step.target {
            case .frame: word(0)
            case let .texture(i, level): word(1); integer(i); integer(level)
            case .image: word(2)
            }
            switch step.action {
            case let .compute(x, y): flag(false); integer(x); integer(y)
            case let .draw(blend, first, count, area):
                flag(true); word(UInt64(blend.rawValue)); integer(first); integer(count); optional(area) { $0.floats($1) }
            }
            integer(step.bindings.count)
            for binding in step.bindings {
                switch binding {
                case .frame: word(0)
                case let .texture(i): word(1); integer(i)
                case let .textureMip(i, mip): word(2); integer(i); integer(mip)
                case let .image(i): word(3); integer(i)
                case .linearSampler: word(4)
                case let .uniform(v): word(5); floats(v)
                case let .storage(v): word(6); floats(v)
                case .target: word(7)
                }
            }
        }
    }
}
