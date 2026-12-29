import CLoomBridge
import Foundation
import LoomBridge

private typealias GU = MetalGlassUniforms

public enum MetalGlassHalf {
    public static func round(_ x: Float) -> Float { loom_glass_half(x) }
}

public struct MetalGlassInputs: Hashable {
    public var numbers: MetalGlassNumbers
    private var custom: [String: [Double]]
    private var packed: [Double]?
    public var shadowOffset: [Double]?

    init(numbers: MetalGlassNumbers = [:], colors: [String: [Double]] = [:], shadowOffset: [Double]? = nil) {
        (self.numbers, custom, self.shadowOffset) = (numbers, colors, shadowOffset)
    }

    fileprivate init(recipe: [Double]) {
        let k = MetalGlassNumber.names.count + 2
        self.init(numbers: MetalGlassNumbers(recipe: recipe), shadowOffset: Int(recipe[k]) & 8 == 0 ? nil : [recipe[k+13], recipe[k+14]])
        packed = recipe
    }

    public var colors: [String: [Double]] {
        get {
            guard packed != nil else { return custom }
            var result: [String: [Double]] = [:]
            for key in ["ShadowColorMatrixFillColor", "FaceColorMatrixFillColor", "BleedColorMatrixFillColor"] { result[key] = color(key) }
            return result
        }
        set { custom = newValue; packed = nil }
    }

    public static func == (a: Self, b: Self) -> Bool { a.numbers == b.numbers && a.colors == b.colors && a.shadowOffset == b.shadowOffset }
    public func hash(into hasher: inout Hasher) { hasher.combine(numbers); hasher.combine(colors); hasher.combine(shadowOffset) }

    private static let defaults = MetalGlassRecipe.read([0], count: MetalGlassNumber.names.count)
    public static let serverDefaults = Dictionary(uniqueKeysWithValues: zip(MetalGlassNumber.names, defaults).filter { $0.0 != "KeyFillHighlightSpreadSDR" })

    public func has(_ key: String) -> Bool { numbers[key] != nil }

    public func num(_ key: String) -> Double { MetalGlassNumber(name: key).map { num($0) } ?? 0 }

    func num(_ number: MetalGlassNumber) -> Double {
        if let v = numbers[number] { return v }
        if number == .keyFillHighlightSpreadSDR { return num(.keyFillHighlightSpread) }
        return Self.defaults[number.rawValue]
    }

    public func color(_ key: String) -> [Double]? {
        guard let v = packed else { return custom[key] }
        let i: Int
        switch key {
        case "ShadowColorMatrixFillColor": i = 0
        case "FaceColorMatrixFillColor": i = 1
        case "BleedColorMatrixFillColor": i = 2
        default: return nil
        }
        let k = MetalGlassNumber.names.count + 2, start = k + 1 + i * 4
        return Int(v[k]) & (1 << i) == 0 ? nil : Array(v[start ..< start + 4])
    }

    public subscript(key: String) -> Double {
        get { num(key) }
        set { numbers[key] = newValue }
    }
}

public struct MetalGlassElement: Hashable {
    public var frame: [Double]
    public var cornerRadius: Double
    public var continuous: Bool
    public var gradientOvalization: Double
    public var stretch = CGSize(width: 1, height: 1)

    public init(frame: [Double], cornerRadius: Double, continuous: Bool = true, gradientOvalization: Double = 0.5) {
        self.frame = frame
        self.cornerRadius = cornerRadius
        self.continuous = continuous
        self.gradientOvalization = gradientOvalization
    }

    public var isStretched: Bool { stretch.width > 0 && stretch.height > 0 && stretch != CGSize(width: 1, height: 1) }
}

public struct MetalGlassRim: Hashable {
    public var keyAngle: Double = 0
    public var fillAngle: Double = .pi
    public var keySpread: Double = 1.4944381720201447
    public var fillSpread: Double = 1.4944381720201447
    public var keyHeight: Double = 1
    public var fillHeight: Double = 1
    public var keyAmount: Double = 0.5
    public var fillAmount: Double = 0.5
    public var curvature: Double = 0.75
    public var diffuseAmountScale: Double = 0.15
    public var diffuseHeightScale: Double = 8
    public var diffuseSpreadScale: Double = 0.65
    public var keyColor: [Double] = [1, 1, 1, 1]
    public var fillColor: [Double] = [1, 1, 1, 1]
    public var opacity: Double = 1
    public var matrix: [Double] = [1.1202, -0.1894, -0.019, 0, 0.1471, -0.0563, 0.9871, -0.0191, 0, 0.1471,
                                   -0.0563, -0.1893, 1.1574, 0, 0.1471, 0, 0, 0, 1, 0]
    public var clamp: Double = 1
}

