import Foundation

public enum GlassProgramShader: UInt32, CaseIterable, Sendable {
    case body = 1, overlay = 2, controls = 3, pyramid8 = 4, pyramid16 = 5, sdf = 6, opacity = 7, flood = 8
}

public enum GlassProgramEntry: UInt32, CaseIterable, Sendable {
    case glassFrag = 1, tintFrag, rimFrag
    case vibrantFrag, groupFrag, overFrag, clipFrag, displaceFrag, foregroundFrag
    case capture, copyBase, copyBlur, downsample
    case pathCS, blurCS, gradientsCS, roundedCS, clearCS, unionCS, borderCS
    case keepFrag, mixFrag
    case floodInitCS, floodJumpCS, floodFieldCS
    case softenCS, normalsCS

    public var name: String {
        switch self {
        case .glassFrag: "glass_frag"
        case .tintFrag: "tint_frag"
        case .rimFrag: "rim_frag"
        case .vibrantFrag: "vibrant_frag"
        case .groupFrag: "group_frag"
        case .overFrag: "over_frag"
        case .clipFrag: "clip_frag"
        case .displaceFrag: "displace_frag"
        case .foregroundFrag: "foreground_frag"
        case .capture: "lg_capture"
        case .copyBase: "lg_copy_base"
        case .copyBlur: "lg_copy_blur"
        case .downsample: "lg_downsample"
        case .pathCS: "path_cs"
        case .blurCS: "blur_cs"
        case .gradientsCS: "gradients_cs"
        case .roundedCS: "rounded_cs"
        case .clearCS: "clear_cs"
        case .unionCS: "union_cs"
        case .borderCS: "border_cs"
        case .keepFrag: "keep_frag"
        case .mixFrag: "mix_frag"
        case .floodInitCS: "flood_init_cs"
        case .floodJumpCS: "flood_jump_cs"
        case .floodFieldCS: "flood_field_cs"
        case .softenCS: "soften_cs"
        case .normalsCS: "normals_cs"
        }
    }
}

public enum GlassProgramFormat: UInt32, Sendable {
    case rgba8Unorm = 0, rgba16Float = 1, r32Float = 2, r8Unorm = 3

    public var bytesPerTexel: Int {
        switch self {
        case .rgba8Unorm, .r32Float: 4
        case .rgba16Float: 8
        case .r8Unorm: 1
        }
    }
}

public struct GlassProgramTexture: Equatable, Sendable {
    public var width: Int
    public var height: Int
    public var format: GlassProgramFormat
    public var mips: Int = 1
}

public enum GlassProgramTarget: Equatable, Sendable {
    case frame
    case texture(Int, mip: Int)
    case image
}

public enum GlassProgramBinding: Equatable, Sendable {
    case frame
    case texture(Int)
    case textureMip(Int, mip: Int)
    case image(Int)
    case linearSampler
    case uniform([Float])
    case storage([Float])
    case target
}

public enum GlassProgramBlend: UInt32, Sendable {
    case replace = 0, sourceOver = 1
}

public enum GlassProgramAction: Equatable, Sendable {
    case compute(x: Int, y: Int)
    case draw(blend: GlassProgramBlend, first: Int, count: Int, area: [Float]?)
}

public struct GlassProgramStep: Equatable, Sendable {
    public var shader: GlassProgramShader
    public var entry: GlassProgramEntry
    public var target: GlassProgramTarget
    public var action: GlassProgramAction
    public var bindings: [GlassProgramBinding]
}

public struct GlassProgramImage: Equatable, Sendable {
    public enum Content: Equatable, Sendable {
        case pixels([UInt8])
        case steps(textures: [GlassProgramTexture], steps: [GlassProgramStep])
    }

    public var id: UInt64
    public var texture: GlassProgramTexture
    public var content: Content
}

