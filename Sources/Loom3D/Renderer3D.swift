import CLoomBridge
import Foundation
import LoomCore
import LoomModelPayload
import LoomUI
import LoomSIMD

extension MTLDevice {
    func sceneTexture(_ format: MTLPixelFormat, _ width: Int, _ height: Int, usage: MTLTextureUsage = [.renderTarget, .shaderRead], storage: MTLStorageMode = .private, samples: Int = 1) -> MTLTexture? {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: max(1, width), height: max(1, height), mipmapped: false)
        if samples > 1 { d.textureType = .type2DMultisample }
        d.sampleCount = samples
        d.usage = usage
        d.storageMode = storage
        return makeTexture(descriptor: d)
    }

    func sceneDepth(_ compare: MTLCompareFunction, write: Bool) -> MTLDepthStencilState? {
        let d = MTLDepthStencilDescriptor()
        d.depthCompareFunction = compare
        d.isDepthWriteEnabled = write
        return makeDepthStencilState(descriptor: d)
    }

    func sceneSampler(_ u: MTLSamplerAddressMode = .clampToEdge, _ v: MTLSamplerAddressMode = .clampToEdge, compare: MTLCompareFunction = .never, mip: MTLSamplerMipFilter = .notMipmapped, anisotropy: Int = 1) -> MTLSamplerState? {
        let d = MTLSamplerDescriptor()
        d.minFilter = .linear
        d.magFilter = .linear
        d.sAddressMode = u
        d.tAddressMode = v
        d.compareFunction = compare
        d.mipFilter = mip
        d.maxAnisotropy = anisotropy
        return makeSamplerState(descriptor: d)
    }
}

extension MeshEntry {
    var gpu: GPUMesh? { upload as? GPUMesh }
}

extension TerrainBaseVertices {
    var buffer: MTLBuffer? { (upload as? GPUMesh)?.vertices }
}

extension LoomMaterialTextures: MaterialInputs3D {}

extension ModelTexture3D {
    var gpu: MTLTexture? {
        get { gpuStorage as? MTLTexture }
        set { gpuStorage = newValue }
    }
}

final class GPUMesh: TerrainUpload3D {
    let vertices: MTLBuffer, indices: MTLBuffer, indexCount: Int

    let primitive: MTLPrimitiveType
    let indexType: MTLIndexType

    var vertexBytes: Int { vertices.length }

    init?(_ entry: MeshEntry, device: MTLDevice, indices sharedIndices: MTLBuffer?) {
        guard entry.triangles > 0 else { return nil }
        let vertexBuffer: MTLBuffer?
        if let words = entry.terrainWords {
            vertexBuffer = device.makeBuffer(bytes: words, length: words.count * MemoryLayout<UInt32>.stride, options: .storageModeShared)
        } else if let data = entry.data, data.isValidForUpload {
            let vertices = data.vertices
            vertexBuffer = device.makeBuffer(bytes: vertices, length: vertices.count * MemoryLayout<Vertex3D>.stride, options: .storageModeShared)
        } else { return nil }
        let indexBuffer: MTLBuffer?
        if let sharedIndices { indexBuffer = sharedIndices }
        else if let indices = entry.data?.indices, !indices.isEmpty {
            indexBuffer = device.makeBuffer(bytes: indices, length: indices.count * MemoryLayout<UInt32>.stride, options: .storageModeShared)
        } else { return nil }
        let count = entry.sharedTerrainIndices ? TerrainTile.stripIndices.count : entry.triangles * 3
        let stride = sharedIndices == nil ? MemoryLayout<UInt32>.stride : MemoryLayout<UInt16>.stride
        guard let v = vertexBuffer, let i = indexBuffer, count <= i.length / stride else { return nil }
        vertices = v
        indices = i
        primitive = entry.sharedTerrainIndices ? .triangleStrip : .triangle
        indexType = sharedIndices == nil ? .uint32 : .uint16
        indexCount = count
    }
}

final class GPUSkinnedMesh: ModelUpload3D {
    let vertices: MTLBuffer, indices: MTLBuffer, indexCount: Int

    init?(_ submesh: ModelSubmesh3D, device: MTLDevice) {
        guard !submesh.indices.isEmpty, !submesh.vertices.isEmpty,
              let v = device.makeBuffer(bytes: submesh.vertices, length: submesh.vertices.count * MemoryLayout<ModelVertex3D>.stride, options: .storageModeShared),
              let i = device.makeBuffer(bytes: submesh.indices, length: submesh.indices.count * MemoryLayout<UInt32>.stride, options: .storageModeShared) else { return nil }
        vertices = v
        indices = i
        indexCount = submesh.indices.count
    }
}

private final class GPUMorph: ModelUpload3D {
    let vertices: MTLBuffer

    init?(_ mesh: MorphedMesh3D, device: MTLDevice) {
        guard !mesh.vertices.isEmpty,
              let buffer = device.makeBuffer(bytes: mesh.vertices, length: mesh.vertices.count * MemoryLayout<ModelVertex3D>.stride, options: .storageModeShared) else { return nil }
        vertices = buffer
    }
}

final class ParticleHeightTexture3D {
    let field = ParticleHeights3D()
    private(set) var texture: MTLTexture?
    private var uploaded = false

    func update(scene: Scene3DModel, center: SIMD2<Float>, extent: Float, device: MTLDevice) -> MTLTexture? {
        let side = ParticleHeights3D.side
        if field.update(scene: scene, center: center, extent: extent) { uploaded = false }
        if texture == nil {
            texture = device.sceneTexture(.r32Float, side, side, usage: .shaderRead, storage: .managed)
            uploaded = false
        }
        if !uploaded, let texture {
            texture.replace(region: MTLRegionMake2D(0, 0, side, side), mipmapLevel: 0, withBytes: field.heights, bytesPerRow: side * 4)
            uploaded = true
        }
        return texture
    }
}

extension ModelSubmesh3D {
    var gpu: GPUSkinnedMesh? { upload as? GPUSkinnedMesh }
}

struct Instance3D {
    var m: M4
    var color: UInt32, params: UInt32
    var boneOffset: UInt32 = 0, boneCount: UInt32 = 0
}

struct ModelSurface3D {
    var glow = F4.zero, mode = F4(-1, 0, 0, 0)

    enum Part { case plain, solid, clear }

    init(_ material: ModelMaterial3D, _ part: Part = .solid) {
        glow = F4(material.emission.color, 0)
        (mode.z, mode.w) = (material.emission.texture >= 0 ? 1 : 0, material.normalScale)
        guard part != .plain else { return }
        switch material.coverage {
        case .opaque: break
        case let .mask(cutoff): mode.x = cutoff - 0.001
        case .blend: if part == .solid { mode.x = 0.999 } else { mode.y = 1 }
        }
    }
}

struct PanelDraw {
    var instance: Instance3D
    var texture: MTLTexture
    var bevel: Float = 0, shade: Float = 1
}

struct Uniforms3D {
    var viewProj = M4(diagonal: F4(1, 1, 1, 1)), lightViewProj = M4(diagonal: F4(1, 1, 1, 1))
    var camPos = F4(0, 0, 0, 0)
    var lightDir = F4(0, -1, 0, 0), lightColor = F4(0, 0, 0, 0), ambient = F4(0, 0, 0, 0)
    var fogColor = F4(0, 0, 0, 0), fog = F4(0, 0, 0, 0)
    var pointPos: (F4, F4, F4, F4) = (.zero, .zero, .zero, .zero)
    var pointColor: (F4, F4, F4, F4) = (.zero, .zero, .zero, .zero)
    var clock = F4.zero
    var ripples: (F4, F4, F4, F4) = (.zero, .zero, .zero, .zero)
    var shadow = F4(0, 0.0015, 0.65, 1)
    var occluders = SIMD64<Float>()
    var pushers = SIMD16<Float>()
    var camRight = F4(1, 0, 0, 0), camUp = F4(0, 1, 0, 0)
    var wind = F4.zero, weather = F4(0, 0, 1, 0)
    var clouds = F4.zero, cloudDrift = F4.zero, phases = F4.zero
}

public struct Frame3DStats {
    public var drawCalls = 0, instances = 0, culled = 0, triangles = 0, skipped = 0
    public var gpuMs: Double = 0
    public var drawableBytes = 0, drawableWaitMs: Double = 0
}

struct GlyphResources {
    let atlas: GlyphAtlas3D
    let pipelines: GlyphPipelineSet?
    let grassGBuffer: MTLRenderPipelineState?
    let vignette: MTLRenderPipelineState?
    let particles: MTLRenderPipelineState?, particlesGBuffer: MTLRenderPipelineState?
    let shadowCutout: MTLRenderPipelineState?, shadowCutoutModel: MTLRenderPipelineState?
}

struct GlyphPipelineSet {
    let main: MTLRenderPipelineState
    let model: MTLRenderPipelineState?
    let modelBlend: MTLRenderPipelineState?
    let terrain: MTLRenderPipelineState?
    let grass: MTLRenderPipelineState?
}

struct ScenePipelineSet {
    let main: MTLRenderPipelineState
    let terrain: MTLRenderPipelineState?
    let panel: MTLRenderPipelineState?
    let model: MTLRenderPipelineState?
}

struct AsciiFrame {
    var config: Ascii3DConfig
    var background: UInt32
    var fogColor: UInt32
    var time: Float
    var scale: Float
    var fineRects: [SIMD4<Float>] = []
    var fineLevel = 2
    var sets: [F4] = [], tints: [F4] = []
}

private final class SceneResource<Key: Equatable, Resource> {
    private let lock = NSLock()
    private var ready: [(key: Key, value: Resource)] = []
    private var pending: [Key] = []
    private var failures: [Key] = []
    private let limit: Int?

    init(limit: Int? = nil) { self.limit = limit }

    func failed(_ key: Key) -> Bool { lock.withLock { failures.contains(key) } }
    func bytes(_ size: (Resource) -> Int) -> Int { lock.withLock { ready.reduce(0) { $0 + size($1.value) } } }

    func get(_ key: Key, wait: Bool, retry: Bool = true, make: @escaping () -> Resource?) -> Resource? {
        let start = lock.withLock { () -> (Resource?, Bool) in
            if let i = ready.firstIndex(where: { $0.key == key }) {
                let hit = ready[i]
                if i + 1 != ready.count {
                    ready.remove(at: i)
                    ready.append(hit)
                }
                return (hit.value, false)
            }
            if (!wait || !retry) && failures.contains(key) { return (nil, false) }
            if !wait {
                guard limit == nil ? !pending.contains(key) : pending.isEmpty else { return (nil, false) }
                pending.append(key)
            }
            return (nil, true)
        }
        guard start.1 else { return start.0 }
        func build() -> Resource? {
            let made = make()
            return lock.withLock {
                if !wait { pending.removeAll { $0 == key } }
                if let hit = ready.first(where: { $0.key == key }) { return hit.value }
                if let made {
                    failures.removeAll { $0 == key }
                    if let limit, ready.count == limit { ready.removeFirst() }
                    ready.append((key, made))
                } else if !failures.contains(key) {
                    if limit != nil { failures.removeAll() }
                    failures.append(key)
                }
                return made
            }
        }
        if wait { return build() }
        DispatchQueue.global(qos: .userInitiated).async { _ = build() }
        return nil
    }
}

final class Metal3D {
    let device: MTLDevice
    let queue: MTLCommandQueue
    let main: MTLRenderPipelineState
    let shadow: MTLRenderPipelineState
    let depthLess: MTLDepthStencilState
    let compareSampler: MTLSamplerState
    let memoryless: Bool
    let library: MTLLibrary

    static func supportsMemoryless(_ device: MTLDevice) -> Bool {
        if #available(macOS 10.15, *) { return device.supportsFamily(.apple1) }
        return false
    }

    static func attachmentStorage(memoryless: Bool) -> MTLStorageMode {
        if #available(macOS 11.0, *), memoryless { return .memoryless }
        return .private
    }

    private var preparingTerrain = false
    private let terrainPipelineLock = NSLock()
    private var terrainPipeline: MTLRenderPipelineState?
    var terrainMain: MTLRenderPipelineState? { terrainPipelineLock.withLock { terrainPipeline } }

    private var clearShadowPipeline: MTLRenderPipelineState?
    var shadowClear: MTLRenderPipelineState? { terrainPipelineLock.withLock { clearShadowPipeline } }
    lazy var blankHeights: MTLTexture? = {
        guard let t = device.sceneTexture(.r32Float, 1, 1, usage: .shaderRead, storage: .managed) else { return nil }
        t.replace(region: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0, withBytes: [Float(0)], bytesPerRow: 4)
        return t
    }()
    lazy var ignoreDepth = device.sceneDepth(.always, write: false)
    lazy var overwriteDepth = device.sceneDepth(.always, write: true)

    func prepareTerrainPipeline() {
        guard !preparingTerrain else { return }
        preparingTerrain = true
        let clear = MTLRenderPipelineDescriptor()
        clear.vertexFunction = library.makeFunction(name: "loom3dClearShadow")
        clear.depthAttachmentPixelFormat = .depth32Float
        device.makeRenderPipelineState(descriptor: clear) { [weak self] pipeline, _ in
            guard let self else { return }
            self.terrainPipelineLock.withLock { self.clearShadowPipeline = pipeline }
        }
        guard let vertex = library.makeFunction(name: "loom3dTerrainVertex"),
              let fragment = library.makeFunction(name: "loom3dTerrainFragment") else { return }
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = vertex
        descriptor.fragmentFunction = fragment
        descriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
        descriptor.depthAttachmentPixelFormat = .depth32Float
        descriptor.rasterSampleCount = Metal3D.sampleCount
        device.makeRenderPipelineState(descriptor: descriptor) { [weak self] pipeline, _ in
            guard let self else { return }
            self.terrainPipelineLock.withLock { self.terrainPipeline = pipeline }
        }
    }

    lazy var panel = library.pipeline("loom3dPanelVertex", "loom3dPanelFragment", blends: true, samples: Metal3D.sampleCount)
    lazy var modelMain = library.pipeline("loom3dModelVertex", "loom3dModelFragment", samples: Metal3D.sampleCount)
    lazy var modelCut = library.pipeline("loom3dModelVertex", "loom3dModelFragmentCut", samples: Metal3D.sampleCount)
    lazy var modelBlend = library.pipeline("loom3dModelVertex", "loom3dModelFragmentCut", blends: true, samples: Metal3D.sampleCount)
    lazy var depthRead = device.sceneDepth(.lessEqual, write: false)
    lazy var modelShadowCutout = library.pipeline("loom3dModelShadowVertexCutout", "loom3dModelShadowFragmentCutout", [])
    lazy var modelShadow = library.shadowPipeline("loom3dModelShadowVertex")
    lazy var gbufferPipelines: ScenePipelineSet? = {
        func make(_ vertex: String, _ fragment: String, blend: Bool = false) -> MTLRenderPipelineState? {
            library.pipeline(vertex, fragment, [.bgra8Unorm, .rgba8Unorm], blends: blend)
        }
        guard let main = make("loom3dVertex", "loom3dFragmentG") else { return nil }
        return ScenePipelineSet(main: main, terrain: make("loom3dTerrainVertex", "loom3dTerrainFragmentG"),
                                panel: make("loom3dPanelVertex", "loom3dPanelFragmentG", blend: true), model: make("loom3dModelVertex", "loom3dModelFragmentG"))
    }()
    static let extraAtlasCacheLimit = 4
    private let glyphs = SceneResource<ObjectIdentifier, GlyphResources>()
    private let extra = SceneResource<[UInt32], GlyphAtlas3D>(limit: Metal3D.extraAtlasCacheLimit)

    var glyphsUnavailable: Bool { glyphs.failed(ObjectIdentifier(device)) }
    var builtGlyphAtlasBytes: Int { glyphs.bytes { $0.atlas.texture.allocatedSize } }
    var cachedExtraAtlasBytes: Int { extra.bytes { $0.texture.allocatedSize } }

    func extraGlyphsFailed(_ scalars: [UInt32]) -> Bool { extra.failed(scalars) }

