import Foundation
import LoomCore
import LoomUI
import LoomSIMD

struct LinearUniforms3D {
    var viewProj = M4(diagonal: F4(1, 1, 1, 1))
    var camera = F4.zero
    var right = F4.zero
    var up = F4.zero
    var ambient = F4.zero
    var sunDirection = F4.zero
    var sun = F4.zero
    var pointPlace: (F4, F4, F4, F4) = (.zero, .zero, .zero, .zero)
    var pointColor: (F4, F4, F4, F4) = (.zero, .zero, .zero, .zero)

    init(_ scene: Uniforms3D, lights: SceneLights3D) {
        viewProj = scene.viewProj
        camera = scene.camPos
        right = scene.camRight
        up = scene.camUp
        ambient = F4(lights.ambient, Float(lights.points.count))
        sunDirection = F4(-lights.direction, 0)
        sun = F4(lights.sun, 0)
        func place(_ i: Int) -> F4 { i < lights.points.count ? lights.points[i].place : .zero }
        func color(_ i: Int) -> F4 { i < lights.points.count ? F4(lights.points[i].color, 0) : .zero }
        pointPlace = (place(0), place(1), place(2), place(3))
        pointColor = (color(0), color(1), color(2), color(3))
    }
}

struct GlossUniforms3D {
    var world: M4
    var color: F4
    var textureTransform: F4
    var emissiveTransform: F4
    var surface: F4
    var coat: F4
    var maps: F4

    init(_ n: Node3D, _ gloss: Gloss3D, color: F4, time: Double, textured: Bool, glowing: Bool, reliefScale: Float?, finished: Bool) {
        world = n.instance
        self.color = color
        textureTransform = gloss.texture.isEmpty ? GlossMap3D.ownPicture : gloss.texture.transform(at: time)
        emissiveTransform = gloss.emissive.transform(at: time)
        surface = F4(gloss.metalness, gloss.roughness, gloss.emission, gloss.fill)
        coat = F4(gloss.clearcoat, gloss.coatRoughness, gloss.lit ? 1 : 0, finished ? 1 : 0)
        maps = F4(textured ? 1 : 0, glowing ? 1 : 0, reliefScale == nil ? 0 : 1, reliefScale ?? 0)
    }
}

final class LinearPipelines3D {
    let model: MTLRenderPipelineState
    let mesh: MTLRenderPipelineState
    let readDepth: MTLDepthStencilState
    let picture: MTLSamplerState
    private let library: MTLLibrary
    private var emitters = [MTLRenderPipelineState?](repeating: nil, count: 4)
    private let views = NSMapTable<AnyObject, AnyObject>.weakToStrongObjects()
    private static var shared: LinearPipelines3D?
    private static var failed = false

    static func shared(_ device: MTLDevice) -> LinearPipelines3D? {
        if let shared, shared.library.device === device { return shared }
        if failed { return nil }
        shared = LinearPipelines3D(device)
        failed = shared == nil
        return shared
    }

    private init?(_ device: MTLDevice) {
        guard let library = try? device.makeLibrary(source: Self.source, options: nil) else { return nil }
        func surface(_ vertex: String) -> MTLRenderPipelineState? {
            library.pipeline(vertex, "loom3dGlossFragment", [.bgra8Unorm_srgb], samples: Metal3D.sampleCount)
        }
        let depth = MTLDepthStencilDescriptor()
        depth.depthCompareFunction = .lessEqual
        depth.isDepthWriteEnabled = false
        let sampling = MTLSamplerDescriptor()
        sampling.minFilter = .linear
        sampling.magFilter = .linear
        sampling.mipFilter = .nearest
        guard let model = surface("loom3dGlossModelVertex"), let mesh = surface("loom3dGlossMeshVertex"),
              let readDepth = device.makeDepthStencilState(descriptor: depth), let picture = device.makeSamplerState(descriptor: sampling) else { return nil }
        self.library = library
        self.model = model
        self.mesh = mesh
        self.readDepth = readDepth
        self.picture = picture
    }

