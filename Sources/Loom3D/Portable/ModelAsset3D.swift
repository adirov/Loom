import CLoomBridge
import Foundation
import LoomBridge
import LoomSIMD
import LoomCore
import LoomModelPayload
import protocol LoomUI.LoomModelAssetSource

public typealias ModelVertex3D = LoomModelVertex3D

extension ModelVertex3D {
    public init(
        position: F3,
        normal: F3,
        uv: SIMD2<Float>,
        weights: F4,
        joints: SIMD4<UInt16>
    ) {
        self.init()
        px = position.x
        py = position.y
        pz = position.z
        u = uv.x
        nx = normal.x
        ny = normal.y
        nz = normal.z
        v = uv.y
        w0 = weights.x
        w1 = weights.y
        w2 = weights.z
        w3 = weights.w
        j0 = joints.x
        j1 = joints.y
        j2 = joints.z
        j3 = joints.w
        pad0 = 0
        pad1 = 0
    }
}

protocol ModelUpload3D: AnyObject {}

public final class ModelTexture3D {
    let rasterAsset = RasterAsset3D()
    public let width: Int
    public let height: Int
    public private(set) var pixels: Data
    var gpuStorage: AnyObject? {
        didSet { if gpuStorage != nil { pixels = Data() } }
    }

    init(_ texture: ModelPreviewPayload.Texture) {
        width = texture.width
        height = texture.height
        pixels = texture.pixels
    }
}

public struct ModelMaterial3D {
    public let color: F4
    public let packedColor: UInt32
    public let metalness: UInt8
    public let roughness: UInt8
    public let materialKind: UInt8
    public let textureIndex: Int
    public let normalIndex: Int
    public let normalScale: Float
    public let finishIndex: Int
    public let isDoubleSided: Bool
    public let glyphKey: String
    let coverage: ModelPreviewPayload.Coverage
    let wrap: ModelPreviewPayload.Wrap
    let emission: ModelPreviewPayload.Emission
    let isPlain: Bool

    init(_ material: ModelPreviewPayload.Material) {
        glyphKey = Self.key(material.name)
        coverage = material.coverage
        wrap = material.wrap
        emission = material.emission
        isPlain = coverage == .opaque && wrap == .init() && emission == .init()
        color = material.color
        let r = UInt32(max(0, min(255, Int((material.color.x * 255).rounded()))))
        let g = UInt32(max(0, min(255, Int((material.color.y * 255).rounded()))))
        let b = UInt32(max(0, min(255, Int((material.color.z * 255).rounded()))))
        let a = UInt32(max(0, min(255, Int((material.color.w * 255).rounded()))))
        packedColor = r | (g << 8) | (b << 16) | (a << 24)
        metalness = UInt8(max(0, min(255, Int((material.metalness * 255).rounded()))))
        roughness = UInt8(max(0, min(255, Int((material.roughness * 255).rounded()))))
        switch material.lighting {
        case .constant: materialKind = 0
        case .physicallyBased: materialKind = 2
        default: materialKind = 1
        }
        textureIndex = Int(material.texture)
        normalIndex = Int(material.normalTexture)
        normalScale = material.normalScale
        finishIndex = Int(material.finishTexture)
        isDoubleSided = material.isDoubleSided
    }

    static func key(_ name: String) -> String {
        var key = name.lowercased().trimmingCharacters(in: .whitespaces)
        if let dot = key.lastIndex(of: "."), key.index(after: dot) < key.endIndex,
           key[key.index(after: dot)...].allSatisfy({ $0.isASCII && $0.isNumber }) {
            key = String(key[..<dot])
        }
        return key
    }

    static let fallback = ModelMaterial3D(ModelPreviewPayload.Material(
        color: F4(1, 1, 1, 1),
        metalness: 0,
        roughness: 0.5,
        texture: -1,
        lighting: .physicallyBased,
        isDoubleSided: false
    ))
}

public final class Model3DPart {
    public struct Piece: Equatable {
        public let submesh: Int
        public let indexStart: Int
        public let indexCount: Int
    }

    public let name: String
    public let joint: Int
    public let pieces: [Piece]
    public let triangles: Int
    public let lo: F3
    public let hi: F3

    init(name: String, joint: Int, pieces: [Piece], triangles: Int, lo: F3, hi: F3) {
        self.name = name
        self.joint = joint
        self.pieces = pieces
        self.triangles = triangles
        self.lo = lo
        self.hi = hi
    }
}

public final class ModelSubmesh3D {
    let rasterAsset = RasterAsset3D()
    public let name: String
    public let hasCards: Bool
    public private(set) var vertices: [ModelVertex3D]
    public private(set) var indices: [UInt32]
    public let triangles: Int
    public let materialIndex: Int
    public let isSkinned: Bool
    public let morph: ModelMorph3D?
    public let lo: F3
    public let hi: F3
    let rankOffsets: [Int32]
    let rankBounds: [F3]
    var upload: ModelUpload3D? {
        didSet {
            guard upload != nil else { return }
            indices = []
            if morph == nil { vertices = [] }
        }
    }

    private static func generatedNormals(_ mesh: ModelPreviewPayload.Mesh) -> [F3]? {
        let count = mesh.vertexCount
        var accum = [F3](repeating: .zero, count: count)
        var magnitudes = [Float](repeating: 0, count: count)
        var t = 0
        while t + 2 < mesh.indices.count {
            let ia = Int(mesh.indices[t]), ib = Int(mesh.indices[t + 1]), ic = Int(mesh.indices[t + 2])
            t += 3
            let pa = F3(mesh.positions[ia * 3], mesh.positions[ia * 3 + 1], mesh.positions[ia * 3 + 2])
            let pb = F3(mesh.positions[ib * 3], mesh.positions[ib * 3 + 1], mesh.positions[ib * 3 + 2])
            let pc = F3(mesh.positions[ic * 3], mesh.positions[ic * 3 + 1], mesh.positions[ic * 3 + 2])
            let fn = simd_cross(pb - pa, pc - pa)
            let magnitude = simd_length(fn)
            guard magnitude.isFinite else { return nil }
            if magnitude == 0 {
                if fn != .zero { return nil }
                if pa != pb, pa != pc, pb != pc {
                    let origin = SIMD3<Double>(pa)
                    if simd_cross(SIMD3<Double>(pb) - origin, SIMD3<Double>(pc) - origin) != .zero { return nil }
                }
            }
            accum[ia] += fn
            accum[ib] += fn
            accum[ic] += fn
            magnitudes[ia] += magnitude
            magnitudes[ib] += magnitude
            magnitudes[ic] += magnitude
        }
        for i in 0 ..< count {
            let length = simd_length(accum[i])
            guard length.isFinite, magnitudes[i].isFinite, length > 0 || accum[i] == .zero else { return nil }
            accum[i] = length > 1e-6 * magnitudes[i] ? accum[i] / length : F3(0, 1, 0)
        }
        return accum
    }

    private static func preciseNormalSums(_ mesh: ModelPreviewPayload.Mesh) -> [SIMD4<Double>] {
        var sums = [SIMD4<Double>](repeating: .zero, count: mesh.vertexCount)
        func position(_ index: Int) -> SIMD3<Double> {
            let offset = index * 3
            return SIMD3(Double(mesh.positions[offset]), Double(mesh.positions[offset + 1]), Double(mesh.positions[offset + 2]))
        }
        var t = 0
        while t + 2 < mesh.indices.count {
            let ia = Int(mesh.indices[t]), ib = Int(mesh.indices[t + 1]), ic = Int(mesh.indices[t + 2])
            t += 3
            let p = position(ia)
            let fn = simd_cross(position(ib) - p, position(ic) - p)
            let areaAndMagnitude = SIMD4(fn.x, fn.y, fn.z, simd_length(fn))
            sums[ia] += areaAndMagnitude
            sums[ib] += areaAndMagnitude
            sums[ic] += areaAndMagnitude
        }
        return sums
    }