    lazy var blankGlyphs: MTLTexture? = {
        let d = MTLTextureDescriptor()
        d.textureType = .type2DArray
        d.pixelFormat = .r8Unorm
        d.width = 1
        d.height = 1
        d.arrayLength = 1
        d.usage = .shaderRead
        d.storageMode = .managed
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0, slice: 0, withBytes: [UInt8(0)], bytesPerRow: 1, bytesPerImage: 1)
        return t
    }()

    func extraGlyphAtlas(_ scalars: [UInt32], wait: Bool) -> GlyphAtlas3D? {
        guard !scalars.isEmpty, scalars.count <= LoomGlyphScalars.maxPerScene else { return nil }
        return extra.get(scalars, wait: wait) { [device] in GlyphAtlas3D(device: device, scalars: scalars) }
    }

    func glyphResources(wait: Bool) -> GlyphResources? {
        glyphs.get(ObjectIdentifier(device), wait: wait, make: makeGlyphResources)
    }

    private func makeGlyphResources() -> GlyphResources? {
        guard let atlas = GlyphAtlas3D(device: device) else { return nil }
        func makeShadow(_ vertex: String) -> MTLRenderPipelineState? { library.pipeline(vertex, "loom3dShadowFragmentGlyph", []) }
        func make(_ vertex: String, _ fragment: String, gbuffer: Bool = false, blend: Bool = false) -> MTLRenderPipelineState? {
            library.pipeline(vertex, fragment, gbuffer ? [.bgra8Unorm, .rgba8Unorm] : [.bgra8Unorm], blends: blend, samples: gbuffer ? 1 : Metal3D.sampleCount)
        }
        let pipelines = make("loom3dVertexGlyph", "loom3dFragmentGlyph").map {
            GlyphPipelineSet(main: $0, model: make("loom3dModelVertexGlyph", "loom3dModelFragmentGlyph"),
                             modelBlend: make("loom3dModelVertexGlyph", "loom3dModelFragmentGlyph", blend: true),
                             terrain: make("loom3dTerrainVertex", "loom3dTerrainFragmentGlyph"), grass: make("loom3dGrassVertex", "loom3dGrassFragment"))
        }
        if pipelines == nil { NSLog("Loom3D: the glyph material shaders don't compile, so glyph materials draw as lambert") }
        return GlyphResources(atlas: atlas, pipelines: pipelines, grassGBuffer: make("loom3dGrassVertex", "loom3dGrassFragmentG", gbuffer: true), vignette: vignette,
                              particles: make("loom3dParticlesVertex", "loom3dGrassFragment"), particlesGBuffer: make("loom3dParticlesVertex", "loom3dGrassFragmentG", gbuffer: true),
                              shadowCutout: makeShadow("loom3dShadowVertexGlyph"), shadowCutoutModel: makeShadow("loom3dModelShadowVertexGlyph"))
    }

    private let vignettes = SceneResource<ObjectIdentifier, MTLRenderPipelineState>()
    var vignette: MTLRenderPipelineState? {
        vignettes.get(ObjectIdentifier(device), wait: true, retry: false) { [library, device] in
            guard let v = library.makeFunction(name: "loom3dVignetteVertex"), let f = library.makeFunction(name: "loom3dVignetteFragment") else { return nil }
            let d = MTLRenderPipelineDescriptor()
            d.vertexFunction = v
            d.fragmentFunction = f
            d.colorAttachments[0].pixelFormat = .bgra8Unorm
            d.colorAttachments[0].isBlendingEnabled = true
            d.colorAttachments[0].sourceRGBBlendFactor = .zero
            d.colorAttachments[0].destinationRGBBlendFactor = .sourceColor
            d.colorAttachments[0].sourceAlphaBlendFactor = .zero
            d.colorAttachments[0].destinationAlphaBlendFactor = .one
            d.depthAttachmentPixelFormat = .depth32Float
            d.rasterSampleCount = Metal3D.sampleCount
            return try? device.makeRenderPipelineState(descriptor: d)
        }
    }

    lazy var linearSampler = device.sceneSampler()
    lazy var repeatSampler = device.sceneSampler(.repeat, .repeat)
    private var modelSamplers: [UInt32: MTLSamplerState] = [:]

    func modelSampler(_ wrap: ModelPreviewPayload.Wrap) -> MTLSamplerState? {
        modelSampler(wrap.u.rawValue | wrap.v.rawValue << 2)
    }

    func modelSampler(_ key: UInt32) -> MTLSamplerState? {
        if key == 0 { return repeatSampler }
        if let known = modelSamplers[key] { return known }
        let modes: [MTLSamplerAddressMode] = [.repeat, .clampToEdge, .mirrorRepeat, .clampToZero]
        let made = device.sceneSampler(modes[Int(key & 3)], modes[Int(key >> 2 & 3)])
        modelSamplers[key] = made
        return made
    }

    lazy var whiteTexture: MTLTexture? = {
        guard let t = device.sceneTexture(.rgba8Unorm, 1, 1, usage: .shaderRead, storage: .shared) else { return nil }
        var px: UInt32 = 0xFFFF_FFFF
        t.replace(region: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0, withBytes: &px, bytesPerRow: 4)
        return t
    }()
    lazy var card: MeshEntry = MeshEntry(Primitives.card())
    lazy var bevelCard: MeshEntry = MeshEntry(Primitives.cardGrid(40))
    static let sampleCount = 4

    private static var sharedState: Metal3D?
    private static var failed = false
    public static var disabled = false

    static func shared() -> Metal3D? {
        if let sharedState { return sharedState }
        if failed || disabled { return nil }
        sharedState = Metal3D()
        failed = sharedState == nil
        return sharedState
    }

    private init?() {
        guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { return nil }
        let library: MTLLibrary
        if #available(macOS 11.0, *), device.supportsFamily(.apple7), device.supportsShaderBarycentricCoordinates,
           let specialized = try? device.makeLibrary(source: "#define TERRAIN_BARYCENTRICS 1\n" + Self.source, options: nil) {
            library = specialized
        } else if let standard = try? device.makeLibrary(source: Self.source, options: nil) {
            library = standard
        } else { return nil }
        guard let main = library.pipeline("loom3dVertex", "loom3dFragment", samples: Self.sampleCount),
              let shadow = library.shadowPipeline("loom3dShadowVertex"),
              let depthLess = device.sceneDepth(.less, write: true),
              let sampler = device.sceneSampler(compare: .less) else { return nil }
        self.library = library
        self.device = device
        self.queue = queue
        self.main = main
        self.shadow = shadow
        self.depthLess = depthLess
        compareSampler = sampler
        memoryless = Self.supportsMemoryless(device)
    }

    private var terrainIndices: MTLBuffer?
    private var quadIndices: MTLBuffer?

    private struct MaterialKey: Hashable { let library: Int; let name: String }
    private var materialPipelines: [MaterialKey: MTLRenderPipelineState] = [:]
    private var materialFailures: Set<MaterialKey> = []

    func materialPipeline(_ name: String, library key: Int?) -> MTLRenderPipelineState? {
        let cacheKey = MaterialKey(library: key ?? 0, name: name)
        if let p = materialPipelines[cacheKey] { return p }
        guard !materialFailures.contains(cacheKey), let fragment = LoomShaders.materialFunction(name, library: key),
              let vertex = library.makeFunction(name: "loom3dMaterialVertex") else { return nil }
        guard let p = device.pipeline(vertex, fragment, depth: true, samples: Metal3D.sampleCount) else {
            materialFailures.insert(cacheKey)
            return nil
        }
        materialPipelines[cacheKey] = p
        return p
    }

    func gpu(_ m: MeshEntry) -> GPUMesh? {
        if let g = m.gpu { return g }
        let needsIndices = m.sharedTerrainIndices && terrainIndices == nil
        if needsIndices {
            let indices = TerrainTile.stripIndices
            terrainIndices = device.makeBuffer(bytes: indices, length: indices.count * MemoryLayout<UInt16>.stride, options: .storageModeShared)
            guard terrainIndices != nil else { return nil }
        }
        if m.packedQuads && quadIndices == nil {
            let indices = TerrainTile.quadIndices
            quadIndices = device.makeBuffer(bytes: indices, length: indices.count * MemoryLayout<UInt16>.stride, options: .storageModeShared)
            guard quadIndices != nil else { return nil }
        }
        let indices = m.sharedTerrainIndices ? terrainIndices : m.packedQuads ? quadIndices : nil
        guard let g = GPUMesh(m, device: device, indices: indices) else { return nil }
        if m.terrainUpload { m.data = nil; m.terrainWords = nil }
        m.upload = g
        return g
    }

    func gpu(_ s: ModelSubmesh3D) -> GPUSkinnedMesh? {
        if let g = s.gpu { return g }
        guard let g = GPUSkinnedMesh(s, device: device) else { return nil }
        s.upload = g
        return g
    }

    func gpu(_ m: MorphedMesh3D) -> MTLBuffer? {
        if let g = m.upload as? GPUMorph { return g.vertices }
        guard let g = GPUMorph(m, device: device) else { return nil }
        m.upload = g
        return g.vertices
    }

    func gpu(_ t: ModelTexture3D) -> MTLTexture? {
        if let g = t.gpu { return g }
        guard t.width > 0, t.height > 0, t.width <= Int.max / 4 / t.height,
              t.pixels.count == t.width * t.height * 4 else { return nil }
        guard let tex = device.sceneTexture(.rgba8Unorm, t.width, t.height, usage: .shaderRead, storage: .shared) else { return nil }
        t.pixels.withUnsafeBytes { raw in
            guard let ptr = raw.baseAddress else { return }
            tex.replace(region: MTLRegionMake2D(0, 0, t.width, t.height), mipmapLevel: 0, withBytes: ptr, bytesPerRow: t.width * 4)
        }
        t.gpu = tex
        return tex
    }

    static let relief = """
    static float3 loom3dRelief(float3 plain, float3 texel, float scale, float3 p1, float3 p2, float2 t1, float2 t2) {
        float3 up = normalize(plain);
        float side = dot(cross(p1, p2), up) < 0.0 ? -1.0 : 1.0;
        float3 right = cross(up, p1 * t2.x - p2 * t1.x) * side;
        float3 above = cross(up, p2 * t1.y - p1 * t2.y) * side;
        float longest = sqrt(max(dot(right, right), dot(above, above)));
        if (!(longest > 0.0)) { return up; }
        float3 n = texel * 2.0 - 1.0;
        return (right * n.x + above * n.y) * (scale / longest) + up * n.z;
    }
    """

    static let source = """
    #include <metal_stdlib>
    using namespace metal;
    struct V { packed_float3 p; char4 n; uchar4 c; };
    struct ModelV { float4 posU; float4 normV; float4 weights; ushort4 joints; uint2 pad; };
    struct Inst { float4x4 m; uint color; uint params; uint boneOffset; uint boneCount; };
    struct U {
        float4x4 viewProj; float4x4 lightViewProj; float4 camPos; float4 lightDir; float4 lightColor; float4 ambient;
        float4 fogColor; float4 fog; float4 pointPos[4]; float4 pointColor[4]; float4 clock; float4 ripples[4]; float4 shadow; float4 occluders[16]; float4 pushers[4]; float4 camRight; float4 camUp; float4 wind; float4 weather; float4 clouds; float4 cloudDrift; float4 phases;
    };

    constant float loom3dWrap = 4096.0;
    constant float loom3dGustW1 = 6.2831853 * 847.0 / 4096.0;
    constant float loom3dGustW2 = 6.2831853 * 1890.0 / 4096.0;

    struct LoomPhase { uint whole; float part; };

    static LoomPhase loom3dPhase(float wraps, float lo, float rate, float extra) {
        float scaled = loom3dWrap * rate;
        float n = floor(scaled);
        float wf = wraps * (scaled - n);
        float m = floor(wf);
        float x = (wf - m) + lo * rate + extra;
        float fx = floor(x);
        LoomPhase p;
        p.whole = uint(wraps) * uint(n) + uint(m) + uint(int(fx));
        p.part = x - fx;
        return p;
    }

    static uint loom3dHashCell(int2 c) {
        uint h = uint(c.x) * 0x8da6b343u + uint(c.y) * 0xd8163841u;
        h ^= h >> 15; h *= 0x2c1b3c6du; h ^= h >> 12; h *= 0x297a2d39u; h ^= h >> 15;
        return h;
    }

    static float loom3dValueNoise(float2 p) {
        float2 i = floor(p), f = fract(p);
        float2 s = f * f * (3.0 - 2.0 * f);
        int2 c = int2(i);
        float a = float(loom3dHashCell(c) & 0xffffu) / 65535.0;
        float b = float(loom3dHashCell(c + int2(1, 0)) & 0xffffu) / 65535.0;
        float d = float(loom3dHashCell(c + int2(0, 1)) & 0xffffu) / 65535.0;
        float e = float(loom3dHashCell(c + int2(1, 1)) & 0xffffu) / 65535.0;
        return mix(mix(a, b, s.x), mix(d, e, s.x), s.y);
    }

    static float loom3dCloud(float3 world, constant U &u) {
        if (u.clouds.x <= 0.0 || u.clouds.w <= 0.0) { return 1.0; }
        float2 p = (world.xz + u.cloudDrift.xy) / max(u.clouds.y, 0.5);
        float n = loom3dValueNoise(p) * 0.65 + loom3dValueNoise(p * 2.13 + 17.3) * 0.35;
        float edge = mix(0.02, 0.3, u.clouds.z);
        float mask = smoothstep(1.0 - u.clouds.x - edge, 1.0 - u.clouds.x + edge, n);
        return 1.0 - u.clouds.w * mask;
    }

    static float loom3dShadowAt(float3 world, float3 N, constant U &u, depth2d<float> shadowMap, sampler ss) {
        float4 lp = u.lightViewProj * float4(world + N * u.shadow.x * 1.5, 1.0);
        float3 p = lp.xyz / lp.w;
        float2 uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
        if (any(uv <= float2(0.0)) || any(uv >= float2(1.0)) || p.z >= 1.0) { return 1.0; }
        float z = p.z - u.shadow.y;
        float2 edge = min(uv, 1.0 - uv);
        float fade = saturate(min(edge.x, edge.y) * 24.0);
        float o = 0.75 / u.fog.w;
        float sum = shadowMap.sample_compare(ss, uv + float2(-o, -o), z) + shadowMap.sample_compare(ss, uv + float2(o, -o), z)
                  + shadowMap.sample_compare(ss, uv + float2(-o, o), z) + shadowMap.sample_compare(ss, uv + float2(o, o), z);
        return mix(1.0, sum * 0.25, fade);
    }

    static float loom3dCapsuleOcclusion(float3 p, float3 n, constant U &u) {
        float keep = 1.0;
        int count = int(u.clock.w);
        for (int k = 0; k < count; k++) {
            float3 a = u.occluders[2 * k].xyz, b = u.occluders[2 * k + 1].xyz;
            float r = u.occluders[2 * k].w;
            float3 ba = b - a;
            float reach = length(ba) * 0.5 + r * 5.0;
            float3 m = p - (a + b) * 0.5;
            if (dot(m, m) > reach * reach) { continue; }
            float h = saturate(dot(p - a, ba) / max(dot(ba, ba), 1e-6));
            float3 d = a + ba * h - p;
            float l = length(d);
            if (l < 1e-4 || l > r * 6.0) { continue; }
            keep *= 1.0 - saturate(max(dot(n, d / l), 0.0) * min(r * r / (l * l), 1.0)) * 0.8;
        }
        return keep;
    }

    static float loom3dCapsuleShadow(float3 p, float3 dir, float reach, constant U &u) {
        float lightKeep = 1.0;
        int count = int(u.clock.w);
        for (int k = 0; k < count; k++) {
            float3 a = u.occluders[2 * k].xyz, b = u.occluders[2 * k + 1].xyz;
            float r = u.occluders[2 * k].w;
            float3 ba = b - a, oa = p - a;
            float span = length(ba) * 0.5 + r * 12.0;
            float3 m = p - (a + b) * 0.5;
            if (dot(m, m) > span * span) { continue; }
            float baba = dot(ba, ba), bard = dot(ba, dir), baoa = dot(ba, oa), rdoa = dot(dir, oa);
            float denom = baba - bard * bard;
            float s = denom > 1e-6 ? saturate((baoa - rdoa * bard) / denom) : 0.0;
            float3 oc = p - (a + ba * s);
            float bb = dot(oc, dir);
            float c = dot(oc, oc) - r * r;
            float h = bb * bb - c;
            float t = -bb - sqrt(max(h, 0.0));
            if (t <= 0.0 || t > reach) { continue; }
            float d = sqrt(max(0.0, r * r - h)) - r;
            lightKeep *= smoothstep(0.0, 1.0, 2.5 * 3.0 * d / t);
        }
        return lightKeep;
    }
    struct VO { float4 position [[position]]; float3 world; float3 normal; float4 color; float4 lightPos; uint params [[flat]]; };

    struct TerrainV { float height; char4 n; uchar4 c; };

    struct PackedTerrainV { ushort lo, hi; packed_char3 n; packed_uchar3 c; };
    static_assert(sizeof(PackedTerrainV) == 10, "Terrain vertex layout");

    static TerrainV terrainSample(const device uint *vertices, uint vid) {
        PackedTerrainV v = reinterpret_cast<const device PackedTerrainV *>(vertices)[vid];
        return {as_type<float>(ushort2(v.lo, v.hi)), char4(v.n, 0), uchar4(v.c, 255)};
    }

    static V terrainVertex(const device V *raw, Inst i, uint vid) {
        const device uint *tile = reinterpret_cast<const device uint *>(raw) + i.boneOffset;
        TerrainV v = terrainSample(tile + 66, vid);
        V out;
        out.p = packed_float3(as_type<float>(tile[vid % 33]), v.height, as_type<float>(tile[33 + vid / 33]));
        out.n = v.n;
        out.c = v.c;
        return out;
    }

    static V terrainEdit(const device V *raw, const device V *original, Inst i, uint vid) {
        const device uint *edit = reinterpret_cast<const device uint *>(raw) + i.boneOffset;
        i.boneOffset = edit[0];
        V v = terrainVertex(original, i, vid);
        uint x = vid % 33, z = vid / 33, row = edit[1 + z], first = row & 63u, end = (row >> 6) & 63u;
        if (x >= first && x < end) {
            uint firstVertex = (33 * z + first) & ~1u;
            TerrainV updated = terrainSample(edit + (row >> 12), vid - firstVertex);
            v.p = packed_float3(v.p[0], updated.height, v.p[2]);
            v.n = updated.n;
            v.c = updated.c;
        }
        return v;
    }

    static V blockVertex(const device V *raw, uint vid) {
        const device uint *tile = reinterpret_cast<const device uint *>(raw);
        const device uint *quad = tile + 68 + (vid >> 2) * 2;
        uint coords = quad[0], face = coords >> 24, corner = vid & 3u;
        bool opposite = corner >= 2;
        uint x = (coords >> ((face == 0 ? opposite : corner == 1 || corner == 2) ? 12 : 0)) & 63u;
        uint z = (coords >> (corner == 1 || corner == 2 ? 18 : 6)) & 63u;
        uint levels = quad[1], top = levels & 2047u, bottom = (levels >> 11) & 2047u;
        const device uint *palette = tile + tile[67];
        uint color = palette[3 * top + (face == 0 ? 1 : 2)], level = (levels >> (24 + corner * 2)) & 3u;
        uint normal = face == 0 ? 0x7f00u : face == 1 ? 0x7fu : face == 2 ? 0x81u : face == 3 ? 0x7f0000u : 0x810000u;
        V out;
        out.p = packed_float3(as_type<float>(tile[x]), as_type<float>(palette[3 * (opposite ? bottom : top)]), as_type<float>(tile[33 + z]));
        out.n = as_type<char4>(normal);
        out.c = as_type<uchar4>((color & 0xffffffu) | (((tile[66] >> (level * 8)) & 255u) << 24));
        return out;
    }

    static V sceneVertex(const device V *vertices, const device V *original, Inst i, uint vid) {
        if ((i.params & (1u << 25)) != 0u) { return terrainEdit(vertices, original, i, vid); }
        if ((i.params & 64u) != 0u) { return terrainVertex(vertices, i, vid); }
        if ((i.params & (1u << 24)) != 0u) { return blockVertex(vertices, vid); }
        return vertices[vid];
    }

    static float3x3 loom3dInverse(float3x3 m) {
        float3 a = m[0], b = m[1], c = m[2];
        float3 r0 = cross(b, c), r1 = cross(c, a), r2 = cross(a, b);
        float d = dot(a, r0);
        float k = abs(d) > 1e-12 ? 1.0 / d : 0.0;
        return transpose(float3x3(r0 * k, r1 * k, r2 * k));
    }

    static VO loom3dMake(V v, Inst i, constant U &u) {
        float4 w = i.m * float4(float3(v.p), 1.0);
        float3 c0 = i.m[0].xyz, c1 = i.m[1].xyz, c2 = i.m[2].xyz;
        float3 s2 = max(float3(dot(c0, c0), dot(c1, c1), dot(c2, c2)), float3(1e-8));
        float3 n = float3(v.n.xyz) / 127.0;
        VO o;
        o.position = u.viewProj * w;
        o.world = w.xyz;
        o.normal = float3x3(c0, c1, c2) * (n / s2);
        float4 vc = float4(v.c) / 255.0;
        float4 ic = unpack_unorm4x8_to_float(i.color);
        o.color = float4(vc.rgb * ic.rgb, vc.a);
        o.lightPos = u.lightViewProj * w;
        o.params = i.params;
        return o;
    }

    vertex VO loom3dVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device V *original [[buffer(3)]]) {
        Inst i = inst[iid];
        return loom3dMake(sceneVertex(verts, original, i, vid), i, u);
    }

    struct VOM { float4 position [[position]]; float3 world; float3 normal; float4 color; float4 lightPos; uint params [[flat]]; float3 local; float3 localNormal; float3 localCamera [[flat]]; float3 modelX [[flat]]; float3 modelY [[flat]]; float3 modelZ [[flat]]; };

    vertex VOM loom3dMaterialVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device V *original [[buffer(3)]]) {
        Inst i = inst[iid];
        V v = sceneVertex(verts, original, i, vid);
        VO b = loom3dMake(v, i, u);
        float3x3 linear = float3x3(i.m[0].xyz, i.m[1].xyz, i.m[2].xyz);
        float3x3 back = loom3dInverse(linear);
        VOM o;
        o.position = b.position; o.world = b.world; o.normal = b.normal; o.color = b.color; o.lightPos = b.lightPos; o.params = b.params;
        o.local = float3(v.p);
        o.localNormal = float3(v.n.xyz) / 127.0;
        o.localCamera = back * (u.camPos.xyz - i.m[3].xyz);
        o.modelX = linear[0]; o.modelY = linear[1]; o.modelZ = linear[2];
        return o;
    }

    vertex float4 loom3dShadowVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device V *original [[buffer(3)]]) {
        Inst i = inst[iid];
        if ((i.params & 4u) == 0u) { return float4(0.0, 0.0, -2.0, 1.0); }
        float3 p = float3(sceneVertex(verts, original, i, vid).p);
        return u.lightViewProj * (i.m * float4(p, 1.0));
    }

    vertex float4 loom3dClearShadow(uint vid [[vertex_id]]) {
        return float4(vid == 1 ? 3 : -1, vid == 2 ? 3 : -1, 1, 1);
    }

    static float2 loom3dGloss(uint params) {
        return float2((params >> 8) & 255u, (params >> 16) & 255u) / 255.0;
    }

    static float3 loom3dShade(VO in, float3 base, float ao, float2 gloss, constant U &u, depth2d<float> shadowMap, sampler ss) {
        uint mat = in.params & 3u;
        float3 col;
        if (mat == 0u) {
            col = base;
        } else {
            float3 N = normalize(in.normal);
            float3 L = -u.lightDir.xyz;
            float ndl = max(dot(N, L), 0.0);
            float sh = 1.0;
            bool receives = u.lightDir.w > 0.5 && (in.params & 8u) != 0u;
            if (receives && ndl > 0.0) { sh = loom3dShadowAt(in.world, N, u, shadowMap, ss); }
            float ambientKeep = receives ? mix(u.shadow.w, 1.0, sh * smoothstep(0.0, 0.2, ndl)) : 1.0;
            float contact = u.clock.w > 0.5 ? loom3dCapsuleOcclusion(in.world, N, u) : 1.0;
            float hemi = 0.8 + 0.2 * N.y;
            float cloud = loom3dCloud(in.world, u);
            float3 lit = u.ambient.rgb * hemi * ao * ambientKeep * contact + u.lightColor.rgb * ndl * mix(1.0 - u.shadow.z, 1.0, sh) * mix(0.75, 1.0, ao) * cloud;
            int count = int(u.ambient.w);
            for (int k = 0; k < count; k++) {
                float3 d = u.pointPos[k].xyz - in.world;
                float dist = length(d);
                float att = saturate(1.0 - dist / u.pointPos[k].w);
                float diffuse = max(dot(N, d / max(dist, 1e-4)), 0.0) * att * att;
                if (diffuse > 0.0 && u.clock.w > 0.5 && (in.params & 8u) != 0u) { diffuse *= loom3dCapsuleShadow(in.world, d / max(dist, 1e-4), dist, u) * contact; }
                lit += u.pointColor[k].rgb * diffuse;
            }
            col = base * lit;
            if (mat == 2u) {
                float rough = gloss.x;
                float metal = gloss.y;
                float3 V = normalize(u.camPos.xyz - in.world);
                float3 H = normalize(V + L);
                float shin = exp2(10.0 * (1.0 - rough) + 1.0);
                float spec = pow(max(dot(N, H), 0.0), shin) * (shin + 8.0) / 25.0 * ndl * sh;
                float3 F0 = mix(float3(0.04), base, metal);
                float3 F = F0 + (1.0 - F0) * pow(1.0 - max(dot(N, V), 0.0), 5.0) * (1.0 - rough) * 0.5;
                col = base * (1.0 - metal) * lit + F * (spec * u.lightColor.rgb + u.ambient.rgb * 0.5 * ao);
            }
        }
        if (u.fog.z > 0.5) {
            float d = distance(u.camPos.xyz, in.world);
            float f = saturate((d - u.fog.x) / max(u.fog.y - u.fog.x, 1e-3));
            col = mix(col, u.fogColor.rgb, f);
        }
        if (u.weather.x > 0.0) {
            col = mix(col, u.fogColor.rgb, u.weather.x * 0.4 * exp(-max(in.world.y, 0.0) * 1.2));
        }
        return col;
    }

    static float3 loom3dShade(VO in, float3 base, float ao, constant U &u, depth2d<float> shadowMap, sampler ss) {
        return loom3dShade(in, base, ao, loom3dGloss(in.params), u, shadowMap, ss);
    }

    fragment float4 loom3dFragment(VO in [[stage_in]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]]) {
        return float4(loom3dShade(in, in.color.rgb, in.color.a, u, shadowMap, ss), 1.0);
    }

    struct GOut { float4 color [[color(0)]]; float4 g [[color(1)]]; };

    static float4 loom3dGBuffer(float3 world, float3 normal, uint params, constant U &u) {
        float d = distance(u.camPos.xyz, world);
        uint style = (params >> 28) & 7u;
        float3 n = normal * rsqrt(max(dot(normal, normal), 1e-8));
        uint set = ((params >> 26) & 3u) | ((params >> 29) & 4u);
        return float4(d / (d + 8.0), float(min(style, 7u)) / 7.0, float((set << 1) | (style == 3u ? 1u : 0u)) / 15.0, dot(n, float3(0.36, 0.8, 0.48)) * 0.5 + 0.5);
    }

    fragment GOut loom3dFragmentG(VO in [[stage_in]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]]) {
        GOut o;
        o.color = float4(loom3dShade(in, in.color.rgb, in.color.a, u, shadowMap, ss), 1.0);
        o.g = loom3dGBuffer(in.world, in.normal, in.params, u);
        return o;
    }

    struct GlyphMat { float4 cellFillGrain; float4 countSparseInk; uint4 codes; float4 extra; float4 live; };

    static float loom3dFogFactor(float3 world, constant U &u) {
        if (u.fog.z < 0.5) { return 0.0; }
        return saturate((distance(u.camPos.xyz, world) - u.fog.x) / max(u.fog.y - u.fog.x, 1e-3));
    }

    static float3 loom3dWeathered(float3 albedo, float ink, float3 n, constant U &u) {
        if (u.weather.y <= 0.0 && u.weather.w <= 0.0) { return albedo; }
        float up = saturate(normalize(n).y * 1.5 - 0.3);
        if (u.weather.y > 0.0) { albedo = mix(albedo, float3(0.92), u.weather.y * up * ink); }
        if (u.weather.w > 0.0) { albedo *= 1.0 - 0.28 * u.weather.w * (0.4 + 0.6 * up); }
        return albedo;
    }

    static float3 loom3dWetSheen(float3 lit, float3 world, float3 n, constant U &u) {
        if (u.weather.w <= 0.0) { return lit; }
        float3 N = normalize(n);
        float3 V = normalize(u.camPos.xyz - world);
        float spec = pow(max(dot(reflect(-V, N), -u.lightDir.xyz), 0.0), 40.0);
        float3 sheen = u.lightColor.rgb * spec * 0.3 * u.weather.w * saturate(N.y);
        float3 capped = min(sheen, lit * 0.3);
        float3 room = saturate(1.0 - lit);
        return lit + capped * room / max(room + capped, float3(1e-3));
    }

    static float3 loom3dInkFloor(float3 lit, float3 stroke, float ink, GlyphMat g, float3 world, constant U &u) {
        if (g.extra.y <= 0.0 || ink <= 0.0) { return lit; }
        float3 floorColor = mix(stroke * g.extra.y, u.fogColor.rgb, loom3dFogFactor(world, u));
        return max(lit, floorColor * ink);
    }
    constant float2 loom3dGlyphSlot = float2(40.0, 64.0);

    static uint loom3dHash2(int2 c) {
        uint h = uint(c.x) * 0x8da6b343u + uint(c.y) * 0xd8163841u;
        h ^= h >> 15; h *= 0x2c1b3c6du; h ^= h >> 12; h *= 0x297a2d39u; h ^= h >> 15;
        return h;
    }

    static float loom3dGlyphInk(texture2d_array<float> atlas, texture2d_array<float> extra, sampler gs, float2 uv, uint code, uint weight, float2 dx, float2 dy) {
        float a;
        if (code >= 128u) {
            uint glyphs = extra.get_array_size() / 3u;
            if (code - 128u >= glyphs) { return 0.0; }
            a = extra.sample(gs, uv, code - 128u + min(weight, 2u) * glyphs, gradient2d(dx, dy)).r;
        } else {
            if (code <= 32u || code >= 127u) { return 0.0; }
            a = atlas.sample(gs, uv, code - 33u + min(weight, 2u) * 94u, gradient2d(dx, dy)).r;
        }
        float texels = max(length(dx * loom3dGlyphSlot), length(dy * loom3dGlyphSlot));
        float sharp = saturate((a - 0.45) * 1.6 / clamp(texels, 0.04, 1.0) + 0.5);
        return mix(sharp, saturate(a * 1.25), saturate(texels - 1.5));
    }

    static float loom3dGust(float3 world, constant U &u) {
        if (u.wind.z <= 0.0) { return 0.0; }
        float phase = dot(world.xz, u.wind.xy) * 0.8;
        return u.wind.z * u.weather.z * saturate(0.55 + 0.3 * sin(u.clock.x * loom3dGustW1 - phase) + 0.15 * sin(u.clock.x * loom3dGustW2 - phase * 1.7 + world.x * 0.3));
    }

    static uint loom3dGlyphPick(uint h, uint count) {
        return min(((h & 0xffffu) * count) >> 16, count - 1u);
    }

    static uint loom3dPick(uint h, uint slot, uint count) {
        uint x = h ^ (slot * 0x9e3779b9u);
        x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15;
        return loom3dGlyphPick(x, count);
    }

    static float loom3dGustWave(float3 world, constant U &u) {
        if (u.wind.z <= 0.0) { return 0.0; }
        float phase = dot(world.xz, u.wind.xy) * 0.8;
        float t = u.clock.x;
        return u.wind.z * u.weather.z * (-0.3 / loom3dGustW1 * cos(loom3dGustW1 * t - phase) - 0.15 / loom3dGustW2 * cos(loom3dGustW2 * t - phase * 1.7 + world.x * 0.3));
    }

    static float loom3dLightLevel(float3 world, float3 n, constant U &u, depth2d<float> shadowMap, sampler ss) {
        float3 N = normalize(n);
        float ndl = max(dot(N, -u.lightDir.xyz), 0.0);
        float sh = 1.0;
        if (u.lightDir.w > 0.5 && ndl > 0.0) {
            float4 lp = u.lightViewProj * float4(world + N * u.shadow.x * 1.5, 1.0);
            float3 p = lp.xyz / lp.w;
            float2 uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
            if (all(uv > float2(0.0)) && all(uv < float2(1.0)) && p.z < 1.0) { sh = shadowMap.sample_compare(ss, uv, p.z - u.shadow.y); }
        }
        float luminance = dot(u.lightColor.rgb, float3(0.3, 0.5, 0.2));
        return 8.0 * ndl * sh * loom3dCloud(world, u) * min(luminance, 2.0) + 2.0 * dot(u.ambient.rgb, float3(0.3, 0.5, 0.2));
    }

    static float2 loom3dGlyphPlane(float3 lp, float3 ln, GlyphMat g) {
        float3 an = abs(ln);
        float2 plane;
        if (an.y >= an.x && an.y >= an.z) {
            plane = float2(lp.x, ln.y >= 0.0 ? lp.z : -lp.z);
        } else if (an.x >= an.z) {
            plane = float2(ln.x >= 0.0 ? -lp.z : lp.z, -lp.y);
        } else {
            plane = float2(ln.z >= 0.0 ? lp.x : -lp.x, -lp.y);
        }
        return plane / max(g.cellFillGrain.xy, float2(1e-3));
    }

    static float loom3dGlyphInkAt(float3 lp, float3 ln, GlyphMat g, texture2d_array<float> atlas, texture2d_array<float> extra, sampler gs) {
        float2 q = loom3dGlyphPlane(lp, ln, g);
        float2 dx = dfdx(q), dy = dfdy(q);
        float2 cell = floor(q);
        uint h = loom3dHash2(int2(cell));
        if (float((h >> 16) & 255u) / 255.0 < g.countSparseInk.y) { return 0.0; }
        uint count = clamp(uint(g.countSparseInk.x), 1u, 16u);
        uint k = loom3dGlyphPick(h, count);
        return loom3dGlyphInk(atlas, extra, gs, q - cell, (g.codes[k >> 2] >> ((k & 3u) * 8u)) & 255u, uint(g.countSparseInk.w) & 3u, dx, dy);
    }

    static float loom3dCardInk(float2 uv, uint card, GlyphMat g, texture2d_array<float> atlas, texture2d_array<float> extra, sampler gs) {
        uint count = clamp(uint(g.countSparseInk.x), 1u, 16u);
        uint k = loom3dGlyphPick(card, count);
        return loom3dGlyphInk(atlas, extra, gs, uv, (g.codes[k >> 2] >> ((k & 3u) * 8u)) & 255u, uint(g.countSparseInk.w) & 3u, dfdx(uv), dfdy(uv));
    }

    static float3 loom3dGlyphAlbedo(float3 base, float3 lp, float3 ln, GlyphMat g, texture2d_array<float> atlas, texture2d_array<float> extra, sampler gs, thread float &inkOut, thread float3 &stroke, float3 world, float motion, float lightLevel, constant U &u) {
        float2 q = loom3dGlyphPlane(lp, ln, g);
        float2 dx = dfdx(q), dy = dfdy(q);
        float2 cell = floor(q);
        uint h = loom3dHash2(int2(cell));
        uint count = clamp(uint(g.countSparseInk.x), 1u, 16u);
        uint weight = uint(g.countSparseInk.w) & 3u;
        uint k = loom3dGlyphPick(h, count);
        float ink = 0.0;
        if (float((h >> 16) & 255u) / 255.0 >= g.countSparseInk.y) {
            if (g.live.w > 0.5) {
                LoomPhase idle = loom3dPhase(u.phases.x, u.clock.x, g.live.x, float((h >> 8) & 255u) / 255.0);
                LoomPhase driven = loom3dPhase(u.phases.y, u.phases.z, g.live.z, g.live.z * loom3dGustWave(world, u) + g.live.y * motion + g.extra.z * lightLevel + float((h >> 12) & 255u) / 255.0);
                uint s = idle.whole + driven.whole * 7919u;
                uint now = loom3dPick(h, s, count);
                uint before = loom3dPick(h, s - 1u, count);
                float fade = clamp(g.live.x * 0.06, 0.0, 0.5);
                float t = idle.part;
                ink = loom3dGlyphInk(atlas, extra, gs, q - cell, (g.codes[now >> 2] >> ((now & 3u) * 8u)) & 255u, weight, dx, dy);
                if (t < fade && before != now) {
                    float old = loom3dGlyphInk(atlas, extra, gs, q - cell, (g.codes[before >> 2] >> ((before & 3u) * 8u)) & 255u, weight, dx, dy);
                    ink = mix(old, ink, t / fade);
                }
            } else {
                ink = loom3dGlyphInk(atlas, extra, gs, q - cell, (g.codes[k >> 2] >> ((k & 3u) * 8u)) & 255u, weight, dx, dy);
            }
        }
        float grain = 1.0 + (float(h >> 24) / 255.0 - 0.5) * g.cellFillGrain.w;
        inkOut = ink;
        stroke = base * grain;
        return base * grain * mix(g.cellFillGrain.z, g.countSparseInk.z, ink);
    }

    static float loom3dStreak(float3 r, float3 l, float jitter) {
        float2 rh = r.xz, lh = l.xz;
        float lateral = dot(rh, rh) > 1e-6 && dot(lh, lh) > 1e-6 ? 1.0 - dot(normalize(rh), normalize(lh)) : 1.0;
        float vertical = r.y - l.y + jitter;
        return exp(-lateral / 0.0012) * exp(-(vertical * vertical) / 0.05);
    }

    static float3 loom3dWater(float3 world, float3 base, GlyphMat g, constant U &u, texture2d_array<float> atlas, texture2d_array<float> extra, sampler gs, depth2d<float> shadowMap, sampler ss) {
        float t = u.clock.x;
        uint weight = uint(g.countSparseInk.w) & 3u;
        float3 v = normalize(u.camPos.xyz - world);
        float sh = u.lightDir.w > 0.5 ? loom3dShadowAt(world, float3(0.0, 1.0, 0.0), u, shadowMap, ss) : 1.0;
        float ambientKeep = u.lightDir.w > 0.5 ? mix(u.shadow.w, 1.0, sh) : 1.0;
        float fresnel = pow(1.0 - saturate(v.y), 4.0);
        float3 col = (base * (u.ambient.rgb * 0.5 + 0.08) + u.fogColor.rgb * fresnel * 0.3) * ambientKeep;
        float2 drift = float2(u.phases.x * (loom3dWrap * 0.12) + t * 0.12, 0.0);
        float2 size = max(g.cellFillGrain.xy, float2(1e-3));
        float2 q = (world.xz + drift) / size;
        float2 dx = dfdx(q), dy = dfdy(q);
        float2 cell = floor(q);
        float2 centre = (cell + 0.5) * size - drift;
        float3 cw = float3(centre.x, world.y, centre.y);
        float3 cv = normalize(u.camPos.xyz - cw);
        float3 r = float3(-cv.x, cv.y, -cv.z);
        uint h = loom3dHash2(int2(cell));
        float jitter = (float(h >> 24) / 255.0 - 0.5) * 0.06;
        float cloud = loom3dCloud(world, u);
        col *= mix(1.0, 0.7, 1.0 - cloud);
        float3 glow = u.lightColor.rgb * loom3dStreak(r, -u.lightDir.xyz, jitter) * sh * cloud;
        int count = int(u.ambient.w);
        for (int k = 0; k < count; k++) {
            float3 d = u.pointPos[k].xyz - cw;
            float dist = length(d);
            float att = saturate(1.0 - dist / (u.pointPos[k].w * 2.5));
            glow += u.pointColor[k].rgb * loom3dStreak(r, d / max(dist, 1e-4), jitter) * att;
        }
        float level = max(glow.r, max(glow.g, glow.b));
        uint glyphCount = clamp(uint(g.countSparseInk.x), 1u, 16u);
        uint k = min(((h & 0xffffu) * glyphCount) >> 16, glyphCount - 1u);
        if (g.live.w > 0.5) {
            LoomPhase idle = loom3dPhase(u.phases.x, t, g.live.x, float((h >> 8) & 255u) / 255.0 + g.live.z * loom3dGustWave(world, u));
            LoomPhase gust = loom3dPhase(u.phases.y, u.phases.z, g.live.z, idle.part);
            k = loom3dPick(h, idle.whole + gust.whole, glyphCount);
        }
        uint code = level > 0.55 ? 61u : (level > 0.18 ? 45u : (g.codes[k >> 2] >> ((k & 3u) * 8u)) & 255u);
        float ink = loom3dGlyphInk(atlas, extra, gs, q - cell, code, weight, dx, dy);
        if (level > 0.18) {
            col += glow / max(level, 1e-4) * ink * (level > 0.55 ? 1.4 : 0.8);
        } else {
            float waves = sin(world.z * 14.0 + sin(world.x * 3.0 + t * (6.2831853 * 652.0 / 4096.0)) * 1.2 + t * (6.2831853 * 717.0 / 4096.0));
            float glints = pow(max(0.0, waves), 28.0) * 0.5 * sh;
            float marks = step(0.65, sin(world.z * 3.0 + world.x * 0.9 + t * (6.2831853 * 196.0 / 4096.0)));
            float rings = 0.0;
            int ripples = int(u.clock.z);
            for (int i = 0; i < ripples; i++) {
                float dist = length(world.xz - u.ripples[i].xz);
                rings += pow(max(0.0, sin(dist * 20.0 - t * (6.2831853 * 2282.0 / 4096.0))), 22.0) * exp(-dist * 0.65) * u.ripples[i].w;
            }
            if (u.wind.w > 0.0) {
                float2 rcell = floor(world.xz / 0.7);
                uint rh = loom3dHash2(int2(rcell) + int2(9001, 77));
                float life = fract(t * (5325.0 / 4096.0) + float(rh & 0xffffu) / 65535.0);
                float2 drop = (rcell + 0.25 + 0.5 * float2(float((rh >> 16) & 255u), float(rh >> 24)) / 255.0) * 0.7;
                float gap = abs(length(world.xz - drop) - life * 0.3);
                float live = float((rh >> 8) & 255u) / 255.0 < u.wind.w ? 1.0 : 0.0;
                rings += saturate(1.0 - gap / 0.025) * (1.0 - life) * live;
            }
            float3 tint = mix(base, float3(1.0), 0.35) + u.lightColor.rgb * 0.15;
            col += tint * ink * (marks * 0.25 * g.countSparseInk.z + glints + saturate(rings) * 0.9) * ambientKeep;
        }
        if (u.fog.z > 0.5) {
            float f = saturate((distance(u.camPos.xyz, world) - u.fog.x) / max(u.fog.y - u.fog.x, 1e-3));
            col = mix(col, u.fogColor.rgb, f);
        }
        return col;
    }

    struct VOG { float4 position [[position]]; float3 world; float3 normal; float4 color; float4 lightPos; uint params [[flat]]; float3 local; float3 localNormal; float2 uv; uint card [[flat]]; };

    static VO loom3dFromGlyph(VOG in) {
        VO v;
        v.position = in.position; v.world = in.world; v.normal = in.normal; v.color = in.color; v.lightPos = in.lightPos; v.params = in.params;
        return v;
    }

    static float3 loom3dInstanceScale(Inst i) {
        return float3(length(i.m[0].xyz), length(i.m[1].xyz), length(i.m[2].xyz));
    }

    vertex VOG loom3dVertexGlyph(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device V *original [[buffer(3)]]) {
        Inst i = inst[iid];
        V v = sceneVertex(verts, original, i, vid);
        VO b = loom3dMake(v, i, u);
        VOG o;
        o.position = b.position; o.world = b.world; o.normal = b.normal; o.color = b.color; o.lightPos = b.lightPos; o.params = b.params;
        o.local = float3(v.p) * loom3dInstanceScale(i);
        o.localNormal = float3(v.n.xyz) / 127.0;
        o.uv = float2(0.0);
        o.card = 0u;
        return o;
    }

    fragment float4 loom3dFragmentGlyph(VOG in [[stage_in]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]],
            constant GlyphMat *glyphs [[buffer(3)]], texture2d_array<float> atlas [[texture(2)]], texture2d_array<float> extra [[texture(3)]], sampler gs [[sampler(2)]]) {
        float3 base = in.color.rgb;
        if ((in.params & 3u) == 3u) {
            GlyphMat g = glyphs[(in.params >> 8) & 127u];
            if (g.countSparseInk.w > 3.5) { return float4(loom3dWater(in.world, base, g, u, atlas, extra, gs, shadowMap, ss), 1.0); }
            float ink = 0.0;
            float3 stroke = base;
            float light = g.extra.z > 0.0 ? loom3dLightLevel(in.world, in.normal, u, shadowMap, ss) : 0.0;
            float3 albedo = loom3dWeathered(loom3dGlyphAlbedo(base, in.local, in.localNormal, g, atlas, extra, gs, ink, stroke, in.world, float((in.params >> 16) & 255u) / 8.0, light, u), ink, in.normal, u);
            if (g.extra.x > 0.0 && ink < g.extra.x) { discard_fragment(); }
            float3 lit = loom3dWetSheen(loom3dShade(loom3dFromGlyph(in), albedo, in.color.a, u, shadowMap, ss), in.world, in.normal, u);
            return float4(loom3dInkFloor(lit, stroke, ink, g, in.world, u), 1.0);
        }
        return float4(loom3dShade(loom3dFromGlyph(in), base, in.color.a, u, shadowMap, ss), 1.0);
    }

    struct VignetteOut { float4 position [[position]]; float2 uv; };

    vertex VignetteOut loom3dVignetteVertex(uint vid [[vertex_id]]) {
        VignetteOut o;
        float2 p = float2(vid == 1 ? 3.0 : -1.0, vid == 2 ? 3.0 : -1.0);
        o.position = float4(p, 0.0, 1.0);
        o.uv = p * 0.5 + 0.5;
        return o;
    }

    fragment float4 loom3dVignetteFragment(VignetteOut in [[stage_in]], constant U &u [[buffer(0)]]) {
        float k = 1.0 - smoothstep(0.3, 0.79, length((in.uv - 0.5) * float2(1.0, 1.12))) * u.clock.y;
        return float4(k, k, k, 1.0);
    }

    struct Card { float x, y, z, height; uint color; uint glyph; };
    struct GO { float4 position [[position]]; float3 world; float4 color; float4 lightPos; float2 uv; uint glyph [[flat]]; uint params [[flat]]; };

    struct GrassLive { float4 rates; uint4 codes; };

    vertex GO loom3dGrassVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device Card *cards [[buffer(0)]], constant Inst &i [[buffer(1)]], constant U &u [[buffer(2)]], constant GrassLive &live [[buffer(3)]]) {
        Card c = cards[iid];
        uint corner = vid % 6u;
        float2 k = float2(corner == 1u || corner == 2u || corner == 4u ? 1.0 : 0.0, corner == 2u || corner == 4u || corner == 5u ? 1.0 : 0.0);
        float3 root = (i.m * float4(c.x, c.y, c.z, 1.0)).xyz;
        float scale = length(i.m[1].xyz);
        float h = c.height * scale;
        float3 toCamera = u.camPos.xyz - root;
        float3 viewDir = length(toCamera) > 1e-4 ? normalize(toCamera) : float3(0.0, 0.0, 1.0);
        float3 right = cross(float3(0.0, 1.0, 0.0), viewDir);
        right = length(right) > 1e-3 ? normalize(right) : float3(1.0, 0.0, 0.0);
        float3 up = normalize(cross(viewDir, right));
        float phase = float(c.glyph >> 24) / 255.0 * 6.2831;
        float sway = sin(u.phases.w + root.x * 0.7 + root.z * 0.4 + phase) * k.y * h * 0.12 * as_type<float>(i.boneOffset) * u.weather.z;
        float3 world = root + right * ((k.x - 0.5) * h * 0.625 + sway) + up * (k.y * h);
        float2 bend = float2(0.0);
        float lower = 0.0;
        for (int p = 0; p < 4; p++) {
            float r = u.pushers[p].w;
            if (r <= 0.0) { continue; }
            float2 d = root.xz - u.pushers[p].xz;
            float dist = length(d);
            if (dist >= r || dist < 1e-3) { continue; }
            float f = 1.0 - dist / r;
            bend += d / dist * f * f;
            lower += f * f;
        }
        world += float3(bend.x, -min(lower, 1.0) * 0.45, bend.y) * (k.y * h);
        GO o;
        o.position = u.viewProj * float4(world, 1.0);
        o.world = world;
        o.color = unpack_unorm4x8_to_float(c.color) * unpack_unorm4x8_to_float(i.color);
        o.lightPos = u.lightViewProj * float4(world, 1.0);
        o.uv = float2(k.x, 1.0 - k.y);
        uint code = c.glyph & 255u;
        if (live.rates.w > 0.5) {
            float cardPhase = float(c.glyph >> 24) / 255.0 * 6.2831;
            float turns = loom3dPhase(u.phases.x, u.clock.x, live.rates.x, 0.0).part + loom3dPhase(u.phases.y, u.phases.z, live.rates.z * 1.5 / 6.2831853, 0.0).part;
            float wave = sin(6.2831853 * turns + live.rates.z * 1.5 * loom3dGustWave(root, u) + live.rates.y * (length(bend) + lower) * 3.0 + cardPhase);
            world += up * (k.y * h * 0.08 * wave);
            o.position = u.viewProj * float4(world, 1.0);
            o.world = world;
            o.lightPos = u.lightViewProj * float4(world, 1.0);
            o.color.rgb *= 1.0 + 0.12 * wave;
        }
        o.glyph = code | (min(i.boneCount, 2u) << 8);
        o.params = i.params;
        return o;
    }

    static float4 loom3dGrassColor(GO in, constant U &u, depth2d<float> shadowMap, sampler ss, texture2d_array<float> atlas, texture2d_array<float> extra, sampler gs) {
        float ink = loom3dGlyphInk(atlas, extra, gs, in.uv, in.glyph & 255u, in.glyph >> 8, dfdx(in.uv), dfdy(in.uv));
        if (ink < 0.4) { discard_fragment(); }
        VO v;
        v.position = in.position; v.world = in.world; v.normal = float3(0.0, 1.0, 0.0); v.color = in.color; v.lightPos = in.lightPos; v.params = in.params;
        return float4(loom3dShade(v, in.color.rgb * (0.7 + (1.0 - in.uv.y) * 0.4), 1.0, u, shadowMap, ss), 1.0);
    }

    fragment float4 loom3dGrassFragment(GO in [[stage_in]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d_array<float> atlas [[texture(2)]], texture2d_array<float> extra [[texture(3)]], sampler gs [[sampler(2)]]) {
        return loom3dGrassColor(in, u, shadowMap, ss, atlas, extra, gs);
    }

    fragment GOut loom3dGrassFragmentG(GO in [[stage_in]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d_array<float> atlas [[texture(2)]], texture2d_array<float> extra [[texture(3)]], sampler gs [[sampler(2)]]) {
        GOut o;
        o.color = loom3dGrassColor(in, u, shadowMap, ss, atlas, extra, gs);
        o.g = loom3dGBuffer(in.world, float3(0.0, 1.0, 0.0), in.params, u);
        return o;
    }

    struct ParticleSpec {
        float4 box; float4 boxSize; float4 velocityLow; float4 velocityHigh; float4 accel; float4 life; float4 size;
        float4 colorStart; float4 colorEnd; float4 spin; float4 grid; float4 wind; uint4 codes; uint4 splashCodes; uint4 counts;
    };

    static float loom3dRand(uint h, uint salt) {
        uint x = h ^ (salt * 0x9e3779b9u);
        x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; x ^= x >> 16;
        return float(x & 0xffffffu) / 16777216.0;
    }

    static float loom3dParticleGround(texture2d<float> heights, constant ParticleSpec &s, float2 xz) {
        int2 c = clamp(int2(floor((xz - s.grid.xy) / max(s.grid.z, 1e-3))), int2(0), int2(47));
        return heights.read(uint2(c)).r;
    }

    static uint loom3dCode(uint4 codes, uint count, float r) {
        uint n = clamp(count, 1u, 16u);
        uint k = min(uint(r * float(n)), n - 1u);
        return (codes[k >> 2] >> ((k & 3u) * 8u)) & 255u;
    }

    static float3 loom3dParticleAt(constant ParticleSpec &s, float3 p0, float3 v0, float age, float wanderPhase) {
        float k = s.velocityLow.w;
        float3 a = s.accel.xyz;
        float3 p = k > 1e-3 ? p0 + a / k * age + (v0 - a / k) * (1.0 - exp(-k * age)) / k : p0 + v0 * age + 0.5 * a * age * age;
        if (s.accel.w > 0.0) {
            p += float3(sin(age * 1.7 + wanderPhase), sin(age * 1.3 + wanderPhase * 1.9) * 0.6, sin(age * 1.1 + wanderPhase * 2.7)) * s.accel.w;
        }
        return p;
    }

    static float3 loom3dParticleVelocity(constant ParticleSpec &s, float3 v0, float age) {
        float k = s.velocityLow.w;
        float3 a = s.accel.xyz;
        return k > 1e-3 ? a / k + (v0 - a / k) * exp(-k * age) : v0 + a * age;
    }

    static float3 loom3dParticleWrap(constant ParticleSpec &s, float3 p) {
        float span = s.boxSize.w;
        if (span <= 0.0) { return p; }
        float2 xz = s.box.xz + (fract((p.xz - s.box.xz) / span + 0.5) - 0.5) * span;
        return float3(xz.x, p.y, xz.y);
    }

    vertex GO loom3dParticlesVertex(uint vid [[vertex_id]], uint iid [[instance_id]], constant ParticleSpec &s [[buffer(1)]], constant U &u [[buffer(2)]], texture2d<float> heights [[texture(0)]]) {
        GO o;
        o.position = float4(0.0, 0.0, -2.0, 1.0);
        o.world = float3(0.0); o.color = float4(0.0); o.lightPos = float4(0.0); o.uv = float2(0.0); o.glyph = 0u; o.params = 0u;
        uint count = s.counts.y;
        uint splashes = s.counts.z & 255u;
        bool splash = iid >= count;
        uint i = splash ? (iid - count) / max(splashes, 1u) : iid;
        uint piece = splash ? (iid - count) % max(splashes, 1u) : 0u;
        if (i >= count) { return o; }
        uint h = loom3dHash2(int2(int(i), int(s.counts.w)));
        float r[10];
        for (uint k = 0; k < 10; k++) { r[k] = loom3dRand(h, k + 1u); }
        float lifeSpan = mix(s.life.x, s.life.y, r[0]);
        float cycle = max(lifeSpan, mix(s.life.z, s.life.w, r[1]));
        float age = fract(u.phases.x * fract(loom3dWrap / cycle) + u.clock.x / cycle + r[2]) * cycle;
        float3 base;
        if (s.boxSize.w > 0.0) {
            base = float3(r[3] * s.boxSize.w, s.box.y + (r[4] - 0.5) * s.boxSize.y, r[5] * s.boxSize.w);
        } else {
            base = s.box.xyz + (float3(r[3], r[4], r[5]) - 0.5) * s.boxSize.xyz;
        }
        float3 v0 = mix(s.velocityLow.xyz, s.velocityHigh.xyz, float3(r[6], r[7], r[8])) + s.wind.xyz;
        float phase = r[9] * 6.2831;
        bool collide = s.grid.w > 0.5;
        float hit = -1.0;
        if (collide) {
            float3 end = loom3dParticleWrap(s, loom3dParticleAt(s, base, v0, lifeSpan, phase));
            if (end.y < loom3dParticleGround(heights, s, end.xz)) {
                float lo = 0.0, hi = lifeSpan;
                for (int k = 0; k < 10; k++) {
                    float mid = (lo + hi) * 0.5;
                    float3 q = loom3dParticleWrap(s, loom3dParticleAt(s, base, v0, mid, phase));
                    if (q.y < loom3dParticleGround(heights, s, q.xz)) { hi = mid; } else { lo = mid; }
                }
                hit = hi;
            }
        }
        float3 p;
        float3 velocity;
        float sizeNow;
        float bright = 1.0;
        uint code;
        bool streak = s.size.z > 0.0;
        float spin = 0.0;
        if (!splash) {
            if (age > lifeSpan) { return o; }
            float shown = age;
            float hop = 0.0;
            if (hit >= 0.0 && age > hit) {
                float since = age - hit;
                if (s.colorEnd.w <= 0.0 || since > 0.35) { return o; }
                shown = hit;
                hop = s.colorEnd.w * 0.5 * sin(3.14159 * since / 0.35);
                streak = false;
            }
            p = loom3dParticleWrap(s, loom3dParticleAt(s, base, v0, shown, phase));
            p.y += hop;
            velocity = loom3dParticleVelocity(s, v0, shown);
            float t = saturate(age / lifeSpan);
            sizeNow = mix(s.size.x, s.size.y, t);
            code = loom3dCode(s.codes, s.counts.x, r[9]);
            spin = mix(s.spin.x, s.spin.y, r[6]) * age;
            o.color = float4(mix(s.colorStart.rgb, s.colorEnd.rgb, t), 1.0);
        } else {
            if (hit < 0.0) { return o; }
            float since = age - hit;
            if (since < 0.0 || since > s.spin.w) { return o; }
            float3 q = loom3dParticleWrap(s, loom3dParticleAt(s, base, v0, hit, phase));
            float angle = (float(piece) + r[4]) * 2.094;
            float spread = since / s.spin.w;
            p = float3(q.x + cos(angle) * spread * 0.12 * float(splashes > 1u), loom3dParticleGround(heights, s, q.xz) + 0.02 + spread * 0.04, q.z + sin(angle) * spread * 0.12 * float(splashes > 1u));
            velocity = float3(0.0);
            sizeNow = s.spin.z * (0.6 + 0.6 * spread);
            code = loom3dCode(s.splashCodes, s.counts.z >> 8, loom3dRand(h, 20u + piece));
            bright = 1.0 - spread * 0.6;
            streak = false;
            o.color = float4(s.colorStart.rgb, 1.0);
        }
        uint corner = vid % 6u;
        float2 k = float2(corner == 1u || corner == 2u || corner == 4u ? 1.0 : 0.0, corner == 2u || corner == 4u || corner == 5u ? 1.0 : 0.0);
        float3 toCamera = u.camPos.xyz - p;
        float dist = length(toCamera);
        float far = saturate((dist - 3.0) / 25.0) * s.size.w;
        float3 right = u.camRight.xyz, up = u.camUp.xyz;
        float width = sizeNow, len = sizeNow;
        float speed = length(velocity);
        if (streak && speed > 1e-3) {
            float3 axis = velocity / speed;
            float3 side = cross(axis, toCamera / max(dist, 1e-4));
            if (length(side) > 1e-3) {
                right = normalize(side);
                up = axis;
                len = sizeNow + speed * s.size.z * (1.0 - 0.6 * far);
            }
        } else if (spin != 0.0) {
            float c = cos(spin), sn = sin(spin);
            float3 r0 = right;
            right = r0 * c + up * sn;
            up = up * c - r0 * sn;
        }
        bright *= 1.0 - 0.65 * far;
        float3 world = p + right * ((k.x - 0.5) * width) + up * ((k.y - 0.5) * len);
        o.position = u.viewProj * float4(world, 1.0);
        o.world = world;
        o.lightPos = u.lightViewProj * float4(world, 1.0);
        o.color.rgb *= bright;
        bool narrow = len > width * 2.5;
        o.uv = float2(narrow ? 0.5 + (k.x - 0.5) * 0.35 : k.x, 1.0 - k.y);
        o.glyph = code;
        o.params = s.colorStart.w > 0.5 ? 1u : 0u;
        return o;
    }

    #ifdef TERRAIN_BARYCENTRICS
    struct TerrainOut {
        float4 position [[position]];
        uint instance [[flat]];
    };

    vertex TerrainOut loom3dTerrainVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]]) {
        Inst i = inst[iid];
        TerrainOut o;
        o.position = u.viewProj * (i.m * float4(float3(terrainVertex(verts, i, vid).p), 1));
        o.instance = iid;
        return o;
    }

    static float4 loom3dTerrainSurface(TerrainOut in, uint primitive, float3 weight, constant U &u, const device V *verts, const device Inst *instances, thread VO &v, thread float3 &local, thread float3 &localNormal) {
        Inst i = instances[in.instance];
        uint x = (primitive / 512) * 8 + (primitive % 16) / 2, z = primitive / 16 % 32;
        uint base = z * 33 + x;
        bool upper = (primitive & 1) != 0;
        const device uint *tile = reinterpret_cast<const device uint *>(verts) + i.boneOffset;
        const device uint *vertices = tile + 66;
        TerrainV a = terrainSample(vertices, base + (upper ? 33 : 0));
        TerrainV b = terrainSample(vertices, base + (upper ? 34 : 33));
        TerrainV c = terrainSample(vertices, base + 1);
        float2 low = float2(as_type<float>(tile[x]), as_type<float>(tile[33 + z]));
        float2 high = float2(as_type<float>(tile[x + 1]), as_type<float>(tile[34 + z]));
        float2 xz = mix(low, high, upper ? float2(1 - weight.x, 1 - weight.z) : weight.zy);
        float3 p = float3(xz.x, a.height * weight.x + b.height * weight.y + c.height * weight.z, xz.y);
        float3 n = (float3(a.n.xyz) * weight.x + float3(b.n.xyz) * weight.y + float3(c.n.xyz) * weight.z) / 127.0;
        float4 vc = (float4(a.c) * weight.x + float4(b.c) * weight.y + float4(c.c) * weight.z) / 255.0;
        float3 c0 = i.m[0].xyz, c1 = i.m[1].xyz, c2 = i.m[2].xyz;
        float3 s2 = max(float3(dot(c0, c0), dot(c1, c1), dot(c2, c2)), float3(1e-8));
        if ((i.params & 128u) != 0u) {
            v.world = p;
            v.normal = n;
        } else {
            v.world = (i.m * float4(p, 1)).xyz;
            v.normal = float3x3(c0, c1, c2) * (n / s2);
        }
        v.lightPos = u.lightViewProj * float4(v.world, 1);
        v.params = i.params;
        local = p * sqrt(s2);
        localNormal = n;
        return float4(vc.rgb * unpack_unorm4x8_to_float(i.color).rgb, vc.a);
    }

    static float4 loom3dTerrainColor(TerrainOut in, uint primitive, float3 weight, constant U &u, const device V *verts, const device Inst *instances, depth2d<float> shadowMap, sampler ss, thread VO &v) {
        float3 local, localNormal;
        float4 base = loom3dTerrainSurface(in, primitive, weight, u, verts, instances, v, local, localNormal);
        return float4(loom3dShade(v, base.rgb, base.a, u, shadowMap, ss), 1);
    }

    fragment float4 loom3dTerrainFragmentGlyph(TerrainOut in [[stage_in]], uint primitive [[primitive_id]],
            float3 weight [[barycentric_coord]],
            constant U &u [[buffer(0)]], const device V *verts [[buffer(1)]], const device Inst *instances [[buffer(2)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]],
            constant GlyphMat *glyphs [[buffer(3)]], texture2d_array<float> atlas [[texture(2)]], texture2d_array<float> extra [[texture(3)]], sampler gs [[sampler(2)]]) {
        VO v;
        float3 local, localNormal;
        float4 base = loom3dTerrainSurface(in, primitive, weight, u, verts, instances, v, local, localNormal);
        float3 albedo = base.rgb;
        if ((v.params & 3u) == 3u) {
            GlyphMat g = glyphs[(v.params >> 8) & 127u];
            if (g.countSparseInk.w > 3.5) { return float4(loom3dWater(v.world, albedo, g, u, atlas, extra, gs, shadowMap, ss), 1); }
            float ink = 0.0;
            float3 stroke = albedo;
            float light = g.extra.z > 0.0 ? loom3dLightLevel(v.world, v.normal, u, shadowMap, ss) : 0.0;
            albedo = loom3dWeathered(loom3dGlyphAlbedo(albedo, local, localNormal, g, atlas, extra, gs, ink, stroke, v.world, 0.0, light, u), ink, v.normal, u);
            if (g.extra.x > 0.0 && ink < g.extra.x) { discard_fragment(); }
            return float4(loom3dInkFloor(loom3dWetSheen(loom3dShade(v, albedo, base.a, u, shadowMap, ss), v.world, v.normal, u), stroke, ink, g, v.world, u), 1);
        }
        return float4(loom3dShade(v, albedo, base.a, u, shadowMap, ss), 1);
    }

    fragment float4 loom3dTerrainFragment(TerrainOut in [[stage_in]], uint primitive [[primitive_id]],
            float3 weight [[barycentric_coord]],
            constant U &u [[buffer(0)]], const device V *verts [[buffer(1)]], const device Inst *instances [[buffer(2)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]]) {
        VO v;
        return loom3dTerrainColor(in, primitive, weight, u, verts, instances, shadowMap, ss, v);
    }

    fragment GOut loom3dTerrainFragmentG(TerrainOut in [[stage_in]], uint primitive [[primitive_id]],
            float3 weight [[barycentric_coord]],
            constant U &u [[buffer(0)]], const device V *verts [[buffer(1)]], const device Inst *instances [[buffer(2)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]]) {
        VO v;
        GOut o;
        o.color = loom3dTerrainColor(in, primitive, weight, u, verts, instances, shadowMap, ss, v);
        o.g = loom3dGBuffer(v.world, v.normal, v.params, u);
        return o;
    }
    #endif

    struct PO { float4 position [[position]]; float3 world; float3 normal; float4 color; float4 lightPos; uint params [[flat]]; float2 uv; float3 axisX [[flat]]; float3 axisY [[flat]]; float3 axisZ [[flat]]; float3 centre [[flat]]; float4 bevel [[flat]]; float shade [[flat]]; };

    vertex PO loom3dPanelVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], constant float4 &shape [[buffer(3)]]) {
        V v = verts[vid];
        Inst i = inst[iid];
        VO b = loom3dMake(v, i, u);
        PO o;
        o.position = b.position; o.world = b.world; o.normal = b.normal; o.color = b.color; o.lightPos = b.lightPos; o.params = b.params;
        o.uv = float2(float(v.p[0]) + 0.5, 0.5 - float(v.p[1]));
        o.axisX = float3(0.0); o.axisY = float3(0.0); o.axisZ = float3(0.0); o.centre = float3(0.0); o.bevel = float4(0.0); o.shade = shape.y;
        if (shape.x > 0.0) {
            float3 c0 = i.m[0].xyz, c1 = i.m[1].xyz, c2 = i.m[2].xyz;
            float w = max(length(c0), 1e-6), h = max(length(c1), 1e-6), d = max(length(c2), 1e-6);
            float depth = w * 0.5;
            float r = min(shape.x * w, min(w, h) * 0.5);
            float2 inner = float2(w * 0.5 - r, h * 0.5 - r);
            float2 flatShare = inner / (inner + r * 1.5707963);
            float2 a = float2(float(v.p[0]), float(v.p[1])) * 2.0;
            float2 m = min(abs(a), float2(1.0));
            float2 side = float2(a.x < 0.0 ? -1.0 : 1.0, a.y < 0.0 ? -1.0 : 1.0);
            float2 bend = float2(m.x <= flatShare.x ? 0.0 : (m.x - flatShare.x) / max(1.0 - flatShare.x, 1e-6), m.y <= flatShare.y ? 0.0 : (m.y - flatShare.y) / max(1.0 - flatShare.y, 1e-6)) * 1.5707963;
            float2 run = float2(m.x <= flatShare.x ? m.x / max(flatShare.x, 1e-6) * inner.x : inner.x, m.y <= flatShare.y ? m.y / max(flatShare.y, 1e-6) * inner.y : inner.y);
            float2 out = r * sin(bend);
            float reach = length(out);
            if (reach > r) { out *= r / reach; reach = r; }
            float lift = sqrt(max(r * r - reach * reach, 0.0));
            float3 q = float3(side * (run + out), depth - r + lift);
            float3 n = float3(side * out, lift) / max(r, 1e-6);
            float4 world = i.m * float4(q.x / w, q.y / h, (q.z - depth) / d, 1.0);
            o.position = u.viewProj * world;
            o.world = world.xyz;
            o.normal = c0 / w * n.x + c1 / h * n.y + c2 / d * n.z;
            o.lightPos = u.lightViewProj * world;
            o.uv = float2(q.x / w + 0.5, 0.5 - q.y / h);
            o.axisX = c0 / w; o.axisY = c1 / h; o.axisZ = c2 / d;
            o.centre = i.m[3].xyz - o.axisZ * depth;
            o.bevel = float4(inner, depth - r, r);
        }
        return o;
    }

    static bool loom3dPanelBevel(thread PO &in, constant U &u) {
        if (in.bevel.w <= 0.0) { return true; }
        float3 rel = in.world - in.centre;
        float3 local = float3(dot(rel, in.axisX), dot(rel, in.axisY), dot(rel, in.axisZ));
        float3 core = clamp(local, -in.bevel.xyz, in.bevel.xyz);
        float3 ln = local - core;
        float len = length(ln);
        float3 n = len > 1e-6 ? ln / len : float3(0.0, 0.0, 1.0);
        float3 normal = in.axisX * n.x + in.axisY * n.y + in.axisZ * n.z;
        in.normal = normal;
        float3 view = normalize(u.camPos.xyz - in.world);
        float own = n.z + dot(in.axisZ, view);
        float3 others[4] = { in.axisX, -in.axisX, in.axisY, -in.axisY };
        float reachOf[4] = { n.x, -n.x, n.y, -n.y };
        for (int k = 0; k < 4; k++) {
            if (reachOf[k] > 0.0005 && reachOf[k] + dot(others[k], view) > own + 0.008) { return false; }
        }
        return true;
    }

    static float4 loom3dPanelColor(PO in, bool front, constant U &u, depth2d<float> shadowMap, sampler ss, float4 t) {
        VO v;
        v.position = in.position; v.world = in.world; v.normal = front ? in.normal : -in.normal; v.color = in.color; v.lightPos = in.lightPos; v.params = in.params;
        float3 albedo = t.rgb / t.a * in.color.rgb;
        float3 col = loom3dShade(v, albedo, 1.0, u, shadowMap, ss);
        col = mix(albedo, col, saturate(in.shade));
        return float4(col * t.a, t.a);
    }

    fragment float4 loom3dPanelFragment(PO in [[stage_in]], bool front [[front_facing]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d<float> panel [[texture(1)]], sampler ls [[sampler(1)]]) {
        PO p = in;
        if (!loom3dPanelBevel(p, u)) { discard_fragment(); }
        float4 t = panel.sample(ls, p.uv);
        if (t.a < 0.004) { discard_fragment(); }
        return loom3dPanelColor(p, front, u, shadowMap, ss, t);
    }

    fragment GOut loom3dPanelFragmentG(PO in [[stage_in]], bool front [[front_facing]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d<float> panel [[texture(1)]], sampler ls [[sampler(1)]]) {
        PO p = in;
        if (!loom3dPanelBevel(p, u)) { discard_fragment(); }
        float4 t = panel.sample(ls, p.uv);
        if (t.a < 0.004) { discard_fragment(); }
        GOut o;
        o.color = loom3dPanelColor(p, front, u, shadowMap, ss, t);
        o.g = loom3dGBuffer(p.world, p.normal, p.params, u);
        return o;
    }

    static float4x4 loom3dSkinMatrix(ModelV v, Inst i, const device float4x4 *bones) {
        uint maxJ = i.boneCount - 1u;
        return bones[i.boneOffset + min(uint(v.joints.x), maxJ)] * v.weights.x
             + bones[i.boneOffset + min(uint(v.joints.y), maxJ)] * v.weights.y
             + bones[i.boneOffset + min(uint(v.joints.z), maxJ)] * v.weights.z
             + bones[i.boneOffset + min(uint(v.joints.w), maxJ)] * v.weights.w;
    }

    static PO loom3dModelMake(ModelV v, Inst i, constant U &u, const device float4x4 *bones) {
        float3 lp = v.posU.xyz;
        float3 ln = v.normV.xyz;
        if (i.boneCount > 0u) {
            float4x4 s = loom3dSkinMatrix(v, i, bones);
            lp = (s * float4(lp, 1.0)).xyz;
            ln = float3x3(s[0].xyz, s[1].xyz, s[2].xyz) * ln;
        }
        float4 w = i.m * float4(lp, 1.0);
        if (v.pad.x != 0u) {
            float2 off = float2(as_type<short2>(v.pad.x)) / 1024.0 * length(i.m[0].xyz);
            w.xyz += u.camRight.xyz * off.x + u.camUp.xyz * off.y;
        }
        float3 c0 = i.m[0].xyz, c1 = i.m[1].xyz, c2 = i.m[2].xyz;
        float3 s2 = max(float3(dot(c0, c0), dot(c1, c1), dot(c2, c2)), float3(1e-8));
        PO o;
        o.position = u.viewProj * w;
        o.world = w.xyz;
        o.normal = float3x3(c0, c1, c2) * (ln / s2);
        o.color = unpack_unorm4x8_to_float(i.color);
        o.lightPos = u.lightViewProj * w;
        if (v.pad.y != 0u) { o.color *= unpack_unorm4x8_to_float(~v.pad.y); }
        o.params = i.params;
        o.uv = float2(v.posU.w, 1.0 - v.normV.w);
        o.axisX = float3(0.0); o.axisY = float3(0.0); o.axisZ = float3(0.0); o.centre = float3(0.0); o.bevel = float4(0.0); o.shade = 1.0;
        if ((i.params & 64u) != 0u) { o.position = float4(0.0, 0.0, -2.0, 1.0); }
        return o;
    }

    vertex PO loom3dModelVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device ModelV *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device float4x4 *bones [[buffer(3)]]) {
        return loom3dModelMake(verts[vid], inst[iid], u, bones);
    }

    vertex VOG loom3dModelVertexGlyph(uint vid [[vertex_id]], uint iid [[instance_id]], const device ModelV *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device float4x4 *bones [[buffer(3)]]) {
        ModelV v = verts[vid];
        Inst i = inst[iid];
        PO p = loom3dModelMake(v, i, u, bones);
        VOG o;
        o.position = p.position; o.world = p.world; o.normal = p.normal; o.color = p.color; o.lightPos = p.lightPos; o.params = p.params; o.uv = p.uv;
        o.local = v.posU.xyz * loom3dInstanceScale(i);
        o.localNormal = v.normV.xyz;
        o.card = 0u;
        if (v.pad.x != 0u) {
            short2 corner = as_type<short2>(v.pad.x);
            o.local = float3(corner.x > 0 ? 1.0 : 0.0, corner.y > 0 ? 0.0 : 1.0, 0.0);
            o.card = loom3dHashCell(int2(as_type<int>(v.posU.x), as_type<int>(v.posU.z) ^ as_type<int>(v.posU.y))) | 1u;
        }
        return o;
    }

    struct ModelSurf { float4 glow; float4 mode; };

    static float loom3dModelAlpha(float alpha, bool textured, float2 uv, constant ModelSurf &surf, texture2d<float> albedo, sampler ms) {
        alpha = textured ? alpha * albedo.sample(ms, uv).a : alpha;
        if (surf.mode.x > -0.5 && alpha < surf.mode.x) { discard_fragment(); }
        if (surf.mode.y > 0.0 && alpha >= 0.999) { discard_fragment(); }
        return surf.mode.y > 0.0 ? alpha : 1.0;
    }

    static float3 loom3dModelBase(float3 base, bool textured, float2 uv, constant ModelSurf &surf, texture2d<float> albedo, sampler ms) {
        if (!textured) { return base; }
        float4 t = albedo.sample(ms, uv);
        if (surf.mode.x < -0.5 && surf.mode.y <= 0.0) { return base * t.rgb; }
        return t.a > 0.0 ? base * t.rgb / t.a : float3(0.0);
    }

    static float3 loom3dModelGlow(float3 world, float2 uv, constant ModelSurf &surf, constant U &u, texture2d<float> glow, sampler gw) {
        float3 light = surf.glow.rgb;
        if (surf.mode.z > 0.0) { light *= glow.sample(gw, uv).rgb; }
        light *= 1.0 - loom3dFogFactor(world, u);
        if (u.weather.x > 0.0) { light *= 1.0 - u.weather.x * 0.4 * exp(-max(world.y, 0.0) * 1.2); }
        return light;
    }

    fragment float4 loom3dModelFragmentGlyph(VOG in [[stage_in]], bool front [[front_facing]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d<float> albedo [[texture(1)]], sampler ms [[sampler(1)]],
            constant GlyphMat *glyphs [[buffer(3)]], texture2d_array<float> atlas [[texture(2)]], texture2d_array<float> extra [[texture(3)]], sampler gs [[sampler(2)]],
            constant ModelSurf &surf [[buffer(4)]], texture2d<float> glow [[texture(4)]], sampler gw [[sampler(3)]]) {
        bool textured = (in.params & 16u) != 0u, glyph = (in.params & 3u) == 3u;
        if (glyph && surf.mode.y > 0.0) { discard_fragment(); }
        float alpha = glyph ? 1.0 : loom3dModelAlpha(in.color.a, textured, in.uv, surf, albedo, ms);
        float3 base = in.color.rgb;
        if (glyph) { if (textured) { base *= albedo.sample(ms, in.uv).rgb; } }
        else { base = loom3dModelBase(base, textured, in.uv, surf, albedo, ms); }
        float ink = 0.0;
        float3 stroke = base;
        GlyphMat g = glyphs[(in.params >> 8) & 127u];
        if (glyph) {
            if (g.countSparseInk.w > 3.5) { return float4(loom3dWater(in.world, base, g, u, atlas, extra, gs, shadowMap, ss), 1.0); }
            if (in.card != 0u) {
                ink = loom3dCardInk(in.local.xy, in.card, g, atlas, extra, gs);
                float grain = 1.0 + (float(in.card >> 24) / 255.0 - 0.5) * g.cellFillGrain.w;
                stroke = base * grain;
                base = loom3dWeathered(base * grain * mix(g.cellFillGrain.z, g.countSparseInk.z, ink), ink, in.normal, u);
            } else {
                float light = g.extra.z > 0.0 ? loom3dLightLevel(in.world, in.normal, u, shadowMap, ss) : 0.0;
                base = loom3dWeathered(loom3dGlyphAlbedo(base, in.local, in.localNormal, g, atlas, extra, gs, ink, stroke, in.world, float((in.params >> 16) & 255u) / 8.0, light, u), ink, in.normal, u);
            }
            if (g.extra.x > 0.0 && ink < g.extra.x) { discard_fragment(); }
        }
        VO v = loom3dFromGlyph(in);
        v.normal = (front || (in.params & 32u) == 0u) ? in.normal : -in.normal;
        float3 lit = loom3dShade(v, base, 1.0, u, shadowMap, ss);
        if (glyph) { lit = loom3dInkFloor(loom3dWetSheen(lit, in.world, v.normal, u), stroke, ink, g, in.world, u); }
        else { lit += loom3dModelGlow(in.world, in.uv, surf, u, glow, gw); }
        return float4(saturate(lit) * alpha, alpha);
    }

    static float4 loom3dShadowCard(ModelV v, Inst i, constant U &u, float4 w) {
        if (v.pad.x == 0u) { return w; }
        float2 off = float2(as_type<short2>(v.pad.x)) / 1024.0 * length(i.m[0].xyz);
        float3 L = normalize(u.lightDir.xyz);
        float3 right = cross(float3(0.0, 1.0, 0.0), L);
        right = length(right) > 1e-3 ? normalize(right) : float3(1.0, 0.0, 0.0);
        float3 up = cross(L, right);
        return float4(w.xyz + right * off.x + up * off.y, w.w);
    }

    static float4 loom3dModelShadowPlace(ModelV v, Inst i, constant U &u, const device float4x4 *bones) {
        if ((i.params & 4u) == 0u || (i.params & 64u) != 0u) { return float4(0.0, 0.0, -2.0, 1.0); }
        float3 lp = v.posU.xyz;
        if (i.boneCount > 0u) {
            float4x4 s = loom3dSkinMatrix(v, i, bones);
            lp = (s * float4(lp, 1.0)).xyz;
        }
        return u.lightViewProj * loom3dShadowCard(v, i, u, i.m * float4(lp, 1.0));
    }

    vertex float4 loom3dModelShadowVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device ModelV *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device float4x4 *bones [[buffer(3)]]) {
        return loom3dModelShadowPlace(verts[vid], inst[iid], u, bones);
    }

    struct SCO { float4 position [[position]]; float2 uv; float alpha; uint params [[flat]]; };

    vertex SCO loom3dModelShadowVertexCutout(uint vid [[vertex_id]], uint iid [[instance_id]], const device ModelV *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device float4x4 *bones [[buffer(3)]]) {
        SCO o;
        o.position = loom3dModelShadowPlace(verts[vid], inst[iid], u, bones);
        o.uv = float2(verts[vid].posU.w, 1.0 - verts[vid].normV.w);
        o.alpha = unpack_unorm4x8_to_float(inst[iid].color).a * unpack_unorm4x8_to_float(~verts[vid].pad.y).a;
        o.params = inst[iid].params;
        return o;
    }

    fragment void loom3dModelShadowFragmentCutout(SCO in [[stage_in]], constant ModelSurf &surf [[buffer(4)]], texture2d<float> albedo [[texture(1)]], sampler ms [[sampler(1)]]) {
        loom3dModelAlpha(in.alpha, (in.params & 16u) != 0u, in.uv, surf, albedo, ms);
    }

    struct SGO { float4 position [[position]]; float3 local; float3 localNormal; uint params [[flat]]; uint card [[flat]]; };

    vertex SGO loom3dShadowVertexGlyph(uint vid [[vertex_id]], uint iid [[instance_id]], const device V *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device V *original [[buffer(3)]]) {
        Inst i = inst[iid];
        SGO o;
        o.params = i.params; o.card = 0u; o.local = float3(0.0); o.localNormal = float3(0.0, 1.0, 0.0);
        if ((i.params & 4u) == 0u) { o.position = float4(0.0, 0.0, -2.0, 1.0); return o; }
        V v = sceneVertex(verts, original, i, vid);
        o.position = u.lightViewProj * (i.m * float4(float3(v.p), 1.0));
        o.local = float3(v.p) * loom3dInstanceScale(i);
        o.localNormal = float3(v.n.xyz) / 127.0;
        return o;
    }

    vertex SGO loom3dModelShadowVertexGlyph(uint vid [[vertex_id]], uint iid [[instance_id]], const device ModelV *verts [[buffer(0)]], const device Inst *inst [[buffer(1)]], constant U &u [[buffer(2)]], const device float4x4 *bones [[buffer(3)]]) {
        Inst i = inst[iid];
        SGO o;
        o.params = i.params; o.card = 0u; o.local = float3(0.0); o.localNormal = float3(0.0, 1.0, 0.0);
        if ((i.params & 4u) == 0u || (i.params & 64u) != 0u) { o.position = float4(0.0, 0.0, -2.0, 1.0); return o; }
        ModelV v = verts[vid];
        float3 lp = v.posU.xyz;
        if (i.boneCount > 0u) {
            float4x4 s = loom3dSkinMatrix(v, i, bones);
            lp = (s * float4(lp, 1.0)).xyz;
        }
        o.position = u.lightViewProj * loom3dShadowCard(v, i, u, i.m * float4(lp, 1.0));
        o.local = v.posU.xyz * loom3dInstanceScale(i);
        o.localNormal = v.normV.xyz;
        if (v.pad.x != 0u) {
            short2 corner = as_type<short2>(v.pad.x);
            o.local = float3(corner.x > 0 ? 1.0 : 0.0, corner.y > 0 ? 0.0 : 1.0, 0.0);
            o.card = loom3dHashCell(int2(as_type<int>(v.posU.x), as_type<int>(v.posU.z) ^ as_type<int>(v.posU.y))) | 1u;
        }
        return o;
    }

    fragment void loom3dShadowFragmentGlyph(SGO in [[stage_in]], constant GlyphMat *glyphs [[buffer(3)]], texture2d_array<float> atlas [[texture(2)]], texture2d_array<float> extra [[texture(3)]], sampler gs [[sampler(2)]]) {
        if ((in.params & 3u) != 3u) { return; }
        GlyphMat g = glyphs[(in.params >> 8) & 127u];
        if (g.extra.x <= 0.0) { return; }
        float ink = in.card != 0u ? loom3dCardInk(in.local.xy, in.card, g, atlas, extra, gs) : loom3dGlyphInkAt(in.local, in.localNormal, g, atlas, extra, gs);
        if (ink < g.extra.x) { discard_fragment(); }
    }

    \(relief)

    template <bool cuts>
    static float4 loom3dModelColor(PO in, bool front, constant U &u, depth2d<float> shadowMap, sampler ss, texture2d<float> albedo, sampler ms, constant ModelSurf &surf, texture2d<float> glow, sampler gw, texture2d<float> relief, texture2d<float> finish);

    fragment float4 loom3dModelFragment(PO in [[stage_in]], bool front [[front_facing]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d<float> albedo [[texture(1)]], sampler ms [[sampler(1)]],
            constant ModelSurf &surf [[buffer(4)]], texture2d<float> glow [[texture(4)]], sampler gw [[sampler(3)]],
            texture2d<float> relief [[texture(5)]], texture2d<float> finish [[texture(6)]]) {
        return loom3dModelColor<false>(in, front, u, shadowMap, ss, albedo, ms, surf, glow, gw, relief, finish);
    }

    fragment float4 loom3dModelFragmentCut(PO in [[stage_in]], bool front [[front_facing]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d<float> albedo [[texture(1)]], sampler ms [[sampler(1)]],
            constant ModelSurf &surf [[buffer(4)]], texture2d<float> glow [[texture(4)]], sampler gw [[sampler(3)]],
            texture2d<float> relief [[texture(5)]], texture2d<float> finish [[texture(6)]]) {
        return loom3dModelColor<true>(in, front, u, shadowMap, ss, albedo, ms, surf, glow, gw, relief, finish);
    }

    fragment GOut loom3dModelFragmentG(PO in [[stage_in]], bool front [[front_facing]], constant U &u [[buffer(0)]], depth2d<float> shadowMap [[texture(0)]], sampler ss [[sampler(0)]], texture2d<float> albedo [[texture(1)]], sampler ms [[sampler(1)]],
            constant ModelSurf &surf [[buffer(4)]], texture2d<float> glow [[texture(4)]], sampler gw [[sampler(3)]],
            texture2d<float> relief [[texture(5)]], texture2d<float> finish [[texture(6)]]) {
        GOut o;
        o.color = loom3dModelColor<false>(in, front, u, shadowMap, ss, albedo, ms, surf, glow, gw, relief, finish);
        o.g = loom3dGBuffer(in.world, in.normal, in.params, u);
        return o;
    }

    template <bool cuts>
    static float4 loom3dModelColor(PO in, bool front, constant U &u, depth2d<float> shadowMap, sampler ss, texture2d<float> albedo, sampler ms, constant ModelSurf &surf, texture2d<float> glow, sampler gw, texture2d<float> relief, texture2d<float> finish) {
        bool textured = (in.params & 16u) != 0u;
        float alpha = cuts ? loom3dModelAlpha(in.color.a, textured, in.uv, surf, albedo, ms) : 1.0;
        float3 base = loom3dModelBase(in.color.rgb, textured, in.uv, surf, albedo, ms);
        float3 normal = in.normal;
        if ((in.params & (1u << 24)) != 0u) {
            normal = loom3dRelief(normal, relief.sample(ms, in.uv).xyz, surf.mode.w, dfdx(in.world), dfdy(in.world), dfdx(in.uv), dfdy(in.uv));
        }
        float ao = 1.0;
        float2 gloss = loom3dGloss(in.params);
        if ((in.params & (1u << 25)) != 0u) {
            float3 t = finish.sample(ms, in.uv).rgb;
            ao = t.r;
            gloss *= t.gb;
        }
        VO v;
        v.position = in.position;
        v.world = in.world;
        v.normal = (front || (in.params & 32u) == 0u) ? normal : -normal;
        v.color = in.color;
        v.lightPos = in.lightPos;
        v.params = in.params;
        float3 lit = loom3dShade(v, base, ao, gloss, u, shadowMap, ss) + loom3dModelGlow(in.world, in.uv, surf, u, glow, gw);
        return float4(saturate(lit) * alpha, alpha);
    }
    """
}

