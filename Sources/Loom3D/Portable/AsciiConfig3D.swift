import CLoomBridge
import LoomCore

public typealias SceneGlyph3D = (String, Int, Int, Bool) -> [UInt8]?

public struct Ascii3DConfig: Equatable {
    public static let defaultRamp = " .:-=+*#%@"
    public static let defaultEdges = "|/-\\"
    public static let defaultWater = " .-~=≈"
    public static let defaultGrass = " .,;!|"
    public static let defaultStars = "·+*"
    public static let quietGlyphs = " .,"
    public static let maxRamp = 24
    public static let maxSet = 8
    public static let maxPalette = 16
    public static let cellWidth: ClosedRange<Float> = 4...32
    public static let cellHeight: ClosedRange<Float> = 6...48

    public var cell = SIMD2<Float>(6, 10)
    public var ramp = Ascii3DConfig.defaultRamp
    public var edges = true
    public var edgeGlyphs = Ascii3DConfig.defaultEdges
    public var water = Ascii3DConfig.defaultWater
    public var grass = Ascii3DConfig.defaultGrass
    public var stars: Float = 0
    public var palette: [UInt32] = []
    public var hueShift: Float = 0
    public var fog: SIMD2<Float>? = nil
    public var fogColor: UInt32? = nil
    public var background: UInt32? = nil
    public var horizon: UInt32? = nil
    public var shade: Float = 0.12
    public var exposure: Float = 1
    public var edgeThreshold: Float = 0.15
    public var glow: Float = 1
    public var vignette: Float = 0
    public var animate = true
    public var bold = false
    public var crisp = false
    public var levels = 0
    public var quiet: Float = 0
    public var outline: Float = 0
    public var outlineColor: UInt32? = nil
    public var focus: Float = 0.5
    public var groundDim: Float = 0
    public var aerial: Float = 0
    public var aerialRange: SIMD2<Float>? = nil

    public init() {}

    public init?(_ value: Value?) {
        guard let value else { return nil }
        guard case let .record(r) = value else {
            guard value.isTruthy else { return nil }
            self.init()
            return
        }
        if r["enabled"]?.isTruthy == false { return nil }
        self.init()
        func number(_ key: String) -> Float { Float(r[key]?.asDouble ?? .nan) }
        func pair(_ key: String) -> SIMD2<Float> {
            guard let list = r[key]?.asList, list.count == 2 else { return SIMD2(repeating: .nan) }
            return SIMD2(Float(list[0].asDouble ?? .nan), Float(list[1].asDouble ?? .nan))
        }
        let size = pair("cell"), haze = pair("fog"), range = pair("aerialRange")
        (outline, outlineColor) = Self.outline(r["outline"])
        var values = [size.x, size.y, number("stars"), number("hueShift"), haze.x, haze.y,
                      number("shade"), number("exposure"), number("edgeThreshold"), number("glow"), number("vignette"),
                      number("quiet"), outline, number("focus"), number("groundDim"), number("aerial"), range.x, range.y, number("levels"), number("cell")]
        guard loom_ascii_3d_normalize(&values, values.count) else { return nil }
        apply(values)
        levels = Int(values[18])
        if let s = r["ramp"]?.asString, !s.isEmpty { ramp = String(s.prefix(Self.maxRamp)) }
        if let e = r["edges"] { edges = e.isTruthy }
        if let s = r["edgeGlyphs"]?.asString, s.count == 4 { edgeGlyphs = s }
        if let s = r["water"]?.asString, !s.isEmpty { water = String(s.prefix(Self.maxSet)) }
        if let s = r["grass"]?.asString, !s.isEmpty { grass = String(s.prefix(Self.maxSet)) }
        palette = r["palette"]?.asList?.prefix(Self.maxPalette).map { Scene3DModel.color($0, .max) } ?? []
        fogColor = r["fogColor"].map { Scene3DModel.color($0, 0xFF00_0000) }
        background = r["background"].map { Scene3DModel.color($0, 0xFF00_0000) }
        horizon = r["horizon"].map { Scene3DModel.color($0, 0xFF00_0000) }
        animate = r["animate"]?.isTruthy ?? true
        bold = r["bold"]?.isTruthy ?? false
        crisp = r["crisp"]?.isTruthy ?? false
    }