    init(_ mesh: ModelPreviewPayload.Mesh, ranks: [Int32] = [], reach: MorphReach3D? = nil) {
        name = mesh.name
        hasCards = mesh.cards.count == mesh.vertexCount * 2 && mesh.cards.contains { $0 != 0 }
        let count = mesh.vertexCount
        let hasNormals = mesh.normals.count == count * 3
        let hasUV = mesh.texcoords.count == count * 2
        let hasColors = mesh.colors.count == count * 4
        let skinned = mesh.isSkinned
        var verts: [ModelVertex3D] = []
        verts.reserveCapacity(count)
        var lo = F3(repeating: .greatestFiniteMagnitude)
        var hi = F3(repeating: -.greatestFiniteMagnitude)
        var smoothNormals: [F3]? = nil
        var preciseNormals: [SIMD4<Double>] = []
        if !hasNormals {
            smoothNormals = Self.generatedNormals(mesh)
            if smoothNormals == nil {
                preciseNormals = Self.preciseNormalSums(mesh)
            }
        }
        for i in 0 ..< count {
            let p = F3(mesh.positions[i * 3], mesh.positions[i * 3 + 1], mesh.positions[i * 3 + 2])
            let box = reach?.box(i, p)
            if let box {
                lo = simd_min(lo, box.0)
                hi = simd_max(hi, box.1)
            } else if !(p.x > lo.x && p.x < hi.x && p.y > lo.y && p.y < hi.y && p.z > lo.z && p.z < hi.z) {
                lo = simd_min(lo, p)
                hi = simd_max(hi, p)
            }
            let n: F3
            if hasNormals {
                let raw = F3(mesh.normals[i * 3], mesh.normals[i * 3 + 1], mesh.normals[i * 3 + 2])
                let l = simd_length(raw)
                n = l > 1e-6 ? raw / l : F3(0, 1, 0)
            } else if let smoothNormals {
                n = smoothNormals[i]
            } else {
                let accumulated = preciseNormals[i]
                let area = SIMD3(accumulated.x, accumulated.y, accumulated.z)
                let length = simd_length(area)
                n = length > 1e-6 * accumulated.w ? F3(area / length) : F3(0, 1, 0)
            }
            let uv = hasUV ? SIMD2<Float>(mesh.texcoords[i * 2], mesh.texcoords[i * 2 + 1]) : .zero
            let weights: F4
            let joints: SIMD4<UInt16>
            if skinned {
                let b = i * 4
                weights = F4(mesh.jointWeights[b], mesh.jointWeights[b + 1], mesh.jointWeights[b + 2], mesh.jointWeights[b + 3])
                joints = SIMD4<UInt16>(mesh.jointIndices[b], mesh.jointIndices[b + 1], mesh.jointIndices[b + 2], mesh.jointIndices[b + 3])
            } else {
                weights = F4(1, 0, 0, 0)
                joints = SIMD4<UInt16>(0, 0, 0, 0)
            }
            var vertex = ModelVertex3D(position: p, normal: n, uv: uv, weights: weights, joints: joints)
            if hasColors {
                let at = i * 4
                vertex.pad1 = ~(UInt32(mesh.colors[at]) | UInt32(mesh.colors[at + 1]) << 8 | UInt32(mesh.colors[at + 2]) << 16 | UInt32(mesh.colors[at + 3]) << 24)
            }
            if hasCards {
                let ox = mesh.cards[i * 2], oy = mesh.cards[i * 2 + 1]
                let qx = Int16(max(-32767, min(32767, (ox * 1024).rounded()))), qy = Int16(max(-32767, min(32767, (oy * 1024).rounded())))
                vertex.pad0 = UInt32(UInt16(bitPattern: qx)) | UInt32(UInt16(bitPattern: qy)) << 16
                let side = max(abs(ox), abs(oy))
                let (near, far) = box ?? (p, p)
                lo = simd_min(lo, near - F3(repeating: side))
                hi = simd_max(hi, far + F3(repeating: side))
            }
            verts.append(vertex)
        }
        self.vertices = verts
        let triangleCount = mesh.indices.count / 3
        if skinned, !ranks.isEmpty, triangleCount > 0, verts.count == count {
            var triangleRank = [Int32](repeating: 0, count: triangleCount)
            var counts = [Int32](repeating: 0, count: ranks.count + 1)
            for t in 0 ..< triangleCount {
                let v = verts[min(Int(mesh.indices[t * 3]), count - 1)]
                var joint = Int(v.j0), best = v.w0
                if v.w1 > best { best = v.w1; joint = Int(v.j1) }
                if v.w2 > best { best = v.w2; joint = Int(v.j2) }
                if v.w3 > best { joint = Int(v.j3) }
                let r = joint < ranks.count ? ranks[joint] : Int32(ranks.count - 1)
                triangleRank[t] = r
                counts[Int(r) + 1] += 1
            }
            var offsets = [Int32](repeating: 0, count: ranks.count + 1)
            for r in 0 ..< ranks.count {
                offsets[r + 1] = offsets[r] + counts[r + 1]
                counts[r] = offsets[r]
            }
            var sorted = [UInt32](repeating: 0, count: triangleCount * 3)
            for t in 0 ..< triangleCount {
                let r = Int(triangleRank[t])
                let at = Int(counts[r]) * 3
                counts[r] += 1
                sorted[at] = mesh.indices[t * 3]
                sorted[at + 1] = mesh.indices[t * 3 + 1]
                sorted[at + 2] = mesh.indices[t * 3 + 2]
            }
            self.indices = sorted
            self.rankOffsets = offsets
            var bounds = [F3](repeating: F3(repeating: .greatestFiniteMagnitude), count: ranks.count * 2)
            for r in 0 ..< ranks.count {
                guard offsets[r + 1] > offsets[r] else {
                    bounds[r * 2 + 1] = F3(repeating: -.greatestFiniteMagnitude)
                    continue
                }
                var lo = F3(repeating: .greatestFiniteMagnitude), hi = F3(repeating: -.greatestFiniteMagnitude)
                for k in Int(offsets[r]) * 3 ..< Int(offsets[r + 1]) * 3 {
                    let i = min(Int(sorted[k]), count - 1), v = verts[i]
                    if let box = reach?.box(i, F3(v.px, v.py, v.pz)) {
                        lo = simd_min(lo, box.0)
                        hi = simd_max(hi, box.1)
                        continue
                    }
                    if v.px > lo.x, v.px < hi.x, v.py > lo.y, v.py < hi.y, v.pz > lo.z, v.pz < hi.z { continue }
                    let p = F3(v.px, v.py, v.pz)
                    lo = simd_min(lo, p)
                    hi = simd_max(hi, p)
                }
                bounds[r * 2] = lo
                bounds[r * 2 + 1] = hi
            }
            self.rankBounds = bounds
        } else {
            self.indices = mesh.indices
            self.rankOffsets = []
            self.rankBounds = []
        }
        self.triangles = mesh.triangleCount
        self.materialIndex = Int(mesh.material)
        self.isSkinned = skinned
        self.morph = ModelMorph3D(mesh)
        self.lo = count > 0 ? lo : .zero
        self.hi = count > 0 ? hi : .zero
    }
}