public struct GlassProgram: Equatable, Sendable {
    public static let magic: UInt32 = 0x4c47_4c31
    public static let maxSide = 16384
    public static let maxTextures = 64
    public static let maxImages = 64
    public static let maxSteps = 256
    public static let maxBytes = 64 << 20

    public var bounds: [Float]
    public var textures: [GlassProgramTexture]
    public var images: [GlassProgramImage]
    public var steps: [GlassProgramStep]

    public var isValid: Bool {
        guard bounds.count == 4, bounds.allSatisfy({ $0.isFinite && abs($0) <= 1e6 }), textures.count <= GlassProgram.maxTextures,
              images.count <= GlassProgram.maxImages, steps.count <= GlassProgram.maxSteps, textures.allSatisfy(GlassProgram.usable) else { return false }
        for (i, image) in images.enumerated() {
            guard GlassProgram.usable(image.texture), image.texture.mips == 1 else { return false }
            switch image.content {
            case let .pixels(p):
                guard p.count == image.texture.width * image.texture.height * image.texture.format.bytesPerTexel else { return false }
            case let .steps(own, inner):
                guard own.count <= GlassProgram.maxTextures, inner.count <= GlassProgram.maxSteps, own.allSatisfy(GlassProgram.usable),
                      inner.allSatisfy({ valid($0, textures: own, images: i, inImage: true) }) else { return false }
            }
        }
        return steps.allSatisfy { valid($0, textures: textures, images: images.count, inImage: false) } && byteCount <= GlassProgram.maxBytes
    }

    static func usable(_ t: GlassProgramTexture) -> Bool {
        t.width >= 1 && t.height >= 1 && t.width <= maxSide && t.height <= maxSide && t.mips >= 1 && t.mips <= 15
            && max(t.width, t.height) >> (t.mips - 1) >= 1
    }

    private func valid(_ s: GlassProgramStep, textures: [GlassProgramTexture], images limit: Int, inImage: Bool) -> Bool {
        func level(_ i: Int, _ mip: Int) -> Bool { i >= 0 && i < textures.count && mip >= 0 && mip < textures[i].mips }
        switch s.target {
        case .frame:
            guard !inImage, case let .draw(_, _, _, area) = s.action, area != nil else { return false }
        case let .texture(i, mip):
            guard level(i, mip), textures[i].format != .r8Unorm else { return false }
        case .image:
            guard inImage else { return false }
        }
        switch s.action {
        case let .compute(x, y):
            guard x >= 1, y >= 1, x <= GlassProgram.maxSide, y <= GlassProgram.maxSide else { return false }
        case let .draw(_, first, count, area):
            guard first >= 0, count >= 1, first <= 1024, count <= 1024 else { return false }
            if let area {
                guard area.count == 4, area.allSatisfy({ $0.isFinite && $0 >= 0 && $0 <= Float(GlassProgram.maxSide) }) else { return false }
            }
        }
        guard s.bindings.count <= 16 else { return false }
        return s.bindings.allSatisfy { b in
            switch b {
            case .frame: !inImage
            case let .texture(i): i >= 0 && i < textures.count
            case let .textureMip(i, mip): level(i, mip)
            case let .image(i): i >= 0 && i < limit
            case .linearSampler, .target: true
            case let .uniform(v), let .storage(v): !v.isEmpty && v.count <= 1 << 16
            }
        }
    }

    public var byteCount: Int {
        var n = 32 + textures.count * 16
        for image in images {
            n += 28
            switch image.content {
            case let .pixels(p): n += 4 + (p.count + 3) / 4 * 4
            case let .steps(own, inner): n += 8 + own.count * 16 + inner.reduce(0) { $0 + GlassProgram.byteCount($1) }
            }
        }
        return n + steps.reduce(0) { $0 + GlassProgram.byteCount($1) }
    }

