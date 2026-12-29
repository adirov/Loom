import CLoomBridge
import Foundation
import LoomBridge
import LoomSIMD
import LoomCore
import LoomModelPayload
import protocol LoomUI.LoomModelAssetSource

public typealias ModelVertex3D = LoomModelVertex3D

protocol ModelUpload3D: AnyObject {}

public final class ModelTexture3D {
    let rasterAsset = RasterAsset3D()
    public let width: Int, height: Int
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
    public let color: F4, packedColor: UInt32
    public let metalness: UInt8, roughness: UInt8, materialKind: UInt8
    public let textureIndex: Int, normalIndex: Int, normalScale: Float, finishIndex: Int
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
        public let submesh: Int, indexStart: Int, indexCount: Int
    }

    public let name: String
    public let joint: Int
    public let pieces: [Piece]
    public let triangles: Int
    public let lo: F3, hi: F3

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
    public let lo: F3, hi: F3
    let rankOffsets: [UInt32]
    let rankBounds: [F3]
    var upload: ModelUpload3D? {
        didSet {
            guard upload != nil else { return }
            indices = []
            if morph == nil { vertices = [] }
        }
    }

    init(_ mesh: ModelPreviewPayload.Mesh, builder: UInt64, tracks: [Float]) throws {
        let morph = ModelMorph3D(mesh)
        let result = withExtendedLifetime(morph) {
            loom_mesh_prepare(builder, morph?.morph.id ?? 0, mesh.positions, mesh.positions.count,
                              mesh.normals, mesh.normals.count, mesh.indices, mesh.indices.count,
                              mesh.texcoords, mesh.texcoords.count, mesh.colors, mesh.colors.count,
                              mesh.cards, mesh.cards.count, mesh.jointWeights, mesh.jointWeights.count,
                              mesh.jointIndices, mesh.jointIndices.count, tracks, tracks.count)
        }
        if result.mesh.state == LOOM_BRIDGE_REFUSED { throw ModelPreviewPayloadError.limitExceeded }
        let prepared = try LoomBridgeObject(result.mesh)
        var vertices = [ModelVertex3D](repeating: .init(), count: result.mesh.length)
        var indices = [UInt32](repeating: 0, count: mesh.indices.count)
        var offsets = [UInt32](repeating: 0, count: result.ranks == 0 ? 0 : result.ranks + 1)
        var bounds = [LoomRigVector](repeating: .init(), count: result.ranks * 2)
        try prepared.use { id in
            guard loom_mesh_vertices(id, &vertices, vertices.count) == LOOM_BRIDGE_DONE,
                  loom_mesh_indices(id, &indices, indices.count) == LOOM_BRIDGE_DONE,
                  loom_mesh_offsets(id, &offsets, offsets.count) == LOOM_BRIDGE_DONE,
                  loom_mesh_bounds(id, &bounds, bounds.count) == LOOM_BRIDGE_DONE else { throw LoomBridgeError.failed }
        }
        self.vertices = vertices
        self.indices = indices
        rankOffsets = offsets
        rankBounds = bounds.map(\.vector)
        name = mesh.name
        hasCards = result.cards
        triangles = mesh.triangleCount
        materialIndex = Int(mesh.material)
        isSkinned = mesh.isSkinned
        self.morph = morph
        lo = result.bounds.lo.vector
        hi = result.bounds.hi.vector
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
    public let bindTranslation: F3, bindRotation: F4, bindScale: F3
    public let inverseBindMatrix: M4
}

public final class Skeleton3D {
    public let joints: [Joint3D], order: [Int], indexByName: [String: Int]
    public let bindGlobal: [M4]

    init(_ skeleton: ModelPreviewPayload.Skeleton, builder: UInt64, ranks: [LoomMeshOrder]) throws {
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
            if j.name.utf8.contains(UInt8(ascii: "/")), let leaf = j.name.split(separator: "/").last.map(String.init), map[leaf] == nil {
                map[leaf] = i
            }
        }
        joints = list
        indexByName = map