public struct MetalGlassTint: Hashable {
    public var matrix: [Double]
    public var clamp: Double = 1.2
    public var distances: [Double] = [-1, 0, 10]
    public var alphas: [Double] = [1, 1, 0]
    public var fillOffset: Double = -0.5
    public var bezier: [Double] = [0.60938, 0.00663, 0.47124, 0.99115]
}

public struct MetalGlassForeground: Hashable {
    public var refractionAmount: Double = -150
    public var refractionHeight: Double = 100
    public var refractionOffset: Double = -10
    public var refractionAngle: Double = 0
    public var aberrationAmount: Double = -15
    public var aberrationHeight: Double = 20
    public var aberrationOffset: Double = 0
    public var aberrationAngle: Double = 0
    public var edgeStart: Double = -4.5
    public var edgeEnd: Double = -3
    public var edgeOpacityStart: Double = 0
    public var edgeOpacityEnd: Double = 1

    public static func contentDisplacement(depth: Double) -> MetalGlassForeground {
        var f = MetalGlassForeground.contentLensing
        f.refractionAmount = -depth
        f.refractionHeight = max(depth, 0.001)
        f.refractionOffset = 0
        f.aberrationAmount = 0
        return f
    }

    public static var contentLensing: MetalGlassForeground {
        var f = MetalGlassForeground()
        f.refractionAmount = -16
        f.refractionHeight = 16
        f.refractionOffset = -3.3
        f.refractionAngle = 0
        f.aberrationAmount = -5
        f.aberrationHeight = 6.6
        f.aberrationOffset = 0
        f.aberrationAngle = Double.pi / 2
        f.edgeStart = 0
        f.edgeEnd = 0
        f.edgeOpacityStart = 0
        f.edgeOpacityEnd = 1
        return f
    }

    public static func contentOffscreen(glassPixels r: [Double]) -> [Int] {
        let x0 = Int(r[0].rounded(.down)) - 23, y0 = Int(r[1].rounded(.down)) - 23
        let w = Int(r[2].rounded(.up)) + 46, h = Int(r[3].rounded(.up)) + 46
        return [x0, y0, (w + 63) / 64 * 64, (h + 63) / 64 * 64]
    }

    public static var none: MetalGlassForeground {
        var f = MetalGlassForeground()
        f.refractionAmount = 0
        f.aberrationAmount = 0
        f.edgeStart = 0; f.edgeEnd = 0; f.edgeOpacityStart = 0; f.edgeOpacityEnd = 0
        return f
    }
}

public struct MetalGlassOptions: Hashable {
    public var pyramid: String = "diamond13"
    public var captureSnap: String = "down"
    public var pyramidApronK: Double = 3.0.squareRoot()
    public var pyramidEdgeMode: Int = 2
    public var pyramidReach: Double = 2
    public var pyramidExtraOutset: Double = 0
    public var pyramidCoversStretch = false
    public var pyramidYUp: Bool = true
    public var pyramidCaptureFormat: String = "auto"
    public var pyramidNoBaseMip: Int = -1
    public var pyramidLossy: Bool = true
    public var captureLossy: Bool = false
    public var compressionRule: Bool = true
    public var drawRim: Bool = true
    public var drawGlass: Bool = true
    public var headroom: Double = 1
    public var targetGamma: Double = 2.2
}

public struct MetalGlassScene: Hashable {
    public var name: String
    public var canvas: [Double] = [400, 300]
    public var scale: Double = 2
    public var backdropScale: Double = 0.5
    public var marginWidth: Double
    public var smoothness: Double = 8
    public var elements: [MetalGlassElement]
    public var inputs: MetalGlassInputs
    public var rim: MetalGlassRim? = MetalGlassRim()
    public var tint: MetalGlassTint?
    public var foreground: MetalGlassForeground?
    public var contentFill: MetalGlassTint?
    public var renderOptions: MetalGlassOptions = MetalGlassOptions()
    public var shapeTransform: [Double]?
    public var originPx: [Double] = [0, 0]

