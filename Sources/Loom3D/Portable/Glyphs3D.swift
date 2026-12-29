import CLoomBridge
import LoomBridge
import Foundation
import LoomCore
import LoomSIMD

struct GlyphGPU {
    var cellFillGrain = F4.zero
    var countSparseInk = F4.zero
    var codes = SIMD4<UInt32>(repeating: 0)
    var extra = F4.zero
    var live = F4.zero
}

struct GlyphMaterial3D: Hashable {
    var glyphs: [UInt8]
    var cell: SIMD2<Float>
    var fill: Float
    var grain: Float
    var sparse: Float
    var ink: Float
    var water = false
    var ripples: [String] = []
    var weight = 0
    var inkFloor: Float = 0
    var cutout: Float = 0
    var live = LiveGlyphs3D()
    var variants: [Variant] = []

    struct Variant: Hashable {
        var key: String
        var glyph: GlyphMaterial3D
    }

    static let maxVariants = 32

    static func materialKey(_ name: String) -> String { ModelMaterial3D.key(name) }

    static let weights = ["regular": 0, "bold": 1, "heavy": 2]

    struct Alphabet {
        let glyphs: String
        let scale: Float
        let fill: Float
        let sparse: Float
    }

    static let maxGlyphs = 16
    static let maxPerScene = 128
    static let baseCell = SIMD2<Float>(0.105, 0.15)
    static let alphabets: [String: Alphabet] = [
        "stone": Alphabet(glyphs: "##ooo+++::", scale: 1, fill: 0.08, sparse: 0),
        "foliage": Alphabet(glyphs: "//\\\\Y", scale: 1.35, fill: 0.045, sparse: 0.28),
        "cloth": Alphabet(glyphs: "======+++", scale: 0.62, fill: 0.08, sparse: 0),
        "metal": Alphabet(glyphs: "===##", scale: 0.62, fill: 0.08, sparse: 0),
        "soil": Alphabet(glyphs: "..,,::'`-~", scale: 1, fill: 0.07, sparse: 0.3),
        "wood": Alphabet(glyphs: "==-=-=|:", scale: 1, fill: 0.08, sparse: 0),
        "skin": Alphabet(glyphs: "::..o", scale: 0.62, fill: 0.3, sparse: 0.15),
    ]

    static func printable(_ s: String) -> [UInt8] {
        Array(s.utf8.filter { $0 >= 32 && $0 < 127 }.prefix(maxGlyphs))
    }

    init(_ record: LoomRecord?, codes: GlyphCodes3D = .ascii) {
        let name = record?["alphabet"]?.asString ?? "stone"
        let preset = Self.alphabets[name]
        var glyphs = preset.map { Self.printable($0.glyphs) } ?? codes.codes(name)
        if glyphs.isEmpty || !glyphs.contains(where: { $0 != 32 }) { glyphs = Self.printable(Self.alphabets["stone"]!.glyphs) }
        self.glyphs = glyphs
        let scale = Scene3DModel.float(record?["scale"], 1).clamped(0.05...20)
        cell = Self.baseCell * (preset?.scale ?? 1) * scale
        fill = Scene3DModel.float(record?["fill"], preset?.fill ?? 0.08).clamped(0...1)
        grain = Scene3DModel.float(record?["grain"], 0.3).clamped(0...1)
        sparse = preset?.sparse ?? 0
        ink = Scene3DModel.float(record?["ink"], 1.35).clamped(0.5...4)
        weight = Self.weights[record?["weight"]?.asString ?? "regular"] ?? 0
        inkFloor = Scene3DModel.float(record?["inkFloor"], 0).clamped(0...1)
        cutout = Scene3DModel.float(record?["cutout"], 0).clamped(0...1)
        live = LiveGlyphs3D(record?["live"])
        if let record, case let .record(map)? = record["alphabets"] {
            var base: [String: Value] = [:]
            for key in record.keys where key != "alphabets" && key != "case" { base[key] = record[key] }
            let names = map.keys.sorted()
            #if DEBUG
            if names.count > Self.maxVariants {
                print("Loom3D: .glyphs(alphabets:) uses at most \(Self.maxVariants) materials, got \(names.count); dropped: \(names.dropFirst(Self.maxVariants).joined(separator: ", "))")
            }
            #endif
            for name in names.prefix(Self.maxVariants) {
                var fields = base
                if case let .record(over)? = map[name] {
                    for key in over.keys { fields[key] = over[key] }
                } else if let alphabet = map[name]?.asString {
                    fields["alphabet"] = .string(alphabet)
                } else {
                    #if DEBUG
                    print("Loom3D: .glyphs(alphabets:) entry \"\(name)\" is neither an alphabet nor a record; it uses the base alphabet")
                    #endif
                    continue
                }
                variants.append(Variant(key: Self.materialKey(name), glyph: GlyphMaterial3D(LoomRecord(fields), codes: codes)))
            }
        }
    }

