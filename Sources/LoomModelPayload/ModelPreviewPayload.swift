import Foundation
import LoomWireBytes
import LoomSIMD

public enum ModelPreviewPayloadError: Error, Equatable {
    case malformed
    case limitExceeded
    case empty
}

public struct ModelPreviewPayload: Equatable {
    public static let maxPositionMagnitude: Float = 1e9

    public enum Lighting: UInt32 {
        case blinn = 0
        case physicallyBased = 1
        case lambert = 2
        case phong = 3
        case constant = 4
    }

    public struct Mesh: Equatable {
        public var positions: [Float]
        public var normals: [Float]
        public var texcoords: [Float]
        public var indices: [UInt32]
        public var material: Int32
        public var jointIndices: [UInt16]
        public var jointWeights: [Float]
        public var name: String
        public var cards: [Float]
        public var colors: [UInt8]
        public var morphTargets: [MorphTarget]
        public var morphWeights: [Float]

        public init(
            positions: [Float],
            normals: [Float],
            texcoords: [Float],
            indices: [UInt32],
            material: Int32,
            jointIndices: [UInt16] = [],
            jointWeights: [Float] = [],
            name: String = "",
            cards: [Float] = [],
            colors: [UInt8] = [],
            morphTargets: [MorphTarget] = [],
            morphWeights: [Float] = []
        ) {
            self.name = name
            self.cards = cards
            self.colors = colors
            self.morphTargets = morphTargets
            self.morphWeights = morphWeights
            self.positions = positions
            self.normals = normals
            self.texcoords = texcoords
            self.indices = indices
            self.material = material
            self.jointIndices = jointIndices
            self.jointWeights = jointWeights
        }

        public var vertexCount: Int {
            return positions.count / 3
        }

        public var triangleCount: Int {
            return indices.count / 3
        }

        public var isSkinned: Bool {
            return !jointIndices.isEmpty
        }
    }

    public enum Coverage: Equatable {
        case opaque
        case mask(cutoff: Float)
        case blend
    }

    public struct Wrap: Equatable {
        public enum Mode: UInt32 {
            case `repeat` = 0
            case clamp = 1
            case mirror = 2
        }

        public var u: Mode
        public var v: Mode

        public init(u: Mode = .repeat, v: Mode = .repeat) {
            self.u = u
            self.v = v
        }

        fileprivate var code: UInt32 { u.rawValue | v.rawValue << 2 }

        fileprivate init?(code: UInt32) {
            guard code < 16, let u = Mode(rawValue: code & 3), let v = Mode(rawValue: code >> 2) else { return nil }
            self.init(u: u, v: v)
        }
    }

    public struct Emission: Equatable {
        public var color: SIMD3<Float>
        public var texture: Int32
        public var wrap: Wrap

        public init(color: SIMD3<Float> = .zero, texture: Int32 = -1, wrap: Wrap = Wrap()) {
            self.color = color
            self.texture = texture
            self.wrap = wrap
        }
    }

    public struct Material: Equatable {
        public var color: SIMD4<Float>
        public var metalness: Float
        public var roughness: Float
        public var texture: Int32
        public var lighting: Lighting
        public var isDoubleSided: Bool
        public var name: String
        public var coverage: Coverage
        public var wrap: Wrap
        public var emission: Emission
        public var normalTexture: Int32
        public var normalScale: Float
        public var finishTexture: Int32

        public init(color: SIMD4<Float>, metalness: Float, roughness: Float, texture: Int32, lighting: Lighting, isDoubleSided: Bool, name: String = "",
                    coverage: Coverage = .opaque, wrap: Wrap = Wrap(), emission: Emission = Emission(), normalTexture: Int32 = -1, normalScale: Float = 1, finishTexture: Int32 = -1) {
            self.color = color
            self.metalness = metalness
            self.roughness = roughness
            self.texture = texture
            self.lighting = lighting
            self.isDoubleSided = isDoubleSided
            self.name = name
            self.coverage = coverage
            self.wrap = wrap
            self.emission = emission
            self.normalTexture = normalTexture
            self.normalScale = normalScale
            self.finishTexture = finishTexture
        }

        fileprivate var isExtended: Bool { coverage != .opaque || wrap != Wrap() || emission != Emission() }
        fileprivate var hasSurfaceMaps: Bool { normalTexture >= 0 || finishTexture >= 0 }
    }

    public struct Texture: Equatable {
        public var width: Int
        public var height: Int
        public var pixels: Data

        public init(width: Int, height: Int, pixels: Data) {
            self.width = width
            self.height = height
            self.pixels = pixels
        }
    }

    public struct Joint: Equatable {
        public var name: String
        public var parentIndex: Int32
        public var bindTranslation: SIMD3<Float>
        public var bindRotation: SIMD4<Float>
        public var bindScale: SIMD3<Float>
        public var inverseBindMatrix: simd_float4x4

        public init(
            name: String,
            parentIndex: Int32,
            bindTranslation: SIMD3<Float> = .zero,
            bindRotation: SIMD4<Float> = SIMD4(0, 0, 0, 1),
            bindScale: SIMD3<Float> = SIMD3(1, 1, 1),
            inverseBindMatrix: simd_float4x4 = matrix_identity_float4x4
        ) {
            self.name = name
            self.parentIndex = parentIndex
            self.bindTranslation = bindTranslation
            self.bindRotation = bindRotation
            self.bindScale = bindScale
            self.inverseBindMatrix = inverseBindMatrix
        }
    }

    public struct Skeleton: Equatable {
        public var joints: [Joint]

        public init(joints: [Joint]) {
            self.joints = joints
        }
    }

    public struct AnimationTrack: Equatable {
        public var jointIndex: UInt32
        public var times: [Float]
        public var translations: [Float]
        public var rotations: [Float]
        public var scales: [Float]

        public init(
            jointIndex: UInt32,
            times: [Float],
            translations: [Float] = [],
            rotations: [Float] = [],
            scales: [Float] = []
        ) {
            self.jointIndex = jointIndex
            self.times = times
            self.translations = translations
            self.rotations = rotations
            self.scales = scales
        }
    }

    public struct AnimationEvent: Equatable {
        public var time: Float
        public var name: String