    private mutating func apply(_ v: [Float]) {
        cell = SIMD2(v[0], v[1])
        (stars, hueShift, shade, exposure, edgeThreshold, glow) = (v[2], v[3], v[6], v[7], v[8], v[9])
        (vignette, quiet, outline, focus, groundDim, aerial) = (v[10], v[11], v[12], v[13], v[14], v[15])
        fog = v[4].isFinite ? SIMD2(v[4], v[5]) : nil
        aerialRange = v[16].isFinite ? SIMD2(v[16], v[17]) : nil
    }

    init?(settings words: [UInt32]) {
        guard words.count >= 28 else { return nil }
        let flags = words[22]
        self.init()
        apply(words.prefix(18).map(Float.init(bitPattern:)))
        var rest = words.dropFirst(24)
        func letters() -> String? {
            guard let count = rest.popFirst(), count <= rest.count else { return nil }
            let scalars = rest.prefix(Int(count)).compactMap(UnicodeScalar.init)
            rest = rest.dropFirst(Int(count))
            return String(String.UnicodeScalarView(scalars))
        }
        guard let ramp = letters(), let edges = letters(), let water = letters(), let grass = letters(), rest.count <= Self.maxPalette, rest.count == flags >> 16 else { return nil }
        (self.ramp, edgeGlyphs, self.water, self.grass, palette) = (ramp, edges, water, grass, Array(rest))
        (self.edges, animate, crisp, bold) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0, flags & 8 != 0)
        fogColor = flags & 64 != 0 ? words[18] : nil
        background = flags & 128 != 0 ? words[19] : nil
        horizon = flags & 256 != 0 ? words[20] : nil
        outlineColor = flags & 512 != 0 ? words[21] : nil
        levels = Int(words[23])
    }

    static func outline(_ v: Value?) -> (Float, UInt32?) {
        guard let v else { return (0, nil) }
        if case .bool(let on) = v { return (on ? 1 : 0, nil) }
        if let d = v.asDouble { return (d.isFinite ? Float(d).clamped(0...1) : 0, nil) }
        if v.asString != nil { return (1, Scene3DModel.color(v, 0xFFFF_FFFF)) }
        if let list = v.asList, list.count == 2, list[0].asString != nil {
            let strength = list[1].asDouble.map { $0.isFinite ? Float($0).clamped(0...1) : 1 } ?? 1
            return (strength, Scene3DModel.color(list[0], 0xFFFF_FFFF))
        }
        return (0, nil)
    }

    var asciiAerialRange: SIMD2<Float> { aerialRange ?? fog ?? SIMD2(12, 60) }
}

struct AsciiGlyphSet: Equatable {
    var ramp: [Character] = []
    var edges: [Character] = []
    var water: [Character] = []
    var grass: [Character] = []
    var stars: [Character] = []
    var quiet: [Character] = Array(Ascii3DConfig.quietGlyphs)

    var all: [Character] { ramp + edges + water + grass + stars + quiet }
    var edgeStart: Int { ramp.count }
    var waterStart: Int { ramp.count + edges.count }
    var grassStart: Int { waterStart + water.count }
    var starStart: Int { grassStart + grass.count }
    var quietStart: Int { starStart + stars.count }
}

extension Ascii3DConfig {
    struct GlyphKey: Equatable {
        var ramp: String
        var edgeGlyphs: String
        var water: String
        var grass: String
        var bold: Bool
    }

    var glyphKey: GlyphKey { GlyphKey(ramp: ramp, edgeGlyphs: edgeGlyphs, water: water, grass: grass, bold: bold) }

    var animatesWithoutNodes: Bool { animate && stars > 0 }
}

extension AsciiGlyphSet {
    init(config: Ascii3DConfig, contains: (Character) -> Bool) {
        func filtered(_ s: String) -> [Character] {
            var out: [Character] = []
            for c in s where contains(c) && !out.contains(c) { out.append(c) }
            return out.isEmpty ? [" "] : out
        }
        self.init()
        ramp = Array(filtered(config.ramp).prefix(Ascii3DConfig.maxRamp))
        edges = config.edgeGlyphs.map { contains($0) ? $0 : " " }
        if edges.count != 4 { edges = Array(Ascii3DConfig.defaultEdges) }
        water = Array(filtered(config.water).prefix(Ascii3DConfig.maxSet))
        grass = Array(filtered(config.grass).prefix(Ascii3DConfig.maxSet))
        stars = Array(filtered(Ascii3DConfig.defaultStars).prefix(4))
    }
}