    func glyph(forMaterial key: String) -> GlyphMaterial3D? {
        variants.first { $0.key == key }?.glyph
    }

    init(water record: LoomRecord?, codes: GlyphCodes3D = .ascii) {
        self.init(record.map { r -> LoomRecord in
            var fields: [String: Value] = [:]
            for key in r.keys { fields[key] = r[key] }
            if fields["alphabet"] == nil { fields["alphabet"] = .string("-") }
            if fields["ink"] == nil { fields["ink"] = .double(1) }
            return LoomRecord(fields)
        } ?? LoomRecord(["alphabet": .string("-"), "ink": .double(1)]), codes: codes)
        water = true
        cell = SIMD2<Float>(0.18, 0.22) * Scene3DModel.float(record?["scale"], 1).clamped(0.05...20)
        sparse = 0
        ripples = (record?["ripples"]?.asList ?? []).compactMap { $0.asString }.filter { !$0.isEmpty }.prefix(Self.maxRipples).map { String($0.prefix(200)) }
    }

    static let maxRipples = 4

    var gpu: GlyphGPU {
        var codes = SIMD4<UInt32>(repeating: 0)
        for (k, g) in glyphs.prefix(Self.maxGlyphs).enumerated() {
            codes[k >> 2] |= UInt32(g) << UInt32((k & 3) * 8)
        }
        return GlyphGPU(cellFillGrain: F4(cell.x, cell.y, fill, grain), countSparseInk: F4(Float(glyphs.count), sparse, ink, Float(weight) + (water ? 4 : 0)), codes: codes, extra: F4(cutout, inkFloor, live.light, 0), live: live.gpu)
    }
}

struct LiveGlyphs3D: Hashable {
    var rate: Float = 0
    var motion: Float = 0
    var wind: Float = 0
    var light: Float = 0

    init() {}

    init(_ value: Value?) {
        guard let value, value != .null, value != .bool(false) else { return }
        rate = 0.15
        motion = 1
        wind = 1
        guard case let .record(r) = value else { return }
        rate = Scene3DModel.float(r["rate"], rate).clamped(0...20)
        motion = Scene3DModel.float(r["motion"], motion).clamped(0...20)
        wind = Scene3DModel.float(r["wind"], wind).clamped(0...20)
        light = Scene3DModel.float(r["light"], 0).clamped(0...20)
    }

    var enabled: Bool { rate > 0 || motion > 0 || wind > 0 || light > 0 }
    var gpu: F4 { F4(rate, motion, wind, enabled ? 1 : 0) }
}

final class GlyphCodes3D {
    static let ascii = GlyphCodes3D(extended: false)
    static let firstExtended = 128
    let extended: Bool
    private(set) var scalars: [UInt32] = []
    private var assigned: [UInt32: UInt8] = [:]
    private(set) var dropped = 0

    init(extended: Bool = true) {
        self.extended = extended
    }