        public init(time: Float, name: String) {
            self.time = time
            self.name = name
        }
    }

    public struct AnimationClip: Equatable {
        public var name: String
        public var duration: Float
        public var tracks: [AnimationTrack]
        public var events: [AnimationEvent]

        public init(name: String, duration: Float, tracks: [AnimationTrack], events: [AnimationEvent] = []) {
            self.name = name
            self.duration = duration
            self.tracks = tracks
            self.events = events
        }
    }

    public var meshes: [Mesh]
    public var materials: [Material]
    public var textures: [Texture]
    public var skeleton: Skeleton?
    public var animations: [AnimationClip]
    public var morphClips: [MorphClip]

    public init(
        meshes: [Mesh],
        materials: [Material],
        textures: [Texture],
        skeleton: Skeleton? = nil,
        animations: [AnimationClip] = [],
        morphClips: [MorphClip] = []
    ) {
        self.meshes = meshes
        self.materials = materials
        self.textures = textures
        self.skeleton = skeleton
        self.animations = animations
        self.morphClips = morphClips
    }

    public static let magic: UInt32 = 0x334D_4754
    public static let version: UInt32 = 1
    public static let versionSkinned: UInt32 = 2
    public static let versionSurfaces: UInt32 = 3
    private static let doubleSidedFlag: UInt32 = 1
    private static let namedFlag: UInt32 = 2
    private static let extendedFlag: UInt32 = 4
    private static let extensionBytes = 32
    private static let normalMapFlag: UInt32 = 256
    private static let finishMapFlag: UInt32 = 512
    private static let normalsFlag: UInt32 = 1
    private static let texcoordsFlag: UInt32 = 2
    private static let skinFlag: UInt32 = 4
    private static let meshNamedFlag: UInt32 = 8
    private static let cardsFlag: UInt32 = 16
    private static let colorsFlag: UInt32 = 32
    private static let morphFlag: UInt32 = 64
    public static let maxCardOffset: Float = 30
    private static let trackTranslationFlag: UInt32 = 1
    private static let trackRotationFlag: UInt32 = 2
    private static let trackScaleFlag: UInt32 = 4

    public var requiresVersion3: Bool { hasMorphs || materials.contains { $0.isExtended || $0.hasSurfaceMaps } || meshes.contains { !$0.colors.isEmpty } }

    public var requiresVersion2: Bool {
        if requiresVersion3 || skeleton != nil || !animations.isEmpty || materials.contains(where: { !$0.name.isEmpty }) || meshes.contains(where: { !$0.name.isEmpty || !$0.cards.isEmpty }) {
            return true
        }
        return meshes.contains { !$0.jointIndices.isEmpty || !$0.jointWeights.isEmpty }
    }

    public func estimatedEncodedBytes() -> Int? {
        var total = requiresVersion2 || requiresVersion3 ? 32 : 20
        func add(_ amount: Int) -> Bool {
            guard amount >= 0 else { return false }
            let (next, overflow) = total.addingReportingOverflow(amount)
            guard !overflow else { return false }
            total = next
            return true
        }
        func addMul(_ count: Int, _ stride: Int) -> Bool {
            guard count >= 0, stride >= 0 else { return false }
            let (product, overflow) = count.multipliedReportingOverflow(by: stride)
            guard !overflow else { return false }
            return add(product)
        }
        guard addMul(materials.count, 36) else { return nil }
        for material in materials where !material.name.isEmpty {
            guard add(4), add(material.name.utf8.count) else { return nil }
        }
        guard addMul(materials.count { $0.isExtended }, Self.extensionBytes) else { return nil }
        for material in materials {
            guard add((material.normalTexture >= 0 ? 8 : 0) + (material.finishTexture >= 0 ? 4 : 0)) else { return nil }
        }
        for texture in textures {
            guard add(8), add(texture.pixels.count) else { return nil }
        }
        for mesh in meshes {
            guard add(16), add(mesh.name.isEmpty ? 0 : 4 + mesh.name.utf8.count),
                  addMul(mesh.positions.count, 4),
                  addMul(mesh.normals.count, 4),
                  addMul(mesh.texcoords.count, 4),
                  addMul(mesh.jointIndices.count, 2),
                  addMul(mesh.jointWeights.count, 4),
                  addMul(mesh.cards.count, 4),
                  add(mesh.colors.count),
                  addMul(mesh.indices.count, 4) else {
                return nil
            }
            guard !mesh.morphTargets.isEmpty else { continue }
            guard add(4), addMul(mesh.morphWeights.count, 4) else { return nil }
            for target in mesh.morphTargets {
                guard add(4), addMul(target.positions.count, 4), addMul(target.normals.count, 4) else { return nil }
            }
        }
        if let skeleton {
            for joint in skeleton.joints {
                guard add(4 + joint.name.utf8.count + 4 + 26 * 4) else { return nil }
            }
        }
        for clip in animations {
            guard add(4 + clip.name.utf8.count + 12) else { return nil }
            for track in clip.tracks {
                guard add(12),
                      addMul(track.times.count, 4),
                      addMul(track.translations.count, 4),
                      addMul(track.rotations.count, 4),
                      addMul(track.scales.count, 4) else {
                    return nil
                }
            }
            for event in clip.events {
                guard add(8 + event.name.utf8.count) else { return nil }
            }
        }
        guard hasMorphs else { return total }
        guard add(4) else { return nil }
        for clip in morphClips {
            guard add(4 + clip.name.utf8.count + 8) else { return nil }
            for track in clip.tracks {
                guard add(8), addMul(track.times.count, 4), addMul(track.weights.count, 4) else { return nil }
            }
        }
        return total
    }

    static func isValidName(_ name: String, maxBytes: Int) -> Bool {
        let utf8 = name.utf8
        guard !utf8.isEmpty, utf8.count <= maxBytes else {
            return false
        }
        return !utf8.contains { $0 < 32 || $0 == 47 || $0 == 92 || $0 == 127 }
    }

    private static func isValidQuaternion(_ q: SIMD4<Float>) -> Bool {
        guard q.x.isFinite, q.y.isFinite, q.z.isFinite, q.w.isFinite else {
            return false
        }
        let lenSq = simd_length_squared(q)
        return lenSq.isFinite && lenSq >= 0.96 && lenSq <= 1.04
    }