    func emitter(_ additive: Bool, linear: Bool) -> MTLRenderPipelineState? {
        let key = (additive ? 1 : 0) + (linear ? 2 : 0)
        if let made = emitters[key] { return made }
        let d = MTLRenderPipelineDescriptor()
        d.vertexFunction = library.makeFunction(name: "loom3dEmitterVertex")
        d.fragmentFunction = library.makeFunction(name: linear ? "loom3dEmitterFragment" : "loom3dEmitterFragmentEncoded")
        let color = d.colorAttachments[0]
        color?.pixelFormat = linear ? .bgra8Unorm_srgb : .bgra8Unorm
        color?.blendOver(adds: additive)
        d.depthAttachmentPixelFormat = .depth32Float
        d.rasterSampleCount = Metal3D.sampleCount
        emitters[key] = try? library.device.makeRenderPipelineState(descriptor: d)
        return emitters[key]
    }

    func decoded(_ texture: MTLTexture) -> MTLTexture {
        if let view = views.object(forKey: texture) as? MTLTexture { return view }
        let format: MTLPixelFormat
        switch texture.pixelFormat {
        case .bgra8Unorm: format = .bgra8Unorm_srgb
        case .rgba8Unorm: format = .rgba8Unorm_srgb
        default: return texture
        }
        guard let view = texture.makeTextureView(pixelFormat: format) else { return texture }
        views.setObject(view, forKey: texture)
        return view
    }