    func codes(_ s: String, limit: Int = GlyphMaterial3D.maxGlyphs) -> [UInt8] {
        var out: [UInt8] = []
        var scanned = 0
        for scalar in s.unicodeScalars {
            scanned += 1
            if out.count >= limit || scanned > LoomGlyphScalars.maxScanned { break }
            let v = scalar.value
            if LoomGlyphScalars.isASCII(v) {
                out.append(UInt8(v))
                continue
            }
            guard extended, LoomGlyphScalars.allowed(v) else { continue }
            if let code = assigned[v] {
                out.append(code)
                continue
            }
            guard scalars.count < LoomGlyphScalars.maxPerScene else {
                dropped += 1
                #if DEBUG
                if dropped == 1 { print("Loom3D: a scene draws at most \(LoomGlyphScalars.maxPerScene) distinct non-ASCII glyphs; U+\(String(v, radix: 16, uppercase: true)) and later ones are left out") }
                #endif
                continue
            }
            let code = UInt8(Self.firstExtended + scalars.count)
            assigned[v] = code
            scalars.append(v)
            out.append(code)
        }
        return out
    }
}

typealias GrassCard = LoomGrassCard

final class GlyphGrass3D {
    static let defaultGlyphs = "/\\|"
    let spec: Value
    let cards: [GrassCard]
    let lo: F3
    let hi: F3
    let sway: Float
    let weight: Int
    let push: [String]
    let pushRadius: Float
    let live: LiveGlyphs3D
    let liveCodes: SIMD4<UInt32>
    let glyphCount: Int
    var upload: AnyObject?

    static func cardBudget(_ trust: LoomTrust) -> Int { loom_grass_budget(trust.rawValue) }

    init(spec: Value, budget: Int, codes: GlyphCodes3D = .ascii) {
        self.spec = spec
        let r: LoomRecord
        if case let .record(rec) = spec { r = rec } else { r = LoomRecord([:]) }
        push = (r["push"]?.asList ?? []).compactMap { $0.asString }.filter { !$0.isEmpty }.prefix(4).map { String($0.prefix(200)) }
        live = LiveGlyphs3D(r["live"])
        var glyphs = codes.codes(r["glyphs"]?.asString ?? Self.defaultGlyphs).filter { $0 > 32 }
        if glyphs.isEmpty { glyphs = Array(Self.defaultGlyphs.utf8) }
        var packed = SIMD4<UInt32>(repeating: 0)
        for (k, g) in glyphs.prefix(16).enumerated() { packed[k >> 2] |= UInt32(g) << UInt32((k & 3) * 8) }
        liveCodes = packed
        glyphCount = min(16, glyphs.count)
        let bytes = LoomRustPacket(spec).bytes
        let field = loom_grass_field(bytes, bytes.count, glyphs, glyphs.count, max(0, budget))
        lo = field.lo.vector
        hi = field.hi.vector
        sway = field.sway
        weight = Int(field.weight)
        pushRadius = field.radius
        var out = [GrassCard](repeating: .init(), count: field.blades.length)
        if let handle = try? LoomBridgeObject(field.blades) {
            let count = out.count
            _ = handle.use { loom_grass_blades($0, &out, count) }
        }
        cards = out
    }
}

final class DustPuffs3D {
    private var handle: LoomBridgeObject?
    private var state = LoomDustState()
    var count: Int { state.count }

    func spawn(at point: F3, color: UInt32, time: Double) {
        if handle == nil { handle = try? LoomBridgeObject(loom_dust_open()) }
        guard let handle else { return }
        state = handle.use { loom_dust_spawn($0, .init(point), color, time) }
    }

    func alive(at time: Double) -> Bool { count > 0 && time < state.end }

