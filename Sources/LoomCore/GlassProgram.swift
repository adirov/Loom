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

    public var bounds: [Float]
    public var textures: [GlassProgramTexture]
    public var images: [GlassProgramImage]
    public var steps: [GlassProgramStep]

    public var isValid: Bool { GlassProgramWords.model(self, 4)?.first == 1 }
    public var byteCount: Int { GlassProgramWords.model(self, 1)?.reversed().reduce(0) { ($0 << 8) | Int($1) } ?? 0 }
    public func encoded() -> [UInt8]? { GlassProgramWords.model(self, 0) }
}