    private static func byteCount(_ s: GlassProgramStep) -> Int {
        var n = 24
        if case .compute = s.action { n += 8 } else { n += 32 }
        n += 4
        for b in s.bindings {
            switch b {
            case .frame, .linearSampler, .target: n += 4
            case .texture, .image: n += 8
            case .textureMip: n += 12
            case let .uniform(v), let .storage(v): n += 8 + v.count * 4
            }
        }
        return n
    }

    public func encoded() -> [UInt8]? {
        guard isValid else { return nil }
        var w = GlassProgramWriter()
        w.bytes.reserveCapacity(byteCount)
        w.word(GlassProgram.magic)
        for v in bounds { w.float(v) }
        w.int(textures.count)
        w.int(images.count)
        w.int(steps.count)
        for t in textures { w.texture(t) }
        for image in images {
            w.word(UInt32(truncatingIfNeeded: image.id))
            w.word(UInt32(truncatingIfNeeded: image.id >> 32))
            w.texture(image.texture)
            switch image.content {
            case let .pixels(p):
                w.int(0)
                w.int(p.count)
                w.bytes.append(contentsOf: p)
                while w.bytes.count % 4 != 0 { w.bytes.append(0) }
            case let .steps(own, inner):
                w.int(1)
                w.int(own.count)
                for t in own { w.texture(t) }
                w.int(inner.count)
                for s in inner { w.step(s) }
            }
        }
        for s in steps { w.step(s) }
        return w.bytes
    }
}

struct GlassProgramWriter {
    var bytes: [UInt8] = []

    mutating func word(_ v: UInt32) {
        for shift in stride(from: 0, to: 32, by: 8) { bytes.append(UInt8(truncatingIfNeeded: v >> UInt32(shift))) }
    }

    mutating func int(_ v: Int) { word(UInt32(truncatingIfNeeded: v)) }
    mutating func float(_ v: Float) { word(v.bitPattern) }

    private mutating func floats(_ values: [Float]) {
        int(values.count)
        var at = bytes.count
        bytes.append(contentsOf: repeatElement(0, count: values.count * 4))
        for value in values {
            let bits = value.bitPattern
            bytes[at] = UInt8(truncatingIfNeeded: bits)
            bytes[at + 1] = UInt8(truncatingIfNeeded: bits >> 8)
            bytes[at + 2] = UInt8(truncatingIfNeeded: bits >> 16)
            bytes[at + 3] = UInt8(truncatingIfNeeded: bits >> 24)
            at += 4
        }
    }

    mutating func texture(_ t: GlassProgramTexture) {
        int(t.width)
        int(t.height)
        word(t.format.rawValue)
        int(t.mips)
    }

    mutating func step(_ s: GlassProgramStep, imageName: ((Int) -> UInt64)? = nil) {
        if case .compute = s.action { int(0) } else { int(1) }
        word(s.shader.rawValue)
        word(s.entry.rawValue)
        switch s.target {
        case .frame: int(0); int(0); int(0)
        case let .texture(i, mip): int(1); int(i); int(mip)
        case .image: int(2); int(0); int(0)
        }
        switch s.action {
        case let .compute(x, y):
            int(x)
            int(y)
        case let .draw(blend, first, count, area):
            word(blend.rawValue)
            int(first)
            int(count)
            int(area == nil ? 0 : 1)
            for v in area ?? [0, 0, 0, 0] { float(v) }
        }
        int(s.bindings.count)
        for b in s.bindings {
            switch b {
            case .frame: int(0)
            case let .texture(i): int(1); int(i)
            case let .textureMip(i, mip): int(2); int(i); int(mip)
            case let .image(i):
                int(3)
                if let imageName {
                    let id = imageName(i)
                    word(UInt32(truncatingIfNeeded: id))
                    word(UInt32(truncatingIfNeeded: id >> 32))
                } else {
                    int(i)
                }
            case .linearSampler: int(4)
            case let .uniform(v): int(5); floats(v)
            case let .storage(v): int(6); floats(v)
            case .target: int(7)
            }
        }
    }
}