        order = ranks.map { Int($0.parentFirst) }
        var global = [M4](repeating: M3D.identity, count: count)
        guard loom_mesh_global(builder, &global, count) == LOOM_BRIDGE_DONE else { throw LoomBridgeError.failed }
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
    public let translations: [F3], rotations: [F4], scales: [F3]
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
    public let submeshes: [ModelSubmesh3D], materials: [ModelMaterial3D], textures: [ModelTexture3D]
    public let skeleton: Skeleton3D?, clips: [AnimationClip3D], clipIndexByName: [String: Int]
    fileprivate let poses: LoomBridgeObject?
    let morphLayout: MorphLayout3D?
    public let bindLo: F3, bindHi: F3
    public let lo: F3
    public let hi: F3
    public let totalTriangles: Int, byteCost: Int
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
        guard let poses, skin.count == jointRank.count else { return nil }
        let mask = submeshes.map { UInt8(hidden.contains(ObjectIdentifier($0)) ? 1 : 0) }
        var out = LoomPoseBounds()
        let state = poses.use { loom_pose_bounds($0, skin, skin.count, mask, mask.count, &out) }
        return state == LOOM_BRIDGE_DONE ? (out.lo.vector, out.hi.vector) : nil
    }

    public convenience init(id: String, payload: ModelPreviewPayload, limits: ModelPreviewLimits = .standard) throws {
        try payload.validate(limits: limits)
        try self.init(id: id, validatedPayload: payload)
    }

    private init(id: String, validatedPayload payload: ModelPreviewPayload) throws {
        self.id = id
        let mats = payload.materials.map { ModelMaterial3D($0) }
        let texs = payload.textures.map { ModelTexture3D($0) }
        let joints = (payload.skeleton?.joints ?? []).map { j in
            let pose = LoomRigPose(translation: .init(j.bindTranslation), rotation: .init(j.bindRotation), scale: .init(j.bindScale))
            return LoomPoseJoint(pose: pose, inverse_bind: LoomRigMatrix(j.inverseBindMatrix), parent: Int32(j.parentIndex))
        }
        let jointCount = joints.count
        let builder = try LoomBridgeObject(loom_mesh_begin(joints, jointCount))
        var ranks = [LoomMeshOrder](repeating: .init(), count: jointCount)
        guard loom_mesh_order(builder.id, &ranks, jointCount) == LOOM_BRIDGE_DONE else { throw LoomBridgeError.failed }
        let skel = try payload.skeleton.map { try Skeleton3D($0, builder: builder.id, ranks: ranks) }
        jointRank = ranks.map(\.rank)
        jointsByRank = ranks.map { Int($0.joint) }
        subtreeSize = ranks.map(\.count)
        var tracks = [[Float]](repeating: [], count: payload.meshes.count)
        for clip in payload.morphClips {
            for track in clip.tracks { tracks[Int(track.meshIndex)].append(contentsOf: track.weights) }
        }
        let subs = try zip(payload.meshes, tracks).map { try ModelSubmesh3D($0, builder: builder.id, tracks: $1) }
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
        let result = builder.use { id in
            loom_mesh_finish(id, clipList.map(\.data.id), clipList.map(\.duration), clipList.count)
        }
        let prepared = try LoomBridgeObject(result.poses)
        poses = prepared.id == 0 ? nil : prepared
        materials = mats
        textures = texs
        submeshes = subs
        skeleton = skel
        clips = clipList
        clipIndexByName = clipMap
        morphLayout = MorphLayout3D(payload.meshes, jointCount: jointCount)

        var tris = 0
        var bytes = 0
        for s in subs {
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
        totalTriangles = tris
        byteCost = bytes
        bindLo = result.bind.lo.vector
        bindHi = result.bind.hi.vector
        lo = result.animated.lo.vector
        hi = result.animated.hi.vector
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
    public var clip: String, weight: Float, joint: String?
    public var sync: Bool, loop: Bool, additive: Bool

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

    public let asset: Model3DAsset
    public var clipIndex: Int { Int(samples[0].clip) }
    public var clipName: String { clipIndex < 0 ? "" : asset.clips[clipIndex].name }
    public var time: Float { samples[0].time }
    public var speed: Float { status.speed }
    public var loop: Bool { status.looped != 0 }
    public var playing: Bool { status.playing != 0 }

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
    private var samples = [LoomPoseSample](repeating: LoomPoseSample(clip: -1, root: -1, time: 0, weight: 1, mode: LOOM_POSE_BASE), count: 7)
    private var morph: MorphPose3D?
    private var morphedMeshes: [Int: MorphedMesh3D] = [:]

    public internal(set) var globalPose: [M4]
    public private(set) var skinMatrices: [M4]
    var poseDirty: Bool = true
    var rig: CharacterRig3D?
    private var customEvents: [String: [AnimationEvent3D]] = [:]
    var pendingEvents: [(name: String, clip: String)] = []
    private let control: LoomBridgeObject?
    private var status = LoomPlaybackStatus()
    private var events: [AnimationEvent3D] = []
    private var markers = [UInt32](repeating: 0, count: 16)
    private var masks: [Int: [Float]] = [:]

    public var layerCount: Int { Int(status.layers) }
    public var isBlending: Bool { status.base > 1 }
    public var isActive: Bool { status.active != 0 }

    var layers: [LoomAnimationTrack] {
        guard let control else { return [] }
        return (0..<layerCount).map { i in control.use { loom_playback_layer($0, i) } }
    }

    public func setLayers(_ specs: [AnimationLayer3D]) {
        guard let control else { return }
        let tracks = specs.lazy.compactMap { [asset] spec -> LoomAnimationTrack? in
            guard let index = asset.clipIndexByName[spec.clip] else { return nil }
            let root = spec.joint.map { asset.skeleton?.jointIndex(named: $0) ?? -2 } ?? -1
            return LoomAnimationTrack(clip: Int32(index), root: Int32(root), weight: spec.weight, sync: spec.sync ? 1 : 0,
                                      looped: spec.loop ? 1 : 0, additive: spec.additive ? 1 : 0)
        }.prefix(Self.maxLayers)
        let list = Array(tracks)
        control.use { loom_playback_layers($0, list, list.count) }
        if morph != nil {
            masks.removeAll(keepingCapacity: true)
            for track in list where track.root >= 0 {
                let root = Int(track.root)
                var mask = [Float](repeating: 0, count: asset.skeleton?.joints.count ?? 0)
                for j in asset.subtree(of: root) { mask[j] = 1 }
                masks[root] = mask
            }
        }
        refresh()
    }

    public init(asset: Model3DAsset) {
        self.asset = asset
        let durations = asset.clips.map(\.duration)
        control = try? LoomBridgeObject(loom_playback_open(durations, durations.count))
        morph = asset.morphLayout.map(MorphPose3D.init)
        let n = asset.skeleton?.joints.count ?? 0
        local = asset.skeleton?.joints.map { LoomRigPose(translation: .init($0.bindTranslation), rotation: .init($0.bindRotation), scale: .init($0.bindScale)) } ?? []
        globalPose = asset.skeleton?.bindGlobal ?? []
        skinMatrices = [M4](repeating: M3D.identity, count: n)
        skinGlobals()
        refresh()
        poseDirty = false
    }

    func setLocomotionBlend(clip: Int, weight: Float) {
        control?.use { loom_playback_walk($0, Int32(clamping: clip), weight) }
        refresh()
    }

    func markPoseDirty() { poseDirty = true }

    public func setCustomEvents(_ map: [String: [AnimationEvent3D]]) {
        customEvents = map
        if clipIndex >= 0 { bindEvents(clipIndex) }
    }

    private func bindEvents(_ index: Int) {
        let clip = asset.clips[index]
        let local = customEvents[clip.name] ?? []
        events = clip.events + local + (customEvents[""] ?? [])
        control?.use { loom_playback_events($0, events.map(\.time), events.count, clip.events.count, local.count) }
    }

    public func play(clip name: String, loop: Bool = true, blend: Float = 0, speed: Float? = nil, startTime: Float? = nil) {
        guard let control, let index = asset.clipIndexByName[name] else { return }
        if control.use({ loom_playback_play($0, index, loop, blend, speed ?? .nan, startTime ?? .nan) }) {
            evaluateLocalPose(baseOnly: true)
            evaluateBaseMorphs()
            morph?.capture()
            snapshot = local
        }
        bindEvents(index)
        refresh()
    }

    public func stop() {
        control?.use(loom_playback_stop)
        refresh()
    }

    public func setSpeed(_ value: Float) {
        control?.use { loom_playback_speed($0, value) }
        refresh()
    }

    public func setTime(_ value: Float) {
        control?.use { loom_playback_time($0, value) }
        refresh()
    }

    public func advance(dt: Float) {
        refresh(dt)
    }

    private func refresh(_ dt: Float = 0) {
        guard let control else { return }
        status = control.use { loom_playback_advance($0, dt, pendingEvents.count, &samples, 7) }
        if status.dirty != 0 { poseDirty = true }
        let hits = Int(status.hits)
        if hits > 0 && control.use({ loom_playback_markers($0, &markers, hits) }) == LOOM_BRIDGE_DONE {
            for i in 0..<hits { pendingEvents.append((events[Int(markers[i])].name, clipName)) }
        }
    }

    public func ensureEvaluated() {
        guard poseDirty else { return }
        evaluatePose()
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
        let from = samples[1]
        if from.clip >= 0 { morph?.poseOrigin(asset.clips[Int(from.clip)].morphTracks, at: from.time) }
        morph?.blendFromOrigin(from.weight)
    }

    private func evaluateMorphs() {
        guard morph != nil else { return }
        evaluateBaseMorphs()
        for i in Int(status.base)..<Int(status.count) {
            let sample = samples[i]
            let tracks = asset.clips[Int(sample.clip)].morphTracks
            let mask = masks[Int(sample.root)] ?? []
            if sample.mode == LOOM_POSE_ADD {
                morph?.add(tracks, at: sample.time, weight: sample.weight, mask: mask)
            } else {
                morph?.mix(tracks, at: sample.time, weight: sample.weight, mask: mask)
            }
        }
    }

    private func evaluateLocalPose(baseOnly: Bool = false, compose: Bool = false) {
        guard let poses = asset.poses, status.count > 0 else { return }
        let sampleCount = Int(baseOnly ? status.base : status.count)
        let count = local.count
        let state = poses.use { id in
            if !compose { return loom_pose_evaluate(id, samples, sampleCount, snapshot, snapshot.count, &local, count) }
            return loom_pose_frame(id, samples, sampleCount, snapshot, snapshot.count, &local, &globalPose, &skinMatrices, count)
        }
        precondition(state == LOOM_BRIDGE_DONE)
    }

    public func evaluatePose() {
        evaluateMorphs()
        guard asset.skeleton != nil else {
            poseDirty = false
            return
        }
        evaluateLocalPose(compose: rig == nil)
        if rig != nil {
            if rig?.apply(to: self) != true { composeGlobals() }
            skinGlobals()
        }
        poseDirty = false
    }

    private func skinGlobals() {
        guard let poses = asset.poses else { return }
        let count = skinMatrices.count
        let state = poses.use { loom_pose_skin($0, globalPose, &skinMatrices, count) }
        precondition(state == LOOM_BRIDGE_DONE)
    }

    func readGlobals(_ matrices: [LoomRigMatrix]) -> Bool {
        guard matrices.count == globalPose.count else { return false }
        for (j, m) in matrices.enumerated() {
            globalPose[j] = M4(columns: (m.columns.0.vector, m.columns.1.vector, m.columns.2.vector, m.columns.3.vector))
        }
        return true
    }

    func composeGlobals() {
        guard let poses = asset.poses else { return }
        let count = globalPose.count
        let state = poses.use { loom_pose_compose($0, local, &globalPose, count) }
        precondition(state == LOOM_BRIDGE_DONE)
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
        let scope: String?, name: String, trust: UInt8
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

    static func payload(_ name: String) -> Data? {
        lock.lock(); defer { lock.unlock() }
        return registeredPayloads[name]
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