    public var shadowReach: Double {
        guard inputs.num(.shadowOpacity) > 0 else { return 0 }
        return 2 * inputs.num(.shadowRadius) + (inputs.shadowOffset?.map(abs).max() ?? 0)
    }

    fileprivate var frameBounds: LoomGlassFrame {
        let frames = elements.count == 1 && elements[0].frame.count == 4 ? elements[0].frame : elements.flatMap { $0.frame.prefix(4) }
        return loom_glass_union(frames, frames.count)
    }

    public var unionFrame: [Double] {
        let r = frameBounds
        return [r.x, r.y, r.width, r.height]
    }

    public func offset(by dx: Double, _ dy: Double, canvas size: [Double]) -> MetalGlassScene {
        var s = self
        s.canvas = size
        s.elements = elements.map { e in
            var m = e
            m.frame = [e.frame[0] - dx, e.frame[1] - dy, e.frame[2], e.frame[3]]
            return m
        }
        if let X = shapeTransform, X.count == 4 { s.shapeTransform = [X[0] - dx, X[1] - dy, X[2], X[3]] }
        return s
    }
}

public struct MetalGlassRecipe: Equatable {
    public enum Style: String { case regular, clear }

    public var dark: Bool = false
    public var style: Style = .regular
    public var keyWindow: Bool = true
    public var subdued: Bool = false
    public var interacting: Bool = false
    public var tint: MetalGlassTint?
    public var smoothness: Double = 8
    public var elevation: Double?

    private static let inputCount = MetalGlassNumber.names.count + 17

    fileprivate static func read(_ input: [Double], count: Int) -> [Double] {
        var output = [Double](repeating: 0, count: count)
        precondition(loom_glass_recipe(input, input.count, &output, count) == LOOM_BRIDGE_DONE)
        return output
    }

    private func parameters(scale: Double, value: Double) -> [Double] {
        [dark ? 1 : 0, style == .clear ? 1 : 0, keyWindow ? 1 : 0, subdued ? 1 : 0,
         interacting ? 1 : 0, elevation == nil ? 0 : 1, elevation ?? 0, scale, value]
    }

    private static func tint(_ v: [Double], at i: Int) -> MetalGlassTint {
        MetalGlassTint(matrix: Array(v[i..<i+20]), clamp: v[i+20], alphas: Array(v[i+22...i+24]), fillOffset: v[i+21])
    }

    public static func edgeHighlight(scale: Double) -> Double { loom_glass_edge_highlight(scale) }

    public static func systemBlueTint(dark: Bool, alpha: Double = 1) -> MetalGlassTint {
        tint(read([dark ? 1 : 0, alpha], count: 25), at: 0)
    }

    public func inputs(m: Double, scale: Double = 2) -> MetalGlassInputs {
        MetalGlassInputs(recipe: Self.read(parameters(scale: scale, value: m), count: Self.inputCount))
    }

    public func scene(name: String = "recipe", canvas: [Double] = [400, 300], scale: Double = 2,
                      elements frames: [(frame: [Double], cornerRadius: Double)], layerScale: Double = 1) -> MetalGlassScene {
        var args = parameters(scale: scale, value: layerScale)
        args.reserveCapacity(10 + 2 * frames.count)
        args.append(tint?.fillOffset ?? 0)
        for (frame, _) in frames { args.append(frame[2]); args.append(frame[3]) }
        let k = Self.inputCount, v = Self.read(args, count: k + 53)
        let elements = frames.map { MetalGlassElement(frame: $0.frame, cornerRadius: $0.cornerRadius, continuous: true, gradientOvalization: v[k+2]) }
        var rim = MetalGlassRim()
        rim.keySpread = v[k+3]
        rim.fillSpread = v[k+4]
        rim.opacity = v[k+5]
        rim.matrix = Array(v[k+6...k+25])
        var scene = MetalGlassScene(name: name, canvas: canvas, scale: scale, backdropScale: v[k+1], marginWidth: v[k],
                                    smoothness: smoothness, elements: elements, inputs: MetalGlassInputs(recipe: v), rim: rim, tint: tint)
        scene.tint?.fillOffset = v[k+26]
        if v[k+27] != 0 { scene.contentFill = Self.tint(v, at: k + 28) }
        return scene
    }
}