    private static func isValidMatrix(_ m: simd_float4x4) -> Bool {
        let cols = [m.columns.0, m.columns.1, m.columns.2, m.columns.3]
        for c in cols {
            guard c.x.isFinite, c.y.isFinite, c.z.isFinite, c.w.isFinite else {
                return false
            }
        }
        return true
    }

    private static func allFinite(_ values: [Float]) -> Bool {
        let largest = values.reduce(UInt32(0)) { max($0, $1.bitPattern & 0x7fff_ffff) }
        return largest < Float.infinity.bitPattern
    }

    public func validate(limits: ModelPreviewLimits) throws {
        guard let encodedBytes = estimatedEncodedBytes(), encodedBytes <= limits.maxPayloadBytes else {
            throw ModelPreviewPayloadError.limitExceeded
        }
        guard materials.count <= limits.maxMaterials, textures.count <= limits.maxTextures, meshes.count <= limits.maxMeshes else {
            throw ModelPreviewPayloadError.limitExceeded
        }
        guard !meshes.isEmpty else {
            throw ModelPreviewPayloadError.empty
        }
        let jointCount: Int
        if let skeleton {
            guard !skeleton.joints.isEmpty else {
                throw ModelPreviewPayloadError.malformed
            }
            guard skeleton.joints.count <= limits.maxJoints, skeleton.joints.count <= Int(UInt16.max) else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            jointCount = skeleton.joints.count
            for joint in skeleton.joints {
                guard Self.isValidName(joint.name, maxBytes: limits.maxNameBytes) else {
                    throw ModelPreviewPayloadError.malformed
                }
                guard joint.parentIndex >= -1, Int(joint.parentIndex) < jointCount else {
                    throw ModelPreviewPayloadError.malformed
                }
                guard joint.bindTranslation.x.isFinite, joint.bindTranslation.y.isFinite, joint.bindTranslation.z.isFinite,
                      joint.bindScale.x.isFinite, joint.bindScale.y.isFinite, joint.bindScale.z.isFinite,
                      Self.isValidQuaternion(joint.bindRotation),
                      Self.isValidMatrix(joint.inverseBindMatrix) else {
                    throw ModelPreviewPayloadError.malformed
                }
            }
            var visit = [UInt8](repeating: 0, count: jointCount)
            for start in 0 ..< jointCount where visit[start] == 0 {
                var current = start
                var steps = 0
                while current >= 0 {
                    if visit[current] == 1 {
                        throw ModelPreviewPayloadError.malformed
                    }
                    if visit[current] == 2 {
                        break
                    }
                    visit[current] = 1
                    steps += 1
                    guard steps <= jointCount else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    let next = Int(skeleton.joints[current].parentIndex)
                    if next < 0 {
                        break
                    }
                    current = next
                }
                current = start
                while current >= 0 && visit[current] == 1 {
                    visit[current] = 2
                    let next = Int(skeleton.joints[current].parentIndex)
                    current = next
                }
            }
        } else {
            jointCount = 0
        }

        guard animations.count <= limits.maxAnimationClips else {
            throw ModelPreviewPayloadError.limitExceeded
        }
        if !animations.isEmpty && jointCount == 0 {
            throw ModelPreviewPayloadError.malformed
        }

        var textureBytes = 0
        for texture in textures {
            guard texture.width >= 1, texture.height >= 1, texture.width <= limits.maxTextureDimension, texture.height <= limits.maxTextureDimension else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            let (pixels, overflow1) = texture.width.multipliedReportingOverflow(by: texture.height)
            let (byteCount, overflow2) = pixels.multipliedReportingOverflow(by: 4)
            guard !overflow1, !overflow2, texture.pixels.count == byteCount else {
                throw ModelPreviewPayloadError.malformed
            }
            let (nextTextureBytes, overflow3) = textureBytes.addingReportingOverflow(texture.pixels.count)
            guard !overflow3, nextTextureBytes <= limits.maxTextureBytes else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            textureBytes = nextTextureBytes
        }

        func validateOptionalName(_ name: String) throws {
            guard name.utf8.count <= limits.maxNameBytes else { throw ModelPreviewPayloadError.limitExceeded }
            guard !name.utf8.contains(0) else { throw ModelPreviewPayloadError.malformed }
        }

        for material in materials {
            try validateOptionalName(material.name)
            let values = [material.color.x, material.color.y, material.color.z, material.color.w, material.metalness, material.roughness]
            guard values.allSatisfy({ $0.isFinite && $0 >= 0 && $0 <= 1 }) else {
                throw ModelPreviewPayloadError.malformed
            }
            guard [material.texture, material.emission.texture, material.normalTexture, material.finishTexture].allSatisfy({ $0 >= -1 && Int($0) < textures.count }), material.normalScale.isFinite else {
                throw ModelPreviewPayloadError.malformed
            }
            let glow = material.emission.color
            guard [glow.x, glow.y, glow.z].allSatisfy({ $0 >= 0 && $0 <= 1 }) else { throw ModelPreviewPayloadError.malformed }
            if case let .mask(cutoff) = material.coverage {
                guard cutoff >= 0, cutoff <= 1 else { throw ModelPreviewPayloadError.malformed }
            }
        }

        var vertices = 0
        var triangles = 0
        for mesh in meshes {
            try validateOptionalName(mesh.name)
            let vertexCount = mesh.vertexCount
            guard vertexCount >= 1, mesh.positions.count == vertexCount * 3, !mesh.indices.isEmpty, mesh.indices.count % 3 == 0 else {
                throw ModelPreviewPayloadError.malformed
            }
            guard mesh.normals.isEmpty || mesh.normals.count == vertexCount * 3, mesh.texcoords.isEmpty || mesh.texcoords.count == vertexCount * 2 else {
                throw ModelPreviewPayloadError.malformed
            }
            guard mesh.jointIndices.isEmpty == mesh.jointWeights.isEmpty else {
                throw ModelPreviewPayloadError.malformed
            }
            guard mesh.cards.isEmpty || mesh.cards.count == vertexCount * 2, mesh.cards.allSatisfy({ abs($0) <= ModelPreviewPayload.maxCardOffset }) else {
                throw ModelPreviewPayloadError.malformed
            }
            guard mesh.colors.isEmpty || mesh.colors.count == vertexCount * 4 else { throw ModelPreviewPayloadError.malformed }
            if !mesh.jointIndices.isEmpty {
                guard jointCount > 0, mesh.jointIndices.count == vertexCount * 4, mesh.jointWeights.count == vertexCount * 4 else {
                    throw ModelPreviewPayloadError.malformed
                }
            }
            guard mesh.material >= -1, Int(mesh.material) < materials.count else {
                throw ModelPreviewPayloadError.malformed
            }
            let (nextVertices, vOverflow) = vertices.addingReportingOverflow(vertexCount)
            let (nextTriangles, tOverflow) = triangles.addingReportingOverflow(mesh.triangleCount)
            guard !vOverflow, !tOverflow, nextVertices <= limits.maxVertices, nextTriangles <= limits.maxTriangles else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            vertices = nextVertices
            triangles = nextTriangles
            guard Self.allFinite(mesh.positions), Self.allFinite(mesh.normals), Self.allFinite(mesh.texcoords) else {
                throw ModelPreviewPayloadError.malformed
            }
            if !mesh.jointIndices.isEmpty {
                var base = 0
                for _ in 0 ..< vertexCount {
                    let j0 = Int(mesh.jointIndices[base])
                    let j1 = Int(mesh.jointIndices[base + 1])
                    let j2 = Int(mesh.jointIndices[base + 2])
                    let j3 = Int(mesh.jointIndices[base + 3])
                    guard j0 < jointCount, j1 < jointCount, j2 < jointCount, j3 < jointCount else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    let w0 = mesh.jointWeights[base]
                    let w1 = mesh.jointWeights[base + 1]
                    let w2 = mesh.jointWeights[base + 2]
                    let w3 = mesh.jointWeights[base + 3]
                    guard w0.isFinite, w1.isFinite, w2.isFinite, w3.isFinite,
                          w0 >= 0, w1 >= 0, w2 >= 0, w3 >= 0,
                          w0 <= 1.01, w1 <= 1.01, w2 <= 1.01, w3 <= 1.01 else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    let sum = w0 + w1 + w2 + w3
                    guard sum.isFinite, abs(sum - 1) <= 0.02 else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    base += 4
                }
            }
            let bound = UInt32(vertexCount)
            guard mesh.indices.reduce(0, { max($0, $1) }) < bound else {
                throw ModelPreviewPayloadError.malformed
            }
        }

        var totalKeyframes = 0
        var clipNames = Set<String>()
        for clip in animations {
            guard Self.isValidName(clip.name, maxBytes: limits.maxNameBytes),
                  clipNames.insert(clip.name).inserted else {
                throw ModelPreviewPayloadError.malformed
            }
            guard clip.duration.isFinite, clip.duration >= 0, clip.duration <= limits.maxAnimationDuration else {
                throw ModelPreviewPayloadError.malformed
            }
            guard clip.tracks.count <= jointCount else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            guard clip.events.count <= limits.maxEventsPerClip else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            var seenJoint = [Bool](repeating: false, count: jointCount)
            for track in clip.tracks {
                let ji = Int(track.jointIndex)
                guard ji >= 0, ji < jointCount, !seenJoint[ji] else {
                    throw ModelPreviewPayloadError.malformed
                }
                seenJoint[ji] = true
                let kCount = track.times.count
                guard kCount >= 1 else {
                    throw ModelPreviewPayloadError.malformed
                }
                guard kCount <= limits.maxKeyframesPerTrack else {
                    throw ModelPreviewPayloadError.limitExceeded
                }
                let (nextTotal, kOverflow) = totalKeyframes.addingReportingOverflow(kCount)
                guard !kOverflow, nextTotal <= limits.maxTotalKeyframes else {
                    throw ModelPreviewPayloadError.limitExceeded
                }
                totalKeyframes = nextTotal
                let hasT = !track.translations.isEmpty
                let hasR = !track.rotations.isEmpty
                let hasS = !track.scales.isEmpty
                guard hasT || hasR || hasS else {
                    throw ModelPreviewPayloadError.malformed
                }
                guard (!hasT || track.translations.count == kCount * 3),
                      (!hasR || track.rotations.count == kCount * 4),
                      (!hasS || track.scales.count == kCount * 3) else {
                    throw ModelPreviewPayloadError.malformed
                }
                var prev: Float = -1
                for t in track.times {
                    guard t.isFinite, t >= 0, t <= clip.duration + 0.01, t >= prev else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    prev = t
                }
                guard track.translations.allSatisfy({ $0.isFinite }), track.scales.allSatisfy({ $0.isFinite }) else {
                    throw ModelPreviewPayloadError.malformed
                }
                if hasR {
                    var offset = 0
                    for _ in 0 ..< kCount {
                        let q = SIMD4<Float>(track.rotations[offset], track.rotations[offset + 1], track.rotations[offset + 2], track.rotations[offset + 3])
                        guard Self.isValidQuaternion(q) else {
                            throw ModelPreviewPayloadError.malformed
                        }
                        offset += 4
                    }
                }
            }
            for event in clip.events {
                guard Self.isValidName(event.name, maxBytes: limits.maxNameBytes),
                      event.time.isFinite, event.time >= 0, event.time <= clip.duration + 0.01 else {
                    throw ModelPreviewPayloadError.malformed
                }
            }
        }
        try validateMorphs(limits: limits)
    }