    func cards(at time: Double, into out: inout [GrassCard]) {
        guard let handle, alive(at: time) else {
            out.removeAll(keepingCapacity: true)
            return
        }
        if count > out.count { out.append(contentsOf: repeatElement(GrassCard(), count: count - out.count)) }
        let written = handle.use { loom_dust_cards($0, time, &out, count) }
        out.removeLast(out.count - written)
    }
}

struct SwaySpec3D: Equatable {
    var wind = true
    var push: [String] = []
    var radius: Float = 1.2
    var stiffness: Float = 6
    var damping: Float = 0.6
    var amount: Float = 1
    var kick: Value = .null

    static let maxPush = 8

    init?(_ value: Value?) {
        guard let value, value != .null, value != .bool(false) else { return nil }
        guard case let .record(r) = value else { return }
        if let w = r["wind"] { wind = w.isTruthy }
        push = (r["push"]?.asList ?? []).compactMap { $0.asString }.filter { !$0.isEmpty }.prefix(Self.maxPush).map { String($0.prefix(200)) }
        radius = Scene3DModel.float(r["radius"], 1.2).clamped(0.05...20)
        stiffness = Scene3DModel.float(r["stiffness"], 6).clamped(0.5...40)
        damping = Scene3DModel.float(r["damping"], 0.6).clamped(0...2)
        amount = Scene3DModel.float(r["amount"], 1).clamped(0...4)
        kick = r["kick"] ?? .null
    }
}

struct SwayState3D {
    var tilt = SIMD2<Float>.zero
    var velocity = SIMD2<Float>.zero
    var kick: Value = .null
    var kicks: UInt32 = 0
    var active = false

    static let maxTilt: Float = 1.2

    var matrix: M4 {
        let angle = simd_length(tilt)
        guard angle > 1e-5 else { return M3D.identity }
        let axis = simd_normalize(F3(tilt.y, 0, -tilt.x))
        var m = M4(simd_quatf(angle: angle, axis: axis))
        let squash = min(0.2, angle * 0.15)
        m.columns.0 *= 1 + squash * 0.5
        m.columns.1 *= 1 - squash
        m.columns.2 *= 1 + squash * 0.5
        return m
    }

    mutating func step(target: SIMD2<Float>, spec: SwaySpec3D, dt: Float) {
        let steps = min(8, max(1, Int((dt * 120).rounded(.up))))
        let h = dt / Float(steps)
        let w = spec.stiffness
        for _ in 0..<steps {
            let a = (target - tilt) * (w * w) - velocity * (2 * spec.damping * w)
            velocity += a * h
            tilt += velocity * h
        }
        let angle = simd_length(tilt)
        if angle > Self.maxTilt { tilt *= Self.maxTilt / angle }
    }
}

struct GrassLiveGPU {
    var rates = F4.zero
    var codes = SIMD4<UInt32>(repeating: 0)
}

struct MeshFilter3D: Equatable {
    var hide: [String] = []
    var show: [String] = []

    static let maxPatterns = 64

    init?(_ value: Value?) {
        guard case let .record(r)? = value else { return nil }
        func patterns(_ v: Value?) -> [String] {
            (v?.asList ?? (v.flatMap { $0.asString }.map { [Value.string($0)] } ?? [])).compactMap { $0.asString?.lowercased() }.filter { !$0.isEmpty }.prefix(Self.maxPatterns).map { String($0.prefix(200)) }
        }
        hide = patterns(r["hide"])
        show = patterns(r["show"])
        if hide.isEmpty && show.isEmpty { return nil }
    }

    static func matches(_ pattern: String, _ name: String) -> Bool {
        if pattern == "*" { return true }
        if pattern.hasSuffix(".*") { return name.hasPrefix(String(pattern.dropLast())) || name == String(pattern.dropLast(2)) }
        return name == pattern
    }

    func hides(_ name: String) -> Bool {
        let key = name.lowercased()
        guard hide.contains(where: { Self.matches($0, key) }) else { return false }
        return !show.contains(where: { Self.matches($0, key) })
    }
}