final class TiltShiftPipelines {
    let down: MTLRenderPipelineState
    let up: MTLRenderPipelineState

    private static let cache = SceneResource<ObjectIdentifier, TiltShiftPipelines>()

    static func unavailable(on device: MTLDevice) -> Bool { cache.failed(ObjectIdentifier(device)) }

    static func shared(_ device: MTLDevice, wait: Bool) -> TiltShiftPipelines? {
        cache.get(ObjectIdentifier(device), wait: wait, retry: false) { TiltShiftPipelines(device: device) }
    }

    init?(device: MTLDevice) {
        let library: MTLLibrary
        do {
            library = try device.makeLibrary(source: TiltShiftPipelines.source, options: nil)
        } catch {
            NSLog("Loom3D: the tilt-shift shaders don't compile, so scenes draw without it: %@", "\(error)")
            return nil
        }
        guard let vertex = library.makeFunction(name: "loom3dTiltShiftVertex"),
              let down = library.pipeline("loom3dTiltShiftVertex", "loom3dTiltShiftDown", depth: false),
              let upFragment = library.makeFunction(name: "loom3dTiltShiftUp") else { return nil }
        let upDescriptor = MTLRenderPipelineDescriptor()
        upDescriptor.vertexFunction = vertex
        upDescriptor.fragmentFunction = upFragment
        let blend = upDescriptor.colorAttachments[0]!
        blend.pixelFormat = .bgra8Unorm
        blend.isBlendingEnabled = true
        blend.sourceRGBBlendFactor = .sourceAlpha
        blend.destinationRGBBlendFactor = .oneMinusSourceAlpha
        blend.sourceAlphaBlendFactor = .zero
        blend.destinationAlphaBlendFactor = .one
        guard let up = try? device.makeRenderPipelineState(descriptor: upDescriptor) else { return nil }
        self.down = down
        self.up = up
    }

