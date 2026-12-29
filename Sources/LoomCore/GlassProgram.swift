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

    private static let names = allCases.map { String(decoding: GlassProgramWords.model(2, $0.rawValue), as: UTF8.self) }
    public var name: String { Self.names[Int(rawValue - 1)] }
}

public enum GlassProgramFormat: UInt32, Sendable {
    case rgba8Unorm = 0, rgba16Float = 1, r32Float = 2, r8Unorm = 3

    public var bytesPerTexel: Int { Int(GlassProgramWords.model(3, rawValue).first ?? 0) }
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

    public var isValid: Bool { GlassProgramWords.model(self, 4)?.first == 1 }
    public var byteCount: Int { GlassProgramWords.model(self, 1)?.reversed().reduce(0) { ($0 << 8) | Int($1) } ?? 0 }
    public func encoded() -> [UInt8]? { GlassProgramWords.model(self, 0) }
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