extension LoomRigVector {
    init(_ vector: F3) { self.init(x: vector.x, y: vector.y, z: vector.z) }
    var vector: F3 { F3(x, y, z) }
}

extension LoomRigQuaternion {
    init(_ vector: F4) { self.init(x: vector.x, y: vector.y, z: vector.z, w: vector.w) }
    var vector: F4 { F4(x, y, z, w) }
}

public struct Joint3D {
    public let name: String
    public let parentIndex: Int
    public let bindTranslation: F3
    public let bindRotation: F4
    public let bindScale: F3
    public let inverseBindMatrix: M4
}

public final class Skeleton3D {
    public let joints: [Joint3D]
    public let order: [Int]
    public let indexByName: [String: Int]
    public let bindGlobal: [M4]

    init(_ skeleton: ModelPreviewPayload.Skeleton) {
        let count = skeleton.joints.count
        var list: [Joint3D] = []
        list.reserveCapacity(count)
        var map: [String: Int] = [:]
        map.reserveCapacity(count * 2)
        for (i, j) in skeleton.joints.enumerated() {
            list.append(Joint3D(
                name: j.name,
                parentIndex: Int(j.parentIndex),
                bindTranslation: j.bindTranslation,
                bindRotation: j.bindRotation,
                bindScale: j.bindScale,
                inverseBindMatrix: j.inverseBindMatrix
            ))
            if map[j.name] == nil { map[j.name] = i }
            if let leaf = j.name.split(separator: "/").last.map(String.init), map[leaf] == nil {
                map[leaf] = i
            }
        }
        joints = list
        indexByName = map

        var visited = [Bool](repeating: false, count: count)
        var topo: [Int] = []
        topo.reserveCapacity(count)
        func visit(_ i: Int) {
            if visited[i] { return }
            let p = list[i].parentIndex
            if p >= 0 && p < count && !visited[p] {
                visit(p)
            }
            visited[i] = true
            topo.append(i)
        }
        for i in 0 ..< count { visit(i) }
        order = topo

        var global = [M4](repeating: M3D.identity, count: count)
        for i in topo {
            let j = list[i]
            let local = M3D.tqs(j.bindTranslation, simd_quatf(vector: j.bindRotation), j.bindScale)
            global[i] = j.parentIndex >= 0 ? global[j.parentIndex] * local : local
        }
        bindGlobal = global
    }

    public func jointIndex(named name: String) -> Int? {
        if let i = indexByName[name] { return i }
        if let leaf = name.split(separator: "/").last.map(String.init) { return indexByName[leaf] }
        return nil
    }
}

public struct AnimationTrack3D {
    public let jointIndex: Int
    public let times: [Float]
    public let translations: [F3]
    public let rotations: [F4]
    public let scales: [F3]
}

public struct AnimationEvent3D: Equatable {
    public let time: Float
    public let name: String
}

public final class AnimationClip3D {
    public let name: String
    public let duration: Float
    private let channels: [LoomJointTrack]
    fileprivate let data: LoomBridgeObject
    fileprivate let byteCost: Int

    public var tracks: [AnimationTrack3D] {
        channels.map { track in
            var keys = [LoomJointKey](repeating: LoomJointKey(), count: Int(track.keys))
            let state = data.use { loom_pose_keys($0, track.joint, &keys, keys.count) }
            precondition(state == LOOM_BRIDGE_DONE)
            return AnimationTrack3D(jointIndex: Int(track.joint), times: keys.map(\.time),
                                    translations: track.channels & 1 == 0 ? [] : keys.map { $0.pose.translation.vector },
                                    rotations: track.channels & 2 == 0 ? [] : keys.map { $0.pose.rotation.vector },
                                    scales: track.channels & 4 == 0 ? [] : keys.map { $0.pose.scale.vector })
        }
    }
    public let trackForJoint: [Int32]
    public let events: [AnimationEvent3D]
    public let morphTracks: [MorphTrack3D]

    init(_ clip: ModelPreviewPayload.AnimationClip, morphs: ModelPreviewPayload.MorphClip?, jointCount: Int, values: inout [Float]) throws {
        name = clip.name
        duration = max(clip.duration, morphs?.duration ?? 0)
        morphTracks = (morphs?.tracks ?? []).map {
            MorphTrack3D(submesh: Int($0.meshIndex), targets: $0.weights.count / $0.times.count, times: $0.times, weights: $0.weights)
        }
        values.removeAll(keepingCapacity: true)
        values.reserveCapacity(clip.tracks.reduce(0) { $0 + $1.times.count + $1.translations.count + $1.rotations.count + $1.scales.count })
        var lut = [Int32](repeating: -1, count: jointCount)
        channels = clip.tracks.enumerated().map { index, t in
            lut[Int(t.jointIndex)] = Int32(index)
            values += t.times
            values += t.translations
            values += t.rotations
            values += t.scales
            let flags: UInt32 = (t.translations.isEmpty ? 0 : 1) | (t.rotations.isEmpty ? 0 : 2) | (t.scales.isEmpty ? 0 : 4)
            return LoomJointTrack(joint: t.jointIndex, keys: UInt32(t.times.count), channels: flags)
        }
        byteCost = values.count * 4
        data = try LoomBridgeObject(loom_pose_clip(channels, channels.count, values, values.count))
        trackForJoint = lut
        events = clip.events
            .map { AnimationEvent3D(time: $0.time, name: $0.name) }
            .sorted { $0.time < $1.time }
    }
}

public final class Model3DAsset {
    public let id: String
    public let submeshes: [ModelSubmesh3D]
    public let materials: [ModelMaterial3D]
    public let textures: [ModelTexture3D]
    public let skeleton: Skeleton3D?
    public let clips: [AnimationClip3D]
    public let clipIndexByName: [String: Int]
    fileprivate let poses: LoomBridgeObject?
    let morphLayout: MorphLayout3D?
    public let bindLo: F3
    public let bindHi: F3
    public let lo: F3
    public let hi: F3
    public let totalTriangles: Int
    public let byteCost: Int
    let jointRank: [Int32]
    let subtreeSize: [Int32]
    private let jointsByRank: [Int]
    private var partCache: [String: Model3DPart] = [:]
    private var missingParts: Set<String> = []
    private let partLock = NSLock()
    static let maxCachedParts = 512

    public func part(named name: String) -> Model3DPart? {
        partLock.lock()
        defer { partLock.unlock() }
        if let cached = partCache[name] { return cached }
        if missingParts.contains(name) { return nil }
        guard let skel = skeleton, let joint = skel.jointIndex(named: name), joint < jointRank.count else {
            if missingParts.count < Self.maxCachedParts { missingParts.insert(name) }
            return nil
        }
        let first = Int(jointRank[joint]), last = first + Int(subtreeSize[joint])
        var pieces: [Model3DPart.Piece] = []
        var lo = F3(repeating: .greatestFiniteMagnitude), hi = F3(repeating: -.greatestFiniteMagnitude)
        var triangles = 0
        for (i, sub) in submeshes.enumerated() where sub.rankOffsets.count > last {
            let start = Int(sub.rankOffsets[first]), end = Int(sub.rankOffsets[last])
            guard end > start else { continue }
            pieces.append(Model3DPart.Piece(submesh: i, indexStart: start * 3, indexCount: (end - start) * 3))
            triangles += end - start
            for r in first ..< last where r * 2 + 1 < sub.rankBounds.count && sub.rankOffsets[r + 1] > sub.rankOffsets[r] {
                lo = simd_min(lo, sub.rankBounds[r * 2])
                hi = simd_max(hi, sub.rankBounds[r * 2 + 1])
            }
        }
        let part = Model3DPart(name: name, joint: joint, pieces: pieces, triangles: triangles, lo: pieces.isEmpty ? .zero : lo, hi: pieces.isEmpty ? .zero : hi)
        if partCache.count < Self.maxCachedParts { partCache[name] = part }
        return part
    }