    static let source = """
    #include <metal_stdlib>
    using namespace metal;

    struct TiltShiftOut { float4 position [[position]]; float2 uv; };

    constant float loom3dTiltLevelSigma[7] = { 0.0, 2.0, 4.47, 9.17, 18.44, 36.93, 73.9 };

    vertex TiltShiftOut loom3dTiltShiftVertex(uint vid [[vertex_id]]) {
        TiltShiftOut o;
        float2 p = float2(vid == 1 ? 3.0 : -1.0, vid == 2 ? 3.0 : -1.0);
        o.position = float4(p, 0.0, 1.0);
        o.uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
        return o;
    }

    float loom3dTiltLevel(float y, float4 shape) {
        float focus = shape.x, band = shape.y;
        float offset = y - focus;
        float distance = offset < 0.0 ? (-offset - band) / max(focus - band, 1e-4) : (offset - band) / max(1.0 - focus - band, 1e-4);
        float sigma = shape.z * smoothstep(0.0, 1.0, distance);
        float level = 0.0;
        for (int k = 0; k < 6; k++) {
            float lo = loom3dTiltLevelSigma[k], hi = loom3dTiltLevelSigma[k + 1];
            if (sigma > lo) { level = float(k) + saturate((sigma * sigma - lo * lo) / (hi * hi - lo * lo)); }
        }
        return min(level, shape.w);
    }

    fragment float4 loom3dTiltShiftDown(TiltShiftOut in [[stage_in]], texture2d<float> source [[texture(0)]], sampler linear [[sampler(0)]]) {
        float2 texel = 1.0 / float2(source.get_width(), source.get_height());
        const float3 weights = float3(6.0, 20.0, 6.0) / 32.0;
        float4 sum = float4(0.0);
        for (int y = 0; y < 3; y++) {
            for (int x = 0; x < 3; x++) {
                float2 offset = float2(float(x - 1), float(y - 1)) * (5.0 / 3.0) * texel;
                sum += source.sample(linear, in.uv + offset) * (weights[x] * weights[y]);
            }
        }
        return sum;
    }

    fragment float4 loom3dTiltShiftUp(TiltShiftOut in [[stage_in]], texture2d<float> coarse [[texture(0)]], sampler linear [[sampler(0)]], constant float4 *params [[buffer(0)]]) {
        float2 texel = 1.0 / float2(coarse.get_width(), coarse.get_height());
        const float3 weights = float3(0.25, 0.5, 0.25);
        float3 sum = float3(0.0);
        for (int y = 0; y < 3; y++) {
            for (int x = 0; x < 3; x++) {
                sum += coarse.sample(linear, in.uv + float2(float(x - 1), float(y - 1)) * texel).rgb * (weights[x] * weights[y]);
            }
        }
        float weight = saturate(loom3dTiltLevel(in.uv.y, params[0]) - params[1].x);
        float noise = fract(52.9829189 * fract(dot(in.position.xy, float2(0.06711056, 0.00583715))));
        return float4(sum + (noise - 0.5) * params[1].y / 255.0, weight);
    }
    """
}