public enum MetalGlassUniforms {
    private static let layout: (count: Int, maxElements: Int, fields: [(String, Int)]) = {
        var input = LoomRustReader((try? loom_glass_layout().bytes()) ?? [])
        guard let count = input.count(), let max = input.count(), let fields = input.items(minimum: 8, { row -> (String, Int)? in
            guard let name = row.utf8(), let offset = row.count() else { return nil }
            return (name, offset)
        }) else { preconditionFailure() }
        return (count, max, fields)
    }()

    public static let count = layout.count
    public static let maxElements = layout.maxElements
    public static let fields = layout.fields
    private static let offsets = Dictionary(uniqueKeysWithValues: fields)
    public static let displacement_mat = offsets["displacement_mat"]!
    public static let inner_refraction_amount = offsets["inner_refraction_amount"]!
    public static let inner_refraction_inv_height = offsets["inner_refraction_inv_height"]!
    public static let outer_refraction_amount = offsets["outer_refraction_amount"]!
    public static let outer_refraction_inv_height = offsets["outer_refraction_inv_height"]!
    public static let refraction_threshold0 = offsets["refraction_threshold0"]!
    public static let refraction_threshold1 = offsets["refraction_threshold1"]!
    public static let blur_radius = offsets["blur_radius"]!
    public static let edge_bleed_blur_radius = offsets["edge_bleed_blur_radius"]!
    public static let edge_bleed_amount = offsets["edge_bleed_amount"]!
    public static let edge_bleed_inv_height = offsets["edge_bleed_inv_height"]!
    public static let shadow_amount = offsets["shadow_amount"]!
    public static let shadow_inv_height = offsets["shadow_inv_height"]!
    public static let shadow_offset = offsets["shadow_offset"]!
    public static let shadow_blur_radius = offsets["shadow_blur_radius"]!
    public static let shadow_inv_radius = offsets["shadow_inv_radius"]!
    public static let face_cm0 = offsets["face_cm0"]!
    public static let bleed_cm0 = offsets["bleed_cm0"]!
    public static let shadow_cm0 = offsets["shadow_cm0"]!
    public static let shadow_contribution = offsets["shadow_contribution"]!
    public static let shadow_face_opacity = offsets["shadow_face_opacity"]!
    public static let blur_alpha0 = offsets["blur_alpha0"]!
    public static let blur_dist0 = offsets["blur_dist0"]!
    public static let edge_bleed_dist0 = offsets["edge_bleed_dist0"]!
    public static let edge_bleed_dist1 = offsets["edge_bleed_dist1"]!
    public static let edge_bleed_opacity = offsets["edge_bleed_opacity"]!
    public static let face_opacity = offsets["face_opacity"]!
    public static let bleed_darken = offsets["bleed_darken"]!
    public static let shadow_dist_offset = offsets["shadow_dist_offset"]!
    public static let shadow_opacity = offsets["shadow_opacity"]!
    public static let refraction_opacity = offsets["refraction_opacity"]!
    public static let holding_tone_opacity = offsets["holding_tone_opacity"]!
    public static let sdr_shadow_dist0 = offsets["sdr_shadow_dist0"]!
    public static let sdr_shadow_inv = offsets["sdr_shadow_inv"]!
    public static let ring_shadow_offset = offsets["ring_shadow_offset"]!
    public static let ring_shadow_stroke_width = offsets["ring_shadow_stroke_width"]!
    public static let ring_shadow_radius = offsets["ring_shadow_radius"]!
    public static let ring_shadow_opacity = offsets["ring_shadow_opacity"]!
    public static let ring_shadow_mask = offsets["ring_shadow_mask"]!
    public static let key_fill_highlight_dir = offsets["key_fill_highlight_dir"]!
    public static let key_fill_highlight_height = offsets["key_fill_highlight_height"]!
    public static let key_fill_highlight_spread = offsets["key_fill_highlight_spread"]!
    public static let key_fill_highlight_amount = offsets["key_fill_highlight_amount"]!
    public static let key_fill_highlight_effect_offset = offsets["key_fill_highlight_effect_offset"]!
    public static let key_fill_highlight_color_bias = offsets["key_fill_highlight_color_bias"]!
    public static let blur_fill_blur_radius = offsets["blur_fill_blur_radius"]!
    public static let blur_fill_lighten_opacity = offsets["blur_fill_lighten_opacity"]!
    public static let blur_fill_darken_opacity = offsets["blur_fill_darken_opacity"]!
    public static let blur_fill_normal_opacity = offsets["blur_fill_normal_opacity"]!
    public static let aberration_amount = offsets["aberration_amount"]!
    public static let aberration_dir = offsets["aberration_dir"]!
    public static let inv_aberration_height = offsets["inv_aberration_height"]!
    public static let aberration_offset = offsets["aberration_offset"]!
    public static let sdr_white_value = offsets["sdr_white_value"]!
    public static let clamp_limit = offsets["clamp_limit"]!
    public static let face_color_matrix_max_luma_complement = offsets["face_color_matrix_max_luma_complement"]!
    public static let preserve_hue = offsets["preserve_hue"]!
    public static let blur_fill_enabled = offsets["blur_fill_enabled"]!
    public static let stroke_mode = offsets["stroke_mode"]!
    public static let highlight_extension = offsets["highlight_extension"]!
    public static let wants_highlight_bias_correction = offsets["wants_highlight_bias_correction"]!
    public static let sdf_arg = offsets["sdf_arg"]!
    public static let sdf_tr = offsets["sdf_tr"]!
    public static let sdf_arg2 = offsets["sdf_arg2"]!
    public static let flag_c = offsets["flag_c"]!
    public static let flag_r = offsets["flag_r"]!
    public static let flag_e = offsets["flag_e"]!
    public static let edr_scale = offsets["edr_scale"]!
    public static let shape_center = offsets["shape_center"]!
    public static let capture_origin = offsets["capture_origin"]!
    public static let points_to_texels = offsets["points_to_texels"]!
    public static let device_scale = offsets["device_scale"]!
    public static let element_count = offsets["element_count"]!
    public static let smoothness = offsets["smoothness"]!
    public static let canvas_size = offsets["canvas_size"]!
    public static let origin_px = offsets["origin_px"]!
    public static let elements = offsets["elements"]!
    public static let elementStride = offsets["element_stride"]!
    public static let shape_xform = offsets["shape_xform"]!
    public static let backdrop_clarity = offsets["backdrop_clarity"]!
}