    func subtree(of joint: Int) -> ArraySlice<Int> {
        let first = Int(jointRank[joint])
        return jointsByRank[first ..< first + Int(subtreeSize[joint])]
    }

    func posedBounds(_ skin: [M4], hidden: Set<ObjectIdentifier>) -> (F3, F3)? {
        guard skin.count == jointRank.count else { return nil }
        var lo = F3(repeating: .greatestFiniteMagnitude), hi = F3(repeating: -.greatestFiniteMagnitude)
        for sub in submeshes where !hidden.contains(ObjectIdentifier(sub)) {
            guard sub.isSkinned, sub.rankBounds.count == skin.count * 2, sub.rankOffsets.count == skin.count + 1 else {
                lo = simd_min(lo, sub.lo)
                hi = simd_max(hi, sub.hi)
                continue
            }
            for joint in 0 ..< skin.count {
                let rank = Int(jointRank[joint])
                guard rank >= 0, rank < skin.count, sub.rankOffsets[rank + 1] > sub.rankOffsets[rank] else { continue }
                let box = M3D.transformBounds(skin[joint], sub.rankBounds[rank * 2], sub.rankBounds[rank * 2 + 1])
                lo = simd_min(lo, box.0)
                hi = simd_max(hi, box.1)
            }
        }
        return lo.x <= hi.x ? (lo, hi) : nil
    }

    public convenience init(id: String, payload: ModelPreviewPayload, limits: ModelPreviewLimits = .standard) throws {
        try payload.validate(limits: limits)
        try self.init(id: id, validatedPayload: payload)
    }

    private init(id: String, validatedPayload payload: ModelPreviewPayload) throws {
        for mesh in payload.meshes {
            var furthest: Int32 = 0
            for position in mesh.positions { furthest = max(furthest, Int32(bitPattern: position.bitPattern & 0x7FFF_FFFF)) }
            guard furthest <= Int32(bitPattern: ModelPreviewPayload.maxPositionMagnitude.bitPattern) else { throw ModelPreviewPayloadError.limitExceeded }
        }
        self.id = id
        let mats = payload.materials.map { ModelMaterial3D($0) }
        let texs = payload.textures.map { ModelTexture3D($0) }
        let skel = payload.skeleton.map { Skeleton3D($0) }
        let jointCount = skel?.joints.count ?? 0
        var ranks = [Int32](repeating: 0, count: jointCount)
        var sizes = [Int32](repeating: 1, count: jointCount)
        var byRank: [Int] = []
        if let skel {
            var children = [[Int]](repeating: [], count: jointCount)
            var roots: [Int] = []
            for (i, j) in skel.joints.enumerated() {
                if j.parentIndex >= 0 && j.parentIndex < jointCount && j.parentIndex != i { children[j.parentIndex].append(i) } else { roots.append(i) }
            }
            var visited = [Bool](repeating: false, count: jointCount)
            var order: [Int] = []
            var stack = roots.reversed().map { $0 }
            while let j = stack.popLast() {
                guard !visited[j] else { continue }
                visited[j] = true
                order.append(j)
                stack.append(contentsOf: children[j].reversed())
            }
            for j in 0 ..< jointCount where !visited[j] { order.append(j) }
            for (r, j) in order.enumerated() { ranks[j] = Int32(r) }
            byRank = order
            for j in order.reversed() {
                let p = skel.joints[j].parentIndex
                if p >= 0, p < jointCount, p != j, visited[p] { sizes[p] += sizes[j] }
            }
        }
        jointRank = ranks
        jointsByRank = byRank
        subtreeSize = sizes
        let reaches = MorphReach3D.all(payload)
        let subs = payload.meshes.indices.map { ModelSubmesh3D(payload.meshes[$0], ranks: ranks, reach: reaches[$0]) }
        var clipList: [AnimationClip3D] = []
        var clipMap: [String: Int] = [:]
        var morphClips: [String: ModelPreviewPayload.MorphClip] = [:]
        for c in payload.morphClips { morphClips[c.name] = c }
        let jointClips = Set(payload.animations.map(\.name))
        let morphOnly = payload.morphClips.filter { !jointClips.contains($0.name) }
            .map { ModelPreviewPayload.AnimationClip(name: $0.name, duration: $0.duration, tracks: []) }
        var keys: [Float] = []
        clipList.reserveCapacity(payload.animations.count + morphOnly.count)
        for c in payload.animations + morphOnly {
            let built = try AnimationClip3D(c, morphs: morphClips[c.name], jointCount: jointCount, values: &keys)
            if clipMap[built.name] == nil { clipMap[built.name] = clipList.count }
            clipList.append(built)
        }
        let poses: LoomBridgeObject?
        if let skel, !skel.joints.isEmpty {
            let joints = skel.joints.enumerated().map { i, j in
                let pose = LoomRigPose(translation: .init(j.bindTranslation), rotation: .init(j.bindRotation), scale: .init(j.bindScale))
                return LoomPoseJoint(pose: pose, rank: ranks[i], size: sizes[i])
            }
            poses = try withExtendedLifetime(clipList) {
                try LoomBridgeObject(loom_pose_set(joints, joints.count, clipList.map(\.data.id), clipList.count))
            }
        } else {
            poses = nil
        }
        self.poses = poses
        materials = mats
        textures = texs
        submeshes = subs
        skeleton = skel
        clips = clipList
        clipIndexByName = clipMap
        morphLayout = MorphLayout3D(payload.meshes, jointCount: jointCount)

        var bLo = F3(repeating: .greatestFiniteMagnitude)
        var bHi = F3(repeating: -.greatestFiniteMagnitude)
        var tris = 0
        var bytes = 0
        for s in subs {
            bLo = simd_min(bLo, s.lo)
            bHi = simd_max(bHi, s.hi)
            tris += s.triangles
            bytes += s.vertices.count * MemoryLayout<ModelVertex3D>.stride + s.indices.count * 4 + (s.morph?.byteCost ?? 0)
        }
        for t in texs {
            bytes += t.pixels.count
        }
        if let skel {
            bytes += skel.joints.count * MemoryLayout<Joint3D>.stride
        }
        for c in clipList {
            bytes += c.byteCost
            for tr in c.morphTracks { bytes += (tr.times.count + tr.weights.count) * 4 }
        }
        if subs.isEmpty {
            bLo = .zero
            bHi = .zero
        }
        bindLo = bLo
        bindHi = bHi
        totalTriangles = tris
        byteCost = bytes

        var animLo = bLo
        var animHi = bHi
        if let skel, let poses, !clipList.isEmpty {
            let jointCount = skel.joints.count
            var squares = [Float](repeating: -1, count: jointCount)
            var minWeightSum: Float = 1, maxWeightSum: Float = 1
            var cardReach: Float = 0
            var bindPos = [F3](repeating: .zero, count: jointCount)
            for j in 0 ..< jointCount {
                let c = skel.bindGlobal[j].columns.3
                bindPos[j] = F3(c.x, c.y, c.z)
            }
            @inline(__always) func widen(_ joint: Int, _ weight: Float, _ p: F3, _ box: (F3, F3)?) {
                guard weight > 0, joint < jointCount else { return }
                let bind = bindPos[joint]
                var far = p - bind
                if let box { far = simd_max(simd_abs(box.0 - bind), simd_abs(box.1 - bind)) }
                let squared = simd_length_squared(far)
                if squared > squares[joint] { squares[joint] = squared }
            }
            for (s, reach) in zip(subs, reaches) where s.isSkinned {
                for (i, v) in s.vertices.enumerated() {
                    let p = F3(v.px, v.py, v.pz), box = reach?.box(i, p)
                    let sum = v.w0 + v.w1 + v.w2 + v.w3
                    minWeightSum = min(minWeightSum, sum)
                    maxWeightSum = max(maxWeightSum, sum)
                    if v.pad0 != 0 {
                        let x = Float(Int16(truncatingIfNeeded: v.pad0)) / 1024
                        let y = Float(Int16(truncatingIfNeeded: v.pad0 >> 16)) / 1024
                        cardReach = max(cardReach, (x * x + y * y).squareRoot())
                    }
                    widen(Int(v.j0), v.w0, p, box)
                    widen(Int(v.j1), v.w1, p, box)
                    widen(Int(v.j2), v.w2, p, box)
                    widen(Int(v.j3), v.w3, p, box)
                }
            }
            for j in squares.indices where squares[j] > 0 { squares[j] = squares[j].squareRoot() }
            let jointRadii = squares
            var cardLo = bLo, cardHi = bHi
            var gPose = [M4](repeating: M3D.identity, count: jointCount)
            var pose = [LoomRigPose](repeating: LoomRigPose(), count: jointCount)
            for (index, clip) in clipList.enumerated() {
                let sampleCount = 8
                for step in 0 ... sampleCount {
                    let t = clip.duration > 0 ? clip.duration * Float(step) / Float(sampleCount) : 0
                    var sample = LoomPoseSample(clip: Int32(index), root: -1, time: t, weight: 1, mode: LOOM_POSE_BASE)
                    let state = poses.use { loom_pose_evaluate($0, &sample, 1, [], 0, &pose, jointCount) }
                    precondition(state == LOOM_BRIDGE_DONE)
                    for j in skel.order {
                        let joint = skel.joints[j]
                        let local = M3D.tqs(pose[j].translation.vector, simd_quatf(vector: pose[j].rotation.vector), pose[j].scale.vector)
                        gPose[j] = joint.parentIndex >= 0 ? gPose[joint.parentIndex] * local : local
                        if cardReach > 0 {
                            let (x, y, z, t) = gPose[j].columns
                            let scale = max(simd_length(F3(x.x, x.y, x.z)),
                                            simd_length(F3(y.x, y.y, y.z)), simd_length(F3(z.x, z.y, z.z)))
                            let radius = F3(repeating: scale * max(0, jointRadii[j]))
                            let jointPosition = F3(t.x, t.y, t.z)
                            cardLo = simd_min(cardLo, jointPosition - radius)
                            cardHi = simd_max(cardHi, jointPosition + radius)
                        }
                        guard jointRadii[j] >= 0 else { continue }
                        let skin = gPose[j] * joint.inverseBindMatrix
                        let center = skin * F4(bindPos[j], 1)
                        let pos = F3(center.x, center.y, center.z)
                        let (x, y, z, _) = skin.columns
                        let ext = F3(
                            simd_length(F3(x.x, y.x, z.x)),
                            simd_length(F3(x.y, y.y, z.y)),
                            simd_length(F3(x.z, y.z, z.z))
                        ) * jointRadii[j]
                        animLo = simd_min(animLo, pos - ext)
                        animHi = simd_max(animHi, pos + ext)
                    }
                }
            }
            if minWeightSum != 1 || maxWeightSum != 1 {
                animLo = simd_min(animLo * minWeightSum, animLo * maxWeightSum)
                animHi = simd_max(animHi * minWeightSum, animHi * maxWeightSum)
            }
            if cardReach > 0 {
                let reach = F3(repeating: cardReach)
                animLo = simd_min(cardLo, animLo - reach)
                animHi = simd_max(cardHi, animHi + reach)
            }
        }
        lo = animLo
        hi = animHi
    }