    public func encoded(forceVersion2: Bool = false) -> Data {
        let useV3 = requiresVersion3
        let useV2 = forceVersion2 || requiresVersion2 || useV3
        var writer = ModelPreviewWriter()
        writer.u32(ModelPreviewPayload.magic)
        writer.u32(requiresVersion3 ? ModelPreviewPayload.versionSurfaces : (useV2 ? ModelPreviewPayload.versionSkinned : ModelPreviewPayload.version))
        writer.u32(UInt32(materials.count))
        writer.u32(UInt32(textures.count))
        writer.u32(UInt32(meshes.count))
        if useV2 {
            writer.u32(UInt32(skeleton?.joints.count ?? 0))
            writer.u32(UInt32(animations.count))
            writer.u32(0)
        }
        for material in materials {
            writer.floats([material.color.x, material.color.y, material.color.z, material.color.w, material.metalness, material.roughness])
            writer.u32(UInt32(bitPattern: material.texture))
            writer.u32(material.lighting.rawValue)
            let named = useV2 && !material.name.isEmpty
            let maps = (material.normalTexture >= 0 ? ModelPreviewPayload.normalMapFlag : 0) | (material.finishTexture >= 0 ? ModelPreviewPayload.finishMapFlag : 0)
            writer.u32((material.isDoubleSided ? ModelPreviewPayload.doubleSidedFlag : 0) | (named ? ModelPreviewPayload.namedFlag : 0)
                | (material.isExtended ? ModelPreviewPayload.extendedFlag : 0) | maps)
            if named { writer.string(material.name) }
            if material.isExtended { writer.surface(material) }
            if material.normalTexture >= 0 {
                writer.u32(UInt32(bitPattern: material.normalTexture))
                writer.floats([material.normalScale])
            }
            if material.finishTexture >= 0 { writer.u32(UInt32(bitPattern: material.finishTexture)) }
        }
        for texture in textures {
            writer.u32(UInt32(texture.width))
            writer.u32(UInt32(texture.height))
            writer.bytes(texture.pixels)
        }
        for mesh in meshes {
            var flags: UInt32 = 0
            if !mesh.normals.isEmpty {
                flags |= ModelPreviewPayload.normalsFlag
            }
            if !mesh.texcoords.isEmpty {
                flags |= ModelPreviewPayload.texcoordsFlag
            }
            if useV2 && !mesh.jointIndices.isEmpty {
                flags |= ModelPreviewPayload.skinFlag
            }
            if useV2 && !mesh.name.isEmpty {
                flags |= ModelPreviewPayload.meshNamedFlag
            }
            if useV2 && !mesh.cards.isEmpty {
                flags |= ModelPreviewPayload.cardsFlag
            }
            if !mesh.colors.isEmpty { flags |= ModelPreviewPayload.colorsFlag }
            if !mesh.morphTargets.isEmpty { flags |= ModelPreviewPayload.morphFlag }
            writer.u32(UInt32(mesh.vertexCount))
            writer.u32(UInt32(mesh.triangleCount))
            writer.u32(flags)
            writer.u32(UInt32(bitPattern: mesh.material))
            if useV2 && !mesh.name.isEmpty { writer.string(mesh.name) }
            writer.floats(mesh.positions)
            if !mesh.normals.isEmpty {
                writer.floats(mesh.normals)
            }
            if !mesh.texcoords.isEmpty {
                writer.floats(mesh.texcoords)
            }
            if useV2 && !mesh.jointIndices.isEmpty {
                writer.u16s(mesh.jointIndices)
                writer.floats(mesh.jointWeights)
            }
            if useV2 && !mesh.cards.isEmpty {
                writer.floats(mesh.cards)
            }
            if !mesh.colors.isEmpty { writer.bytes(Data(mesh.colors)) }
            if !mesh.morphTargets.isEmpty { Self.write(mesh.morphTargets, weights: mesh.morphWeights, to: &writer) }
            writer.indices(mesh.indices)
        }
        if useV2 {
            if let skeleton {
                for joint in skeleton.joints {
                    writer.string(joint.name)
                    writer.u32(UInt32(bitPattern: joint.parentIndex))
                    let m = joint.inverseBindMatrix
                    writer.floats([
                        joint.bindTranslation.x, joint.bindTranslation.y, joint.bindTranslation.z,
                        joint.bindRotation.x, joint.bindRotation.y, joint.bindRotation.z, joint.bindRotation.w,
                        joint.bindScale.x, joint.bindScale.y, joint.bindScale.z,
                        m.columns.0.x, m.columns.0.y, m.columns.0.z, m.columns.0.w,
                        m.columns.1.x, m.columns.1.y, m.columns.1.z, m.columns.1.w,
                        m.columns.2.x, m.columns.2.y, m.columns.2.z, m.columns.2.w,
                        m.columns.3.x, m.columns.3.y, m.columns.3.z, m.columns.3.w,
                    ])
                }
            }
            for clip in animations {
                writer.string(clip.name)
                writer.u32(clip.duration.bitPattern)
                writer.u32(UInt32(clip.tracks.count))
                writer.u32(UInt32(clip.events.count))
                for track in clip.tracks {
                    var flags: UInt32 = 0
                    if !track.translations.isEmpty { flags |= ModelPreviewPayload.trackTranslationFlag }
                    if !track.rotations.isEmpty { flags |= ModelPreviewPayload.trackRotationFlag }
                    if !track.scales.isEmpty { flags |= ModelPreviewPayload.trackScaleFlag }
                    writer.u32(track.jointIndex)
                    writer.u32(UInt32(track.times.count))
                    writer.u32(flags)
                    writer.floats(track.times)
                    if !track.translations.isEmpty { writer.floats(track.translations) }
                    if !track.rotations.isEmpty { writer.floats(track.rotations) }
                    if !track.scales.isEmpty { writer.floats(track.scales) }
                }
                for event in clip.events {
                    writer.u32(event.time.bitPattern)
                    writer.string(event.name)
                }
            }
        }
        if hasMorphs { Self.write(morphClips, to: &writer) }
        return writer.data
    }