public struct MetalGlassCapture: Hashable {
    public var originPoints: [Double]
    public var width: Int
    public var height: Int
    public var texelsPerPoint: Double

    public init(originPoints: [Double], width: Int, height: Int, texelsPerPoint: Double) {
        self.originPoints = originPoints
        self.width = width
        self.height = height
        self.texelsPerPoint = texelsPerPoint
    }

    public init(scene: MetalGlassScene) {
        let snap = scene.renderOptions.captureSnap
        self.init(loom_glass_capture(scene.frameBounds, scene.marginWidth, scene.backdropScale * scene.scale, snap, snap.utf8.count))
    }

    fileprivate init(_ capture: LoomGlassCapture) {
        self.init(originPoints: [capture.origin.x, capture.origin.y], width: capture.width, height: capture.height, texelsPerPoint: capture.texels)
    }
}

public struct MetalGlassVariant: Equatable {
    public var c: Bool
    public var r: Bool
    public var e: Bool

    public var name: String {
        var bytes = [UInt8](repeating: 0, count: 16)
        let n = loom_glass_variant(c, r, e, &bytes, bytes.count)
        return String(decoding: bytes.prefix(n), as: UTF8.self)
    }
}

public struct MetalGlassColorMatrix: Equatable {
    public var rows: [[Double]]

    public static let identity = MetalGlassColorMatrix(rows: [[1, 0, 0, 0, 0], [0, 1, 0, 0, 0], [0, 0, 1, 0, 0]])

    public static let luma: [Double] = [0.2126, 0.7152, 0.0722]

    static func composite(white: Double, black: Double, saturation: Double, fill: [Double]?)
        -> (first: SIMD8<Double>, second: SIMD8<Double>, third: SIMD8<Double>) {
        var input = [white, black, saturation]
        if let fill, fill.count >= 4 { input.append(contentsOf: fill.prefix(4)) }
        var rows = [Double](repeating: 0, count: 24)
        guard loom_glass_composite(input, input.count, &rows, 24) == LOOM_BRIDGE_DONE else { return (.zero, .zero, .zero) }
        return (SIMD8(rows[0..<8]), SIMD8(rows[8..<16]), SIMD8(rows[16..<24]))
    }
}