    static let source = """
    #include <metal_stdlib>
    using namespace metal;

    struct MeshV { packed_float3 p; char4 n; uchar4 c; };
    struct ModelV { float4 posU; float4 normV; float4 weights; ushort4 joints; uint2 pad; };
    struct Scene {
        float4x4 viewProj; float4 camera; float4 right; float4 up; float4 ambient; float4 sunDirection; float4 sun;
        float4 pointPlace[4]; float4 pointColor[4];
    };
    struct Gloss { float4x4 world; float4 color; float4 textureTransform; float4 emissiveTransform; float4 surface; float4 coat; float4 maps; };
    struct GlossOut { float4 position [[position]]; float3 world; float3 normal; float2 uv; float3 tint; };

    static GlossOut glossOut(float3 p, float3 n, float2 uv, float3 tint, constant Gloss &g, constant Scene &s) {
        float3 c0 = g.world[0].xyz, c1 = g.world[1].xyz, c2 = g.world[2].xyz;
        float3 s2 = max(float3(dot(c0, c0), dot(c1, c1), dot(c2, c2)), float3(1e-12));
        GlossOut o;
        float4 w = g.world * float4(p, 1.0);
        o.position = s.viewProj * w;
        o.world = w.xyz;
        o.normal = float3x3(c0, c1, c2) * (n / s2);
        o.uv = uv;
        o.tint = tint;
        return o;
    }

    static float decode(float c) { return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4); }
    static float3 straight(float4 t) {
        float3 c = t.rgb / max(t.a, 1e-4);
        return float3(decode(c.r), decode(c.g), decode(c.b)) * t.a;
    }
    static float encode(float c) { return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1.0 / 2.4) - 0.055; }

    vertex GlossOut loom3dGlossModelVertex(uint vid [[vertex_id]], const device ModelV *vertices [[buffer(0)]], constant Gloss &g [[buffer(1)]], constant Scene &s [[buffer(2)]]) {
        ModelV v = vertices[vid];
        return glossOut(v.posU.xyz, v.normV.xyz, float2(v.posU.w, v.normV.w), float3(1.0), g, s);
    }

    vertex GlossOut loom3dGlossMeshVertex(uint vid [[vertex_id]], const device MeshV *vertices [[buffer(0)]], constant Gloss &g [[buffer(1)]], constant Scene &s [[buffer(2)]]) {
        MeshV v = vertices[vid];
        float3 c = float3(v.c.rgb) / 255.0;
        return glossOut(float3(v.p), float3(v.n.xyz) / 127.0, float2(v.p[0] + 0.5, 0.5 - v.p[2]), float3(decode(c.r), decode(c.g), decode(c.b)), g, s);
    }

    \(Metal3D.relief)

    struct Lobes { float3 diffuse; float3 specular; };

    static void light(thread Lobes &lobes, float3 L, float3 power, float3 N, float3 V, float3 f0, float alpha, float2 coat) {
        float nl = dot(N, L);
        if (nl <= 0.0) { return; }
        float3 H = normalize(L + V);
        float nv = max(dot(N, V), 1e-4), nh = saturate(dot(N, H)), lh = saturate(dot(L, H));
        float a2 = alpha * alpha;
        float d = nh * nh * (a2 - 1.0) + 1.0;
        float D = a2 / (d * d);
        float visibility = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2));
        float fresnel = pow(1.0 - lh, 5.0);
        float3 base = D * visibility * (f0 + (1.0 - f0) * fresnel);
        if (coat.x > 0.0) {
            float layer = (0.04 + 0.96 * fresnel) * coat.x;
            float c2 = coat.y * coat.y;
            float cd = nh * nh * (c2 - 1.0) + 1.0;
            base = base * (1.0 - layer) * (1.0 - layer) + layer * (c2 / (cd * cd)) * 0.25 / max(lh * lh, 1e-4);
        }
        lobes.diffuse += power * nl;
        lobes.specular += power * nl * base;
    }

    fragment float4 loom3dGlossFragment(GlossOut in [[stage_in]], bool front [[front_facing]], constant Gloss &g [[buffer(0)]], constant Scene &s [[buffer(1)]],
                                        texture2d<float> base [[texture(0)]], sampler baseSampler [[sampler(0)]],
                                        texture2d<float> glow [[texture(1)]], sampler glowSampler [[sampler(1)]],
                                        texture2d<float> relief [[texture(2)]], texture2d<float> finish [[texture(3)]], sampler ownSampler [[sampler(2)]]) {
        float3 albedo = g.color.rgb * in.tint;
        if (g.maps.x > 0.5) { albedo *= base.sample(baseSampler, in.uv * g.textureTransform.xy + g.textureTransform.zw).rgb; }
        float3 emission = float3(0.0);
        if (g.maps.y > 0.5) { emission = straight(glow.sample(glowSampler, in.uv * g.emissiveTransform.xy + g.emissiveTransform.zw)) * g.surface.z; }
        if (g.coat.z < 0.5) { return float4(albedo + emission, 1.0); }
        float metal = g.surface.x, rough = g.surface.y, open = 1.0;
        float2 own = float2(in.uv.x, 1.0 - in.uv.y);
        if (g.coat.w > 0.5) {
            float3 t = finish.sample(ownSampler, own).rgb;
            open = t.r;
            rough *= t.g;
            metal *= t.b;
        }
        rough = max(rough, 0.089);
        float2 coat = float2(g.coat.x, max(g.coat.y, 0.089) * max(g.coat.y, 0.089));
        float3 bent = in.normal;
        if (g.maps.z > 0.5) { bent = loom3dRelief(bent, relief.sample(ownSampler, own).xyz, g.maps.w, dfdx(in.world), dfdy(in.world), dfdx(own), dfdy(own)); }
        float3 N = normalize(bent) * (front ? 1.0 : -1.0);
        float3 V = normalize(s.camera.xyz - in.world);
        float3 f0 = mix(float3(0.04), albedo, metal);
        Lobes lobes = {float3(0.0), float3(0.0)};
        light(lobes, s.sunDirection.xyz, s.sun.rgb, N, V, f0, rough * rough, coat);
        for (int i = 0; i < int(s.ambient.w); i++) {
            float3 to = s.pointPlace[i].xyz - in.world;
            float square = max(dot(to, to), 1e-4), range = s.pointPlace[i].w;
            float window = saturate(1.0 - square * square / (range * range * range * range));
            light(lobes, to / sqrt(square), s.pointColor[i].rgb * (window * window / square), N, V, f0, rough * rough, coat);
        }
        float3 matte = albedo * (1.0 - metal);
        float3 color = matte * lobes.diffuse + lobes.specular + albedo * s.ambient.rgb * open + emission;
        if (g.surface.w > 0.0) {
            float r2 = rough * rough;
            color += g.surface.w * open * matte * (1.0 - 0.2772 * r2 + 0.3631 * r2 * matte) * (1.0 - (1.0 - 1.1 * r2) * pow(1.0 - saturate(dot(N, V)), 5.0));
        }
        return float4(color, 1.0);
    }

    struct Particle { float4 place; float4 motion; float4 color; float4 extra; };
    struct EmitterOut { float4 position [[position]]; float2 uv; float2 nextUV; float blend [[flat]]; float4 color; };

    static float2 cell(float index, float2 corner, float2 sheet) {
        float row = floor(index / sheet.x);
        return (corner + float2(index - row * sheet.x, row)) / sheet;
    }

    vertex EmitterOut loom3dEmitterVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device Particle *particles [[buffer(0)]], constant float4 &facing [[buffer(1)]], constant Scene &s [[buffer(2)]]) {
        Particle p = particles[iid];
        float2 corner = float2((vid & 1u) != 0u ? 1.0 : -1.0, (vid & 2u) != 0u ? 1.0 : -1.0);
        float3 across = s.right.xyz, along = s.up.xyz, tail = float3(0.0);
        float2 q = corner;
        if (dot(p.motion.xyz, p.motion.xyz) > 1e-12) {
            float3 back = cross(s.right.xyz, s.up.xyz);
            float3 axis = facing.w > 0.5 ? facing.xyz : p.motion.xyz;
            float3 side = cross(back, axis);
            float length2 = dot(side, side);
            across = length2 > 1e-6 * dot(axis, axis) ? side / sqrt(length2) : -s.right.xyz;
            along = cross(across, back);
            tail = corner.y > 0.0 ? (facing.w > 0.5 ? facing.xyz * length(p.motion.xyz) : p.motion.xyz) : float3(0.0);
        } else {
            if (facing.w > 0.5) {
                float3 n = facing.xyz, reference = abs(n.z) < 0.999 ? float3(0.0, 0.0, -1.0) : float3(-1.0, 0.0, 0.0);
                along = normalize(reference - n * dot(reference, n));
                across = cross(along, n);
            }
            float c = cos(p.motion.w), k = sin(p.motion.w);
            q = float2(corner.x * c - corner.y * k, corner.x * k + corner.y * c);
        }
        float3 world = p.place.xyz + (across * q.x + along * q.y) * p.place.w + tail;
        EmitterOut o;
        o.position = p.place.w > 0.0 ? s.viewProj * float4(world, 1.0) : float4(0.0, 0.0, -2.0, 1.0);
        float2 place = float2(corner.x * 0.5 + 0.5, 0.5 - corner.y * 0.5), sheet = p.extra.yz;
        float index = floor(p.extra.x), next = index + 1.0;
        o.uv = cell(index, place, sheet);
        o.nextUV = cell(next < sheet.x * sheet.y ? next : 0.0, place, sheet);
        o.blend = p.extra.x - index;
        o.color = p.color;
        return o;
    }

    static float4 emitted(EmitterOut in, texture2d<float> image, sampler samples) {
        float4 t = image.sample(samples, in.uv);
        if (in.blend > 0.0) { t = mix(t, image.sample(samples, in.nextUV), in.blend); }
        if (t.a <= 0.0 || in.color.a <= 0.0) { discard_fragment(); }
        float3 c = t.rgb / max(t.a, 1e-4);
        float a = t.a * in.color.a;
        return float4(float3(decode(c.r), decode(c.g), decode(c.b)) * in.color.rgb, a);
    }

    fragment float4 loom3dEmitterFragment(EmitterOut in [[stage_in]], texture2d<float> image [[texture(0)]], sampler samples [[sampler(0)]]) {
        float4 c = emitted(in, image, samples);
        return float4(c.rgb * c.a, c.a);
    }

    fragment float4 loom3dEmitterFragmentEncoded(EmitterOut in [[stage_in]], texture2d<float> image [[texture(0)]], sampler samples [[sampler(0)]]) {
        float4 c = emitted(in, image, samples);
        c.rgb = max(c.rgb, 0.0);
        return float4(float3(encode(c.r), encode(c.g), encode(c.b)) * c.a, c.a);
    }
    """
}