    public convenience init(id: String, data: Data, limits: ModelPreviewLimits = .standard) throws {
        let payload = try ModelPreviewPayload.decode(data, limits: limits)
        try self.init(id: id, validatedPayload: payload)
    }

    public func material(at index: Int) -> ModelMaterial3D {
        guard index >= 0 && index < materials.count else { return .fallback }
        return materials[index]
    }

    func texture(at index: Int) -> ModelTexture3D? { textures.indices.contains(index) ? textures[index] : nil }
}

public struct AnimationLayer3D: Equatable {
    public var clip: String
    public var weight: Float
    public var joint: String?
    public var sync: Bool
    public var loop: Bool
    public var additive: Bool

    public init(clip: String, weight: Float = 1, joint: String? = nil, sync: Bool? = nil, loop: Bool = true, additive: Bool = false) {
        self.clip = clip
        self.weight = weight
        self.joint = joint
        self.sync = sync ?? (joint == nil && !additive)
        self.loop = loop
        self.additive = additive
    }
}

public final class AnimationPlayer3D {
    public static let maxLayers = 4

    struct Layer {
        var clip: Int
        var weight: Float
        var root: Int
        var sync: Bool
        var loop: Bool
        var additive: Bool
        var time: Float
        var mask: [Float]
    }

    public let asset: Model3DAsset
    public private(set) var clipIndex: Int = -1
    public private(set) var clipName: String = ""
    public private(set) var time: Float = 0
    public private(set) var speed: Float = 1
    public private(set) var loop: Bool = true
    public private(set) var playing: Bool = false

    private var blendFromClip: Int = -1
    private var blendFromTime: Float = 0
    private var blendFromLoop: Bool = true
    private var blendFromSnapshot: Bool = false
    private var blendDuration: Float = 0
    private var blendElapsed: Float = 0

    var local: [LoomRigPose]
    var localT: [F3] {
        get { local.map { $0.translation.vector } }
        set { for i in local.indices { local[i].translation = .init(newValue[i]) } }
    }
    var localR: [F4] {
        get { local.map { $0.rotation.vector } }
        set { for i in local.indices { local[i].rotation = .init(newValue[i]) } }
    }
    var localS: [F3] {
        get { local.map { $0.scale.vector } }
        set { for i in local.indices { local[i].scale = .init(newValue[i]) } }
    }
    private var snapshot: [LoomRigPose] = []
    private var samples: [LoomPoseSample] = []
    private var morph: MorphPose3D?
    private var morphedMeshes: [Int: MorphedMesh3D] = [:]

    public internal(set) var globalPose: [M4]
    public private(set) var skinMatrices: [M4]
    var poseDirty: Bool = true
    var rig: CharacterRig3D?
    private var locomotionClip: Int = -1
    private var locomotionWeight: Float = 0
    private var customEvents: [String: [AnimationEvent3D]] = [:]
    var pendingEvents: [(name: String, clip: String)] = []
    private(set) var layers: [Layer] = []