public enum MetalGlassPacker {
    public static func shadowVibrancyContribution(_ i: MetalGlassInputs) -> Double {
        loom_glass_shadow_vibrancy(i.num(.shadowOpacity), i.num(.shadowVibrancyContribution))
    }

    public static func blurFillOpacities(_ i: MetalGlassInputs) -> (lighten: Double, darken: Double, normal: Double) {
        let v = loom_glass_blur_fill(i.num(.blurFillLightenOpacity), i.num(.blurFillDarkenOpacity), i.num(.blurFillNormalOpacity))
        return (v.lighten, v.darken, v.normal)
    }

    public static func flags(_ i: MetalGlassInputs) -> MetalGlassVariant {
        var w = GlassProgramWords(uniformCapacity: 96)
        w.inputs(i)
        let v = w.uniforms(LOOM_GLASS_FLAGS, count: 3)
        return MetalGlassVariant(c: v[0] != 0, r: v[1] != 0, e: v[2] != 0)
    }

    public static func hdrFactor(_ i: MetalGlassInputs, headroom: Double) -> Double {
        loom_glass_hdr_scale(i.num(.maxHeadroom), headroom)
    }

    public static func sdfArgs(_ e: MetalGlassElement) -> (arg: [Float], tr: [Float], arg2: [Float]) {
        var w = GlassProgramWords(uniformCapacity: 9)
        w.element(e)
        let v = w.uniforms(LOOM_GLASS_SDF, count: 12)
        return (Array(v[..<4]), Array(v[4..<8]), Array(v[8...]))
    }

    public static func pack(scene: MetalGlassScene, capture: MetalGlassCapture) -> [Float] {
        let elements = scene.elements.prefix(GU.maxElements)
        var w = GlassProgramWords(uniformCapacity: 112 + elements.count * 9)
        w.integer(elements.count)
        for e in elements { w.element(e) }
        w.inputs(scene.inputs)
        w.components(scene.canvas, 2)
        w.components(scene.originPx, 2)
        w.number(scene.scale)
        w.number(scene.smoothness)
        w.number(scene.renderOptions.headroom)
        w.number(scene.renderOptions.targetGamma)
        w.optional(scene.shapeTransform?.count == 4 ? scene.shapeTransform : nil) { $0.numbers($1) }
        w.components(capture.originPoints, 2)
        w.integer(capture.width)
        w.integer(capture.height)
        w.number(capture.texelsPerPoint)
        return w.uniforms(LOOM_GLASS_PANEL, count: GU.count)
    }
}

public enum MetalGlassTintPacker {
    public static func pack(_ t: MetalGlassTint, gamma: Double = 1, offscreen8: Bool = false) -> [Float] {
        var w = GlassProgramWords(uniformCapacity: 34)
        w.tint(t)
        w.number(gamma)
        w.flag(offscreen8)
        return w.uniforms(LOOM_GLASS_TINT, count: 36)
    }
}

public enum MetalGlassForegroundPacker {
    public static func pack(_ f: MetalGlassForeground, scale: Double, width: Int, height: Int) -> [Float] {
        pack(f, scale: scale, width: width, height: height, aspect: nil)
    }

    static func values(_ f: MetalGlassForeground, scale: Double, width: Int, height: Int, aspect: Double?, content: CGRect?) -> [Float] {
        var w = GlassProgramWords(uniformCapacity: 20)
        w.foreground(f)
        w.number(scale)
        w.integer(width)
        w.integer(height)
        w.optional(content) { $0.rect($1) }
        if content == nil { w.optional(aspect) { $0.number($1) } }
        return w.uniforms(LOOM_GLASS_FOREGROUND, count: 22)
    }
}

public enum MetalGlassRimPacker {
    public static func pack(_ r: MetalGlassRim, effectOffset: Double = 0, gamma: Double = 1) -> [Float] {
        var w = GlassProgramWords(uniformCapacity: 44)
        w.rim(r)
        w.number(effectOffset)
        w.number(gamma)
        return w.uniforms(LOOM_GLASS_RIM, count: 52)
    }
}

private extension LoomGlassPixels {
    var pair: [Int] { [x, y] }
}

public struct MetalGlassPyramidPlan: Equatable {
    private var raw: LoomGlassPyramid