    public static func decode(_ data: Data, limits: ModelPreviewLimits) throws -> ModelPreviewPayload {
        try decode(data, limits: limits, blocks: nil)
    }

    package static func decode(_ data: Data, limits: ModelPreviewLimits, blocks: ModelPreviewBlocks?) throws -> ModelPreviewPayload {
        guard data.count <= limits.maxPayloadBytes else {
            throw ModelPreviewPayloadError.limitExceeded
        }
        var reader = ModelPreviewReader(data: data, blocks: blocks)
        guard try reader.u32() == magic else {
            throw ModelPreviewPayloadError.malformed
        }
        let version = try reader.u32()
        guard (ModelPreviewPayload.version...ModelPreviewPayload.versionSurfaces).contains(version) else {
            throw ModelPreviewPayloadError.malformed
        }
        let isV2 = version >= ModelPreviewPayload.versionSkinned, isV3 = version == ModelPreviewPayload.versionSurfaces
        let materialFlags = doubleSidedFlag | (isV2 ? namedFlag : 0) | (isV3 ? extendedFlag | normalMapFlag | finishMapFlag : 0)
        let materialCount = Int(try reader.u32())
        let textureCount = Int(try reader.u32())
        let meshCount = Int(try reader.u32())
        let jointCount: Int
        let clipCount: Int
        if isV2 {
            jointCount = Int(try reader.u32())
            clipCount = Int(try reader.u32())
            let reserved = try reader.u32()
            guard reserved == 0 else {
                throw ModelPreviewPayloadError.malformed
            }
        } else {
            jointCount = 0
            clipCount = 0
        }
        guard materialCount <= limits.maxMaterials,
              textureCount <= limits.maxTextures,
              meshCount <= limits.maxMeshes,
              jointCount <= limits.maxJoints,
              jointCount <= Int(UInt16.max),
              clipCount <= limits.maxAnimationClips else {
            throw ModelPreviewPayloadError.limitExceeded
        }
        guard reader.canFit(sections: [
            (materialCount, 36), (textureCount, 12), (meshCount, 16), (jointCount, 112), (clipCount, 16)
        ]) else {
            throw ModelPreviewPayloadError.malformed
        }
        guard meshCount > 0 else { throw ModelPreviewPayloadError.empty }
        guard clipCount == 0 || jointCount > 0 else {
            throw ModelPreviewPayloadError.malformed
        }

        var materials: [Material] = []
        materials.reserveCapacity(materialCount)
        for _ in 0 ..< materialCount {
            let values = try reader.floats(count: 6)
            let texture = Int32(bitPattern: try reader.u32())
            guard texture >= -1, Int(texture) < textureCount,
                  let lighting = Lighting(rawValue: try reader.u32()) else {
                throw ModelPreviewPayloadError.malformed
            }
            let flags = try reader.u32()
            guard flags & ~materialFlags == 0 else {
                throw ModelPreviewPayloadError.malformed
            }
            let name = flags & namedFlag != 0 ? try reader.string(maxBytes: limits.maxNameBytes) : ""
            var material = Material(color: SIMD4(values[0], values[1], values[2], values[3]), metalness: values[4], roughness: values[5], texture: texture, lighting: lighting, isDoubleSided: flags & doubleSidedFlag != 0, name: name)
            if flags & extendedFlag != 0 { try reader.surface(&material) }
            if flags & normalMapFlag != 0 {
                material.normalTexture = Int32(bitPattern: try reader.u32())
                material.normalScale = try reader.floats(count: 1)[0]
                guard material.normalTexture >= 0, material.normalScale.isFinite else { throw ModelPreviewPayloadError.malformed }
            }
            if flags & finishMapFlag != 0 {
                material.finishTexture = Int32(bitPattern: try reader.u32())
                guard material.finishTexture >= 0 else { throw ModelPreviewPayloadError.malformed }
            }
            guard Int(material.normalTexture) < textureCount, Int(material.finishTexture) < textureCount else { throw ModelPreviewPayloadError.malformed }
            materials.append(material)
        }

        var textures: [Texture] = []
        textures.reserveCapacity(textureCount)
        var textureBytes = 0
        for _ in 0 ..< textureCount {
            let width = Int(try reader.u32())
            let height = Int(try reader.u32())
            guard width >= 1, height >= 1, width <= limits.maxTextureDimension, height <= limits.maxTextureDimension else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            let (pixels, overflow1) = width.multipliedReportingOverflow(by: height)
            let (count, overflow2) = pixels.multipliedReportingOverflow(by: 4)
            guard !overflow1, !overflow2 else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            let (nextBytes, overflow3) = textureBytes.addingReportingOverflow(count)
            guard !overflow3, nextBytes <= limits.maxTextureBytes else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            textureBytes = nextBytes
            textures.append(Texture(width: width, height: height, pixels: try reader.bytes(count: count)))
        }

        var meshes: [Mesh] = []
        meshes.reserveCapacity(meshCount)
        var vertices = 0
        var triangles = 0
        let allowedMeshFlags: UInt32 = isV2 ? (normalsFlag | texcoordsFlag | skinFlag | meshNamedFlag | cardsFlag | (isV3 ? colorsFlag | morphFlag : 0)) : (normalsFlag | texcoordsFlag)
        for _ in 0 ..< meshCount {
            let vertexCount = Int(try reader.u32())
            let triangleCount = Int(try reader.u32())
            let flags = try reader.u32()
            let material = Int32(bitPattern: try reader.u32())
            guard vertexCount >= 1, triangleCount >= 1, flags & ~allowedMeshFlags == 0,
                  material >= -1, Int(material) < materialCount else {
                throw ModelPreviewPayloadError.malformed
            }
            let hasSkin = flags & skinFlag != 0
            let meshName = flags & meshNamedFlag != 0 ? try reader.string(maxBytes: limits.maxNameBytes) : ""
            let vertexStride = 12 + (flags & normalsFlag != 0 ? 12 : 0)
                + (flags & texcoordsFlag != 0 ? 8 : 0) + (hasSkin ? 24 : 0) + (flags & cardsFlag != 0 ? 8 : 0) + (flags & colorsFlag != 0 ? 4 : 0)
            guard !hasSkin || jointCount > 0 else {
                throw ModelPreviewPayloadError.malformed
            }
            let (nextVertices, vOverflow) = vertices.addingReportingOverflow(vertexCount)
            let (nextTriangles, tOverflow) = triangles.addingReportingOverflow(triangleCount)
            guard !vOverflow, !tOverflow, nextVertices <= limits.maxVertices, nextTriangles <= limits.maxTriangles else {
                throw ModelPreviewPayloadError.limitExceeded
            }
            guard reader.canHold(sections: [(vertexCount, vertexStride), (triangleCount, 12)]) else {
                throw ModelPreviewPayloadError.malformed
            }
            vertices = nextVertices
            triangles = nextTriangles
            let positions = try reader.floatArray(count: vertexCount * 3)
            let normals = flags & normalsFlag != 0 ? try reader.floatArray(count: vertexCount * 3) : []
            let texcoords = flags & texcoordsFlag != 0 ? try reader.floatArray(count: vertexCount * 2) : []
            let jointIndices = hasSkin ? try reader.u16s(count: vertexCount * 4) : []
            let jointWeights = hasSkin ? try reader.floatArray(count: vertexCount * 4) : []
            let cards = flags & cardsFlag != 0 ? try reader.floatArray(count: vertexCount * 2) : []
            for c in cards where !(abs(c) <= maxCardOffset) { throw ModelPreviewPayloadError.malformed }
            let colors = flags & colorsFlag != 0 ? try reader.byteArray(count: vertexCount * 4) : []
            let morphs = flags & morphFlag != 0 ? try readMorphs(&reader, vertexCount: vertexCount) : ([], [])
            let indices = try reader.indices(count: triangleCount * 3)
            meshes.append(Mesh(
                positions: positions,
                normals: normals,
                texcoords: texcoords,
                indices: indices,
                material: material,
                jointIndices: jointIndices,
                jointWeights: jointWeights,
                name: meshName,
                cards: cards,
                colors: colors,
                morphTargets: morphs.0,
                morphWeights: morphs.1
            ))
        }

        var skeleton: Skeleton? = nil
        var animations: [AnimationClip] = []
        if isV2 {
            if jointCount > 0 {
                var joints: [Joint] = []
                joints.reserveCapacity(jointCount)
                for _ in 0 ..< jointCount {
                    let name = try reader.string(maxBytes: limits.maxNameBytes)
                    let parentIndex = Int32(bitPattern: try reader.u32())
                    guard parentIndex >= -1, Int(parentIndex) < jointCount else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    let floats = try reader.floats(count: 26)
                    let invBind = simd_float4x4(columns: (
                        SIMD4(floats[10], floats[11], floats[12], floats[13]),
                        SIMD4(floats[14], floats[15], floats[16], floats[17]),
                        SIMD4(floats[18], floats[19], floats[20], floats[21]),
                        SIMD4(floats[22], floats[23], floats[24], floats[25])
                    ))
                    joints.append(Joint(
                        name: name,
                        parentIndex: parentIndex,
                        bindTranslation: SIMD3(floats[0], floats[1], floats[2]),
                        bindRotation: SIMD4(floats[3], floats[4], floats[5], floats[6]),
                        bindScale: SIMD3(floats[7], floats[8], floats[9]),
                        inverseBindMatrix: invBind
                    ))
                }
                skeleton = Skeleton(joints: joints)
            }
            if clipCount > 0 {
                animations.reserveCapacity(clipCount)
                var totalKeyframes = 0
                let allowedTrackFlags = trackTranslationFlag | trackRotationFlag | trackScaleFlag
                for _ in 0 ..< clipCount {
                    let name = try reader.string(maxBytes: limits.maxNameBytes)
                    let duration = Float(bitPattern: try reader.u32())
                    guard duration.isFinite, duration >= 0, duration <= limits.maxAnimationDuration else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    let trackCount = Int(try reader.u32())
                    let eventCount = Int(try reader.u32())
                    guard trackCount <= jointCount, eventCount <= limits.maxEventsPerClip else {
                        throw ModelPreviewPayloadError.limitExceeded
                    }
                    guard reader.canHold(sections: [(trackCount, 16), (eventCount, 9)]) else {
                        throw ModelPreviewPayloadError.malformed
                    }
                    var tracks: [AnimationTrack] = []
                    tracks.reserveCapacity(trackCount)
                    for _ in 0 ..< trackCount {
                        let jointIndex = try reader.u32()
                        let keyframeCount = Int(try reader.u32())
                        let flags = try reader.u32()
                        guard jointIndex < UInt32(jointCount), flags != 0, flags & ~allowedTrackFlags == 0 else {
                            throw ModelPreviewPayloadError.malformed
                        }
                        guard keyframeCount >= 1 else {
                            throw ModelPreviewPayloadError.malformed
                        }
                        guard keyframeCount <= limits.maxKeyframesPerTrack else {
                            throw ModelPreviewPayloadError.limitExceeded
                        }
                        let (nextTotal, kOverflow) = totalKeyframes.addingReportingOverflow(keyframeCount)
                        guard !kOverflow, nextTotal <= limits.maxTotalKeyframes else {
                            throw ModelPreviewPayloadError.limitExceeded
                        }
                        totalKeyframes = nextTotal
                        let keyframeStride = 4 + (flags & trackTranslationFlag != 0 ? 12 : 0)
                            + (flags & trackRotationFlag != 0 ? 16 : 0) + (flags & trackScaleFlag != 0 ? 12 : 0)
                        guard reader.canHold(sections: [(keyframeCount, keyframeStride)]) else {
                            throw ModelPreviewPayloadError.malformed
                        }
                        let times = try reader.floatArray(count: keyframeCount)
                        let translations = flags & trackTranslationFlag != 0 ? try reader.floatArray(count: keyframeCount * 3) : []
                        let rotations = flags & trackRotationFlag != 0 ? try reader.floatArray(count: keyframeCount * 4) : []
                        let scales = flags & trackScaleFlag != 0 ? try reader.floatArray(count: keyframeCount * 3) : []
                        tracks.append(AnimationTrack(
                            jointIndex: jointIndex,
                            times: times,
                            translations: translations,
                            rotations: rotations,
                            scales: scales
                        ))
                    }
                    var events: [AnimationEvent] = []
                    events.reserveCapacity(eventCount)
                    for _ in 0 ..< eventCount {
                        let time = Float(bitPattern: try reader.u32())
                        let eventName = try reader.string(maxBytes: limits.maxNameBytes)
                        events.append(AnimationEvent(time: time, name: eventName))
                    }
                    animations.append(AnimationClip(name: name, duration: duration, tracks: tracks, events: events))
                }
            }
        }

        let morphClips = meshes.contains { !$0.morphTargets.isEmpty } ? try readMorphClips(&reader, meshes: meshes, limits: limits) : []

        guard reader.isAtEnd else {
            throw ModelPreviewPayloadError.malformed
        }
        let payload = ModelPreviewPayload(
            meshes: meshes,
            materials: materials,
            textures: textures,
            skeleton: skeleton,
            animations: animations,
            morphClips: morphClips
        )
        try payload.validate(limits: limits)
        return payload
    }
}