extension SceneRenderer {
    func drawLinear(_ scene: Scene3DModel, uniforms: Uniforms3D, planes: [F4], clear: MTLClearColor, triangleCap: Int, snapshot: MTLTexture?) -> Bool {
        guard let pipelines = LinearPipelines3D.shared(metal.device), let target = nextTarget(snapshot) else { return false }
        guard inFlight.wait(timeout: .now()) == .success else { stats.skipped += 1; return false }
        guard let commands = metal.queue.makeCommandBuffer() else { inFlight.signal(); return false }
        texturesPending = false
        pass.colorAttachments[0].texture = msaaColor
        pass.colorAttachments[0].resolveTexture = target.texture
        pass.colorAttachments[0].clearColor = MTLClearColor(red: Self.decoded(clear.red), green: Self.decoded(clear.green), blue: Self.decoded(clear.blue), alpha: clear.alpha)
        pass.depthAttachment.texture = msaaDepth
        var calls = 0, triangles = 0, culled = 0
        if let enc = commands.makeRenderCommandEncoder(descriptor: pass) {
            var frame = LinearUniforms3D(uniforms, lights: SceneLights3D(scene.authoredNodes))
            enc.setDepthStencilState(metal.depthLess)
            enc.setFrontFacing(.counterClockwise)
            enc.setVertexBytes(&frame, length: MemoryLayout<LinearUniforms3D>.stride, index: 2)
            enc.setFragmentBytes(&frame, length: MemoryLayout<LinearUniforms3D>.stride, index: 1)
            for n in scene.nodes where n.hasBounds && n.visible && n.shown && (n.kind == .mesh || n.kind == .voxels || n.kind == .model) {
                guard M3D.boxVisible(planes, n.lo, n.hi, margin: 0) else { culled += 1; continue }
                drawSurface(n, scene: scene, pipelines: pipelines, encoder: enc, triangleCap: triangleCap, triangles: &triangles, calls: &calls)
            }
            calls += drawEmitters(scene, frame: frame, pipelines: pipelines, encoder: enc, linear: true)
            enc.endEncoding()
        }
        finish(commands, drawable: target.drawable, wait: snapshot != nil)
        stats.drawCalls = calls
        stats.instances = calls
        stats.culled = culled
        stats.triangles = triangles
        stats.gpuMs = lastGPUMs
        return snapshot == nil || commands.status == .completed
    }