final class TiltShiftPass {
    private(set) var levels: [MTLTexture] = []
    private(set) var pending = false
    private var targetSize = SIMD2<Int>(0, 0)
    private let pass = MTLRenderPassDescriptor()
    static let bytesPerTargetPixel = 4.0 / 3.0

    init() {
        pass.colorAttachments[0].storeAction = .store
    }

    var textureBytes: Int { levels.reduce(0) { $0 + $1.width * $1.height * 4 } }

    func release() {
        levels = []
        targetSize = .zero
        pending = false
    }

    private func prepare(device: MTLDevice, size: SIMD2<Int>, count: Int) -> Bool {
        if size != targetSize {
            levels = []
            targetSize = size
        }
        if levels.count > count { levels.removeLast(levels.count - count) }
        var w = size.x, h = size.y
        for k in 0 ..< count {
            w = (w + 1) / 2
            h = (h + 1) / 2
            guard k >= levels.count else { continue }
            guard let texture = device.sceneTexture(.bgra8Unorm, w, h) else {
                release()
                return false
            }
            levels.append(texture)
        }
        return levels.count == count
    }

    func encode(_ commands: MTLCommandBuffer, target: MTLTexture, frame: TiltShiftFrame, device: MTLDevice, sampler: MTLSamplerState, wait: Bool) -> Int {
        pending = false
        guard target.usage.contains(.shaderRead), target.pixelFormat == .bgra8Unorm, target.sampleCount == 1 else { return 0 }
        let effect = frame.effect
        let sigma = effect.blur * frame.pixelsPerPoint
        let count = TiltShift3D.levelCount(sigma: sigma, width: target.width, height: target.height)
        guard count > 0 else { return 0 }
        guard let pipelines = TiltShiftPipelines.shared(device, wait: wait) else {
            pending = !TiltShiftPipelines.unavailable(on: device)
            return 0
        }
        guard prepare(device: device, size: SIMD2(target.width, target.height), count: count) else { return 0 }
        var calls = 0
        var source = target
        for level in levels {
            pass.colorAttachments[0].texture = level
            pass.colorAttachments[0].loadAction = .dontCare
            guard let enc = commands.makeRenderCommandEncoder(descriptor: pass) else { return calls }
            enc.setRenderPipelineState(pipelines.down)
            enc.setFragmentTexture(source, index: 0)
            enc.setFragmentSamplerState(sampler, index: 0)
            enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            enc.endEncoding()
            calls += 1
            source = level
        }
        let shape = F4(effect.focus, effect.band, sigma, Float(count))
        for k in stride(from: count - 1, through: 0, by: -1) {
            let destination = k == 0 ? target : levels[k - 1]
            pass.colorAttachments[0].texture = destination
            pass.colorAttachments[0].loadAction = .load
            guard let enc = commands.makeRenderCommandEncoder(descriptor: pass) else { return calls }
            enc.setRenderPipelineState(pipelines.up)
            enc.setFragmentTexture(levels[k], index: 0)
            enc.setFragmentSamplerState(sampler, index: 0)
            let params: [F4] = [shape, F4(Float(k), k == 0 ? 1 : 0, 0, 0)]
            enc.setFragmentBytes(params, length: params.count * MemoryLayout<F4>.stride, index: 0)
            for rows in effect.blurredRows(height: destination.height) {
                enc.setScissorRect(MTLScissorRect(x: 0, y: rows.lowerBound, width: destination.width, height: rows.count))
                enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
                calls += 1
            }
            enc.endEncoding()
        }
        return calls
    }
}

private struct ModelBatch {
    let submesh: ModelSubmesh3D
    let texture: ModelTexture3D?
    let glow: ModelTexture3D?
    let normalMap: ModelTexture3D?
    let finishMap: ModelTexture3D?
    let material: ModelMaterial3D
    var morph: MorphedMesh3D?
    var indexStart = 0
    var indexCount = -1
    var doubleSided: Bool { material.isDoubleSided }
    var blends: Bool { material.coverage == .blend }
    var start = 0
    var count = 0

    init(_ asset: Model3DAsset, _ index: Int, player: AnimationPlayer3D?, indexStart: Int = 0, indexCount: Int = -1) {
        submesh = asset.submeshes[index]
        morph = player?.morphed(submesh: index)
        material = asset.material(at: submesh.materialIndex)
        (self.indexStart, self.indexCount) = (indexStart, indexCount)
        (texture, glow) = (asset.texture(at: material.textureIndex), asset.texture(at: Int(material.emission.texture)))
        (normalMap, finishMap) = (material.normalScale == 0 ? nil : asset.texture(at: material.normalIndex), asset.texture(at: material.finishIndex))
    }
}

private struct ModelBlend {
    let batch: Int
    let instance: Int
    let distance: Float
}

private struct ModelAssetDraw {
    let batches: Range<Int>
    var count = 0
}

typealias DrawableRelay3D = FrameRelay3D<CAMetalDrawable>

extension FrameRelay3D where Frame == CAMetalDrawable {
    static var patience: TimeInterval { 0.0015 }

    func take(_ layer: CAMetalLayer, patience: TimeInterval) -> Take {
        let width = Int(layer.drawableSize.width), height = Int(layer.drawableSize.height)
        return take(patience: patience) {
            $0.texture.width == width && $0.texture.height == height && $0.texture.isFramebufferOnly == layer.framebufferOnly
        }
    }

    func prefetch(_ layer: CAMetalLayer) { prefetch { layer.nextDrawable() } }
}

final class SceneRenderer {
    let metal: Metal3D
    let layer = CAMetalLayer()
    static let framesInFlight = 3
    var buffers: [MTLBuffer] = []
    var instanceCapacity = 0
    var boneBuffers: [MTLBuffer] = []
    var boneCapacity = 0
    var frame = 0
    let inFlight = DispatchSemaphore(value: SceneRenderer.framesInFlight)
    var msaaColor: MTLTexture?
    var msaaDepth: MTLTexture?
    var shadowMap: MTLTexture?
    var shadowSize = 0
    let pass = MTLRenderPassDescriptor()
    let shadowPass = MTLRenderPassDescriptor()
    private var nativeGlyphs: (words: [UInt32], buffer: MTLBuffer)?
    private var nativeTextures: [UInt64: MTLTexture] = [:]
    private var nativeMeshes: [UInt64: (vertices: MTLBuffer, indices: MTLBuffer)] = [:]
    private let terrainShadows = TerrainShadows()
    private var cullCamera: M4?
    private var cullMargin: Float = 0
    var stats = Frame3DStats()
    var lastGPUMs: Double = 0
    var asciiSets = AsciiNodeSets()
    let tiltShiftPass = TiltShiftPass()

    func asciiBits(_ n: Node3D) -> UInt32 {
        if n.asciiExposure == 1 && n.asciiFill == 0 && n.asciiEdges && n.asciiDetail == 1 && n.asciiTint.w == 0 { return 0 }
        return asciiSets.bits(F4(n.asciiExposure, n.asciiFill, n.asciiEdges ? 0 : 1, n.asciiDetail), tint: n.asciiTint)
    }
    private var visiblePrimitives: [Node3D] = []
    private var visibleGrass: [Node3D] = []
    private(set) var glyphsPending = false
    var resourcesPending: Bool { glyphsPending || tiltShiftPass.pending || drawablePending }
    var texturesPending = false
    var pixelFormat: MTLPixelFormat { layer.pixelFormat }

    func setLinear(_ linear: Bool) {
        let format: MTLPixelFormat = linear ? .bgra8Unorm_srgb : .bgra8Unorm
        guard layer.pixelFormat != format else { return }
        drawables.reset()
        layer.pixelFormat = format
        layer.colorspace = linear ? CGColorSpace(name: CGColorSpace.sRGB) : nil
        msaaColor = nil
        msaaDepth = nil
    }
    let drawables = DrawableRelay3D()
    var relaysDrawables = false
    private(set) var drawablePending = false
    private var dustCards: [GrassCard] = []
    private let particleHeights = ParticleHeightTexture3D()
    private var glyphBuffer: MTLBuffer?
    private var glyphBufferVersion = -1
    private var extraAtlas: GlyphAtlas3D?
    private var particleRanks = ParticleRanks3D()
    var particleDraws: [(node: Node3D, rank: Float)] { particleRanks.draws }

    func extraGlyphTexture(_ wanted: [UInt32], wait: Bool) -> (texture: MTLTexture?, pending: Bool) {
        guard !wanted.isEmpty else { return (metal.blankGlyphs, false) }
        if extraAtlas?.scalars.count != wanted.count || extraAtlas?.scalars != wanted {
            if let built = metal.extraGlyphAtlas(wanted, wait: wait) {
                extraAtlas = built
            } else {
                return (extraAtlas?.texture ?? metal.blankGlyphs, !metal.extraGlyphsFailed(wanted))
            }
        }
        return (extraAtlas?.texture ?? metal.blankGlyphs, false)
    }

    func glyphTableBuffer(_ scene: Scene3DModel) -> MTLBuffer? {
        if glyphBufferVersion != scene.glyphTableVersion || glyphBuffer == nil {
            let table = scene.glyphTable.isEmpty ? [GlyphGPU()] : Array(scene.glyphTable.prefix(GlyphMaterial3D.maxPerScene))
            glyphBuffer = metal.device.makeBuffer(bytes: table, length: table.count * MemoryLayout<GlyphGPU>.stride, options: .storageModeShared)
            glyphBufferVersion = scene.glyphTableVersion
        }
        return glyphBuffer
    }

    static func surfaceParams(_ n: Node3D, material: UInt8, roughness: UInt8, metalness: UInt8, glyphIndex: Int? = nil) -> UInt32 {
        let glyph = glyphIndex ?? n.glyphIndex
        if material == 3 { return glyph >= 0 ? 3 | UInt32(glyph) << 8 | UInt32(min(255, max(0, Int(n.livePhase * 8)))) << 16 : 1 | 128 << 8 }
        return UInt32(material) | UInt32(roughness) << 8 | UInt32(metalness) << 16
    }
    private var shadowFringe: [Node3D] = []
    private var visibleModels: [(node: Node3D, assetDraw: Int, instance: Int)] = []
    private var modelBatches: [ModelBatch] = []
    private var modelAssetDraws: [ModelAssetDraw] = []
    private var modelAssetDrawIndex: [ObjectIdentifier: Int] = [:]
    static let uniformBytes = 1024
    static let instanceStride = MemoryLayout<Instance3D>.stride
    static let boneStride = MemoryLayout<M4>.stride
    private static let maxModelInstances = 65_536
    private static let maxBoneMatrices = 65_536