struct ModelPreviewWriter {
    private(set) var data = Data()

    mutating func u32(_ value: UInt32) {
        LoomWireBytes.append(value, to: &data)
    }

    mutating func bytes(_ value: Data) {
        data.append(value)
    }

    mutating func string(_ value: String) {
        let utf8 = value.utf8
        u32(UInt32(utf8.count))
        data.append(contentsOf: utf8)
    }

    mutating func u16s(_ values: [UInt16]) {
        LoomWireBytes.appendWords(values, to: &data)
    }

    mutating func floats(_ values: [Float]) {
        LoomWireBytes.appendWords(values, to: &data)
    }

    mutating func indices(_ values: [UInt32]) {
        LoomWireBytes.appendWords(values, to: &data)
    }
}

package protocol ModelPreviewBlocks {
    func floats(_ count: Int) throws -> [Float]
    func indices(_ count: Int) throws -> [UInt32]
    func joints(_ count: Int) throws -> [UInt16]
    func colors(_ count: Int) throws -> [UInt8]
}

struct ModelPreviewReader {
    private let data: Data
    private var offset: Int = 0
    private let blocks: ModelPreviewBlocks?

    init(data: Data, blocks: ModelPreviewBlocks? = nil) {
        self.data = data
        self.blocks = blocks
    }