    public static func == (a: Self, b: Self) -> Bool { loom_glass_pyramid_equal(a.raw, b.raw) }

    public var c: Double { get { raw.c } set { raw.c = newValue } }
    public var cpx: Double { get { raw.cpx } set { raw.cpx = newValue } }
    public var downsampleCapture: Bool { get { raw.downsampleCapture } set { raw.downsampleCapture = newValue } }
    public var yUp: Bool { get { raw.yUp } set { raw.yUp = newValue } }
    public var windowTexels: [Int] { get { [raw.windowTexels.0, raw.windowTexels.1] } set { raw.windowTexels = (newValue[0], newValue[1]) } }
    public var capOrigin: [Int] { get { [raw.capOrigin.0, raw.capOrigin.1] } set { raw.capOrigin = (newValue[0], newValue[1]) } }
    public var capSize: [Int] { get { [raw.capSize.0, raw.capSize.1] } set { raw.capSize = (newValue[0], newValue[1]) } }
    public var l0Origin: [Int] { get { [raw.l0Origin.0, raw.l0Origin.1] } set { raw.l0Origin = (newValue[0], newValue[1]) } }
    public var dst0: [Int] { get { [raw.dst0.0, raw.dst0.1] } set { raw.dst0 = (newValue[0], newValue[1]) } }
    public var noBaseMip: Bool { get { raw.noBaseMip } set { raw.noBaseMip = newValue } }
    public var mips: Int { get { raw.mips } set { raw.mips = newValue } }
    public var nTop: Int { get { raw.nTop } set { raw.nTop = newValue } }
    public var radiusL0: Double { get { raw.radiusL0 } set { raw.radiusL0 = newValue } }
    public var apron: Double { get { raw.apron } set { raw.apron = newValue } }
    public var grid: Int { get { raw.grid } set { raw.grid = newValue } }
    public var captureHalf: Bool { get { raw.captureHalf } set { raw.captureHalf = newValue } }
    public var extent: [Double] { get { [raw.extent.0, raw.extent.1] } set { raw.extent = (newValue[0], newValue[1]) } }

    public var skipsPyramid: Bool { loom_glass_skips_pyramid(raw) }
    public var pyramidBounds: [Int] { loom_glass_pyramid_bounds(raw).pair }
    public var captureLossyByRule: Bool { loom_glass_capture_lossy_by_rule(raw) }
    public var pyramidLossyByRule: Bool { loom_glass_pyramid_lossy_by_rule(raw) }
    public var texCoordBase: [Int] { loom_glass_tex_coord_base(raw).pair }
    public var capOriginCanvas: [Int] { loom_glass_cap_origin_canvas(raw).pair }
    public var l0OriginCanvas: [Int] { loom_glass_l0_origin_canvas(raw).pair }
    public var storedSize: [Int] { loom_glass_stored_size(raw).pair }
    public var geometry: MetalGlassCapture { MetalGlassCapture(loom_glass_geometry(raw)) }
    public static func lossyBounds(_ b: [Int]) -> Bool { loom_glass_lossy(b[0], b[1]) }

    public static func maxBlurRadiusPoints(_ i: MetalGlassInputs) -> Double {
        let n = i.numbers
        return loom_glass_max_blur(n.values, n.values.count, n.low, n.high)
    }

    public init(scene: MetalGlassScene) {
        let opts = scene.renderOptions, n = scene.inputs.numbers
        let shape = scene.shapeTransform.flatMap { v in
            v.count == 4 ? LoomGlassFrame(x: v[0], y: v[1], width: v[2], height: v[3]) : nil
        }
        let request = LoomGlassPyramidRequest(frame: scene.frameBounds, shape: shape ?? LoomGlassFrame(),
            canvas: LoomGlassPair(x: scene.canvas[0], y: scene.canvas[1]), scale: scene.scale, backdrop: scene.backdropScale,
            margin: scene.marginWidth, apron: opts.pyramidApronK, reach: opts.pyramidReach, outset: opts.pyramidExtraOutset,
            noBase: opts.pyramidNoBaseMip, yUp: opts.pyramidYUp, stretch: opts.pyramidCoversStretch)
        let format = opts.pyramidCaptureFormat
        raw = loom_glass_pyramid(request, format, format.utf8.count, n.values, n.values.count, n.low, n.high)
    }
}