    init?() {
        guard let m = Metal3D.shared() else { return nil }
        metal = m
        layer.device = m.device
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        if #available(macOS 10.13.2, *) { layer.maximumDrawableCount = SceneRenderer.framesInFlight }
        layer.allowsNextDrawableTimeout = true
        layer.isOpaque = false
        layer.actions = ["bounds": NSNull(), "position": NSNull(), "contents": NSNull(), "contentsScale": NSNull()]
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].storeAction = .multisampleResolve
        pass.depthAttachment.loadAction = .clear
        pass.depthAttachment.storeAction = .dontCare
        pass.depthAttachment.clearDepth = 1
        shadowPass.depthAttachment.loadAction = .clear
        shadowPass.depthAttachment.storeAction = .store
        shadowPass.depthAttachment.clearDepth = 1
    }

    func resize(_ size: CGSize, scale: CGFloat, textureCap: Int, ascii: Bool = false, tiltShift: Bool = false) -> CGSize {
        guard size.width >= 1, size.width <= 16_384,
              size.height >= 1, size.height <= 16_384 else { return .zero }
        releasedOffscreen = false
        if layer.framebufferOnly == tiltShift { layer.framebufferOnly = !tiltShift }
        if !tiltShift { tiltShiftPass.release() }
        var s = scale.isFinite ? min(max(1, scale), 8) : 1
        let perPixel = Double(4 * SceneRenderer.framesInFlight + (ascii ? 3 : metal.memoryless ? 0 : 8 * Metal3D.sampleCount)) + (tiltShift ? TiltShiftPass.bytesPerTargetPixel : 0)
        let bytes = Double(size.width * size.height) * perPixel
        let budget = Double(max(1 << 20, textureCap - shadowSize * shadowSize * 4))
        if bytes * Double(s * s) > budget { s = CGFloat((budget / bytes).squareRoot()) }
        let drawable = CGSize(width: min(16_384, max(1, floor(size.width * s))),
                              height: min(16_384, max(1, floor(size.height * s))))
        if layer.contentsScale != s { layer.contentsScale = s }
        if layer.drawableSize != drawable {
            layer.drawableSize = drawable
            msaaColor = nil
            msaaDepth = nil
        }
        if ascii {
            msaaColor = nil
            msaaDepth = nil
        } else if msaaColor == nil {
            let w = Int(drawable.width), h = Int(drawable.height)
            let storage = Metal3D.attachmentStorage(memoryless: metal.memoryless)
            msaaColor = metal.device.sceneTexture(pixelFormat, w, h, usage: .renderTarget, storage: storage, samples: Metal3D.sampleCount)
            msaaDepth = metal.device.sceneTexture(.depth32Float, w, h, usage: .renderTarget, storage: storage, samples: Metal3D.sampleCount)
        }
        stats.drawableBytes = Int(Double(drawable.width * drawable.height) * perPixel) + shadowSize * shadowSize * 4
        return drawable
    }

    private(set) var releasedOffscreen = false

    func releaseOffscreenMemory() {
        drawables.reset()
        layer.drawableSize = CGSize(width: 1, height: 1)
        msaaColor = nil
        msaaDepth = nil
        shadowMap = nil
        shadowSize = 0
        tiltShiftPass.release()
        terrainShadows.invalidate()
        nativeMeshes.removeAll()
        nativeTextures.removeAll()
        nativeGlyphs = nil
        pass.colorAttachments[0].texture = nil
        pass.colorAttachments[0].resolveTexture = nil
        pass.depthAttachment.texture = nil
        shadowPass.depthAttachment.texture = nil
        releasedOffscreen = true
    }

    func ensureShadowMap(_ size: Int) {
        guard shadowSize != size || shadowMap == nil else { return }
        terrainShadows.invalidate()
        if size == 0 { shadowMap = nil; shadowSize = 0; return }
        shadowMap = metal.device.sceneTexture(.depth32Float, size, size)
        shadowSize = size
    }

    private func reserve(_ buffers: inout [MTLBuffer], capacity: inout Int, count: Int, stride: Int, offset: Int = 0, limit: Int = .max) -> Bool {
        guard count <= limit else { return false }
        guard count > capacity || buffers.isEmpty else { return true }
        let target = min(limit, max(count, capacity * 2, 256))
        let length = offset + target * stride
        let made = (0..<Self.framesInFlight).compactMap { _ in metal.device.makeBuffer(length: length, options: .storageModeShared) }
        guard made.count == Self.framesInFlight else { return false }
        buffers = made
        capacity = target
        return true
    }

    private(set) var ascii: AsciiRenderer?
    private var asciiFailed = false
    private var nativeStyle: (words: [UInt32], config: Ascii3DConfig)?
    var asciiUnavailable: Bool { asciiFailed || metal.gbufferPipelines == nil }

    private func prepareAscii(_ frame: AsciiFrame?, target: SIMD2<Int>, textureCap: Int, layout: AsciiGrid3D? = nil) -> AsciiRenderer? {
        guard let frame, !asciiFailed, metal.gbufferPipelines != nil else {
            if frame == nil { ascii = nil }
            return nil
        }
        if ascii == nil {
            ascii = AsciiRenderer(metal: metal)
            if ascii == nil { asciiFailed = true }
        }
        guard let a = ascii else { return nil }
        let budget = max(1 << 20, textureCap - target.x * target.y * 4 * SceneRenderer.framesInFlight - shadowSize * shadowSize * 4)
        return a.prepare(drawable: target, scale: frame.scale, config: frame.config, budget: budget, layout: layout) ? a : nil
    }

    func drawSprites(_ enc: MTLRenderCommandEncoder, _ scene: Scene3DModel, front: Bool, target: MTLTexture) -> Int {
        guard !scene.spriteNodes.isEmpty, let depth = metal.ignoreDepth else { return 0 }
        let scale = max(scene.scale, 0.5)
        let pixels = SIMD2(Float(target.width), Float(target.height))
        let time = Float(scene.time.truncatingRemainder(dividingBy: 3600))
        var calls = 0
        for n in scene.spriteNodes where n.shown {
            guard let sprites = n.sprites, sprites.front == front, sprites.count > 0,
                  let pipeline = LoomShaders.spritePipeline(sprites.name, place: sprites.place, library: scene.shaderLibrary, samples: Metal3D.sampleCount),
                  let instances = LoomShaders.spriteInstances(sprites.count) else { continue }
            enc.setDepthStencilState(depth)
            enc.setCullMode(.none)
            LoomShaders.encodeSprites(enc, pipeline, size: pixels / scale, scale: scale, time: time, args: sprites.packedArgs, target: pixels, instances: instances, count: sprites.count)
            calls += 1
        }
        return calls
    }

    func bindMaterial(_ enc: MTLRenderCommandEncoder, _ shader: SceneMaterialShader, scene: Scene3DModel, uniforms: Uniforms3D, target: SIMD2<Int>) {
        var values: [Float] = [uniforms.camPos.x, uniforms.camPos.y, uniforms.camPos.z, 1, -uniforms.lightDir.x, -uniforms.lightDir.y, -uniforms.lightDir.z, uniforms.lightDir.w,
                               Float(target.x), Float(target.y), Float(scene.time.truncatingRemainder(dividingBy: 3600)), scene.scale]
        values += LoomShaders.pack(shader.args, theme: .light)
        enc.setFragmentBytes(&values, length: values.count * MemoryLayout<Float>.size, index: 4)
        let inputs = shader.textures.flatMap { scene.materialTextures[$0] } as? LoomMaterialTextures
        let textures = inputs?.textures ?? []
        let samplers = inputs?.samplers ?? []
        for i in 0..<2 {
            enc.setFragmentTexture((i < textures.count ? textures[i] : nil) ?? LoomShaders.placeholderTexture, index: 5 + i)
            enc.setFragmentSamplerState((i < samplers.count ? samplers[i] : nil) ?? LoomShaders.placeholderSampler, index: 4 + i)
        }
        enc.setFragmentTexture(LoomShaders.placeholderTexture, index: 7)
    }

    private func relayedDrawable(_ snapshot: MTLTexture?) -> (drawable: CAMetalDrawable?, wait: CFTimeInterval)? {
        guard snapshot == nil else { return (nil, 0) }
        let start = CACurrentMediaTime()
        let take = drawables.take(layer, patience: relaysDrawables ? DrawableRelay3D.patience : 0)
        let wait = CACurrentMediaTime() - start
        if case .fetching = take, relaysDrawables {
            drawablePending = true
            stats.skipped += 1
            stats.drawableWaitMs = wait * 1000
            return nil
        }
        drawablePending = false
        if case let .ready(drawable) = take { return (drawable, wait) }
        return (nil, wait)
    }

    func nextTarget(_ snapshot: MTLTexture?) -> (texture: MTLTexture, drawable: CAMetalDrawable?)? {
        guard let relay = relayedDrawable(snapshot) else { return nil }
        if let snapshot { return (snapshot, nil) }
        let start = CACurrentMediaTime()
        let drawable = relay.drawable ?? layer.nextDrawable()
        stats.drawableWaitMs = (relay.wait + CACurrentMediaTime() - start) * 1000
        if drawable != nil, relaysDrawables { drawables.prefetch(layer) }
        guard let drawable else { stats.skipped += 1; return nil }
        return (drawable.texture, drawable)
    }

    func colorPass(_ target: MTLTexture, _ clear: MTLClearColor) -> MTLRenderPassDescriptor {
        pass.colorAttachments[0].texture = msaaColor
        pass.colorAttachments[0].resolveTexture = target
        pass.colorAttachments[0].clearColor = clear
        pass.depthAttachment.texture = msaaDepth
        return pass
    }

    func finish(_ commands: MTLCommandBuffer, target: CAMetalDrawable?, calls: Int, instances: Int, triangles: Int, culled: Int = 0) -> Bool {
        let s = inFlight
        commands.addCompletedHandler { [weak self] cb in
            if #available(macOS 10.15, *), cb.gpuEndTime > cb.gpuStartTime { self?.lastGPUMs = (cb.gpuEndTime - cb.gpuStartTime) * 1000 }
            s.signal()
        }
        if let target { commands.present(target) }
        commands.commit()
        if target == nil {
            commands.waitUntilCompleted()
            guard commands.status == .completed else { return false }
        }
        stats.drawCalls = calls
        stats.instances = instances
        stats.culled = culled
        stats.triangles = triangles
        stats.gpuMs = lastGPUMs
        return true
    }

    private func bindFrame(_ enc: MTLRenderCommandEncoder, buffer: MTLBuffer? = nil, bones: MTLBuffer? = nil, uniforms: [UInt32] = [], shadow: Bool = false, linear: Bool = false) {
        enc.setDepthStencilState(metal.depthLess)
        enc.setFrontFacing(.counterClockwise)
        if let buffer {
            enc.setVertexBuffer(buffer, offset: 0, index: 2)
            enc.setVertexBuffer(bones ?? buffer, offset: 0, index: 3)
            if !shadow { enc.setFragmentBuffer(buffer, offset: 0, index: 0) }
        } else {
            enc.setVertexBytes(uniforms, length: uniforms.count * 4, index: 2)
            if !shadow { enc.setFragmentBytes(uniforms, length: uniforms.count * 4, index: linear ? 1 : 0) }
        }
        if shadow {
            enc.setDepthBias(2, slopeScale: 2.5, clamp: 0.02)
        } else if !linear {
            enc.setFragmentTexture(shadowMap, index: 0)
            enc.setFragmentSamplerState(metal.compareSampler, index: 0)
        }
    }

    private func vignette(_ enc: MTLRenderCommandEncoder, pipeline: MTLRenderPipelineState?) -> Int {
        guard let pipeline, let depth = metal.ignoreDepth else { return 0 }
        enc.setRenderPipelineState(pipeline)
        enc.setDepthStencilState(depth)
        enc.setCullMode(.none)
        enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        return 1
    }

    func drawNative(_ frame: [UInt32], resource: (UInt64, Int, UInt32) -> [UInt32]?, snapshot: MTLTexture? = nil) -> Bool {
        let first = 8 + Self.uniformBytes / 4
        guard !releasedOffscreen, frame.count >= first, frame.count <= 1 << 26, frame[5] & ~127 == 0 else { return false }
        let text = frame[5] & 1 != 0
        let size = SIMD2(Int(frame[2]), Int(frame[3]))
        guard text || (msaaColor?.width == size.x && msaaColor?.height == size.y && msaaDepth != nil && msaaColor?.pixelFormat == pixelFormat),
              (frame[5] & 2 != 0) == (pixelFormat == .bgra8Unorm_srgb) else { return false }
        let count = Int(frame[6]), joints = Int(frame[7]), mapped = frame[5] & 4 != 0
        let bones = first + count * 20, descriptors = bones + joints * 16
        let maps = descriptors + count * 8, alpha = maps + (mapped ? count * 8 : 0)
        let blends = frame[5] & 8 != 0, emission = frame[5] & 16 != 0
        guard frame.count >= alpha, !blends || frame.count > alpha else { return false }
        let glow = alpha + (blends ? 1 + Int(frame[alpha]) : 0)
        let tilt = glow + (emission ? count * 8 : 0), shifted = frame[5] & 32 != 0
        let gloss = tilt + (shifted ? 4 : 0), linear = frame[5] & 2 != 0
        let pipes = linear ? LinearPipelines3D.shared(metal.device) : nil
        let table = gloss + (linear ? 40 * count : 0), letters = frame[5] & 64 != 0
        guard !shifted || !layer.framebufferOnly, !linear || pipes != nil && !shifted && !letters,
              text ? frame.count >= table + 37 && !letters && !linear && !shifted : letters ? frame.count >= table + 2 : frame.count == table else { return false }
        var characters: AsciiFrame?
        if text {
            let header = Int(frame[table + 8]), sets = header & 255, rects = header >> 8 & 255, level = header >> 16
            let start = table + 9 + 4 * (rects + 2 * sets)
            guard sets <= 8, rects <= 32, (2...4).contains(level), start <= frame.count else { return false }
            func vectors(_ offset: Int, _ count: Int) -> [F4] {
                (offset..<(offset + count)).map { i in
                    let j = table + 9 + 4 * i
                    return F4(Float(bitPattern: frame[j]), Float(bitPattern: frame[j + 1]), Float(bitPattern: frame[j + 2]), Float(bitPattern: frame[j + 3]))
                }
            }
            let words = frame[start...]
            if nativeStyle?.words.elementsEqual(words) != true {
                let style = Array(words)
                guard let config = Ascii3DConfig(settings: style) else { return false }
                nativeStyle = (style, config)
            }
            guard let config = nativeStyle?.config,
                  frame[table..<(table + 6)].allSatisfy({ (1...16384).contains($0) }) else { return false }
            func pair(_ i: Int) -> SIMD2<Int> { SIMD2(Int(frame[table + i]), Int(frame[table + i + 1])) }
            let layout = AsciiGrid3D(cellPixels: pair(0), grid: pair(2), sceneSize: pair(4))
            characters = AsciiFrame(config: config, background: frame[4], fogColor: frame[table + 6], time: Float(bitPattern: frame[table + 7]), scale: 1,
                                    fineRects: vectors(0, rects), fineLevel: level, sets: vectors(rects, sets), tints: vectors(rects + sets, sets))
            guard prepareAscii(characters, target: size, textureCap: 0, layout: layout) != nil else { return false }
        }
        let cells = text ? ascii : nil
        let entries = letters ? Int(frame[table]) : 0
        var glyphs: GlyphResources?, extra: MTLTexture?
        glyphsPending = false
        if letters {
            let scalars = table + 2 + entries * 20
            guard (1...128).contains(entries), frame[table + 1] <= LoomGlyphScalars.maxPerScene,
                  frame.count == scalars + Int(frame[table + 1]) else { return false }
            glyphs = metal.glyphResources(wait: snapshot != nil)
            let atlas = extraGlyphTexture(Array(frame[scalars...]), wait: snapshot != nil)
            glyphsPending = glyphs == nil && !metal.glyphsUnavailable || atlas.pending
            guard !glyphsPending, glyphs?.pipelines != nil else { return false }
            extra = atlas.texture
            let values = frame[(table + 2)..<scalars]
            if nativeGlyphs?.words.elementsEqual(values) != true {
                let words = Array(values)
                guard let buffer = metal.device.makeBuffer(bytes: words, length: words.count * 4, options: .storageModeShared) else { return false }
                nativeGlyphs = (words, buffer)
            }
        }
        func id(_ offset: Int) -> UInt64 { UInt64(frame[offset]) | UInt64(frame[offset + 1]) << 32 }
        let generation = id(0)
        var visible: [UInt64: (vertices: MTLBuffer, indices: MTLBuffer)] = [:]
        var textures: [UInt64: MTLTexture] = [:]
        func textureID(_ i: Int, _ slot: Int) -> UInt64 {
            if slot == 3 { return emission ? id(glow + i * 8) : 0 }
            if mapped { return id(maps + i * 8 + slot * 2) }
            let mask: UInt32 = slot == 0 ? 16 : 1 << (23 + slot)
            return frame[first + i * 20 + 17] & mask != 0 ? UInt64(1 + 3 * i + slot) : 0
        }
        var triangles = 0
        for i in 0..<count {
            let d = descriptors + i * 8, mesh = id(d)
            let vertices = Int(frame[d + 3]), indices = Int(frame[d + 4])
            let stride = Int(frame[d + 2]), mode = frame[d + 5] & 3
            let instance = first + i * 20
            guard stride == 20 || !text && stride == 64, mode != 3, stride == 64 || mode == 0,
                  frame[instance + 17] & 3 != 3 || stride == 20 && Int((frame[instance + 17] >> 8) & 127) < entries,
                  Int(frame[instance + 18]) + Int(frame[instance + 19]) <= joints,
                  vertices > 0, indices > 0, indices % 3 == 0 else { return false }
            if let cached = visible[mesh] ?? nativeMeshes[mesh] {
                guard cached.vertices.length == vertices * stride, cached.indices.length == indices * 4 else { return false }
                visible[mesh] = cached
            } else {
                guard let v = resource(generation, i, 0), v.count == vertices * (stride / 4),
                      let j = resource(generation, i, 1), j.count == indices, j.allSatisfy({ $0 < vertices }),
                      let vb = metal.device.makeBuffer(bytes: v, length: v.count * 4, options: .storageModeShared),
                      let ib = metal.device.makeBuffer(bytes: j, length: j.count * 4, options: .storageModeShared) else { return false }
                visible[mesh] = (vb, ib)
            }
            if stride == 64 {
                for slot in 0..<(emission ? 4 : 3) {
                    let key = textureID(i, slot)
                    if key == 0 || textures[key] != nil { continue }
                    if mapped || slot == 3, let texture = nativeTextures[key] {
                        textures[key] = texture
                    } else {
                        guard let data = resource(generation, i, UInt32(slot + 2)), data.count >= 2 else { return false }
                        let w = Int(data[0]), h = Int(data[1])
                        guard (1...16384).contains(w), (1...16384).contains(h), data.count == 2 + w * h,
                              let texture = metal.device.sceneTexture(.rgba8Unorm, w, h, usage: .shaderRead, storage: .shared) else { return false }
                        texture.replace(region: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0, withBytes: Array(data.dropFirst(2)), bytesPerRow: 4 * w)
                        textures[key] = texture
                    }
                }
            }
            triangles += indices / 3
        }
        nativeMeshes = visible
        nativeTextures = mapped || emission ? textures : [:]
        let shadows = !linear && Float(bitPattern: frame[8 + 9 * 4 + 3]) > 0.5
        if shadows {
            let size = Float(bitPattern: frame[8 + 13 * 4 + 3])
            guard size > 0, size <= 4096 else { return false }
            ensureShadowMap(Int(size))
            guard shadowMap != nil else { return false }
        }
        guard let target = nextTarget(snapshot), target.texture.width == size.x, target.texture.height == size.y,
              target.texture.pixelFormat == pixelFormat, target.texture.sampleCount == 1,
              let commands = metal.queue.makeCommandBuffer(), inFlight.wait(timeout: .now()) == .success else { return false }
        let uniforms = Array(frame[8..<(linear ? 8 + MemoryLayout<LinearUniforms3D>.stride / 4 : first)])
        let matrices = Array(frame[bones..<descriptors])
        let jointBuffer = matrices.count > 1024 ? metal.device.makeBuffer(bytes: matrices, length: matrices.count * 4, options: .storageModeShared) : nil
        var calls = 0
        func encode(_ pass: MTLRenderPassDescriptor, shadow: Bool) -> Bool {
            guard let enc = commands.makeRenderCommandEncoder(descriptor: pass) else { return false }
            defer { enc.endEncoding() }
            bindFrame(enc, uniforms: uniforms, shadow: shadow, linear: linear)
            glyphs?.atlas.bind(enc, extra: extra, table: nativeGlyphs?.buffer)
            if let jointBuffer { enc.setVertexBuffer(jointBuffer, offset: 0, index: 3) }
            else if !matrices.isEmpty {
                guard matrices.count <= 1024 else { return false }
                enc.setVertexBytes(matrices, length: matrices.count * 4, index: 3)
            }
            func draw(_ i: Int, count: Int, clear: Bool) -> Bool {
                let d = descriptors + i * 8, flags = frame[d + 5], coverage = flags & 3
                let g = visible[id(d)]!
                let glyph = letters && frame[first + i * 20 + 17] & 3 == 3
                let cull = flags & 12 == 4 && !(shadow && glyph)
                if let pipes {
                    let offset = gloss + i * 40
                    let material = Array(frame[offset..<(offset + 40)])
                    enc.setRenderPipelineState(frame[d + 2] == 20 ? pipes.mesh : pipes.model)
                    enc.setVertexBytes(material, length: MemoryLayout<GlossUniforms3D>.stride, index: 1)
                    enc.setFragmentBytes(material, length: MemoryLayout<GlossUniforms3D>.stride, index: 0)
                    func map(_ slot: Int) -> LinearPipelines3D.Map? {
                        guard let texture = textures[textureID(i, slot)], let sampler = metal.repeatSampler else { return nil }
                        return (texture, sampler)
                    }
                    pipes.bindMaps(enc, metal: metal, base: map(0), glow: map(3), relief: textures[textureID(i, 1)], finish: textures[textureID(i, 2)])
                } else if glyph {
                    guard let pipeline = shadow ? glyphs?.shadowCutout : glyphs?.pipelines?.main else { return false }
                    enc.setRenderPipelineState(pipeline)
                } else if frame[d + 2] == 20 {
                    guard let pipeline = shadow ? metal.shadow : text ? metal.gbufferPipelines?.main : metal.main else { return false }
                    enc.setRenderPipelineState(pipeline)
                } else {
                    let solid = shadow ? metal.modelShadow : metal.modelMain
                    let cut = shadow ? metal.modelShadowCutout : metal.modelCut
                    guard let pipeline = clear ? metal.modelBlend : coverage == 0 ? solid : cut else { return false }
                    enc.setRenderPipelineState(pipeline)
                    if !shadow || coverage != 0 {
                        let threshold: Float = coverage == 1 ? Float(bitPattern: frame[d + 6]) - 0.001 : coverage == 2 && !clear ? 0.999 : -1
                        let e = glow + i * 8
                        let tint = emission ? F4(Float(bitPattern: frame[e + 2]), Float(bitPattern: frame[e + 3]), Float(bitPattern: frame[e + 4]), 0) : F4.zero
                        let light = textures[textureID(i, 3)]
                        let surface: [F4] = [tint, F4(threshold, clear ? 1 : 0, light == nil ? 0 : 1, Float(bitPattern: frame[d + 7]))]
                        enc.setFragmentBytes(surface, length: MemoryLayout<ModelSurface3D>.stride, index: 4)
                        enc.setFragmentTexture(textures[textureID(i, 0)] ?? metal.whiteTexture, index: 1)
                        enc.setFragmentSamplerState(metal.modelSampler(mapped ? frame[maps + i * 8 + 6] : 0), index: 1)
                        if !shadow {
                            enc.setFragmentTexture(light ?? metal.whiteTexture, index: 4)
                            enc.setFragmentTexture(textures[textureID(i, 1)] ?? metal.whiteTexture, index: 5)
                            enc.setFragmentTexture(textures[textureID(i, 2)] ?? metal.whiteTexture, index: 6)
                            enc.setFragmentSamplerState(metal.modelSampler(emission ? frame[e + 5] : 0), index: 3)
                        }
                    }
                }
                enc.setVertexBuffer(g.vertices, offset: 0, index: 0)
                if !linear && joints == 0 { enc.setVertexBuffer(g.vertices, offset: 0, index: 3) }
                if !linear { enc.setVertexBytes(Array(frame[(first + i * 20)..<(first + (i + count) * 20)]), length: count * Self.instanceStride, index: 1) }
                func emit(_ cull: MTLCullMode) {
                    enc.setCullMode(cull)
                    enc.drawIndexedPrimitives(type: .triangle, indexCount: g.indices.length / 4, indexType: .uint32, indexBuffer: g.indices, indexBufferOffset: 0, instanceCount: count)
                    calls += 1
                }
                if clear && !cull { emit(.front) }
                emit(clear || cull ? .back : .none)
                return true
            }
            var i = 0
            while i < count {
                let d = descriptors + i * 8
                var end = i + 1
                if !linear, !letters, frame[d + 2] == 20 {
                    while end < count && (end - i + 1) * Self.instanceStride <= 4096 && id(descriptors + end * 8) == id(d) && frame[descriptors + end * 8 + 5] == frame[d + 5] { end += 1 }
                }
                guard draw(i, count: end - i, clear: false) else { return false }
                i = end
            }
            if !linear && !shadow && blends {
                guard let depth = metal.depthRead else { return false }
                enc.setDepthStencilState(depth)
                for index in frame[(alpha + 1)..<glow] {
                    guard index < count, frame[descriptors + Int(index) * 8 + 5] & 3 == 2, draw(Int(index), count: 1, clear: true) else { return false }
                }
            }
            if !linear, !shadow, Float(bitPattern: frame[8 + 22 * 4 + 1]) > 0 {
                calls += vignette(enc, pipeline: metal.vignette)
            }
            return true
        }
        shadowPass.depthAttachment.texture = shadowMap
        shadowPass.depthAttachment.loadAction = .clear
        let c = ScenePluginPolicy.premultipliedClearRGBA(packedBGRA: frame[4])
        let clear = MTLClearColorMake(c.r, c.g, c.b, c.a)
        let color = cells?.configureScenePass(clear: clear) ?? colorPass(target.texture, linear ? Self.linearClear(clear) : clear)
        guard !shadows || encode(shadowPass, shadow: true), encode(color, shadow: false) else {
            inFlight.signal()
            return false
        }
        if let cells, let frame = characters {
            calls += cells.encode(commands, target: target.texture, config: frame.config, background: frame.background, fogColor: frame.fogColor, time: frame.time,
                                  fineRects: frame.fineRects, fineLevel: frame.fineLevel, nodeSets: frame.sets, nodeTints: frame.tints)
        }
        if shifted, let sampler = metal.linearSampler {
            let effect = TiltShift3D(focus: Float(bitPattern: frame[tilt]), band: Float(bitPattern: frame[tilt + 1]), blur: Float(bitPattern: frame[tilt + 2]))
            let input = TiltShiftFrame(effect: effect, pixelsPerPoint: Float(bitPattern: frame[tilt + 3]))
            calls += tiltShiftPass.encode(commands, target: target.texture, frame: input, device: metal.device, sampler: sampler, wait: snapshot != nil)
        }
        return finish(commands, target: target.drawable, calls: calls, instances: count, triangles: triangles)
    }

    func draw(_ scene: Scene3DModel, uniforms: inout Uniforms3D, planes: [F4], clear: MTLClearColor, shadows: Bool, triangleCap: Int, panels: [PanelDraw] = [], snapshot: MTLTexture? = nil, ascii asciiFrame: AsciiFrame? = nil, textureCap: Int = 0, tiltShift: TiltShiftFrame? = nil) -> Bool {
        if scene.linear { return drawLinear(scene, uniforms: uniforms, planes: planes, clear: clear, triangleCap: triangleCap, snapshot: snapshot) }
        defer { asciiSets.reset() }
        guard let relay = relayedDrawable(snapshot) else { return false }
        let relayed = relay.drawable, relayWait = relay.wait
        let nodes = scene.nodes
        let targetSize = snapshot.map { SIMD2($0.width, $0.height) } ?? SIMD2(Int(layer.drawableSize.width), Int(layer.drawableSize.height))
        let asciiRenderer = prepareAscii(asciiFrame, target: targetSize, textureCap: textureCap)
        let pipes = asciiRenderer == nil ? nil : metal.gbufferPipelines
        if let asciiRenderer, snapshot == nil {
            stats.drawableBytes = targetSize.x * targetSize.y * 4 * SceneRenderer.framesInFlight + shadowSize * shadowSize * 4 + asciiRenderer.textureBytes + tiltShiftPass.textureBytes
        }
        if scene.batchesDirty { scene.rebuildBatches(); terrainShadows.invalidate() }
        visiblePrimitives.removeAll(keepingCapacity: true)
        visibleGrass.removeAll(keepingCapacity: true)
        shadowFringe.removeAll(keepingCapacity: true)
        visibleModels.removeAll(keepingCapacity: true)
        modelBatches.removeAll(keepingCapacity: true)
        modelAssetDraws.removeAll(keepingCapacity: true)
        modelAssetDrawIndex.removeAll(keepingCapacity: true)

        var visible = 0, culled = 0, triangles = 0
        var fringeTriangles = 0
        var totalModelInstances = 0
        var totalBones = 0
        var grassCards = 0
        let grassBudget = GlyphGrass3D.cardBudget(scene.trust)
        let batchCount = scene.batches.count
        for b in 0..<batchCount {
            scene.batches[b].count = 0
            scene.batches[b].mainCount = 0
            scene.batches[b].shadowDirty = false
        }
        let margin: Float = shadows ? 2 : 0
        let reuseCull = !scene.hasCrossAttachments && cullMargin == margin && cullCamera.map { simd_equal($0, uniforms.viewProj) } == true
        cullCamera = scene.hasCrossAttachments ? nil : uniforms.viewProj
        cullMargin = margin
        guard planes.count == 6 else { return false }
        for n in nodes where n.hasBounds && n.visible {
            if n.batch >= 0 {
                var fringe = false
                if n.meshFlags != 0 {
                    if !reuseCull || n.terrainVisibility == .unknown {
                        n.terrainVisibility = TerrainVisibility(planes: planes, lo: n.lo, hi: n.hi, margin: margin)
                    }
                    if n.terrainVisibility == .hidden { culled += 1; continue }
                    fringe = n.terrainVisibility == .shadow
                } else if !M3D.boxVisible(planes, n.lo, n.hi, margin: margin) { culled += 1; continue }
                let t = scene.batches[n.batch].mesh.triangles
                if triangles + t > triangleCap { culled += 1; continue }
                triangles += t
                scene.batches[n.batch].count += 1
                if fringe {
                    shadowFringe.append(n)
                    scene.batches[n.batch].mainCount -= 1
                    fringeTriangles += t
                } else {
                    visiblePrimitives.append(n)
                }
                visible += 1
            } else if n.kind == .model, let asset = n.modelAsset {
                if !M3D.boxVisible(planes, n.lo, n.hi, margin: margin) { culled += 1; continue }
                let part = n.partName.isEmpty ? nil : n.modelPart
                if !n.partName.isEmpty && part == nil { culled += 1; continue }
                let t = part?.triangles ?? asset.totalTriangles
                let pieces = part?.pieces.count ?? asset.submeshes.count
                let jointCount = asset.skeleton?.joints.count ?? 0
                guard t <= triangleCap - triangles,
                      pieces <= Self.maxModelInstances - totalModelInstances,
                      jointCount <= Self.maxBoneMatrices - totalBones else { culled += 1; continue }
                triangles += t
                totalModelInstances += pieces
                totalBones += jointCount
                let morphs = n.animPlayer.flatMap { $0.isMorphed ? $0 : nil }
                let id = morphs.map { ObjectIdentifier($0) } ?? part.map { ObjectIdentifier($0) } ?? ObjectIdentifier(asset)
                let draw: Int
                if let index = modelAssetDrawIndex[id] {
                    draw = index
                } else {
                    draw = modelAssetDraws.count
                    modelAssetDrawIndex[id] = draw
                    let start = modelBatches.count
                    if let part {
                        for piece in part.pieces where piece.submesh < asset.submeshes.count {
                            modelBatches.append(ModelBatch(asset, piece.submesh, player: morphs, indexStart: piece.indexStart, indexCount: piece.indexCount))
                        }
                    } else {
                        for index in asset.submeshes.indices { modelBatches.append(ModelBatch(asset, index, player: morphs)) }
                    }
                    modelAssetDraws.append(ModelAssetDraw(batches: start..<modelBatches.count))
                }
                visibleModels.append((n, draw, modelAssetDraws[draw].count))
                modelAssetDraws[draw].count += 1
            } else if n.kind == .grass, let grass = n.grass {
                guard M3D.boxVisible(planes, n.lo, n.hi, margin: 0), grass.cards.count <= grassBudget - grassCards else { culled += 1; continue }
                grassCards += grass.cards.count
                visibleGrass.append(n)
            }
        }

        let neededInstances = visible + totalModelInstances + panels.count
        let needed = max(neededInstances, scene.authoredNodes.count + panels.count)
        guard reserve(&buffers, capacity: &instanceCapacity, count: needed, stride: Self.instanceStride, offset: Self.uniformBytes),
              totalBones == 0 || reserve(&boneBuffers, capacity: &boneCapacity, count: totalBones, stride: Self.boneStride, limit: Self.maxBoneMatrices) else { return false }
        guard inFlight.wait(timeout: .now()) == .success else { stats.skipped += 1; return false }
        let slot = frame % buffers.count
        let buffer = buffers[slot]
        let boneBuffer = totalBones > 0 ? boneBuffers[slot % boneBuffers.count] : nil
        frame += 1

        var start = 0
        for b in 0..<batchCount {
            scene.batches[b].start = start
            scene.batches[b].mainCount += scene.batches[b].count
            start += scene.batches[b].count
            scene.batches[b].count = 0
        }
        for draw in modelAssetDraws {
            for b in draw.batches {
                modelBatches[b].start = start
                modelBatches[b].count = draw.count
                start += draw.count
            }
        }
        let panelStart = start

        guard panelStart + panels.count <= instanceCapacity,
              buffer.length >= SceneRenderer.uniformBytes,
              instanceCapacity <= (buffer.length - SceneRenderer.uniformBytes) / SceneRenderer.instanceStride,
              totalBones <= (boneBuffer?.length ?? 0) / SceneRenderer.boneStride else {
            inFlight.signal()
            return false
        }
        let cameraViewProj = uniforms.viewProj
        if let asciiRenderer { uniforms.viewProj = asciiRenderer.projection(view: targetSize) * cameraViewProj }
        defer { uniforms.viewProj = cameraViewProj }
        let base = buffer.contents()
        base.storeBytes(of: uniforms, as: Uniforms3D.self)
        let out = (base + SceneRenderer.uniformBytes).bindMemory(to: Instance3D.self, capacity: instanceCapacity)
        let placed = visiblePrimitives.count + shadowFringe.count
        func writeInstance(_ n: Node3D) {
            let k = scene.batches[n.batch].start + scene.batches[n.batch].count
            scene.batches[n.batch].count += 1
            let params = Self.surfaceParams(n, material: n.material, roughness: n.roughness, metalness: n.metalness) | (n.castShadow ? 4 : 0) | (n.receiveShadow ? 8 : 0) | UInt32(n.asciiStyle) << 28 | asciiBits(n)
            let flags = n.meshFlags
            let identity: UInt32 = flags & 64 != 0 && simd_equal(n.instance, M3D.identity) ? 128 : 0
            out[k] = Instance3D(m: n.instance, color: n.color, params: params | flags | identity, boneOffset: n.meshOffset)
        }

        for n in visiblePrimitives { writeInstance(n) }
        for n in shadowFringe { writeInstance(n) }

        let boneOut = boneBuffer?.contents().bindMemory(to: M4.self, capacity: max(1, boneCapacity))
        var boneCursor: UInt32 = 0
        var placedModels = 0
        var modelGlyphs = false
        for entry in visibleModels {
            let n = entry.node
            guard let asset = n.modelAsset else { continue }
            var nodeBoneOffset: UInt32 = 0
            var nodeBoneCount: UInt32 = 0
            if let skel = asset.skeleton, !skel.joints.isEmpty, let boneOut {
                n.ensurePoseEvaluated()
                let jc = skel.joints.count
                nodeBoneOffset = boneCursor
                nodeBoneCount = UInt32(jc)
                if let player = n.animPlayer, player.skinMatrices.count == jc {
                    for j in 0..<jc {
                        boneOut[Int(boneCursor) + j] = player.skinMatrices[j]
                    }
                } else {
                    for j in 0 ..< jc {
                        boneOut[Int(boneCursor) + j] = M3D.identity
                    }
                }
                boneCursor += UInt32(jc)
            }
            for b in modelAssetDraws[entry.assetDraw].batches {
                let batch = modelBatches[b]
                let mat = batch.material
                let k = batch.start + entry.instance
                let matKind: UInt8 = n.hasMaterialOverride ? n.material : mat.materialKind
                let rough: UInt8 = n.hasMaterialOverride ? n.roughness : mat.roughness
                let metalVal: UInt8 = n.hasMaterialOverride ? n.metalness : mat.metalness
                let materialIndex = batch.submesh.materialIndex
                let own = n.materialTints.indices.contains(materialIndex) ? n.materialTints[materialIndex] : .none
                let overridden = own.flags & MaterialTint3D.overrides != 0
                let tint = overridden ? own.packed(material: mat.packedColor, node: n.hasColorOverride ? n.color : nil) : (n.hasColorOverride ? SceneColor3D.multiplied(mat.packedColor, n.color) : mat.packedColor)
                let hasTexFlag: UInt32 = batch.texture != nil && own.flags & MaterialTint3D.dropsTexture == 0 ? 16 : 0
                let mapFlags: UInt32 = (batch.normalMap != nil ? 1 << 24 : 0) | (batch.finishMap != nil && !n.hasMaterialOverride ? 1 << 25 : 0)
                let doubleSidedFlag: UInt32 = mat.isDoubleSided ? 32 : 0
                let hiddenFlag: UInt32 = !n.hiddenSubmeshes.isEmpty && n.hiddenSubmeshes.contains(ObjectIdentifier(batch.submesh)) ? 64 : 0
                let glyphIndex = n.glyphMaterialSlots.indices.contains(batch.submesh.materialIndex) ? n.glyphMaterialSlots[batch.submesh.materialIndex] : n.glyphIndex
                if matKind == 3 && glyphIndex >= 0 { modelGlyphs = true }
                let params = Self.surfaceParams(n, material: matKind, roughness: rough, metalness: metalVal, glyphIndex: glyphIndex) | (n.castShadow ? 4 : 0) | (n.receiveShadow ? 8 : 0) | hasTexFlag | mapFlags | doubleSidedFlag | hiddenFlag | UInt32(n.asciiStyle) << 28 | asciiBits(n)
                let useBones = batch.submesh.isSkinned ? nodeBoneCount : 0
                out[k] = Instance3D(m: n.instance, color: tint, params: params, boneOffset: nodeBoneOffset, boneCount: useBones)
                placedModels += 1
            }
        }

        for (i, p) in panels.enumerated() { out[panelStart + i] = p.instance }
        let card = panels.isEmpty ? nil : metal.gpu(metal.card)
        let bevelCard = panels.contains(where: { $0.bevel > 0 }) ? metal.gpu(metal.bevelCard) : nil
        guard let commands = metal.queue.makeCommandBuffer() else { inFlight.signal(); return false }
        var calls = 0
        var shadowRect: TerrainShadowRect?
        let clearPipeline = scene.terrains.isEmpty ? nil : metal.shadowClear
        if shadows && placed > 0 && shadowMap != nil && !scene.hasTerrainWork && !scene.terrains.isEmpty && visibleModels.isEmpty && panels.isEmpty
            && !visiblePrimitives.contains(where: { $0.deformedMesh != nil }) && clearPipeline != nil && metal.overwriteDepth != nil {
            shadowRect = terrainShadows.update(main: visiblePrimitives, fringe: shadowFringe, light: uniforms.lightViewProj, size: shadowSize, scene: scene)
        } else {
            terrainShadows.invalidate()
        }
        if shadows, shadowRect?.empty != true, let map = shadowMap, placed > 0 || placedModels > 0 || card != nil {
            shadowPass.depthAttachment.texture = map
            shadowPass.depthAttachment.loadAction = shadowRect == nil ? .clear : .load
            if let enc = commands.makeRenderCommandEncoder(descriptor: shadowPass) {
                if let rect = shadowRect, let clearPipeline {
                    enc.setScissorRect(MTLScissorRect(x: rect.lo.x, y: rect.lo.y, width: rect.hi.x - rect.lo.x, height: rect.hi.y - rect.lo.y))
                    enc.setRenderPipelineState(clearPipeline)
                    enc.setDepthStencilState(metal.overwriteDepth)
                    enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
                    calls += 1
                }
                bindFrame(enc, buffer: buffer, shadow: true)
                let cutout = scene.hasCutout ? metal.glyphResources(wait: false) : nil
                if let cutout, let table = glyphTableBuffer(scene) {
                    cutout.atlas.bind(enc, extra: extraGlyphTexture(scene.glyphCodes.scalars, wait: snapshot != nil).texture, table: table)
                }
                if placed > 0 {
                    enc.setRenderPipelineState(metal.shadow)
                    enc.setCullMode(.back)
                    var cutting = false
                    for b in scene.batches where b.count > 0 && (shadowRect == nil || b.shadowDirty) {
                        guard let g = metal.gpu(b.mesh) else { continue }
                        let wantsCutout = b.material == 3 && cutout?.shadowCutout != nil
                        if wantsCutout != cutting {
                            cutting = wantsCutout
                            enc.setRenderPipelineState(cutting ? cutout!.shadowCutout! : metal.shadow)
                            enc.setCullMode(cutting ? .none : .back)
                        }
                        if let original = b.mesh.terrainBase?.buffer { enc.setVertexBuffer(original, offset: 0, index: 3) }
                        enc.setVertexBuffer(g.vertices, offset: 0, index: 0)
                        enc.setVertexBuffer(buffer, offset: SceneRenderer.uniformBytes + b.start * SceneRenderer.instanceStride, index: 1)
                        enc.drawIndexedPrimitives(type: g.primitive, indexCount: g.indexCount, indexType: g.indexType, indexBuffer: g.indices, indexBufferOffset: 0, instanceCount: b.count)
                        calls += 1
                    }
                }
                if placedModels > 0, let mShadow = (modelGlyphs ? cutout?.shadowCutoutModel : nil) ?? metal.modelShadow {
                    enc.setRenderPipelineState(mShadow)
                    enc.setVertexBuffer(boneBuffer ?? buffer, offset: 0, index: 3)
                    var cuts = false
                    for b in modelBatches where b.count > 0 {
                        guard let g = metal.gpu(b.submesh) else { continue }
                        var surface = ModelSurface3D(b.material, asciiRenderer != nil || modelGlyphs ? .plain : .solid)
                        let cut = surface.mode.x > -0.5 ? metal.modelShadowCutout : nil
                        if cuts != (cut != nil) {
                            cuts = cut != nil
                            enc.setRenderPipelineState(cut ?? mShadow)
                        }
                        if cuts {
                            enc.setFragmentBytes(&surface, length: MemoryLayout<ModelSurface3D>.stride, index: 4)
                            enc.setFragmentTexture(b.texture.flatMap { metal.gpu($0) } ?? metal.whiteTexture, index: 1)
                            enc.setFragmentSamplerState(metal.modelSampler(b.material.wrap), index: 1)
                        }
                        enc.setCullMode(b.doubleSided || b.submesh.hasCards ? .none : .back)
                        enc.setVertexBuffer(b.morph.flatMap { metal.gpu($0) } ?? g.vertices, offset: 0, index: 0)
                        enc.setVertexBuffer(buffer, offset: SceneRenderer.uniformBytes + b.start * SceneRenderer.instanceStride, index: 1)
                        enc.drawIndexedPrimitives(type: .triangle, indexCount: b.indexCount >= 0 ? b.indexCount : g.indexCount, indexType: .uint32, indexBuffer: g.indices, indexBufferOffset: b.indexStart * 4, instanceCount: b.count)
                        calls += 1
                    }
                }
                if let g = card {
                    enc.setRenderPipelineState(metal.shadow)
                    enc.setCullMode(.none)
                    enc.setVertexBuffer(g.vertices, offset: 0, index: 0)
                    enc.setVertexBuffer(buffer, offset: SceneRenderer.uniformBytes + panelStart * SceneRenderer.instanceStride, index: 1)
                    enc.drawIndexedPrimitives(type: .triangle, indexCount: g.indexCount, indexType: .uint32, indexBuffer: g.indices, indexBufferOffset: 0, instanceCount: panels.count)
                    calls += 1
                }
                enc.endEncoding()
            } else {
                terrainShadows.invalidate()
            }
        }
        let fetchStart = CACurrentMediaTime()
        let drawable = snapshot == nil ? relayed ?? layer.nextDrawable() : nil
        stats.drawableWaitMs = (relayWait + CACurrentMediaTime() - fetchStart) * 1000
        if drawable != nil, relaysDrawables { drawables.prefetch(layer) }
        guard let target = snapshot ?? drawable?.texture else {
            let s = inFlight
            commands.addCompletedHandler { _ in s.signal() }
            commands.commit()
            stats.skipped += 1
            return false
        }
        let scenePass = asciiRenderer?.configureScenePass(clear: clear) ?? colorPass(target, clear)
        let mainPipeline = pipes?.main ?? metal.main
        let vignette = asciiRenderer == nil && uniforms.clock.y > 0
        scene.dust.cards(at: scene.time, into: &dustCards)
        particleRanks.rank(scene, camera: F3(uniforms.camPos.x, uniforms.camPos.y, uniforms.camPos.z), planes: planes)
        let wantsGlyphs = !scene.glyphTable.isEmpty || !visibleGrass.isEmpty || vignette || !dustCards.isEmpty || !particleDraws.isEmpty
        let glyphResources = wantsGlyphs ? metal.glyphResources(wait: snapshot != nil) : nil
        let extra: (texture: MTLTexture?, pending: Bool) = glyphResources != nil ? extraGlyphTexture(scene.glyphCodes.scalars, wait: snapshot != nil) : (nil, false)
        glyphsPending = wantsGlyphs && (glyphResources == nil || extra.pending) && !metal.glyphsUnavailable
        let glyphSet = pipes == nil ? glyphResources?.pipelines : nil
        let atlas = glyphResources?.atlas
        if let enc = commands.makeRenderCommandEncoder(descriptor: scenePass) {
            if asciiRenderer == nil { calls += drawSprites(enc, scene, front: false, target: target) }
            atlas?.bind(enc, extra: extra.texture, table: glyphSet == nil ? nil : glyphTableBuffer(scene))
            if placed > 0 {
                enc.setRenderPipelineState(mainPipeline)
                bindFrame(enc, buffer: buffer)
                enc.setCullMode(.back)
                let terrainPipeline = scene.terrains.isEmpty ? nil : pipes.map { $0.terrain } ?? metal.terrainMain
                var current: MTLRenderPipelineState = mainPipeline
                for b in scene.batches where b.mainCount > 0 {
                    let needsTerrain = b.mesh.sharedTerrainIndices && b.mesh.terrainBase == nil && terrainPipeline != nil
                    let glyphs = atlas != nil && b.material == 3 ? glyphSet : nil
                    var wanted: MTLRenderPipelineState = needsTerrain ? (glyphs?.terrain ?? terrainPipeline!) : (glyphs?.main ?? mainPipeline)
                    if !needsTerrain, pipes == nil, let shader = b.shader, let custom = metal.materialPipeline(shader.name, library: scene.shaderLibrary) {
                        wanted = custom
                        bindMaterial(enc, shader, scene: scene, uniforms: uniforms, target: targetSize)
                    }
                    if wanted !== current {
                        current = wanted
                        enc.setRenderPipelineState(wanted)
                    }
                    let drawingTerrain = needsTerrain
                    guard let g = metal.gpu(b.mesh) else { continue }
                    if let original = b.mesh.terrainBase?.buffer { enc.setVertexBuffer(original, offset: 0, index: 3) }
                    if drawingTerrain {
                        enc.setFragmentBuffer(g.vertices, offset: 0, index: 1)
                        enc.setFragmentBuffer(buffer, offset: SceneRenderer.uniformBytes + b.start * SceneRenderer.instanceStride, index: 2)
                    }
                    enc.setVertexBuffer(g.vertices, offset: 0, index: 0)
                    enc.setVertexBuffer(buffer, offset: SceneRenderer.uniformBytes + b.start * SceneRenderer.instanceStride, index: 1)
                    enc.drawIndexedPrimitives(type: g.primitive, indexCount: g.indexCount, indexType: g.indexType, indexBuffer: g.indices, indexBufferOffset: 0, instanceCount: b.mainCount)
                    calls += 1
                }
            }
            if placedModels > 0, let mMain = (modelGlyphs && atlas != nil ? glyphSet?.model : nil) ?? pipes.map({ $0.model }) ?? metal.modelMain, metal.repeatSampler != nil {
                enc.setRenderPipelineState(mMain)
                bindFrame(enc, buffer: buffer, bones: boneBuffer)
                let fallbackTex = metal.whiteTexture, cut = mMain === metal.modelMain ? metal.modelCut : nil
                var cuts = false
                func draw(_ b: ModelBatch, _ part: ModelSurface3D.Part, _ culls: [MTLCullMode], from start: Int, count: Int) {
                    guard let g = metal.gpu(b.submesh) else { return }
                    var surface = ModelSurface3D(b.material, part)
                    if part != .clear, let cut, cuts != (surface.mode.x > -0.5) {
                        cuts.toggle()
                        enc.setRenderPipelineState(cuts ? cut : mMain)
                    }
                    enc.setFragmentBytes(&surface, length: MemoryLayout<ModelSurface3D>.stride, index: 4)
                    enc.setVertexBuffer(b.morph.flatMap { metal.gpu($0) } ?? g.vertices, offset: 0, index: 0)
                    enc.setVertexBuffer(buffer, offset: SceneRenderer.uniformBytes + start * SceneRenderer.instanceStride, index: 1)
                    enc.setFragmentTexture(b.texture.flatMap { metal.gpu($0) } ?? fallbackTex, index: 1)
                    enc.setFragmentTexture(b.glow.flatMap { metal.gpu($0) } ?? fallbackTex, index: 4)
                    enc.setFragmentTexture(b.normalMap.flatMap { metal.gpu($0) } ?? fallbackTex, index: 5)
                    enc.setFragmentTexture(b.finishMap.flatMap { metal.gpu($0) } ?? fallbackTex, index: 6)
                    enc.setFragmentSamplerState(metal.modelSampler(b.material.wrap), index: 1)
                    enc.setFragmentSamplerState(metal.modelSampler(b.material.emission.wrap), index: 3)
                    for cull in culls {
                        enc.setCullMode(cull)
                        enc.drawIndexedPrimitives(type: .triangle, indexCount: b.indexCount >= 0 ? b.indexCount : g.indexCount, indexType: .uint32, indexBuffer: g.indices, indexBufferOffset: b.indexStart * 4, instanceCount: count)
                        calls += 1
                    }
                }
                let blend = pipes != nil ? nil : (modelGlyphs && atlas != nil ? glyphSet?.modelBlend : nil) ?? metal.modelBlend
                var blended: [ModelBlend] = []
                for (i, b) in modelBatches.enumerated() where b.count > 0 {
                    draw(b, blend == nil ? .plain : .solid, [b.doubleSided || b.submesh.hasCards ? .none : .back], from: b.start, count: b.count)
                    guard b.blends, blend != nil else { continue }
                    let middle = F4((b.submesh.lo + b.submesh.hi) / 2, 1)
                    for k in b.start..<b.start + b.count {
                        let offset = out[k].m * middle - F4(uniforms.camPos.x, uniforms.camPos.y, uniforms.camPos.z, 1)
                        blended.append(ModelBlend(batch: i, instance: k, distance: offset.x * offset.x + offset.y * offset.y + offset.z * offset.z))
                    }
                }
                if let blend, let depth = metal.depthRead, !blended.isEmpty {
                    enc.setRenderPipelineState(blend)
                    enc.setDepthStencilState(depth)
                    for item in blended.sorted(by: { ($0.distance, $1.batch, $1.instance) > ($1.distance, $0.batch, $0.instance) }) {
                        let b = modelBatches[item.batch]
                        draw(b, .clear, b.doubleSided || b.submesh.hasCards ? [.front, .back] : [.back], from: item.instance, count: 1)
                    }
                    enc.setDepthStencilState(metal.depthLess)
                }
            }
            func startCards(_ pipeline: MTLRenderPipelineState) {
                enc.setRenderPipelineState(pipeline)
                bindFrame(enc, buffer: buffer)
                enc.setCullMode(.none)
            }
            if !dustCards.isEmpty, atlas != nil, let dustPipeline = pipes != nil ? glyphResources?.grassGBuffer : glyphSet?.grass {
                startCards(dustPipeline)
                var instance = Instance3D(m: M3D.identity, color: 0xFFFF_FFFF, params: 1, boneOffset: Float(0).bitPattern, boneCount: 1)
                var still = GrassLiveGPU()
                enc.setVertexBytes(&instance, length: MemoryLayout<Instance3D>.stride, index: 1)
                enc.setVertexBytes(&still, length: MemoryLayout<GrassLiveGPU>.stride, index: 3)
                let chunk = 4000 / MemoryLayout<GrassCard>.stride
                var start = 0
                while start < dustCards.count {
                    let part = Array(dustCards[start..<min(dustCards.count, start + chunk)])
                    enc.setVertexBytes(part, length: part.count * MemoryLayout<GrassCard>.stride, index: 0)
                    enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: part.count)
                    calls += 1
                    start += chunk
                }
            }
            if !visibleGrass.isEmpty, atlas != nil, let grassPipeline = pipes != nil ? glyphResources?.grassGBuffer : glyphSet?.grass {
                startCards(grassPipeline)
                for n in visibleGrass {
                    guard let grass = n.grass, let cards = grass.gpu(metal.device) else { continue }
                    var instance = Instance3D(m: n.instance, color: n.color, params: 1 | (n.receiveShadow ? 8 : 0) | UInt32(n.asciiStyle) << 28 | asciiBits(n), boneOffset: grass.sway.bitPattern, boneCount: UInt32(grass.weight))
                    var live = GrassLiveGPU(rates: grass.live.enabled ? F4(grass.live.rate, grass.live.motion, grass.live.wind, Float(grass.glyphCount)) : .zero, codes: grass.liveCodes)
                    enc.setVertexBuffer(cards, offset: 0, index: 0)
                    enc.setVertexBytes(&instance, length: MemoryLayout<Instance3D>.stride, index: 1)
                    enc.setVertexBytes(&live, length: MemoryLayout<GrassLiveGPU>.stride, index: 3)
                    enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: grass.cards.count)
                    calls += 1
                }
            }
            if !particleDraws.isEmpty, atlas != nil, let particlePipeline = pipes != nil ? glyphResources?.particlesGBuffer : glyphResources?.particles {
                startCards(particlePipeline)
                let target = scene.particleCentre
                let heights = particleRanks.collisionReach.flatMap { particleHeights.update(scene: scene, center: SIMD2(target.x, target.z), extent: $0, device: metal.device) }
                particleRanks.forEachSystem(in: scene, heights: heights == nil ? nil : particleHeights.field) { spec, system in
                    var gpu = system
                    let count = Int(system.counts.y)
                    enc.setVertexBytes(&gpu, length: MemoryLayout<ParticlesGPU>.stride, index: 1)
                    if let tex = heights ?? metal.blankHeights { enc.setVertexTexture(tex, index: 0) }
                    enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: count + (spec.hasSplashes ? count * spec.splashCount : 0))
                    calls += 1
                }
            }
            if let g = card, let pipeline = pipes.map({ $0.panel }) ?? metal.panel {
                startCards(pipeline)
                enc.setFrontFacing(.counterClockwise)
                enc.setFragmentSamplerState(metal.linearSampler, index: 1)
                enc.setVertexBuffer(g.vertices, offset: 0, index: 0)
                for (i, p) in panels.enumerated() {
                    let mesh = p.bevel > 0 ? (bevelCard ?? g) : g
                    var shape = F4(mesh === g ? 0 : p.bevel, p.shade, 0, 0)
                    enc.setVertexBuffer(mesh.vertices, offset: 0, index: 0)
                    enc.setVertexBytes(&shape, length: MemoryLayout<F4>.stride, index: 3)
                    enc.setVertexBuffer(buffer, offset: SceneRenderer.uniformBytes + (panelStart + i) * SceneRenderer.instanceStride, index: 1)
                    enc.setFragmentTexture(p.texture, index: 1)
                    enc.drawIndexedPrimitives(type: .triangle, indexCount: mesh.indexCount, indexType: .uint32, indexBuffer: mesh.indices, indexBufferOffset: 0, instanceCount: 1)
                    calls += 1
                }
            }
            if asciiRenderer == nil, !scene.emitterNodes.isEmpty, let pipelines = LinearPipelines3D.shared(metal.device) {
                texturesPending = false
                calls += drawEmitters(scene, frame: LinearUniforms3D(uniforms, lights: SceneLights3D([])), pipelines: pipelines, encoder: enc, linear: false)
            }
            if vignette {
                enc.setFragmentBuffer(buffer, offset: 0, index: 0)
                calls += self.vignette(enc, pipeline: glyphResources?.vignette)
            }
            if asciiRenderer == nil { calls += drawSprites(enc, scene, front: true, target: target) }
            enc.endEncoding()
        }
        if let asciiRenderer, let frame = asciiFrame {
            calls += asciiRenderer.encode(commands, target: target, config: frame.config, background: frame.background, fogColor: frame.fogColor, time: frame.time, fineRects: frame.fineRects, fineLevel: frame.fineLevel, nodeSets: asciiSets.sets, nodeTints: asciiSets.tints)
        }
        if let tiltShift, let sampler = metal.linearSampler {
            calls += tiltShiftPass.encode(commands, target: target, frame: tiltShift, device: metal.device, sampler: sampler, wait: snapshot != nil)
        }
        return finish(commands, target: drawable, calls: calls, instances: placed + placedModels, triangles: triangles - fringeTriangles + grassCards * 2, culled: culled)
    }

    func gpuBytes() -> [(String, Int)] {
        [("instances", buffers.reduce(0) { $0 + $1.allocatedSize }),
         ("pageTextures", nativeTextures.values.reduce(0) { $0 + $1.allocatedSize }),
         ("pageMeshes", nativeMeshes.values.reduce(0) { $0 + $1.vertices.allocatedSize + $1.indices.allocatedSize }),
         ("bones", boneBuffers.reduce(0) { $0 + $1.allocatedSize }),
         ("shadowMap", shadowMap?.allocatedSize ?? 0),
         ("msaa", (msaaColor?.allocatedSize ?? 0) + (msaaDepth?.allocatedSize ?? 0)),
         ("glyphTable", glyphBuffer?.allocatedSize ?? 0),
         ("glyphAtlas", metal.builtGlyphAtlasBytes),
         ("glyphAtlasExtra", extraAtlas?.texture.allocatedSize ?? 0),
         ("particleHeights", particleHeights.texture?.allocatedSize ?? 0),
         ("tiltShift", tiltShiftPass.levels.reduce(0) { $0 + $1.allocatedSize })]
    }

    func waitIdle() {
        for _ in 0..<SceneRenderer.framesInFlight { inFlight.wait() }
        for _ in 0..<SceneRenderer.framesInFlight { inFlight.signal() }
    }
}