    public var layerCount: Int { layers.count }

    public var isBlending: Bool {
        blendDuration > 0 && blendElapsed < blendDuration && (blendFromClip >= 0 || blendFromSnapshot)
    }

    public var isActive: Bool {
        (playing && clipIndex >= 0 && speed != 0) || isBlending || layersAdvance
    }

    private var layersAdvance: Bool {
        for l in layers where l.weight > 0 && !l.sync && (speed != 0 || l.additive) && asset.clips[l.clip].duration > 1e-6 {
            let rate = l.additive ? 1 : speed
            if l.loop || (rate > 0 ? l.time < asset.clips[l.clip].duration : l.time > 0) { return true }
        }
        return false
    }

    public func setLayers(_ specs: [AnimationLayer3D]) {
        let skel = asset.skeleton
        var resolved: [(clip: Int, weight: Float, root: Int, sync: Bool, loop: Bool, additive: Bool)] = []
        resolved.reserveCapacity(min(specs.count, Self.maxLayers))
        for spec in specs {
            guard resolved.count < Self.maxLayers, let ci = asset.clipIndexByName[spec.clip] else { continue }
            let w = spec.weight.isFinite ? max(0, min(1, spec.weight)) : 0
            var root = -1
            if let joint = spec.joint {
                root = skel?.jointIndex(named: joint) ?? -2
            }
            resolved.append((ci, w, root, spec.sync, spec.loop, spec.additive))
        }
        if resolved.count == layers.count && zip(resolved, layers).allSatisfy({ $0.clip == $1.clip && $0.root == $1.root && $0.sync == $1.sync && $0.loop == $1.loop && $0.additive == $1.additive }) {
            for i in 0 ..< layers.count where layers[i].weight != resolved[i].weight {
                layers[i].weight = resolved[i].weight
                poseDirty = true
            }
            return
        }
        var next: [Layer] = []
        next.reserveCapacity(resolved.count)
        let count = skel?.joints.count ?? 0
        for r in resolved {
            var mask: [Float] = []
            if morph != nil, r.root >= 0 {
                mask = [Float](repeating: 0, count: count)
                for j in asset.subtree(of: r.root) { mask[j] = 1 }
            }
            let kept = layers.first { $0.clip == r.clip }?.time ?? 0
            next.append(Layer(clip: r.clip, weight: r.weight, root: r.root, sync: r.sync, loop: r.loop, additive: r.additive, time: kept, mask: mask))
        }
        layers = next
        poseDirty = true
    }

    public init(asset: Model3DAsset) {
        self.asset = asset
        morph = asset.morphLayout.map(MorphPose3D.init)
        let n = asset.skeleton?.joints.count ?? 0
        local = asset.skeleton?.joints.map { LoomRigPose(translation: .init($0.bindTranslation), rotation: .init($0.bindRotation), scale: .init($0.bindScale)) } ?? []
        globalPose = asset.skeleton?.bindGlobal ?? []
        skinMatrices = [M4](repeating: M3D.identity, count: n)
        if let skel = asset.skeleton {
            for i in 0 ..< n {
                skinMatrices[i] = globalPose[i] * skel.joints[i].inverseBindMatrix
            }
        }
        poseDirty = false
    }

    func setLocomotionBlend(clip: Int, weight: Float) {
        let w = weight.isFinite ? max(0, min(1, weight)) : 0
        let c = clip >= 0 && clip < asset.clips.count ? clip : -1
        if c != locomotionClip || abs(w - locomotionWeight) > 1e-5 {
            locomotionClip = c
            locomotionWeight = w
            poseDirty = true
        }
    }

    func markPoseDirty() { poseDirty = true }

    public func setCustomEvents(_ map: [String: [AnimationEvent3D]]) {
        customEvents = map.mapValues { $0.sorted { $0.time < $1.time } }
    }

    public func play(clip name: String, loop: Bool = true, blend: Float = 0, speed: Float? = nil, startTime: Float? = nil) {
        guard let nextIndex = asset.clipIndexByName[name] else {
            return
        }
        let clampedBlend = blend.isFinite ? max(0, min(10, blend)) : 0
        if clampedBlend > 1e-4 && clipIndex >= 0 {
            if isBlending {
                evaluateLocalPose(baseOnly: true)
                evaluateBaseMorphs()
                morph?.capture()
                snapshot = local
                blendFromSnapshot = true
                blendFromClip = -1
            } else {
                blendFromSnapshot = false
                blendFromClip = clipIndex
                blendFromTime = time
                blendFromLoop = self.loop
            }
            blendDuration = clampedBlend
            blendElapsed = 0
        } else {
            blendFromSnapshot = false
            blendFromClip = -1
            blendDuration = 0
            blendElapsed = 0
        }
        clipIndex = nextIndex
        clipName = name
        self.loop = loop
        if let speed, speed.isFinite {
            self.speed = max(-20, min(20, speed))
        }
        let dur = asset.clips[nextIndex].duration
        if let startTime, startTime.isFinite {
            time = Self.clampOrWrap(startTime, duration: dur, loop: loop)
        } else {
            time = 0
        }
        playing = true
        poseDirty = true
        collectEventsAtStart(clipIndex: nextIndex, startTime: time)
    }

    public func stop() {
        playing = false
        blendFromSnapshot = false
        blendFromClip = -1
        blendDuration = 0
        blendElapsed = 0
    }

    public func setSpeed(_ value: Float) {
        guard value.isFinite else { return }
        speed = max(-20, min(20, value))
    }

    public func setTime(_ value: Float) {
        guard value.isFinite else { return }
        if clipIndex >= 0 {
            let dur = asset.clips[clipIndex].duration
            time = Self.clampOrWrap(value, duration: dur, loop: loop)
        } else {
            time = max(0, value)
        }
        poseDirty = true
    }

    public func advance(dt: Float) {
        guard dt > 0, dt.isFinite else { return }
        for i in 0 ..< layers.count where !layers[i].sync && layers[i].weight > 0 {
            let dur = asset.clips[layers[i].clip].duration
            let next = Self.clampOrWrap(layers[i].time + dt * (layers[i].additive ? 1 : speed), duration: dur, loop: layers[i].loop)
            if next != layers[i].time {
                layers[i].time = next
                poseDirty = true
            }
        }
        if isBlending {
            blendElapsed += dt
            if !blendFromSnapshot && blendFromClip >= 0 {
                let fDur = asset.clips[blendFromClip].duration
                blendFromTime = Self.clampOrWrap(blendFromTime + dt * speed, duration: fDur, loop: blendFromLoop)
            }
            if blendElapsed >= blendDuration {
                blendElapsed = blendDuration
                blendFromClip = -1
                blendFromSnapshot = false
                blendDuration = 0
            }
            poseDirty = true
        }
        guard playing, clipIndex >= 0 else { return }
        let clip = asset.clips[clipIndex]
        let delta = dt * speed
        if delta == 0 { return }
        let prev = time
        let dur = clip.duration
        if dur <= 1e-6 {
            time = 0
            if !loop { playing = false }
            poseDirty = true
            return
        }
        let rawNext = prev + delta
        if loop {
            let wrapped = Self.wrappedTime(rawNext, duration: dur)
            collectEvents(clip: clip, from: prev, to: rawNext, duration: dur, looped: true)
            time = wrapped
        } else {
            if delta > 0 {
                let clamped = min(dur, rawNext)
                collectEvents(clip: clip, from: prev, to: clamped, duration: dur, looped: false)
                time = clamped
                if clamped >= dur { playing = false }
            } else {
                let clamped = max(0, rawNext)
                collectEvents(clip: clip, from: prev, to: clamped, duration: dur, looped: false)
                time = clamped
                if clamped <= 0 { playing = false }
            }
        }
        poseDirty = true
    }