    func canHold(sections: [(count: Int, stride: Int)]) -> Bool {
        blocks == nil ? canFit(sections: sections) : sections.allSatisfy { $0.count >= 0 }
    }

    var isAtEnd: Bool {
        return offset == data.count
    }

    var remainingBytes: Int {
        return data.count - offset
    }

    func canFit(sections: [(count: Int, stride: Int)]) -> Bool {
        var available = remainingBytes
        for section in sections {
            guard section.count >= 0, section.stride > 0, section.count <= available / section.stride else {
                return false
            }
            available -= section.count * section.stride
        }
        return true
    }

    private mutating func take(_ count: Int) throws -> Range<Int> {
        guard count >= 0, count <= data.count - offset else {
            throw ModelPreviewPayloadError.malformed
        }
        let start = data.startIndex + offset
        offset += count
        return start ..< start + count
    }

    private func byteCount(_ count: Int, _ size: Int) throws -> Int {
        guard count >= 0 else {
            throw ModelPreviewPayloadError.malformed
        }
        let (result, overflow) = count.multipliedReportingOverflow(by: size)
        guard !overflow, result >= 0 else {
            throw ModelPreviewPayloadError.malformed
        }
        return result
    }

    mutating func u32() throws -> UInt32 {
        let range = try take(4)
        return LoomWireBytes.word(data, at: range.lowerBound, as: UInt32.self)
    }