final class AsciiGlyphAtlas {
    let texture: MTLTexture
    let glyphs: AsciiGlyphSet
    let slot: SIMD2<Int>
    let bytes: Int

    init?(device: MTLDevice, slot: SIMD2<Int>, config: Ascii3DConfig) {
        guard let (set, pixels) = Self.draw(slot: slot, config: config) else { return nil }
        let width = pixels.count / slot.y, height = slot.y
        guard let texture = device.sceneTexture(.r8Unorm, width, height, usage: .shaderRead, storage: .managed) else { return nil }
        texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0, withBytes: pixels, bytesPerRow: width)
        self.texture = texture
        self.glyphs = set
        self.slot = slot
        self.bytes = width * height
    }
}

final class GlyphAtlas3D {
    func bind(_ enc: MTLRenderCommandEncoder, extra: MTLTexture?, table: MTLBuffer?) {
        enc.setFragmentTexture(texture, index: 2)
        enc.setFragmentTexture(extra ?? texture, index: 3)
        enc.setFragmentSamplerState(sampler, index: 2)
        if let table { enc.setFragmentBuffer(table, offset: 0, index: 3) }
    }

    let texture: MTLTexture
    let sampler: MTLSamplerState
    let scalars: [UInt32]

    convenience init?(device: MTLDevice) {
        self.init(device: device, scalars: Self.ascii)
    }