    private func collectEventsAtStart(clipIndex: Int, startTime: Float) {
        let clip = asset.clips[clipIndex]
        emitMatching(events: clip.events, clipName: clip.name) { abs($0 - startTime) <= 1e-5 && startTime == 0 }
        if let extra = customEvents[clip.name] {
            emitMatching(events: extra, clipName: clip.name) { abs($0 - startTime) <= 1e-5 && startTime == 0 }
        }
        if let anyExtra = customEvents[""] {
            emitMatching(events: anyExtra, clipName: clip.name) { abs($0 - startTime) <= 1e-5 && startTime == 0 }
        }
    }

    private func collectEvents(clip: AnimationClip3D, from: Float, to: Float, duration: Float, looped: Bool) {
        guard !clip.events.isEmpty || !customEvents.isEmpty else { return }
        let check: (Float) -> Bool
        if to >= from {
            if looped && to >= duration {
                let wrapped = to.truncatingRemainder(dividingBy: duration)
                let multi = (to - from) >= duration
                check = { t in
                    if multi { return true }
                    return (t > from && t <= duration) || (t >= 0 && t <= wrapped)
                }
            } else {
                check = { t in t > from && t <= to }
            }
        } else {
            if looped && to < 0 {
                var wrapped = to.truncatingRemainder(dividingBy: duration)
                if wrapped < 0 { wrapped += duration }
                let multi = (from - to) >= duration
                check = { t in
                    if multi { return true }
                    return (t >= 0 && t < from) || (t >= wrapped && t <= duration)
                }
            } else {
                check = { t in t >= to && t < from }
            }
        }
        emitMatching(events: clip.events, clipName: clip.name, predicate: check)
        if let extra = customEvents[clip.name] {
            emitMatching(events: extra, clipName: clip.name, predicate: check)
        }
        if let anyExtra = customEvents[""] {
            emitMatching(events: anyExtra, clipName: clip.name, predicate: check)
        }
    }

    private func emitMatching(events: [AnimationEvent3D], clipName: String, predicate: (Float) -> Bool) {
        guard !events.isEmpty else { return }
        for e in events where predicate(e.time) {
            if pendingEvents.count < 16 {
                pendingEvents.append((e.name, clipName))
            }
        }
    }

    private static func clampOrWrap(_ value: Float, duration: Float, loop: Bool) -> Float {
        guard duration > 1e-6 else { return 0 }
        if loop { return wrappedTime(value, duration: duration) }
        return max(0, min(duration, value))
    }

    private static func wrappedTime(_ value: Float, duration: Float) -> Float {
        if value >= 0 && value < duration { return value }
        let remainder = value.truncatingRemainder(dividingBy: duration)
        return remainder < 0 ? remainder + duration : remainder
    }

    public func ensureEvaluated() {
        guard poseDirty else { return }
        evaluatePose()
    }

    private var phase: Float {
        guard clipIndex >= 0, asset.clips[clipIndex].duration > 1e-6 else { return -1 }
        return max(0, min(1, time / asset.clips[clipIndex].duration))
    }

    public func morphWeights(submesh: Int) -> ArraySlice<Float> {
        guard let morph else { return [] }
        return morph.weights[morph.range(of: submesh)]
    }

    var isMorphed: Bool {
        guard morph != nil else { return false }
        ensureEvaluated()
        return asset.submeshes.indices.contains { asset.submeshes[$0].morph?.moves(morphWeights(submesh: $0)) == true }
    }

    func morphed(submesh index: Int) -> MorphedMesh3D? {
        guard morph != nil, asset.submeshes.indices.contains(index), let shape = asset.submeshes[index].morph else { return nil }
        ensureEvaluated()
        let weights = morphWeights(submesh: index)
        guard shape.moves(weights) else { return nil }
        let mesh = morphedMeshes[index] ?? MorphedMesh3D()
        morphedMeshes[index] = mesh
        mesh.update(shape, weights, base: asset.submeshes[index].vertices)
        return mesh
    }

    private func evaluateBaseMorphs() {
        guard morph != nil else { return }
        morph?.pose(clipIndex >= 0 ? asset.clips[clipIndex].morphTracks : [], at: time)
        guard isBlending else { return }
        if !blendFromSnapshot { morph?.poseOrigin(asset.clips[blendFromClip].morphTracks, at: blendFromTime) }
        morph?.blendFromOrigin(max(0, min(1, blendElapsed / blendDuration)))
    }

    private func evaluateMorphs() {
        guard morph != nil else { return }
        evaluateBaseMorphs()
        let phase = self.phase
        if locomotionClip >= 0 && locomotionWeight > 0 && phase >= 0 {
            let clip = asset.clips[locomotionClip]
            morph?.mix(clip.morphTracks, at: phase * clip.duration, weight: locomotionWeight, mask: [])
        }
        for layer in layers where layer.weight > 0 && layer.root >= -1 {
            let clip = asset.clips[layer.clip]
            let at = layer.sync && phase >= 0 ? phase * clip.duration : layer.time
            if layer.additive {
                morph?.add(clip.morphTracks, at: at, weight: layer.weight, mask: layer.mask)
            } else {
                morph?.mix(clip.morphTracks, at: at, weight: layer.weight, mask: layer.mask)
            }
        }
    }

    private func evaluateLocalPose(baseOnly: Bool = false) {
        guard let poses = asset.poses else { return }
        samples.removeAll(keepingCapacity: true)
        samples.append(LoomPoseSample(clip: Int32(clipIndex), root: -1, time: time, weight: 1, mode: LOOM_POSE_BASE))
        if isBlending {
            let alpha = max(0, min(1, blendElapsed / blendDuration))
            samples.append(LoomPoseSample(clip: Int32(blendFromClip), root: -1, time: blendFromTime, weight: alpha, mode: LOOM_POSE_FROM))
        }
        if !baseOnly {
            let phase = self.phase
            if locomotionClip >= 0 && locomotionWeight > 0 && phase >= 0 {
                let t = phase * asset.clips[locomotionClip].duration
                samples.append(LoomPoseSample(clip: Int32(locomotionClip), root: -1, time: t, weight: locomotionWeight, mode: LOOM_POSE_WALK))
            }
            for layer in layers where layer.weight > 0 && layer.root >= -1 {
                let t = layer.sync && phase >= 0 ? phase * asset.clips[layer.clip].duration : layer.time
                samples.append(LoomPoseSample(clip: Int32(layer.clip), root: Int32(layer.root), time: t, weight: layer.weight,
                                               mode: layer.additive ? LOOM_POSE_ADD : LOOM_POSE_REPLACE))
            }
        }
        let state = poses.use { loom_pose_evaluate($0, samples, samples.count, snapshot, snapshot.count, &local, local.count) }
        precondition(state == LOOM_BRIDGE_DONE)
    }

    public func evaluatePose() {
        evaluateMorphs()
        guard let skel = asset.skeleton else {
            poseDirty = false
            return
        }
        evaluateLocalPose()
        if rig?.apply(to: self) != true { composeGlobals() }
        Self.skin(skel, globalPose, into: &skinMatrices)
        poseDirty = false
    }