    static let inlineEmitterInstances = 64
    static let inlineEmitterDraws = 64

    private static func decoded(_ c: Double) -> Double { Double(SceneLight3D.linear(Float(c))) }

    private func drawSurface(_ n: Node3D, scene: Scene3DModel, pipelines: LinearPipelines3D, encoder enc: MTLRenderCommandEncoder, triangleCap: Int, triangles: inout Int, calls: inout Int) {
        let maps = n.materialInputs as? LoomMaterialTextures
        func draw(_ vertices: MTLBuffer, _ indices: MTLBuffer, count: Int, start: Int, type: MTLIndexType, color: UInt32, gloss: Gloss3D, own: MTLTexture? = nil, relief: MTLTexture? = nil, reliefScale: Float = 1, finish: MTLTexture? = nil) {
            let base = gloss.texture.isEmpty ? own.flatMap { t in metal.repeatSampler.map { (texture: t, sampler: $0) } } : maps?.binding(0)
            let glow = gloss.emissive.isEmpty ? nil : maps?.binding(gloss.texture.isEmpty ? 0 : 1)
            guard gloss.texture.isEmpty || base != nil, gloss.emissive.isEmpty || glow != nil else { texturesPending = true; return }
            guard triangles + count / 3 <= triangleCap else { return }
            var surface = GlossUniforms3D(n, gloss, color: SceneLight3D.linear(color), time: scene.time, textured: base != nil, glowing: glow != nil,
                                           reliefScale: relief == nil ? nil : reliefScale, finished: finish != nil)
            enc.setVertexBuffer(vertices, offset: 0, index: 0)
            enc.setVertexBytes(&surface, length: MemoryLayout<GlossUniforms3D>.stride, index: 1)
            enc.setFragmentBytes(&surface, length: MemoryLayout<GlossUniforms3D>.stride, index: 0)
            for (i, map) in [base, glow].enumerated() {
                enc.setFragmentTexture(map.map { i == 0 ? pipelines.decoded($0.texture) : $0.texture } ?? metal.whiteTexture, index: i)
                enc.setFragmentSamplerState(map?.sampler ?? metal.linearSampler, index: i)
            }
            enc.setFragmentTexture(relief ?? metal.whiteTexture, index: 2)
            enc.setFragmentTexture(finish ?? metal.whiteTexture, index: 3)
            enc.setFragmentSamplerState(metal.repeatSampler ?? metal.linearSampler, index: 2)
            enc.drawIndexedPrimitives(type: .triangle, indexCount: count, indexType: type, indexBuffer: indices, indexBufferOffset: start * 4, instanceCount: 1)
            triangles += count / 3
            calls += 1
        }
        if let mesh = n.deformedMesh ?? n.mesh {
            guard mesh.geometry == .ordinary, let g = metal.gpu(mesh) else { return }
            enc.setRenderPipelineState(pipelines.mesh)
            enc.setCullMode(.back)
            draw(g.vertices, g.indices, count: g.indexCount, start: 0, type: g.indexType, color: n.color, gloss: n.gloss ?? .plain(n))
            return
        }
        guard let asset = n.modelAsset, n.partName.isEmpty || n.modelPart != nil else { return }
        enc.setRenderPipelineState(pipelines.model)
        let pieces = n.modelPart?.pieces ?? asset.submeshes.indices.map { Model3DPart.Piece(submesh: $0, indexStart: 0, indexCount: -1) }
        for piece in pieces where piece.submesh < asset.submeshes.count {
            let sub = asset.submeshes[piece.submesh]
            guard !n.hiddenSubmeshes.contains(ObjectIdentifier(sub)), let g = metal.gpu(sub) else { continue }
            let material = asset.material(at: sub.materialIndex)
            let own = asset.texture(at: material.textureIndex).flatMap(metal.gpu)
            let relief = material.normalScale == 0 ? nil : asset.texture(at: material.normalIndex).flatMap(metal.gpu)
            let finish = n.gloss != nil || n.hasMaterialOverride ? nil : asset.texture(at: material.finishIndex).flatMap(metal.gpu)
            enc.setCullMode(material.isDoubleSided ? .none : .back)
            let shape = n.animPlayer?.morphed(submesh: piece.submesh).flatMap { metal.gpu($0) }
            draw(shape ?? g.vertices, g.indices, count: piece.indexCount < 0 ? g.indexCount : piece.indexCount, start: piece.indexStart, type: .uint32, color: SceneColor3D.multiplied(material.packedColor, n.color), gloss: .surface(n, material),
                 own: own, relief: relief, reliefScale: material.normalScale, finish: finish)
        }
    }