    init?(device: MTLDevice, scalars: [UInt32]) {
        guard !scalars.isEmpty, scalars.count <= Self.count + LoomGlyphScalars.maxPerScene else { return nil }
        self.scalars = scalars
        let glyphCount = scalars.count
        let w = Self.slot.x, h = Self.slot.y
        let levels = Int(log2(Double(max(w, h)))) + 1
        let d = MTLTextureDescriptor()
        d.textureType = .type2DArray
        d.pixelFormat = .r8Unorm
        d.width = w
        d.height = h
        d.arrayLength = glyphCount * Self.weights
        d.mipmapLevelCount = levels
        d.usage = .shaderRead
        d.storageMode = .managed
        guard let texture = device.makeTexture(descriptor: d) else { return nil }
        guard let sampler = device.sceneSampler(mip: .linear, anisotropy: 4) else { return nil }
        guard let slices = Self.draw(scalars) else { return nil }
        let length = loom_glyph_level_bytes()
        var pixels = [UInt8](repeating: 0, count: length)
        for (slice, drawn) in slices.enumerated() {
            guard loom_glyph_levels(drawn, drawn.count, &pixels, length) == LOOM_BRIDGE_DONE else { return nil }
            var offset = 0
            for level in 0..<levels {
                let lw = max(1, w >> level), lh = max(1, h >> level)
                let bytes = level == 0 ? drawn : Array(pixels[offset..<(offset + lw * lh)])
                texture.replace(region: MTLRegionMake2D(0, 0, lw, lh), mipmapLevel: level, slice: slice, withBytes: bytes, bytesPerRow: lw, bytesPerImage: lw * lh)
                offset += lw * lh
            }
        }
        self.texture = texture
        self.sampler = sampler
    }
}

extension GlyphGrass3D {
    func gpu(_ device: MTLDevice) -> MTLBuffer? {
        if let upload { return upload as? MTLBuffer }
        guard !cards.isEmpty else { return nil }
        let made = device.makeBuffer(bytes: cards, length: cards.count * MemoryLayout<GrassCard>.stride, options: .storageModeShared)
        upload = made
        return made
    }
}

final class AsciiPipelines {
    let dog: MTLRenderPipelineState
    let edge: MTLRenderPipelineState
    let cell: MTLRenderPipelineState
    let fine: MTLRenderPipelineState
    let compose: MTLRenderPipelineState
    let sampler: MTLSamplerState

    static func compile(_ device: MTLDevice) -> Result<MTLLibrary, Error> {
        Result { try device.makeLibrary(source: AsciiPipelines.source, options: nil) }
    }

    init?(device: MTLDevice) {
        let compiled = AsciiPipelines.compile(device)
        if case let .failure(error) = compiled { NSLog("Loom3D: the ASCII shaders don't compile, so ASCII scenes draw normally: %@", "\(error)") }
        guard case let .success(library) = compiled else { return nil }
        func make(_ fragment: String, _ colors: MTLPixelFormat...) -> MTLRenderPipelineState? { library.pipeline("loomAsciiVertex", fragment, colors, depth: false) }
        guard let dog = make("loomAsciiDog", .r8Unorm), let edge = make("loomAsciiEdge", .r8Unorm),
              let cell = make("loomAsciiCell", .rgba8Unorm, .rgba8Unorm), let fine = make("loomAsciiFine", .rgba8Unorm, .rgba8Unorm),
              let compose = make("loomAsciiCompose", .bgra8Unorm), let sampler = device.sceneSampler() else { return nil }
        self.dog = dog
        self.edge = edge
        self.cell = cell
        self.fine = fine
        self.compose = compose
        self.sampler = sampler
    }

    static let samplesX = AsciiCells3D.samplesX
    static let samplesY = AsciiCells3D.samplesY
}

final class AsciiRenderer {
    let device: MTLDevice
    let pipelines: AsciiPipelines
    private(set) var sceneColor: MTLTexture?
    private(set) var sceneG: MTLTexture?
    private(set) var sceneDepth: MTLTexture?
    private var dogTexture: MTLTexture?
    private var edgeTexture: MTLTexture?
    private var cellA: MTLTexture?
    private var cellB: MTLTexture?
    private var fineA: MTLTexture?
    private var fineB: MTLTexture?
    private var fineAtlas: AsciiGlyphAtlas?
    private var fineAtlasKey: (slot: SIMD2<Int>, config: Ascii3DConfig)?
    private(set) var fineCells = 0
    static let maxFineCells = AsciiGrid3D.maxFineCells
    private var atlas: AsciiGlyphAtlas?
    private var atlasKey: (slot: SIMD2<Int>, config: Ascii3DConfig)?
    let scenePass = MTLRenderPassDescriptor()
    private let single = MTLRenderPassDescriptor()
    private let pair = MTLRenderPassDescriptor()
    private(set) var grid = SIMD2<Int>(0, 0)
    private(set) var cellPixels = SIMD2<Int>(0, 0)
    private(set) var sceneSize = SIMD2<Int>(0, 0)
    private(set) var textureBytes = 0
    var glyphs: AsciiGlyphSet? { atlas?.glyphs }

    static var pipelineCache: [ObjectIdentifier: AsciiPipelines] = [:]

    init?(metal: Metal3D) {
        let id = ObjectIdentifier(metal.device)
        if let cached = AsciiRenderer.pipelineCache[id] {
            pipelines = cached
        } else {
            guard let made = AsciiPipelines(device: metal.device) else { return nil }
            AsciiRenderer.pipelineCache[id] = made
            pipelines = made
        }
        device = metal.device
        scenePass.colorAttachments[0].loadAction = .clear
        scenePass.colorAttachments[0].storeAction = .store
        scenePass.colorAttachments[1].loadAction = .clear
        scenePass.colorAttachments[1].storeAction = .store
        scenePass.colorAttachments[1].clearColor = MTLClearColor(red: 1, green: 0, blue: 0, alpha: 0.5)
        scenePass.depthAttachment.loadAction = .clear
        scenePass.depthAttachment.storeAction = .store
        scenePass.depthAttachment.clearDepth = 1
        for color in [single.colorAttachments[0]!, pair.colorAttachments[0]!, pair.colorAttachments[1]!] {
            color.storeAction = .store
            color.clearColor = MTLClearColorMake(0, 0, 0, 0)
        }
    }

    static let sceneBytesPerPixel = 14

    func prepare(drawable: SIMD2<Int>, scale: Float, config: Ascii3DConfig, budget: Int, layout: AsciiGrid3D? = nil) -> Bool {
        guard drawable.x > 0, drawable.y > 0 else { return false }
        let layout = layout ?? AsciiGrid3D(drawable: drawable, scale: scale, config: config, budget: budget, bytesPerPixel: Self.sceneBytesPerPixel)
        guard layout.grid.x > 0 else { return false }
        let cellPx = layout.cellPixels, cellBytes = layout.cellBytes
        let cols = layout.grid.x, rows = layout.grid.y
        let sw = layout.sceneSize.x, sh = layout.sceneSize.y, perPixel = Self.sceneBytesPerPixel
        if grid != SIMD2(cols, rows) {
            grid = SIMD2(cols, rows)
            cellA = device.sceneTexture(.rgba8Unorm, cols, rows)
            cellB = device.sceneTexture(.rgba8Unorm, cols, rows)
            fineA = nil
            fineB = nil
        }
        if sceneSize != SIMD2(sw, sh) || sceneColor == nil {
            sceneSize = SIMD2(sw, sh)
            sceneColor = device.sceneTexture(.bgra8Unorm, sw, sh)
            sceneG = device.sceneTexture(.rgba8Unorm, sw, sh)
            sceneDepth = device.sceneTexture(.depth32Float, sw, sh)
            dogTexture = device.sceneTexture(.r8Unorm, sw, sh)
            edgeTexture = device.sceneTexture(.r8Unorm, sw, sh)
        }
        cellPixels = cellPx
        if atlas == nil || atlasKey?.slot != cellPx || atlasKey?.config.glyphKey != config.glyphKey {
            atlas = AsciiGlyphAtlas(device: device, slot: cellPx, config: config)
            atlasKey = (cellPx, config)
        }
        textureBytes = sw * sh * perPixel + cellBytes + (atlas?.bytes ?? 0) + (fineA != nil ? cellBytes * 4 + (fineAtlas?.bytes ?? 0) : 0)
        return sceneColor != nil && sceneG != nil && sceneDepth != nil && dogTexture != nil && edgeTexture != nil && cellA != nil && cellB != nil && atlas != nil
    }

    var gridPixels: SIMD2<Int> { grid &* cellPixels }

    func projection(view: SIMD2<Int>) -> M4 {
        AsciiGrid3D.projection(gridPixels: gridPixels, view: view)
    }

    func configureScenePass(clear: MTLClearColor) -> MTLRenderPassDescriptor {
        scenePass.colorAttachments[0].texture = sceneColor
        scenePass.colorAttachments[0].clearColor = MTLClearColor(red: clear.red, green: clear.green, blue: clear.blue, alpha: 1)
        scenePass.colorAttachments[1].texture = sceneG
        scenePass.depthAttachment.texture = sceneDepth
        return scenePass
    }

    static let maxFineRects = AsciiGrid3D.maxFineRects

    func fineCellRects(_ rects: [SIMD4<Float>], target: SIMD2<Int>) -> [SIMD4<Float>] {
        AsciiGrid3D.fineCellRects(cellPixels: cellPixels, grid: grid, rects, target: target)
    }

    private var bridge = AsciiBridge3D()

    func uniforms(_ config: Ascii3DConfig, background: UInt32, fogColor: UInt32, time: Float, target: SIMD2<Int>, fine: [SIMD4<Float>] = [], fineLevel: Int = 1, nodeSets: [F4] = [], nodeTints: [F4] = []) -> [F4] {
        guard let set = atlas?.glyphs else { return [] }
        let frame = AsciiInput3D(width: sceneSize.x, height: sceneSize.y, cols: grid.x, rows: grid.y, pixels: [], depth: [], info: [],
                                 config: config, cellWidth: cellPixels.x, cellHeight: cellPixels.y, time: time, background: background,
                                 fogColor: fogColor, sets: nodeSets, tints: nodeTints, fineLevel: fineLevel, fineRects: fine)
        return bridge.uniforms(frame, glyphs: set, target: target)
    }

    static let uniformCount = 15 + AsciiRenderer.maxFineRects + AsciiNodeSets.capacity * 2 + Ascii3DConfig.maxPalette

    func encode(_ commands: MTLCommandBuffer, target: MTLTexture, config: Ascii3DConfig, background: UInt32, fogColor: UInt32, time: Float, fineRects: [SIMD4<Float>] = [], fineLevel: Int = 2, nodeSets: [F4] = [], nodeTints: [F4] = []) -> Int {
        guard let sceneColor, let sceneG, let sceneDepth, let dogTexture, let edgeTexture, let cellA, let cellB, let atlas else { return 0 }
        let level = max(2, min(4, fineLevel))
        var fine = fineCellRects(fineRects, target: SIMD2(target.width, target.height))
        if !fine.isEmpty {
            if fineA == nil || fineB == nil || fineA?.width != grid.x * level || fineA?.height != grid.y * level {
                fineA = device.sceneTexture(.rgba8Unorm, grid.x * level, grid.y * level)
                fineB = device.sceneTexture(.rgba8Unorm, grid.x * level, grid.y * level)
            }
            let slot = SIMD2(max(2, cellPixels.x / level), max(2, cellPixels.y / level))
            if fineAtlas == nil || fineAtlasKey?.slot != slot || fineAtlasKey?.config.glyphKey != config.glyphKey {
                fineAtlas = AsciiGlyphAtlas(device: device, slot: slot, config: config)
                fineAtlasKey = (slot, config)
            }
            if fineA == nil || fineB == nil || fineAtlas == nil { fine = [] }
        }
        fineCells = fine.reduce(0) { $0 + Int(($1.z - $1.x) * ($1.w - $1.y)) }
        let u = uniforms(config, background: background, fogColor: fogColor, time: time, target: SIMD2(target.width, target.height), fine: fine, fineLevel: level, nodeSets: nodeSets, nodeTints: nodeTints)
        guard u.count == AsciiRenderer.uniformCount else { return 0 }
        let length = u.count * MemoryLayout<F4>.stride
        var calls = 0
        func draw(_ pipeline: MTLRenderPipelineState?, to a: MTLTexture?, and b: MTLTexture? = nil, inputs: [MTLTexture?], scissor: MTLScissorRect? = nil, samples: Bool = false) {
            let pass = b == nil ? single : pair
            let load: MTLLoadAction = pipeline == nil || scissor != nil ? .clear : .dontCare
            pass.colorAttachments[0].texture = a
            pass.colorAttachments[0].loadAction = load
            if let b {
                pass.colorAttachments[1].texture = b
                pass.colorAttachments[1].loadAction = load
            }
            guard let enc = commands.makeRenderCommandEncoder(descriptor: pass) else { return }
            defer { enc.endEncoding() }
            guard let pipeline else { return }
            if let scissor { enc.setScissorRect(scissor) }
            enc.setRenderPipelineState(pipeline)
            if samples {
                enc.setFragmentBytes(u, length: length, index: 0)
                enc.setFragmentSamplerState(pipelines.sampler, index: 0)
            }
            for (index, texture) in inputs.enumerated() { enc.setFragmentTexture(texture, index: index) }
            enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            calls += 1
        }
        let findsEdges = config.edges || config.outline > 0
        if findsEdges { draw(pipelines.dog, to: dogTexture, inputs: [sceneColor]) }
        draw(findsEdges ? pipelines.edge : nil, to: edgeTexture, inputs: [dogTexture, sceneDepth, sceneG])
        draw(pipelines.cell, to: cellA, and: cellB, inputs: [sceneColor, sceneG, edgeTexture], samples: true)
        if !fine.isEmpty, let fineA, let fineB {
            let lo = fine.reduce(SIMD2<Float>(repeating: .greatestFiniteMagnitude)) { simd_min($0, SIMD2($1.x, $1.y)) }
            let hi = fine.reduce(SIMD2<Float>(repeating: 0)) { simd_max($0, SIMD2($1.z, $1.w)) }
            let x = Int(lo.x) * level, y = Int(lo.y) * level
            let w = min(Int(hi.x) * level, fineA.width) - x, h = min(Int(hi.y) * level, fineA.height) - y
            let rect = w > 0 && h > 0 ? MTLScissorRect(x: x, y: y, width: w, height: h) : nil
            draw(rect == nil ? nil : pipelines.fine, to: fineA, and: fineB, inputs: [sceneColor, sceneG, edgeTexture, cellB], scissor: rect, samples: true)
        }
        draw(pipelines.compose, to: target, inputs: [cellA, cellB, atlas.texture, sceneColor, fineA ?? cellA, fineB ?? cellB, fineAtlas?.texture ?? atlas.texture, sceneG], samples: true)
        return calls
    }
}