    private static func skin(_ skel: Skeleton3D, _ globals: [M4], into matrices: inout [M4]) {
        let joints = skel.joints
        for j in joints.indices { matrices[j] = globals[j] * joints[j].inverseBindMatrix }
    }

    func readGlobals(_ matrices: [LoomRigMatrix]) -> Bool {
        guard matrices.count == globalPose.count else { return false }
        for (j, m) in matrices.enumerated() {
            globalPose[j] = M4(columns: (m.columns.0.vector, m.columns.1.vector, m.columns.2.vector, m.columns.3.vector))
        }
        return true
    }

    func composeGlobals(from joint: Int) { composeGlobals(asset.subtree(of: joint)) }

    func composeGlobals(_ joints: ArraySlice<Int>? = nil) {
        guard let skel = asset.skeleton else { return }
        for j in joints ?? skel.order[...] {
            let pose = local[j]
            let matrix = M3D.tqs(pose.translation.vector, simd_quatf(vector: pose.rotation.vector), pose.scale.vector)
            let parent = skel.joints[j].parentIndex
            globalPose[j] = parent >= 0 ? globalPose[parent] * matrix : matrix
        }
    }

    public static func slerp(_ a: F4, _ b: F4, _ u: Float) -> F4 {
        loom_pose_slerp(.init(a), .init(b), u).vector
    }

    public static func sampleTrack(_ track: AnimationTrack3D, at time: Float, bindT: F3, bindR: F4, bindS: F3) -> (F3, F4, F3) {
        guard !track.times.isEmpty else { return (bindT, bindR, bindS) }
        let at = loom_pose_interval(track.times, track.times.count, time)
        let i = at.from, j = at.to
        if i == j {
            return (track.translations.isEmpty ? bindT : track.translations[i],
                    track.rotations.isEmpty ? bindR : track.rotations[i],
                    track.scales.isEmpty ? bindS : track.scales[i])
        }
        let u = F3(repeating: at.share)
        return (track.translations.isEmpty ? bindT : simd_mix(track.translations[i], track.translations[j], u),
                track.rotations.isEmpty ? bindR : slerp(track.rotations[i], track.rotations[j], at.share),
                track.scales.isEmpty ? bindS : simd_mix(track.scales[i], track.scales[j], u))
    }

    public static func skinPoint(
        _ position: F3,
        normal: F3,
        joints: SIMD4<UInt16>,
        weights: F4,
        skinMatrices: [M4]
    ) -> (position: F3, normal: F3) {
        guard !skinMatrices.isEmpty else { return (position, normal) }
        let maxJ = skinMatrices.count - 1
        let m0 = skinMatrices[min(Int(joints.x), maxJ)]
        let m1 = skinMatrices[min(Int(joints.y), maxJ)]
        let m2 = skinMatrices[min(Int(joints.z), maxJ)]
        let m3 = skinMatrices[min(Int(joints.w), maxJ)]
        let skin = M4(columns: (
            m0.columns.0 * weights.x + m1.columns.0 * weights.y + m2.columns.0 * weights.z + m3.columns.0 * weights.w,
            m0.columns.1 * weights.x + m1.columns.1 * weights.y + m2.columns.1 * weights.z + m3.columns.1 * weights.w,
            m0.columns.2 * weights.x + m1.columns.2 * weights.y + m2.columns.2 * weights.z + m3.columns.2 * weights.w,
            m0.columns.3 * weights.x + m1.columns.3 * weights.y + m2.columns.3 * weights.z + m3.columns.3 * weights.w
        ))
        let p4 = skin * F4(position, 1)
        let n3 = simd_float3x3(
            F3(skin.columns.0.x, skin.columns.0.y, skin.columns.0.z),
            F3(skin.columns.1.x, skin.columns.1.y, skin.columns.1.z),
            F3(skin.columns.2.x, skin.columns.2.y, skin.columns.2.z)
        ) * normal
        let nl = simd_length(n3)
        return (F3(p4.x, p4.y, p4.z), nl > 1e-6 ? n3 / nl : normal)
    }
}

public enum ModelLibrary {
    private struct CacheKey: Hashable {
        let scope: String?
        let name: String
        let trust: UInt8
    }

    private static let lock = NSLock()
    private static var registeredPayloads: [String: Data] = [:]
    private static var cache: [CacheKey: Model3DAsset] = [:]
    private static var order: [CacheKey] = []
    private static var cachedBytes = 0
    private static let maxCachedAssets = 64
    private static let maxCachedBytes = 128 << 20

    public static func limits(for trust: LoomTrust) -> ModelPreviewLimits {
        switch trust {
        case .untrusted: return .untrusted
        case .user: return .plugin
        case .app: return .standard
        }
    }

    private static func trustBucket(_ trust: LoomTrust) -> UInt8 {
        switch trust {
        case .untrusted: return 0
        case .user: return 1
        case .app: return 2
        }
    }

    public static func registerPayload(name: String, data: Data) {
        lock.lock()
        registeredPayloads[name] = data
        evict(named: name)
        lock.unlock()
    }

    public static func register(name: String, payload: ModelPreviewPayload) {
        registerPayload(name: name, data: payload.encoded())
    }

    public static func unregister(name: String) {
        lock.lock()
        registeredPayloads[name] = nil
        evict(named: name)
        lock.unlock()
    }

    public static func clearCache() {
        lock.lock()
        cache.removeAll()
        order.removeAll()
        cachedBytes = 0
        lock.unlock()
    }

    static func asset(named name: String, from source: LoomModelAssetSource, trust: LoomTrust) -> Model3DAsset? {
        guard let data = source.modelPayloadData(named: name) else { return nil }
        return asset(named: name, sourceScope: source.modelAssetScope, data: data, trust: trust)
    }

    public static func asset(named name: String, sourceScope: String? = nil, data: Data? = nil, trust: LoomTrust) -> Model3DAsset? {
        let key = CacheKey(scope: sourceScope, name: name, trust: trustBucket(trust))
        lock.lock()
        if let found = cache[key] {
            lock.unlock()
            return found
        }
        let rawData = data ?? (sourceScope == nil ? registeredPayloads[name] : nil)
        lock.unlock()
        guard let rawData else { return nil }
        guard let built = try? Model3DAsset(id: name, data: rawData, limits: limits(for: trust)) else {
            return nil
        }
        guard built.byteCost <= maxCachedBytes else { return built }
        lock.lock()
        if let existing = cache[key] {
            lock.unlock()
            return existing
        }
        while (cache.count >= maxCachedAssets || cachedBytes + built.byteCost > maxCachedBytes), !order.isEmpty {
            let old = order.removeFirst()
            if let removed = cache.removeValue(forKey: old) {
                cachedBytes = max(0, cachedBytes - removed.byteCost)
            }
        }
        cache[key] = built
        order.append(key)
        cachedBytes += built.byteCost
        lock.unlock()
        return built
    }

    static var cachedAssetCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return cache.count
    }

    public static func hasRegistered(name: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return registeredPayloads[name] != nil
    }

    private static func evict(named name: String) {
        let drop = cache.keys.filter { $0.name == name }
        for k in drop {
            if let removed = cache.removeValue(forKey: k) {
                cachedBytes = max(0, cachedBytes - removed.byteCost)
            }
        }
        order.removeAll { $0.name == name }
    }
}