    func drawEmitters(_ scene: Scene3DModel, frame: LinearUniforms3D, pipelines: LinearPipelines3D, encoder enc: MTLRenderCommandEncoder, linear: Bool) -> Int {
        guard !scene.emitterNodes.isEmpty else { return 0 }
        var frame = frame, calls = 0
        enc.setDepthStencilState(pipelines.readDepth)
        enc.setCullMode(.none)
        enc.setVertexBytes(&frame, length: MemoryLayout<LinearUniforms3D>.stride, index: 2)
        enc.setFragmentSamplerState(pipelines.picture, index: 0)
        for n in scene.emitterNodes where n.shown {
            guard let emitter = n.emitter, emitter.count > 0, n.emitterTexture != nil else { continue }
            guard let image = (n.materialInputs as? LoomMaterialTextures)?.binding(0) else { texturesPending = true; continue }
            guard let pipeline = pipelines.emitter(emitter.additive, linear: linear) else { continue }
            var facing = emitter.facing.map { F4($0, 1) } ?? .zero
            enc.setRenderPipelineState(pipeline)
            enc.setVertexBytes(&facing, length: MemoryLayout<F4>.stride, index: 1)
            enc.setFragmentTexture(image.texture, index: 0)
            let instances = emitter.instances()
            guard !instances.isEmpty else { continue }
            let stride = MemoryLayout.size(ofValue: instances[0])
            let inline = instances.count <= Self.inlineEmitterInstances * Self.inlineEmitterDraws
            for start in Swift.stride(from: 0, to: instances.count, by: inline ? Self.inlineEmitterInstances : instances.count) {
                let count = inline ? min(Self.inlineEmitterInstances, instances.count - start) : instances.count
                if inline {
                    if count == instances.count {
                        enc.setVertexBytes(instances, length: count * stride, index: 0)
                    } else {
                        enc.setVertexBytes(Array(instances[start..<(start + count)]), length: count * stride, index: 0)
                    }
                } else {
                    guard let buffer = metal.device.makeBuffer(bytes: instances, length: count * stride, options: .storageModeShared) else { break }
                    enc.setVertexBuffer(buffer, offset: 0, index: 0)
                }
                enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: count)
                calls += 1
            }
        }
        return calls
    }
}