private struct GlassProgramReader {
    let bytes: [UInt8]
    var at = 0
    var isShort = false

    mutating func word() -> UInt32 {
        guard at + 4 <= bytes.count else {
            isShort = true
            return 0
        }
        var v: UInt32 = 0
        for i in 0..<4 { v |= UInt32(bytes[at + i]) << UInt32(8 * i) }
        at += 4
        return v
    }

    mutating func int() -> Int { Int(word()) }
    mutating func float() -> Float { Float(bitPattern: word()) }
    mutating func id() -> UInt64 {
        let low = UInt64(word())
        return low | UInt64(word()) << 32
    }

    mutating func list<T>(_ count: Int, _ item: (inout GlassProgramReader) -> T?) -> [T]? {
        guard count <= bytes.count - at else { return nil }
        var out: [T] = []
        out.reserveCapacity(count)
        for _ in 0..<count {
            guard let value = item(&self), !isShort else { return nil }
            out.append(value)
        }
        return out
    }

    mutating func floats() -> [Float]? { list(int()) { $0.float() } }

    mutating func texture() -> GlassProgramTexture? {
        let width = int(), height = int()
        guard let format = GlassProgramFormat(rawValue: word()) else { return nil }
        return GlassProgramTexture(width: width, height: height, format: format, mips: int())
    }

    mutating func binding() -> GlassProgramBinding? {
        switch word() {
        case 0: return .frame
        case 1: return .texture(int())
        case 2:
            let texture = int()
            return .textureMip(texture, mip: int())
        case 3: return .image(int())
        case 4: return .linearSampler
        case 5: return floats().map { .uniform($0) }
        case 6: return floats().map { .storage($0) }
        case 7: return .target
        default: return nil
        }
    }

    mutating func step() -> GlassProgramStep? {
        let kind = word()
        guard let shader = GlassProgramShader(rawValue: word()), let entry = GlassProgramEntry(rawValue: word()) else { return nil }
        let place = word(), index = int(), mip = int()
        let target: GlassProgramTarget = place == 0 ? .frame : place == 1 ? .texture(index, mip: mip) : .image
        let action: GlassProgramAction
        if kind == 0 {
            let x = int()
            action = .compute(x: x, y: int())
        } else {
            guard let blend = GlassProgramBlend(rawValue: word()) else { return nil }
            let first = int(), count = int(), hasArea = word()
            let area = [float(), float(), float(), float()]
            action = .draw(blend: blend, first: first, count: count, area: hasArea == 0 ? nil : area)
        }
        return list(int()) { $0.binding() }.map { GlassProgramStep(shader: shader, entry: entry, target: target, action: action, bindings: $0) }
    }

    mutating func image() -> GlassProgramImage? {
        let id = id()
        guard let texture = texture() else { return nil }
        if word() == 0 {
            let count = int()
            guard count <= bytes.count - at else { return nil }
            let pixels = Array(bytes[at..<at + count])
            at += (count + 3) / 4 * 4
            return GlassProgramImage(id: id, texture: texture, content: .pixels(pixels))
        }
        guard let textures = list(int(), { $0.texture() }), let steps = list(int(), { $0.step() }) else { return nil }
        return GlassProgramImage(id: id, texture: texture, content: .steps(textures: textures, steps: steps))
    }
}

extension GlassProgram {
    init?(decoding bytes: [UInt8]) {
        var r = GlassProgramReader(bytes: bytes)
        guard r.word() == GlassProgram.magic else { return nil }
        let bounds = [r.float(), r.float(), r.float(), r.float()]
        let textureCount = r.int(), imageCount = r.int(), stepCount = r.int()
        guard let textures = r.list(textureCount, { $0.texture() }), let images = r.list(imageCount, { $0.image() }),
              let steps = r.list(stepCount, { $0.step() }) else { return nil }
        self.init(bounds: bounds, textures: textures, images: images, steps: steps)
    }
}