    mutating func bytes(count: Int) throws -> Data {
        let range = try take(count)
        return Data(data[range])
    }

    mutating func string(maxBytes: Int) throws -> String {
        let count = Int(try u32())
        guard count >= 1, count <= maxBytes else {
            throw count > maxBytes ? ModelPreviewPayloadError.limitExceeded : ModelPreviewPayloadError.malformed
        }
        let range = try take(count)
        let raw = data[range]
        guard !raw.contains(0), let text = LoomWireBytes.text(raw) else {
            throw ModelPreviewPayloadError.malformed
        }
        return text
    }

    mutating func byteArray(count: Int) throws -> [UInt8] {
        if let blocks, count > 0 { return try blocks.colors(count) }
        return [UInt8](try bytes(count: count))
    }

    mutating func floatArray(count: Int) throws -> [Float] {
        if let blocks, count > 0 { return try blocks.floats(count) }
        return try floats(count: count)
    }

    mutating func u16s(count: Int) throws -> [UInt16] {
        if let blocks, count > 0 { return try blocks.joints(count) }
        let range = try take(try byteCount(count, 2))
        return LoomWireBytes.words16(data, in: range)
    }

    mutating func floats(count: Int) throws -> [Float] {
        let range = try take(try byteCount(count, 4))
        return LoomWireBytes.floats(data, in: range)
    }

    mutating func indices(count: Int) throws -> [UInt32] {
        if let blocks, count > 0 { return try blocks.indices(count) }
        let range = try take(try byteCount(count, 4))
        return LoomWireBytes.words32(data, in: range)
    }
}

private extension ModelPreviewWriter {
    mutating func surface(_ material: ModelPreviewPayload.Material) {
        let (mode, cutoff): (UInt32, Float) = switch material.coverage {
        case .opaque: (0, 0)
        case let .mask(cutoff): (1, cutoff)
        case .blend: (2, 0)
        }
        u32(mode)
        u32(cutoff.bitPattern)
        u32(material.wrap.code)
        let glow = material.emission
        floats([glow.color.x, glow.color.y, glow.color.z])
        u32(UInt32(bitPattern: glow.texture))
        u32(glow.wrap.code)
    }
}

private extension ModelPreviewReader {
    mutating func surface(_ material: inout ModelPreviewPayload.Material) throws {
        let mode = try u32(), cutoff = Float(bitPattern: try u32())
        guard mode <= 2, mode == 1 || cutoff.bitPattern == 0, let wrap = ModelPreviewPayload.Wrap(code: try u32()) else { throw ModelPreviewPayloadError.malformed }
        let color = try floats(count: 3), texture = Int32(bitPattern: try u32())
        guard let glowWrap = ModelPreviewPayload.Wrap(code: try u32()) else { throw ModelPreviewPayloadError.malformed }
        material.coverage = mode == 0 ? .opaque : (mode == 1 ? .mask(cutoff: cutoff) : .blend)
        material.wrap = wrap
        material.emission = ModelPreviewPayload.Emission(color: SIMD3(color[0], color[1], color[2]), texture: texture, wrap: glowWrap)
    }
}
