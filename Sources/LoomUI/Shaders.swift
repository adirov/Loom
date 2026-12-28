import Foundation
import LoomCore
import LoomCoreAnimationCA

package extension MTLRenderPipelineColorAttachmentDescriptor {
    func blendOver(adds: Bool = false) {
        isBlendingEnabled = true
        sourceRGBBlendFactor = .one
        sourceAlphaBlendFactor = .one
        destinationRGBBlendFactor = adds ? .one : .oneMinusSourceAlpha
        destinationAlphaBlendFactor = destinationRGBBlendFactor
    }
}

package extension MTLDevice {
    func pipeline(_ vertex: MTLFunction?, _ fragment: MTLFunction?, _ colors: [MTLPixelFormat] = [.bgra8Unorm], blends: Bool = false, depth: Bool = false, samples: Int = 1) -> MTLRenderPipelineState? {
        guard let vertex else { return nil }
        let d = MTLRenderPipelineDescriptor()
        d.vertexFunction = vertex
        d.fragmentFunction = fragment
        for (i, format) in colors.enumerated() { d.colorAttachments[i].pixelFormat = format }
        if blends { d.colorAttachments[0].blendOver() }
        if depth { d.depthAttachmentPixelFormat = .depth32Float }
        d.rasterSampleCount = samples
        return try? makeRenderPipelineState(descriptor: d)
    }
}

package extension MTLLibrary {
    func pipeline(_ vertex: String, _ fragment: String, _ colors: [MTLPixelFormat] = [.bgra8Unorm], blends: Bool = false, depth: Bool = true, samples: Int = 1) -> MTLRenderPipelineState? {
        makeFunction(name: fragment).flatMap { device.pipeline(makeFunction(name: vertex), $0, colors, blends: blends, depth: depth, samples: samples) }
    }

    func shadowPipeline(_ vertex: String) -> MTLRenderPipelineState? { device.pipeline(makeFunction(name: vertex), nil, [], depth: true) }
}

public final class LoomShaders {
    static var live = 0 {
        didSet { LoomFrameCommit.shaderContentsChanged = live > 0 ? contentsChanged : nil }
    }
    private static var refreshScheduled = false
    public static var ignoresVisibility = false
    public static var allowsDocumentPrograms = true
    public internal(set) static var drawCount = 0
    private static var instance: LoomShaders?
    private static var pendingBundles: [Bundle] = []

    static var shared: LoomShaders {
        if let s = instance { return s }
        let s = LoomShaders()
        instance = s
        return s
    }

    let device: MTLDevice?
    let queue: MTLCommandQueue?
    private var libraries: [MTLLibrary] = []
    private var loaded: Set<String> = []
    private var vertex: MTLFunction?
    private var scatterVertex: MTLFunction?
    private var pipelines: [String: MTLRenderPipelineState] = [:]
    private var missing: Set<String> = []
    private var spriteBuffers: [Int: MTLBuffer] = [:]
    private var documentLibraries: [Int: MTLLibrary] = [:] {
        didSet { if documentLibraries.count > LoomShaders.maxDocumentLibraries { evict() } }
    }
    private var libraryOrder: [Int] = []
    static let maxDocumentLibraries = 16
    private var compiling: [Int: [() -> Void]] = [:]
    private(set) var failures: [Int: String] = [:]
    var tripped: Set<String> = []
    private(set) lazy var placeholder: MTLTexture? = {
        guard let device = device else { return nil }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: 1, height: 1, mipmapped: false)
        d.usage = .shaderRead
        guard let texture = device.makeTexture(descriptor: d) else { return nil }
        texture.replace(region: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0, withBytes: [UInt8](repeating: 0, count: 4), bytesPerRow: 4)
        return texture
    }()
    private(set) lazy var defaultSampler: MTLSamplerState? = device?.makeSamplerState(descriptor: MTLSamplerDescriptor())
    private(set) lazy var passBuiltins: LoomShaderChain.Builtins? = {
        guard let blur = builtinPipeline("loom_pass_blur"), let copy = builtinPipeline("loom_pass_copy") else { return nil }
        return LoomShaderChain.Builtins(blur: blur, copy: copy)
    }()
    static let internalFunctions: Set<String> = ["loom_pass_blur", "loom_pass_copy", "pass_blur", "pass_copy",
                                                 "loom_glasswave_content", "loom_glasswave_multiply", "loom_glasswave_mask", "loom_glasswave_displacement",
                                                 "glasswave_content", "glasswave_multiply", "glasswave_mask", "glasswave_displacement",
                                                 "canvas_vert", "glass_frag",
                                                 "tint_frag", "rim_frag", "foreground_frag", "glass_frag_sdf", "tint_frag_sdf", "rim_frag_sdf", "foreground_frag_sdf", "gc_vert", "gc_vibrant_frag", "gc_vibrant_off_frag", "gc_soften_frag", "gc_over_frag", "gc_over_p_frag", "gc_group_frag", "gc_displace_native_frag", "gc_mix_frag", "gc_lift_frag", "gc_most_frag", "gc_clip_frag", "loom_glass_diff_frag", "loom_glass_diff_keep_frag", "loom_glass_under_frag", "loom_glass_diff_frag_merged", "loom_glass_diff_keep_frag_merged", "tint_frag_merged", "tint_frag_sdf_merged", "rim_frag_merged", "rim_frag_sdf_merged", "loom_glass_over_frag",
                                                 "lg_capture", "lg_copy_base", "lg_copy_blur", "lg_downsample", "lg_level_vert", "lg_level_back", "lg_capture_frag", "lg_copy_base_frag", "lg_copy_blur_frag", "lg_downsample_frag",
                                                 "gc_vibrant_frag_tex", "gc_group_frag_tex", "gc_displace_native_frag_tex", "gc_mix_frag_tex", "gc_lift_frag_tex", "gc_most_frag_tex", "sdf_gen_vert", "brim_init", "brim_jump", "sdf_gen_field", "sdf_gen_blur", "sdf_gen_gradients", "sdf_gen_path", "sdf_group_union", "loom_sdf_rounded_frag"]
    let states = LoomShaderSet()

    private init() {
        device = MTLCreateSystemDefaultDevice()
        queue = device?.makeCommandQueue()
        if let bundle = LoomShaders.builtinBundle() { load(bundle) }
        vertex = function("loom_shader_vertex")
        scatterVertex = function("loom_scatter_vertex")
        for b in LoomShaders.pendingBundles { load(b) }
        LoomShaders.pendingBundles = []
    }

    private func function(_ name: String, prefixed: Bool = false) -> MTLFunction? {
        libraries.lazy.compactMap { $0.makeFunction(name: name) ?? (prefixed ? $0.makeFunction(name: "loom_" + name) : nil) }.first
    }

    public static var isAvailable: Bool { shared.device != nil && shared.vertex != nil }
    public static var shadesDocumentsOnGraphicsCard: Bool { isAvailable }
    static var forcesSoftwarePasses = false
    static var softwarePasses: Bool { forcesSoftwarePasses || !isAvailable }

    public static func register(bundle: Bundle) {
        if let s = instance { s.load(bundle) } else { pendingBundles.append(bundle) }
    }

    private func load(_ bundle: Bundle) {
        guard let device = device, !loaded.contains(bundle.bundlePath) else { return }
        loaded.insert(bundle.bundlePath)
        if let library = try? device.makeDefaultLibrary(bundle: bundle) {
            libraries.insert(library, at: 0)
            missing.removeAll()
        }
    }

    static func builtinBundle() -> Bundle? {
        let name = "Loom_LoomUI.bundle"
        var candidates: [URL] = []
        if let r = Bundle.main.resourceURL { candidates.append(r.appendingPathComponent(name)) }
        candidates.append(Bundle.main.bundleURL.appendingPathComponent(name))
        let own = Bundle(for: LoomShaders.self)
        if let r = own.resourceURL { candidates.append(r.appendingPathComponent(name)) }
        candidates.append(own.bundleURL.deletingLastPathComponent().appendingPathComponent(name))
        if let exe = Bundle.main.executableURL { candidates.append(exe.deletingLastPathComponent().appendingPathComponent(name)) }
        candidates += Bundle.allBundles.compactMap { $0.resourceURL?.appendingPathComponent(name) }
        for url in candidates {
            if let b = Bundle(url: url) { return b }
        }
        return nil
    }

    static func source(_ name: String) -> String? {
        builtinBundle()?.url(forResource: name, withExtension: "metal").flatMap { try? String(contentsOf: $0, encoding: .utf8) }
    }

    static func library(for meta: LoomRecord, shaders: [LoomShaderInfo], portableOnly: Bool, ready: @escaping () -> Void) -> Int? {
        guard allowsDocumentPrograms || portableOnly else { return nil }
        let s = shared
        guard let device = s.device else { return nil }
        let program = LoomShaderCode.program(shaders)
        var h = Hasher()
        h.combine(program)
        let key = h.finalize()
        if s.documentLibraries[key] != nil {
            s.libraryOrder.removeAll { $0 == key }
            s.libraryOrder.append(key)
            return key
        }
        if s.failures[key] != nil { return key }
        s.libraryOrder.append(key)
        if s.compiling[key] != nil {
            s.compiling[key]?.append(ready)
            return key
        }
        if let encoded = meta["shaderLibrary"]?.text, let data = Data(base64Encoded: encoded) {
            var dispatch = DispatchData.empty
            dispatch.append(Array(data), count: data.count)
            if let library = try? device.makeLibrary(data: dispatch as __DispatchData) {
                s.documentLibraries[key] = library
                return key
            }
        }
        s.compiling[key] = [ready]
        let options = MTLCompileOptions()
        options.fastMathEnabled = true
        device.makeLibrary(source: program, options: options) { library, error in
            DispatchQueue.main.async {
                let s = LoomShaders.shared
                if let library { s.documentLibraries[key] = library } else { s.failures[key] = error?.localizedDescription ?? "compile failed" }
                let waiting = s.compiling.removeValue(forKey: key) ?? []
                if library != nil { waiting.forEach { $0() } }
            }
        }
        return key
    }

    private func evict() {
        while documentLibraries.count > LoomShaders.maxDocumentLibraries, let oldest = libraryOrder.first {
            libraryOrder.removeFirst()
            guard documentLibraries[oldest] != nil else { continue }
            documentLibraries[oldest] = nil
            let prefix = "\(oldest):"
            pipelines = pipelines.filter { !$0.key.hasPrefix(prefix) }
            missing = missing.filter { !$0.hasPrefix(prefix) }
            spritePipelines = spritePipelines.filter { $0.key.library != oldest }
        }
    }

    public static func compileError(_ document: Document, file: String = "screen.loom") -> (message: String, line: Int, column: Int)? {
        let shaders = LoomShaderCode.shaders(in: document.meta)
        guard allowsDocumentPrograms, !shaders.isEmpty, let device = MTLCreateSystemDefaultDevice() else { return nil }
        do {
            _ = try device.makeLibrary(source: LoomShaderCode.program(shaders, file: file), options: nil)
            return nil
        } catch {
            let log = "\(error)"
            if let e = LoomShaderCode.firstError(log, file: file) { return ("Metal: " + e.message, e.line, e.column) }
            return ("Metal: " + String(log.prefix(400)), shaders[0].line, 1)
        }
    }

    private lazy var instanceVertex: MTLFunction? = function("loom_instance_vertex")

    package static func materialFunction(_ name: String, library key: Int?) -> MTLFunction? {
        let s = shared
        return key.flatMap { s.documentLibraries[$0]?.makeFunction(name: name) } ?? s.function(name)
    }

    package static func pack(_ values: [Value], theme: LoomTheme) -> [Float] {
        LoomShaderState.pack(values, theme: theme)
    }

    package static var placeholderTexture: MTLTexture? { shared.placeholder }

    package static var placeholderSampler: MTLSamplerState? { shared.defaultSampler }

    private struct SpriteKey: Hashable { let name: String; let place: String; let library: Int; let samples: Int }
    private var spritePipelines: [SpriteKey: MTLRenderPipelineState] = [:]

    package static func spritePipeline(_ name: String, place: String, library key: Int?, samples: Int) -> MTLRenderPipelineState? {
        let s = shared, cacheKey = SpriteKey(name: name, place: place, library: key ?? 0, samples: samples)
        if let known = s.spritePipelines[cacheKey] { return known }
        guard let made = s.instancePipeline(name, library: key, place: place, samples: samples, depth: true) else { return nil }
        if s.spritePipelines.count >= 32 { s.spritePipelines.removeAll() }
        s.spritePipelines[cacheKey] = made
        return made
    }

    package static func spriteInstances(_ count: Int) -> MTLBuffer? {
        let s = shared
        if let buffer = s.spriteBuffers[count] { return buffer }
        let defaults = Array(repeating: LoomShaderInstance(values: LoomShaderInstanceSpec.defaults), count: count)
        guard let buffer = LoomShaderChain.instanceBuffer(LoomShaderInstance.pack(defaults, shown: [], atlas: nil)) else { return nil }
        if s.spriteBuffers.count >= 8 { s.spriteBuffers.removeAll() }
        s.spriteBuffers[count] = buffer
        return buffer
    }

    package static func encodeSprites(_ encoder: MTLRenderCommandEncoder, _ pipeline: MTLRenderPipelineState, size: SIMD2<Float>, scale: Float, time: Float, args: [Float], target: SIMD2<Float>, instances: MTLBuffer, count: Int) {
        let uniforms = [size.x, size.y, time, scale] + args + [scale, scale, target.x, target.y]
        LoomShaderChain.encodeInstances(encoder, pipeline, uniforms: uniforms, instances: instances, count: count, inputs: [])
    }

    func instancePipeline(_ name: String, library key: Int? = nil, place: String? = nil, samples: Int = 1, depth: Bool = false) -> MTLRenderPipelineState? {
        let cacheKey = (key.map { "\($0):" } ?? "") + "instance:" + name + (place.map { "@" + $0 } ?? "") + (samples > 1 || depth ? "#\(samples)\(depth ? "d" : "")" : "")
        if let p = pipelines[cacheKey] { return p }
        guard !missing.contains(cacheKey), let device else { return nil }
        if let key, documentLibraries[key] == nil { return nil }
        if place != nil && key == nil { return nil }
        let placed = place.flatMap { p in key.flatMap { documentLibraries[$0]?.makeFunction(name: p) } }
        guard let vertex = place == nil ? instanceVertex : placed else {
            missing.insert(cacheKey)
            return nil
        }
        let own = key.flatMap { documentLibraries[$0]?.makeFunction(name: name) }
        if key != nil && own == nil { return place == nil ? instancePipeline(name, library: nil, samples: samples, depth: depth) : nil }
        let fragment = own ?? function(name, prefixed: true)
        guard fragment != nil, let p = device.pipeline(vertex, fragment, blends: true, depth: depth, samples: samples) else {
            missing.insert(cacheKey)
            return nil
        }
        pipelines[cacheKey] = p
        return p
    }

    private func builtinLibrary() -> MTLLibrary? {
        guard let device else { return nil }
        return LoomShaders.builtinBundle().flatMap { try? device.makeDefaultLibrary(bundle: $0) }
    }

    private(set) lazy var glassWave: LoomGlassWavePipelines? = {
        guard let device, let library = builtinLibrary(),
              let kernel = library.makeFunction(name: "loom_glasswave_crests").flatMap({ try? device.makeComputePipelineState(function: $0) }),
              let radii = library.makeFunction(name: "loom_glasswave_radii").flatMap({ try? device.makeComputePipelineState(function: $0) }),
              let content = builtinPipeline("loom_glasswave_content"), let multiply = builtinPipeline("loom_glasswave_multiply"),
              let mask = builtinPipeline("loom_glasswave_mask"), let displacement = builtinPipeline("loom_glasswave_displacement") else { return nil }
        return LoomGlassWavePipelines(crests: kernel, radii: radii, content: content, multiply: multiply, mask: mask, displacement: displacement)
    }()

    private func builtinPipeline(_ function: String) -> MTLRenderPipelineState? {
        guard let device, let vertex, let fragment = builtinLibrary()?.makeFunction(name: function) else { return nil }
        return device.pipeline(vertex, fragment)
    }

    func pipeline(_ name: String, library key: Int? = nil) -> MTLRenderPipelineState? {
        let cacheKey = key.map { "\($0):\(name)" } ?? name
        if let p = pipelines[cacheKey] { return p }
        guard !missing.contains(cacheKey), !LoomShaders.internalFunctions.contains(name), let device = device, let vertex = vertex else { return nil }
        let scattered = LoomShaderCode.scattered.contains(name)
        if scattered, key != nil { return pipeline(name, library: nil) }
        if key != nil, documentLibraries[key!] == nil { return nil }
        let own = key.flatMap { documentLibraries[$0]?.makeFunction(name: name) }
        if key != nil && own == nil { return pipeline(name, library: nil) }
        let fragment = own ?? function(name, prefixed: true)
        guard fragment != nil, let p = device.pipeline(scattered ? scatterVertex : vertex, fragment, blends: scattered) else {
            missing.insert(cacheKey)
            return nil
        }
        pipelines[cacheKey] = p
        return p
    }

    func makeTexture(width: Int, height: Int, renderTarget: Bool = false) -> MTLTexture? {
        guard let device = device else { return nil }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: false)
        d.usage = renderTarget ? [.shaderRead, .renderTarget] : .shaderRead
        d.storageMode = device.loomUnifiedMemory ? .shared : .managed
        return device.makeTexture(descriptor: d)
    }

    static let stillColorSpace = LoomRasterSpace.sRGB.copyPropertyList()

    func makeStillTarget(width: Int, height: Int, space: CFPropertyList? = LoomShaders.stillColorSpace) -> (IOSurface, MTLTexture)? {
        guard let device = device else { return nil }
        let properties: [IOSurfacePropertyKey: Any] = [.width: width, .height: height, .bytesPerElement: 4, .pixelFormat: UInt32(0x4247_5241)]
        guard let surface = IOSurface(properties: properties) else { return nil }
        if let space { surface.setAttachment(space, forKey: kIOSurfaceColorSpace as String) }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: false)
        d.usage = [.shaderRead, .renderTarget]
        guard let texture = device.makeTexture(descriptor: d, iosurface: surface, plane: 0) else { return nil }
        return (surface, texture)
    }

    static func readBack(_ texture: MTLTexture?) -> CGImage? {
        guard let t = texture, let queue = shared.queue, let buffer = queue.makeCommandBuffer() else { return nil }
        if t.storageMode == .managed, let blit = buffer.makeBlitCommandEncoder() {
            blit.synchronize(resource: t)
            blit.endEncoding()
        }
        buffer.commit()
        buffer.waitUntilCompleted()
        guard let ctx = LoomShaderState.context(t.width, t.height), let data = ctx.data else { return nil }
        t.getBytes(data, bytesPerRow: ctx.bytesPerRow, from: MTLRegionMake2D(0, 0, t.width, t.height), mipmapLevel: 0)
        return ctx.makeImage()
    }

    private(set) static var batch: LoomShaderBatch?
    private(set) static var batchCount = 0

    static func batched(_ draws: () -> Void) {
        guard instance != nil, batch == nil else { return draws() }
        let made = LoomShaderBatch()
        batch = made
        draws()
        batch = nil
        if made.finish() { batchCount += 1 }
    }

    static func refresh(after host: LoomShaderHost? = nil) {
        guard let s = instance else { return }
        autoreleasepool {
            batched {
                for state in s.states.all {
                    if let host, state.fill || host.isPiece, state.shaderHost !== host { continue }
                    if host == nil || state.shaderHost === host { state.inputs?.refresh() }
                    state.refresh()
                }
            }
        }
    }

    static func refreshElementInputs(after host: LoomShaderHost) {
        guard LoomShaderTextures.elementCaptures > 0, let s = instance else { return }
        for state in s.states.all {
            guard let inputs = state.inputs, inputs.capturesElements, state.shaderHost === host else { continue }
            inputs.refresh()
        }
    }

    private static var captureScheduled = false

    static func scheduleCaptures() {
        guard !captureScheduled else { return }
        captureScheduled = true
        DispatchQueue.main.async {
            captureScheduled = false
            guard let s = instance else { return }
            capture(s.states.all)
        }
    }

    private static func capture(_ states: [LoomShaderState]) {
        autoreleasepool {
            for state in states { state.prepareCapture() }
            LoomLayerTransaction.flush()
            LoomLayerTransaction.begin(animated: false)
            batched { for state in states { state.captureIfNeeded() } }
            LoomLayerTransaction.commit()
        }
    }

    /// Finishes the captures that wait for the next run loop turn and covers every running shader under `roots` with its
    /// current frame, because `CALayer.render(in:)` leaves a `CAMetalLayer` out. The caller removes the returned layers.
    static func snapshotFrames(under roots: [CALayer]) -> [CALayer] {
        guard let s = instance else { return [] }
        let states = s.states.all.filter { state in
            var layer: CALayer? = state.owner
            while let current = layer, !roots.contains(where: { $0 === current }) {
                layer = (current as? LoomShaderSource)?.owner ?? current.superlayer
            }
            return layer != nil
        }
        guard !states.isEmpty else { return [] }
        if states.contains(where: \.waitsForCapture) { capture(states) }
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        return states.compactMap { $0.snapshotFrame() }
    }

    static func contentsChanged() {
        guard !refreshScheduled else { return }
        refreshScheduled = true
        DispatchQueue.main.async {
            refreshScheduled = false
            LoomLayerTransaction.begin(animated: false)
            refresh()
            LoomLayerTransaction.commit()
        }
    }

    public static func renderImage(_ name: String, content: CGImage?, size: CGSize, scale: CGFloat, args: [Value] = [], time: Double = 0, theme: LoomTheme = .light, library: Int? = nil) -> CGImage? {
        let s = shared
        guard let queue = s.queue, let pipeline = s.pipeline(name, library: library) else { return nil }
        let pw = Int((size.width * scale).rounded(.up)), ph = Int((size.height * scale).rounded(.up))
        guard pw > 0, ph > 0, let target = s.makeTexture(width: pw, height: ph, renderTarget: true) else { return nil }
        var input: MTLTexture?
        if let content, let ctx = LoomShaderState.context(pw, ph) {
            ctx.draw(content, in: CGRect(x: 0, y: 0, width: pw, height: ph))
            input = s.makeTexture(width: pw, height: ph)
            if let data = ctx.data { input?.replace(region: MTLRegionMake2D(0, 0, pw, ph), mipmapLevel: 0, withBytes: data, bytesPerRow: ctx.bytesPerRow) }
        }
        let packed = LoomShaderState.pack(args, theme: theme)
        let uniforms = LoomShaderState.uniforms(size: size, scale: scale, time: Float(time), args: packed)
        let grid = LoomScatterDraw.grid(name, size: size, args: packed, trusted: true)
        guard let buffer = LoomShaderState.encode(queue: queue, pipeline: pipeline, target: target, uniforms: uniforms, texture: input, grid: grid) else { return nil }
        buffer.commit()
        buffer.waitUntilCompleted()
        return readBack(target)
    }
}

final class LoomShaderSet: LoomManualTicks {
    private var entries = LoomWeakSet<LoomShaderState>()
    func add(_ s: LoomShaderState) { entries.insert(s) }
    func remove(_ s: LoomShaderState) { entries.remove(s) }
    var all: [LoomShaderState] { entries.live }
    var isEmpty: Bool { all.isEmpty }

    func tick() {
        for state in all where state.animated { state.tick() }
    }
}

final class LoomShaderMetalLayer: CAMetalLayer {
    override func action(forKey event: String) -> CAAction? { NSNull() }
}

final class LoomShaderSource: LoomActionlessCALayer {
    weak var owner: LoomLayer?
}

final class LoomShaderStillLayer: LoomActionlessCALayer {}

final class LoomShaderBatch {
    static let soloDraws = 60
    private var buffer: MTLCommandBuffer?
    private var states: [LoomShaderState] = []
    private var shows: [() -> Void] = []

    func commandBuffer(from queue: MTLCommandQueue) -> MTLCommandBuffer? {
        if buffer == nil { buffer = queue.makeCommandBuffer() }
        return buffer
    }

    func add(_ state: LoomShaderState, show: @escaping () -> Void) {
        states.append(state)
        shows.append(show)
    }

    func finish() -> Bool {
        guard let buffer else { return false }
        if #available(macOS 10.15, *) {
            let states = self.states
            buffer.addCompletedHandler { done in
                let seconds = done.gpuEndTime - done.gpuStartTime
                DispatchQueue.main.async { LoomShaderBatch.record(seconds, for: states) }
            }
        }
        buffer.commit()
        buffer.waitUntilScheduled()
        LoomLayerTransaction.begin(animated: false)
        shows.forEach { $0() }
        LoomLayerTransaction.commit()
        return true
    }

    static func record(_ seconds: Double, for states: [LoomShaderState]) {
        let fits = states.allSatisfy { seconds <= $0.budget }
        for state in states {
            if fits { state.recordGPUTime(seconds / Double(states.count)) } else { state.soloDraws = soloDraws }
        }
    }
}

final class LoomShaderFrames {
    static let limit = 3
    private(set) var surfaces: [(surface: IOSurface, texture: MTLTexture)] = []
    private var shown: Int?
    private var width = 0
    private var height = 0
    private var space: CGColorSpace?

    static func roomy(_ pixels: Int) -> Int {
        (pixels + max(32, pixels / 4) + 15) / 16 * 16
    }

    func next(width: Int, height: Int, space: CGColorSpace, resizable: Bool = false) -> (index: Int, surface: IOSurface, texture: MTLTexture)? {
        let fits = resizable && width <= self.width && height <= self.height && self.width * self.height <= 2 * Self.roomy(width) * Self.roomy(height)
        if !fits && (width != self.width || height != self.height) || space !== self.space {
            let resized = resizable && self.width > 0 && space === self.space
            removeAll()
            self.width = resized ? Self.roomy(width) : width
            self.height = resized ? Self.roomy(height) : height
            self.space = space
        }
        for (i, frame) in surfaces.enumerated() where i != shown && !frame.surface.isInUse {
            return (i, frame.surface, frame.texture)
        }
        guard surfaces.count < LoomShaderFrames.limit,
              let made = LoomShaderSurfacePool.shared.take(width: self.width, height: self.height, space: space) ?? LoomShaders.shared.makeStillTarget(width: self.width, height: self.height, space: space.copyPropertyList()) else { return nil }
        surfaces.append(made)
        return (surfaces.count - 1, made.0, made.1)
    }

    func show(_ index: Int) { shown = index }

    func removeAll() {
        if let space { LoomShaderSurfacePool.shared.put(surfaces, space: space) }
        surfaces.removeAll()
        shown = nil
    }
}

final class LoomShaderSurfacePool {
    static let shared = LoomShaderSurfacePool()
    static let byteLimit = 8 << 20
    static let lifetime: TimeInterval = 1
    private var idle: [(surface: IOSurface, texture: MTLTexture, space: CGColorSpace, since: TimeInterval)] = []
    private var bytes = 0
    private var draining = false
    private(set) var reuses = 0
    var count: Int { idle.count }

    func take(width: Int, height: Int, space: CGColorSpace) -> (IOSurface, MTLTexture)? {
        guard let i = idle.firstIndex(where: { $0.texture.width == width && $0.texture.height == height && $0.space === space && !$0.surface.isInUse }) else { return nil }
        let entry = idle.remove(at: i)
        bytes -= entry.surface.allocationSize
        reuses += 1
        return (entry.surface, entry.texture)
    }

    func put(_ frames: [(surface: IOSurface, texture: MTLTexture)], space: CGColorSpace) {
        guard !frames.isEmpty else { return }
        let now = CACurrentMediaTime()
        for frame in frames where frame.surface.allocationSize <= LoomShaderSurfacePool.byteLimit {
            idle.append((frame.surface, frame.texture, space, now))
            bytes += frame.surface.allocationSize
        }
        while bytes > LoomShaderSurfacePool.byteLimit, !idle.isEmpty { bytes -= idle.removeFirst().surface.allocationSize }
        scheduleDrain()
    }

    func removeAll() {
        idle.removeAll()
        bytes = 0
    }

    private func scheduleDrain() {
        guard !draining, !idle.isEmpty else { return }
        draining = true
        DispatchQueue.main.asyncAfter(deadline: .now() + LoomShaderSurfacePool.lifetime) { [weak self] in
            guard let self else { return }
            self.draining = false
            let cutoff = CACurrentMediaTime() - LoomShaderSurfacePool.lifetime
            self.idle.removeAll { $0.since <= cutoff }
            self.bytes = self.idle.reduce(0) { $0 + $1.surface.allocationSize }
            self.scheduleDrain()
        }
    }
}

final class LoomStillShaderCache {
    static let shared = LoomStillShaderCache()
    static let idleLimit = 8 << 20
    private struct Entry {
        let surface: IOSurface
        var users: Int
    }
    private var entries: [Int: Entry] = [:]
    private var idle: [Int] = []
    private(set) var idleBytes = 0
    private(set) var renders = 0

    static func cost(_ surface: IOSurface) -> Int { surface.allocationSize }

    var count: Int { entries.count }

    func acquire(_ key: Int) -> IOSurface? {
        guard var entry = entries[key] else { return nil }
        if entry.users == 0, let i = idle.firstIndex(of: key) {
            idle.remove(at: i)
            idleBytes -= Self.cost(entry.surface)
        }
        entry.users += 1
        entries[key] = entry
        return entry.surface
    }

    func insert(_ key: Int, _ surface: IOSurface) -> IOSurface {
        if let existing = acquire(key) { return existing }
        renders += 1
        entries[key] = Entry(surface: surface, users: 1)
        return surface
    }

    func release(_ key: Int) {
        guard var entry = entries[key], entry.users > 0 else { return }
        entry.users -= 1
        guard entry.users == 0 else {
            entries[key] = entry
            return
        }
        entries[key] = entry
        idle.append(key)
        idleBytes += Self.cost(entry.surface)
        while idleBytes > Self.idleLimit, !idle.isEmpty {
            let oldest = idle.removeFirst()
            if let gone = entries.removeValue(forKey: oldest) { idleBytes -= Self.cost(gone.surface) }
        }
    }

    func drain() {
        for key in idle { entries[key] = nil }
        idle.removeAll()
        idleBytes = 0
    }
}

enum LoomCaptureRenderers {
    private static let limit = 12
    private static let idle: TimeInterval = 5
    private static var free: [(space: CGColorSpace, queue: ObjectIdentifier, renderer: CARenderer)] = []
    private static var uses = 0

    static func take(_ target: MTLTexture, space: CGColorSpace, queue: MTLCommandQueue) -> CARenderer {
        guard #available(macOS 10.14, *) else { return CARenderer(mtlTexture: target, options: [kCARendererColorSpace: space]) }
        let id = ObjectIdentifier(queue)
        let renderer: CARenderer
        if let index = free.lastIndex(where: { $0.space === space && $0.queue == id }) {
            renderer = free.remove(at: index).renderer
            renderer.setDestination(target)
        } else {
            renderer = CARenderer(mtlTexture: target, options: [kCARendererColorSpace: space, kCARendererMetalCommandQueue: queue])
        }
        return renderer
    }

    static func give(_ renderer: CARenderer, space: CGColorSpace, queue: MTLCommandQueue) {
        renderer.layer = nil
        guard #available(macOS 10.14, *), free.count < limit else { return }
        free.append((space, ObjectIdentifier(queue), renderer))
        uses += 1
        let last = uses
        DispatchQueue.main.asyncAfter(deadline: .now() + idle) { if last == uses { free.removeAll() } }
    }
}

final class LoomShaderState {
    let source = LoomShaderSource()
    private let canvas = LoomShaderSource()
    private var renderer: CARenderer?
    private(set) var metalLayer: LoomShaderMetalLayer?
    private var drawSpace: CGColorSpace = LoomRasterSpace.sRGB
    let stillLayer = LoomShaderStillLayer()
    let frameLayer = LoomShaderStillLayer()
    private let frames = LoomShaderFrames()
    private var retrying = false
    private(set) var skippedFrames = 0
    private(set) var shown = 0
    var frameSurfaces: [IOSurface] { frames.surfaces.map(\.surface) }
    var still = false
    private(set) var stillKey: Int?
    weak var owner: LoomLayer?
    weak var shaderHost: LoomShaderHost?
    var name = ""
    var library: Int?
    var budget: Double = 0.008
    var trusted = false
    private var overBudget = 0
    var soloDraws = 0
    private struct Tween<Value> {
        var start: Value?
        var curve: LoomCurve?
        var elapsed = 0.0

        var progress: Float? { curve.map { Float($0.progress(at: elapsed)) } }
        mutating func begin(from start: Value, curve: LoomCurve) { (self.start, self.curve, elapsed) = (start, curve, 0) }
        mutating func clear() { (start, curve) = (nil, nil) }
        mutating func step(_ dt: Double) {
            guard let curve else { return }
            elapsed += dt
            if elapsed >= curve.duration + curve.delay { clear() }
        }
    }

    var args: [Float] = Array(repeating: 0, count: 32)
    private var argTween = Tween<[Float]>()
    private var clock: LoomShaderClockState?
    var shownArgs: [Float] {
        guard let k = argTween.progress, let start = argTween.start else { return args }
        return zip(start, args).map { $0 + ($1 - $0) * k }
    }
    var fill = false
    var animated = false
    private(set) var maxFps: Double = 0
    var nextTick: Double = 0
    var software = false
    private let softwareWork = LoomSoftwarePassWork()
    var contents: Any?
    var background: CGColor?
    var borderWidth: CGFloat = 0
    private var texture: MTLTexture?
    private var signature: Int?
    private var drawnSize = CGSize.zero
    private var drawnScale: CGFloat = 0
    private var needsDraw = true
    private var dynamic = false
    private var needsCapture = false
    private var preparedSize: SIMD2<Int>?
    var waitsForCapture: Bool { needsCapture }
    var inputs: LoomShaderTextures?
    var holdsTexture: Bool { texture != nil }
    private(set) var passes: [LoomShaderPass] = []
    private var passTween = Tween<[LoomShaderPass]>()
    private var stopMotionFrames: (() -> Void)?
    private(set) var instances: [LoomShaderInstance]?
    private(set) var place: String?
    private var instanceMotion: LoomInstanceMotion?
    private var instanceRevision = 0
    private var packedInstances: (revision: Int, buffer: MTLBuffer)?
    var packedInstanceBuffer: MTLBuffer? { packedInstances?.buffer }
    private(set) var passSource: LoomPassSource?
    weak var host: LoomView?
    private static var passUsers = 0

    var shownPasses: [LoomShaderPass] {
        guard let k = passTween.progress, let start = passTween.start else { return passes }
        return LoomShaderPass.mix(start, passes, k)
    }
    #if DEBUG || LOOM_TEST_CLOCK
    weak var manualClock: LoomFrameClock?
    private var manualStart: TimeInterval = 0

    func useManualTime(_ clock: LoomFrameClock) {
        guard manualClock !== clock else { return }
        manualClock = clock
        manualStart = clock.frameTarget
        let shaders = clock.manualTicks as? LoomShaderSet ?? LoomShaderSet()
        clock.manualTicks = shaders
        shaders.add(self)
        if animated { LoomShaderTicker.shared.remove(self) }
    }
    #endif
    private let start = CACurrentMediaTime()
    private var pausedAt: Double?
    private var offset: Double = 0

    init(owner: LoomLayer) {
        self.owner = owner
        source.owner = owner
        source.anchorPoint = .zero
        canvas.anchorPoint = .zero
        canvas.isGeometryFlipped = false
        source.isGeometryFlipped = true
        for layer in [stillLayer, frameLayer] {
            layer.anchorPoint = .zero
            layer.contentsGravity = .resize
            layer.isHidden = true
        }
        LoomShaders.live += 1
        LoomShaders.shared.states.add(self)
    }

    var metal: LoomShaderMetalLayer {
        if let metalLayer { return metalLayer }
        let made = LoomShaderMetalLayer()
        made.anchorPoint = .zero
        made.pixelFormat = .bgra8Unorm
        made.isOpaque = false
        made.framebufferOnly = true
        made.presentsWithTransaction = false
        if #available(macOS 10.13.2, *) { made.maximumDrawableCount = 3 }
        made.colorspace = drawSpace
        made.device = LoomShaders.shared.device
        made.isHidden = true
        LoomShaderState.shape(made, like: frameLayer)
        metalLayer = made
        return made
    }

    private static func shape(_ layer: CALayer, like model: CALayer) {
        guard layer.cornerRadius != model.cornerRadius else { return }
        layer.cornerRadius = model.cornerRadius
        layer.loomCopyCornerCurve(from: model)
        layer.masksToBounds = model.masksToBounds
    }

    deinit {
        LoomShaders.live -= 1
        LoomShaders.shared.states.remove(self)
        if let stillKey { LoomStillShaderCache.shared.release(stillKey) }
        LoomShaderTicker.shared.remove(self)
        stopMotionFrames?()
        if !passes.isEmpty { LoomShaderState.releasePassUser() }
    }

    private static func releasePassUser() {
        passUsers -= 1
        if passUsers == 0 { LoomPassTexturePool.shared.drain() }
    }

    func setPasses(_ new: [LoomShaderPass], curve: LoomCurve?) {
        guard new != passes else { return }
        if let curve, draws > 0, LoomShaderPass.sameShape(new, passes) {
            passTween.begin(from: shownPasses, curve: curve)
            startMotion()
        } else {
            passTween.clear()
        }
        if passes.isEmpty && !new.isEmpty { LoomShaderState.passUsers += 1 }
        if !passes.isEmpty && new.isEmpty { LoomShaderState.releasePassUser() }
        passes = new
        if draws > 0 { dynamic = true }
        needsDraw = true
    }

    var shownInstances: [[Float]] { instanceMotion?.shown ?? instances?.map(\.values) ?? [] }

    private func setInstances(_ new: [LoomShaderInstance]?, curve: LoomCurve?) {
        guard new != instances else { return }
        if let new {
            let motion = instanceMotion ?? LoomInstanceMotion()
            instanceMotion = motion
            motion.retarget(old: instances ?? [], new: new, curve: draws > 0 ? curve : nil)
            if motion.isMoving { startMotion() }
        } else {
            instanceMotion = nil
        }
        instances = new
        instanceRevision &+= 1
        if draws > 0 { dynamic = true }
        needsDraw = true
    }

    private func instanceBuffer(_ instances: [LoomShaderInstance], atlas: LoomShaderAtlas?) -> MTLBuffer? {
        let reusable = atlas == nil && instanceMotion?.isMoving != true
        if reusable, let packedInstances, packedInstances.revision == instanceRevision { return packedInstances.buffer }
        let buffer = LoomShaderChain.instanceBuffer(LoomShaderInstance.pack(instances, shown: shownInstances, atlas: atlas))
        packedInstances = reusable ? buffer.map { (instanceRevision, $0) } : nil
        return buffer
    }

    private func startMotion() {
        guard stopMotionFrames == nil, let host else { return }
        stopMotionFrames = host.loomFrames(maxFps: maxFps) { [weak self] dt in self?.stepMotion(dt) }
    }

    private func stepMotion(_ dt: Double) {
        passTween.step(dt)
        argTween.step(dt)
        instanceMotion?.step(dt)
        if passTween.curve == nil && argTween.curve == nil && instanceMotion?.isMoving != true {
            stopMotionFrames?()
            stopMotionFrames = nil
        }
        needsDraw = true
        if !animated { refresh() }
    }

    static func context(_ w: Int, _ h: Int) -> CGContext? {
        LoomRasterSpace.context(width: w, height: h)
    }

    static func pack(_ values: [Value], theme: LoomTheme, space: CGColorSpace = LoomRasterSpace.sRGB, limit: Double = LoomShaderArguments.unlimited) -> [Float] {
        LoomShaderArguments.packScalars(values, limit: limit) { v in
            let c = theme.color(ColorRef(v), default: "clear")
            let comps = (c.converted(to: space, intent: .defaultIntent, options: nil) ?? c).components ?? []
            if comps.count >= 4 { return SIMD4(Float(comps[0]), Float(comps[1]), Float(comps[2]), Float(comps[3])) }
            return comps.count == 2 ? SIMD4(Float(comps[0]), Float(comps[0]), Float(comps[0]), Float(comps[1])) : .zero
        }
    }

    static func uniforms(size: CGSize, scale: CGFloat, time: Float, args: [Float]) -> [Float] {
        [Float(size.width), Float(size.height), time, Float(scale)] + args + [Float(scale), Float(scale), Float((size.width * scale).rounded(.up)), Float((size.height * scale).rounded(.up))]
    }

    func recordGPUTime(_ seconds: Double) {
        guard seconds > 0 else { return }
        if seconds > budget { overBudget += 1 } else { overBudget = 0 }
        guard overBudget >= 3, let owner else { return }
        LoomShaders.shared.tripped.insert(trippedKey)
        owner.endShading()
    }

    var trippedKey: String { "\(library ?? 0):\(name)" }

    @discardableResult
    func update(_ v: Value, theme: LoomTheme, bounded: Bool = false, pointer: LoomPointerBinding? = nil, curve: LoomCurve? = nil, uniforms: [Float]? = nil) -> Bool {
        let spec = LoomShaderSpec(v)
        setClock(LoomShaderClock(spec.clock))
        maxFps = spec.clampedFps
        let space = spec.fill ? LoomRasterSpace.sRGB : displaySpace
        if spec.passes != .null {
            guard var list = LoomShaderPass.list(spec.passes, trusted: !bounded, theme: theme, space: space) else { return false }
            if let pointer, pointer.shaderArgument != nil { _ = LoomShaderPass.inject(pointer.argument, into: &list) }
            setPasses(list, curve: curve)
        } else if !passes.isEmpty {
            setPasses([], curve: nil)
        }
        if spec.place != place {
            place = spec.place
            needsDraw = true
        }
        if let placeName = spec.place, !placeName.isEmpty {
            guard spec.fill, let count = spec.instances.asDouble, count.isFinite else { return false }
            setInstances(Array(repeating: LoomShaderInstance(values: LoomShaderInstanceSpec.defaults), count: LoomShaderArguments.clampInstanceCount(count, trusted: !bounded)), curve: nil)
        } else if spec.instances != .null {
            guard spec.fill, let list = LoomShaderInstance.list(spec.instances, limit: LoomShaderArguments.instanceLimit(trusted: !bounded)) else { return false }
            setInstances(list, curve: curve)
        } else if instances != nil {
            setInstances(nil, curve: nil)
        }
        var packed = uniforms ?? LoomShaderState.pack(spec.args, theme: theme, space: space, limit: LoomShaderArguments.limit(trusted: !bounded, unlimited: true))
        if let pointer, let index = pointer.shaderArgument {
            LoomShaderArguments.inject(pointer.argument, at: index, into: &packed)
        }
        if spec.name != name || packed != args || spec.fill != fill {
            if spec.animatesArgs, let curve, draws > 0, spec.name == name, spec.fill == fill {
                argTween.begin(from: shownArgs, curve: curve)
                startMotion()
            } else {
                argTween.clear()
            }
            if draws > 0 { dynamic = true }
            name = spec.name
            args = packed
            if spec.fill != fill { signature = nil }
            fill = spec.fill
            needsDraw = true
        }
        if spec.still != still {
            still = spec.still
            needsDraw = true
        }
        if spec.animated != animated {
            animated = spec.animated
            #if DEBUG || LOOM_TEST_CLOCK
            if manualClock != nil { return true }
            #endif
            if animated { LoomShaderTicker.shared.add(self) } else { LoomShaderTicker.shared.remove(self) }
        }
        return true
    }

    func refresh() {
        guard let owner = owner else { return }
        refreshes += 1
        mirror(owner)
        if fill {
            if owner.bounds.size != drawnSize || owner.contentsScale != drawnScale { needsDraw = true }
        } else if currentSignature() != signature || (needsDraw && texture == nil) {
            needsCapture = true
            LoomShaders.scheduleCaptures()
            return
        }
        if needsDraw { draw() }
    }

    func captureIfNeeded() {
        guard needsCapture, let owner = owner else { return }
        if pending(source) || (contents == nil && (owner as? TextLayer).map { $0.box != nil && !$0.hasGlyphs } == true) { return }
        guard preparedSize == LoomShaderState.pixelSize(owner) else {
            LoomShaders.scheduleCaptures()
            return
        }
        preparedSize = nil
        needsCapture = false
        signature = currentSignature()
        capture()
        draw()
    }

    private func currentSignature() -> Int {
        var h = Hasher()
        h.combine(contents.map { ObjectIdentifier($0 as AnyObject) })
        h.combine(background.map { $0.components ?? [] } ?? [])
        h.combine(borderWidth)
        if let owner = owner {
            h.combine(owner.bounds.width); h.combine(owner.bounds.height)
            h.combine(owner.cornerRadius)
            h.combine(owner.masksToBounds)
            h.combine(owner.contentsScale)
        }
        LoomShaderState.hash(source, into: &h)
        return h.finalize()
    }

    private func mirror(_ owner: LoomLayer) {
        if source.frame != owner.bounds { source.frame = owner.bounds }
        if !fill {
            source.backgroundColor = background
            source.borderWidth = borderWidth
            source.borderColor = owner.borderColor
            source.cornerRadius = owner.cornerRadius
            source.loomCopyCornerCurve(from: owner)
            source.masksToBounds = owner.masksToBounds
            source.contents = contents
            source.contentsGravity = owner.contentsGravity
            source.contentsScale = owner.contentsScale
            source.contentsRect = owner.contentsRect
            source.contentsCenter = owner.contentsCenter
        }
        let radius = fill ? owner.cornerRadius : 0
        for layer in [stillLayer, frameLayer] where layer.cornerRadius != radius {
            layer.cornerRadius = radius
            layer.loomCopyCornerCurve(from: owner)
            layer.masksToBounds = radius > 0
        }
        if let metalLayer { LoomShaderState.shape(metalLayer, like: frameLayer) }
    }

    private static func hash(_ l: CALayer, into h: inout Hasher) {
        guard let subs = l.sublayers else { h.combine(0); return }
        h.combine(subs.count)
        for s in subs {
            h.combine(ObjectIdentifier(s))
            let frame = s.frame, origin = s.bounds.origin
            h.combine(frame.origin.x); h.combine(frame.origin.y); h.combine(frame.width); h.combine(frame.height)
            h.combine(origin.x); h.combine(origin.y)
            h.combine(s.isHidden)
            h.combine(s.opacity)
            h.combine(s.cornerRadius)
            h.combine(s.borderWidth)
            h.combine(s.shownContents.map(ObjectIdentifier.init))
            h.combine(s.backgroundColor.map { $0.components ?? [] } ?? [])
            if !CATransform3DIsIdentity(s.transform) { h.combine(s.transform.m11); h.combine(s.transform.m12); h.combine(s.transform.m21); h.combine(s.transform.m22); h.combine(s.transform.m41); h.combine(s.transform.m42) }
            if let shape = s as? CAShapeLayer { h.combine(shape.path.map { ObjectIdentifier($0) }) }
            if let live = s as? LiveTextLayer { h.combine(live.version) }
            if let g = s as? CAGradientLayer { h.combine((g.colors ?? []).count) }
            hash(s, into: &h)
        }
    }

    private func pending(_ l: CALayer) -> Bool {
        for s in l.sublayers ?? [] {
            if let t = s as? TextLayer, t.box != nil, !t.hasGlyphs, t.bounds.width > 0 { return true }
            if pending(s) { return true }
        }
        return false
    }

    static var keepsCaptures = false
    private(set) var lastCapture: CGImage?
    private(set) var captures = 0, draws = 0, refreshes = 0
    private var framesInFlight = 0

    private static func pixelSize(_ owner: LoomLayer) -> SIMD2<Int> {
        let scale = owner.contentsScale
        return SIMD2(Int((owner.bounds.width * scale).rounded(.up)), Int((owner.bounds.height * scale).rounded(.up)))
    }

    func prepareCapture() {
        guard needsCapture, let owner = owner else { return }
        let size = LoomShaderState.pixelSize(owner)
        preparedSize = size
        let scale = owner.contentsScale
        let pw = size.x, ph = size.y
        guard !software, pw > 0, ph > 0, pw <= 8192, ph <= 8192, let queue = LoomShaders.shared.queue else {
            texture = nil
            renderer = nil
            return
        }
        if texture == nil || texture!.width != pw || texture!.height != ph {
            texture = LoomShaders.shared.makeTexture(width: pw, height: ph, renderTarget: true)
        }
        let space = displaySpace
        if drawSpace !== space {
            drawSpace = space
            metalLayer?.colorspace = space
        }
        if renderer == nil || renderer!.bounds.width != CGFloat(pw) || renderer!.bounds.height != CGFloat(ph) || rendererSpace !== space {
            rendererSpace = space
            renderer = texture.map { LoomCaptureRenderers.take($0, space: space, queue: queue) }
            renderer?.layer = canvas
            renderer?.bounds = CGRect(x: 0, y: 0, width: pw, height: ph)
        }
        let frame = CGRect(x: 0, y: 0, width: pw, height: ph)
        let transform = CATransform3DScale(CATransform3DMakeTranslation(0, CGFloat(ph), 0), scale, -scale, 1)
        if canvas.frame != frame { canvas.frame = frame }
        if !CATransform3DEqualToTransform(canvas.sublayerTransform, transform) { canvas.sublayerTransform = transform }
        if source.superlayer !== canvas { canvas.addSublayer(source) }
    }

    private func capture() {
        guard let renderer = renderer, let texture = texture, texture.width == Int(renderer.bounds.width), texture.height == Int(renderer.bounds.height) else { return }
        renderer.renderCaptureFrame()
        self.renderer = nil
        if let rendererSpace, let queue = LoomShaders.shared.queue { LoomCaptureRenderers.give(renderer, space: rendererSpace, queue: queue) }
        captures += 1
        if LoomShaderState.keepsCaptures { lastCapture = LoomShaders.readBack(texture) }
    }

    var time: Double {
        #if DEBUG || LOOM_TEST_CLOCK
        if let manualClock { return animated ? manualClock.frameTarget - manualStart : 0 }
        #endif
        if let p = pausedAt { return p - offset }
        return CACurrentMediaTime() - start - offset
    }

    private var clockNow: Double {
        #if DEBUG || LOOM_TEST_CLOCK
        if let manualClock { return manualClock.frameTarget }
        #endif
        return CACurrentMediaTime()
    }

    private func setClock(_ next: LoomShaderClock?) {
        guard let next else {
            clock = nil
            return
        }
        let now = clockNow
        if let clock, clock.name == next.name {
            clock.set(next, now: now)
        } else {
            clock = LoomShaderClockState.make(next, view: host, now: now)
        }
    }

    var shaderTime: Double {
        guard let clock else { return time }
        if let anchor = clock.spec.anchor { return anchor.time(at: clockNow) }
        return clock.advance(to: clockNow)
    }

    func pause() {
        if pausedAt == nil { pausedAt = CACurrentMediaTime() - start }
    }

    func resume() {
        if let p = pausedAt {
            offset += (CACurrentMediaTime() - start) - p
            pausedAt = nil
        }
    }

    func snapshotFrame() -> CALayer? {
        guard let owner, !owner.isDisplacementMap, let metalLayer, !metalLayer.isHidden, metalLayer.superlayer === owner else { return nil }
        let layer = LoomShaderStillLayer()
        layer.anchorPoint = .zero
        layer.contentsGravity = .resize
        layer.frame = owner.bounds
        layer.contentsScale = owner.contentsScale
        LoomShaderState.shape(layer, like: frameLayer)
        draw(snapshot: layer)
        guard layer.contents != nil else { return nil }
        owner.insertSublayer(layer, above: metalLayer)
        return layer
    }

    func draw(snapshot: LoomShaderStillLayer? = nil) {
        guard let owner = owner else { return }
        if software {
            drawSoftware(owner)
            return
        }
        let s = LoomShaders.shared
        guard let queue = s.queue, let pipeline = instances != nil ? s.instancePipeline(name, library: library, place: place) : s.pipeline(name, library: library) else {
            owner.endShading()
            return
        }
        let scale = owner.contentsScale
        let size = owner.bounds.size
        let pw = Int((size.width * scale).rounded(.up)), ph = Int((size.height * scale).rounded(.up))
        guard pw > 0, ph > 0 else { return }
        if !fill && texture == nil {
            needsCapture = true
            LoomShaders.scheduleCaptures()
            return
        }
        #if DEBUG || LOOM_TEST_CLOCK
        let moving = (animated || stopMotionFrames != nil) && manualClock == nil
        #else
        let moving = animated || stopMotionFrames != nil
        #endif
        let continuous = moving && snapshot == nil
        if continuous {
            let metal = self.metal
            if metal.superlayer !== owner { owner.insertSublayer(metal, at: 0) }
            if metal.frame != owner.bounds { metal.frame = owner.bounds }
            if metal.contentsScale != scale { metal.contentsScale = scale }
            let drawable = CGSize(width: pw, height: ph)
            if metal.drawableSize != drawable { metal.drawableSize = drawable }
        }
        let bindings = inputs?.bindings ?? []
        _ = s.placeholder
        _ = s.defaultSampler
        var steps: [LoomShaderChain.Step] = []
        var builtins: LoomShaderChain.Builtins?
        if !passes.isEmpty {
            guard let resolved = LoomShaderChain.resolve(shownPasses, library: library), let b = s.passBuiltins else {
                owner.endShading()
                return
            }
            steps = resolved
            builtins = b
        }
        let time = LoomShaderSpec.seconds(from: shaderTime, still: still, moving: moving)
        let shaderArgs = argTween.curve == nil ? args : shownArgs
        let uniforms = LoomShaderState.uniforms(size: size, scale: scale, time: time, args: shaderArgs)
        let ownContent = fill ? nil : texture
        let grid = LoomScatterDraw.grid(name, size: size, args: shaderArgs, trusted: trusted)
        let first: (MTLCommandBuffer, MTLTexture) -> Bool
        if let instances {
            let packed = instanceBuffer(instances, atlas: bindings.first ?? nil)
            let count = instances.count
            first = { buffer, target in
                guard let packed else { return false }
                return LoomShaderChain.drawInstances(buffer, pipeline, into: target, uniforms: LoomShaderChain.uniforms(size: size, scale: scale, time: time, args: shaderArgs, contentScale: scale, sourceScale: scale, target: target), instances: packed, count: count, inputs: bindings)
            }
        } else {
            first = { buffer, target in
                LoomShaderChain.draw(buffer, pipeline, into: target, uniforms: LoomShaderChain.uniforms(size: size, scale: scale, time: time, args: shaderArgs, contentScale: scale, sourceScale: scale, target: target), content: ownContent, source: ownContent, inputs: bindings, grid: grid)
            }
        }
        let plain = builtins == nil && instances == nil
        var cachedSource: (cache: LoomPassSource, key: Int)?
        if builtins != nil, instances == nil, fill, !animated, !still, bindings.allSatisfy({ $0 == nil }) {
            var key = Hasher()
            key.combine(name)
            key.combine(library)
            key.combine(shaderArgs)
            key.combine(pw)
            key.combine(ph)
            key.combine(Double(size.width))
            key.combine(Double(size.height))
            key.combine(Double(scale))
            let cache = passSource ?? LoomPassSource()
            passSource = cache
            cachedSource = (cache, key.finalize())
        } else if passSource != nil {
            passSource = nil
        }
        let encode: (MTLTexture) -> MTLCommandBuffer? = { target in
            if plain { return LoomShaderState.encode(queue: queue, pipeline: pipeline, target: target, uniforms: uniforms, texture: ownContent, inputs: bindings, viewport: (pw, ph), grid: grid) }
            return LoomShaderChain.encode(queue: queue, builtins: builtins, target: target, size: size, scale: scale, time: time, source: ownContent, inputs: bindings, steps: steps, cachedSource: cachedSource, first: first)
        }
        if let snapshot {
            guard let (surface, target) = LoomShaders.shared.makeStillTarget(width: pw, height: ph, space: drawSpace.copyPropertyList()), let buffer = encode(target) else { return }
            buffer.commit()
            buffer.waitUntilCompleted()
            if buffer.error == nil { snapshot.contents = surface }
            return
        }
        if still && !continuous {
            guard drawStill(width: pw, height: ph, scale: scale, encode: encode) else { return }
            dropFrames()
            shown += 1
        } else if continuous {
            dropStill()
            dropFrames()
            if framesInFlight > 0 {
                needsDraw = true
                return
            }
            framesInFlight += 1
            LoomShaderTicker.shared.wake()
            let layer = metal
            let counts = shown == 0
            LoomShaderState.renderQueue.async { [weak self] in
                if let next = layer.nextDrawable(), let buffer = encode(next.texture) {
                    self?.observeGPUTime(buffer)
                    if counts {
                        let presented: () -> Void = { DispatchQueue.main.async { self?.shown += 1 } }
                        if #available(macOS 10.15.4, *) { next.addPresentedHandler { _ in presented() } } else { buffer.addCompletedHandler { _ in presented() } }
                    }
                    buffer.present(next)
                    buffer.commit()
                }
                DispatchQueue.main.async { self?.framesInFlight -= 1 }
            }
        } else {
            guard let frame = frames.next(width: pw, height: ph, space: drawSpace, resizable: plain) else {
                skippedFrames += 1
                retryDraw()
                return
            }
            let show = { [self] in
                dropStill()
                frames.show(frame.index)
                showFrame(frame.surface, owner: owner, scale: scale, visible: CGRect(x: 0, y: 0, width: CGFloat(pw) / CGFloat(frame.texture.width), height: CGFloat(ph) / CGFloat(frame.texture.height)))
                shown += 1
            }
            if soloDraws > 0 { soloDraws -= 1 }
            if plain, soloDraws == 0, !usesManualClock, let batch = LoomShaders.batch, let buffer = batch.commandBuffer(from: queue) {
                guard LoomShaderState.encode(into: buffer, pipeline: pipeline, target: frame.texture, uniforms: uniforms, texture: ownContent, inputs: bindings, viewport: (pw, ph), grid: grid) else { return }
                batch.add(self, show: show)
            } else {
                guard let buffer = encode(frame.texture) else { return }
                observeGPUTime(buffer)
                buffer.commit()
                if usesManualClock { buffer.waitUntilCompleted() }
                buffer.waitUntilScheduled()
                show()
            }
        }
        drawnSize = size
        drawnScale = scale
        needsDraw = false
        draws += 1
        LoomShaders.drawCount += 1
        if !animated && !dynamic && !fill {
            texture = nil
            renderer = nil
        }
        if continuous, let metalLayer, metalLayer.isHidden { metalLayer.isHidden = false }
    }

    private func drawSoftware(_ owner: LoomLayer) {
        let shown = shownPasses
        guard !fill, instances == nil, LoomSoftwarePasses.supports(name: name, passes: shown) else {
            owner.endShading()
            return
        }
        let scale = owner.contentsScale
        let size = owner.bounds.size
        let pw = Int((size.width * scale).rounded(.up)), ph = Int((size.height * scale).rounded(.up))
        guard pw > 0, ph > 0 else { return }
        guard let captured = LoomSoftwarePasses.capture(source, width: pw, height: ph, scale: scale) else {
            owner.endShading()
            return
        }
        if LoomShaderState.keepsCaptures { lastCapture = captured }
        captures += 1
        drawnSize = size
        drawnScale = scale
        needsDraw = false
        draws += 1
        LoomShaders.drawCount += 1
        let work = softwareWork
        let generation = work.next()
        LoomSoftwarePasses.queue.async { [weak self] in
            guard work.isLatest(generation) else { return }
            let blurred = LoomSoftwarePasses.apply(shown, to: captured, size: size, scale: scale)
            DispatchQueue.main.async {
                guard let self, work.isLatest(generation), let owner = self.owner, owner.shader === self else { return }
                guard let blurred else {
                    owner.endShading()
                    return
                }
                LoomLayerTransaction.begin(animated: false)
                self.dropFrames()
                self.stillLayer.contents = blurred
                self.placeStill(owner, scale: scale)
                LoomLayerTransaction.commit()
            }
        }
    }

    private func showFrame(_ surface: IOSurface, owner: LoomLayer, scale: CGFloat, visible: CGRect) {
        if frameLayer.contentsRect != visible { frameLayer.contentsRect = visible }
        frameLayer.contents = surface
        attach(frameLayer, to: owner, scale: scale)
    }

    func dropFrames() {
        guard !frames.surfaces.isEmpty || frameLayer.contents != nil else { return }
        frames.removeAll()
        frameLayer.contents = nil
        if !frameLayer.isHidden { frameLayer.isHidden = true }
    }

    private func retryDraw() {
        needsDraw = true
        guard !retrying else { return }
        retrying = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.004) { [weak self] in
            guard let self else { return }
            self.retrying = false
            guard self.needsDraw else { return }
            LoomLayerTransaction.begin(animated: false)
            self.refresh()
            LoomLayerTransaction.commit()
        }
    }

    private func drawStill(width: Int, height: Int, scale: CGFloat, encode: (MTLTexture) -> MTLCommandBuffer?) -> Bool {
        guard let owner else { return false }
        let bindings = inputs?.bindings ?? []
        let shared = bindings.allSatisfy { $0 == nil }
        var key = Hasher()
        key.combine(name)
        key.combine(library)
        key.combine(args)
        key.combine(shownPasses)
        key.combine(shownInstances)
        key.combine(width)
        key.combine(height)
        key.combine(scale)
        let wanted = key.finalize()
        if shared, stillKey == wanted, stillLayer.contents != nil {
            placeStill(owner, scale: scale)
            return true
        }
        var surface = shared ? LoomStillShaderCache.shared.acquire(wanted) : nil
        if surface == nil {
            guard let (rendered, target) = LoomShaders.shared.makeStillTarget(width: width, height: height), let buffer = encode(target) else { return false }
            observeGPUTime(buffer)
            buffer.commit()
            buffer.waitUntilCompleted()
            guard buffer.error == nil else { return false }
            surface = shared ? LoomStillShaderCache.shared.insert(wanted, rendered) : rendered
        }
        dropStill()
        stillKey = shared ? wanted : nil
        stillLayer.contents = surface
        placeStill(owner, scale: scale)
        return true
    }

    private func placeStill(_ owner: LoomLayer, scale: CGFloat) {
        attach(stillLayer, to: owner, scale: scale)
    }

    private func attach(_ layer: CALayer, to owner: LoomLayer, scale: CGFloat) {
        if layer.superlayer !== owner { owner.addSublayer(layer) }
        if layer.frame != owner.bounds { layer.frame = owner.bounds }
        if layer.contentsScale != scale { layer.contentsScale = scale }
        if layer.isHidden { layer.isHidden = false }
        if let metalLayer, !metalLayer.isHidden { metalLayer.isHidden = true }
    }

    func dropStill() {
        if software { softwareWork.next() }
        if let stillKey {
            LoomStillShaderCache.shared.release(stillKey)
            self.stillKey = nil
        }
        if stillLayer.contents != nil { stillLayer.contents = nil }
        if !stillLayer.isHidden { stillLayer.isHidden = true }
    }

    static let renderQueue = DispatchQueue(label: "loom.shader.render", qos: .userInteractive)

    static func encode(queue: MTLCommandQueue, pipeline: MTLRenderPipelineState, target: MTLTexture, uniforms: [Float], texture: MTLTexture?, inputs: [LoomShaderTexture?] = [], viewport: (width: Int, height: Int)? = nil, grid: LoomScatterGrid? = nil) -> MTLCommandBuffer? {
        guard let buffer = queue.makeCommandBuffer(), encode(into: buffer, pipeline: pipeline, target: target, uniforms: uniforms, texture: texture, inputs: inputs, viewport: viewport, grid: grid) else { return nil }
        return buffer
    }

    static func encode(into buffer: MTLCommandBuffer, pipeline: MTLRenderPipelineState, target: MTLTexture, uniforms: [Float], texture: MTLTexture?, inputs: [LoomShaderTexture?], viewport: (width: Int, height: Int)?, grid: LoomScatterGrid?) -> Bool {
        guard LoomShaderChain.draw(buffer, pipeline, into: target, uniforms: uniforms, content: texture, source: texture, inputs: inputs, viewport: viewport, grid: grid) else { return false }
        if inputs.contains(where: { $0 != nil }) { buffer.addCompletedHandler { _ in withExtendedLifetime(inputs) {} } }
        return true
    }

    func observeGPUTime(_ buffer: MTLCommandBuffer) {
        if #available(macOS 10.15, *) {
            buffer.addCompletedHandler { [weak self] b in
                let t = b.gpuEndTime - b.gpuStartTime
                guard t > 0 else { return }
                DispatchQueue.main.async { self?.recordGPUTime(t) }
            }
        }
    }

    func setPointerArgument(_ index: Int, _ value: SIMD4<Float>) {
        let passesChanged = !passes.isEmpty && LoomShaderPass.inject(value, into: &passes)
        let argChanged = LoomShaderArguments.inject(value, at: index, into: &args)
        guard passesChanged || argChanged else { return }
        dynamic = true
        needsDraw = true
        if !animated { refresh() }
    }

    func invalidateInputs() {
        needsDraw = true
        dynamic = true
    }

    func inputsChanged() {
        invalidateInputs()
        refresh()
    }

    func tick() {
        needsDraw = true
        draw()
    }

    private var rendererSpace: CGColorSpace?
}

enum LoomLayerRedirects {
    private static var subclasses: [ObjectIdentifier: AnyClass] = [:]
    private static var bases: [ObjectIdentifier: AnyClass] = [:]

    @inline(__always)
    static func isClass(_ l: CALayer, _ cls: AnyClass) -> Bool {
        let t = ObjectIdentifier(type(of: l))
        return t == ObjectIdentifier(cls) || (shadedAny && baseIs(t, cls))
    }

    private(set) static var shadedAny = false

    private static func baseIs(_ t: ObjectIdentifier, _ cls: AnyClass) -> Bool {
        guard let base = bases[t] else { return false }
        return ObjectIdentifier(base) == ObjectIdentifier(cls)
    }

    static func shade(_ layer: LoomLayer) {
        guard let cls = object_getClass(layer), bases[ObjectIdentifier(cls)] == nil, let sub = subclass(of: cls) else { return }
        object_setClass(layer, sub)
    }

    static func unshade(_ layer: LoomLayer) {
        guard let isa = object_getClass(layer), let base = bases[ObjectIdentifier(isa)] else { return }
        object_setClass(layer, base)
    }

    private static func subclass(of cls: AnyClass) -> AnyClass? {
        if let sub = subclasses[ObjectIdentifier(cls)] { return sub }
        let contents = #selector(setter: CALayer.contents)
        let background = #selector(setter: CALayer.backgroundColor)
        let border = #selector(setter: CALayer.borderWidth)
        let classSelector = NSSelectorFromString("class")
        guard let sub = objc_allocateClassPair(cls, "LoomShaded_\(NSStringFromClass(cls))", 0) else { return nil }
        let contentsBlock: @convention(block) (LoomLayer, AnyObject?) -> Void = { layer, value in
            layer.redirectContents(value)
        }
        let backgroundBlock: @convention(block) (LoomLayer, CGColor?) -> Void = { layer, value in
            layer.redirectBackground(value)
        }
        let borderBlock: @convention(block) (LoomLayer, CGFloat) -> Void = { layer, value in
            layer.redirectBorder(value)
        }
        let classBlock: @convention(block) (AnyObject) -> AnyClass = { _ in cls }
        for (selector, block) in [(contents, contentsBlock as Any), (background, backgroundBlock as Any), (border, borderBlock as Any), (classSelector, classBlock as Any)] {
            guard let method = class_getInstanceMethod(cls, selector) else { continue }
            class_addMethod(sub, selector, imp_implementationWithBlock(block), method_getTypeEncoding(method))
        }
        objc_registerClassPair(sub)
        subclasses[ObjectIdentifier(cls)] = sub
        bases[ObjectIdentifier(sub)] = cls
        shadedAny = true
        return sub
    }
}

extension LoomSoftwarePasses {
    static func capture(_ layer: CALayer, width: Int, height: Int, scale: CGFloat) -> CGImage? {
        guard width > 0, height > 0, width <= maxPixels / height,
              let ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                  space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.translateBy(x: 0, y: CGFloat(height))
        ctx.scaleBy(x: scale, y: -scale)
        let origin = layer.bounds.origin
        ctx.translateBy(x: -origin.x, y: -origin.y)
        layer.render(in: ctx)
        return ctx.makeImage()
    }
}

extension LoomLayer {
    fileprivate func redirectContents(_ value: AnyObject?) {
        guard let shader else { super.contents = value; return }
        shader.contents = value
        LoomShaders.contentsChanged()
    }

    fileprivate func redirectBackground(_ value: CGColor?) {
        guard let shader else { super.backgroundColor = value; return }
        shader.background = value
    }

    fileprivate func redirectBorder(_ value: CGFloat) {
        guard let shader else { super.borderWidth = value; return }
        shader.borderWidth = value
    }

    var paintHost: CALayer { shader?.source ?? self }

    var paintedContents: Any? { shader.map { $0.contents } ?? super.contents }

    func beginShading() -> LoomShaderState {
        if let s = shader { return s }
        let s = LoomShaderState(owner: self)
        (s.contents, s.background, s.borderWidth) = (super.contents, super.backgroundColor, super.borderWidth)
        for sub in sublayers ?? [] { s.source.addSublayer(sub) }
        s.source.frame = bounds
        shader = s
        (super.contents, super.backgroundColor, super.borderWidth) = (nil, nil, 0)
        LoomLayerRedirects.shade(self)
        return s
    }

    func endShading() {
        guard let s = shader else { return }
        shader = nil
        LoomLayerRedirects.unshade(self)
        s.metalLayer?.removeFromSuperlayer()
        s.stillLayer.removeFromSuperlayer()
        s.frameLayer.removeFromSuperlayer()
        s.dropStill()
        s.dropFrames()
        for sub in s.source.sublayers ?? [] { addSublayer(sub) }
        (super.contents, super.backgroundColor, super.borderWidth) = (s.contents, s.background, s.borderWidth)
        LoomShaderTicker.shared.remove(s)
    }
}

protocol LoomEffectHost: AnyObject {
    var hostView: LoomHost? { get }
    var root: CALayer { get }
    var scale: CGFloat { get }
    var theme: LoomTheme { get }
    var themeGeneration: Int { get }
    var trust: LoomTrust { get }
}

protocol LoomShaderHost: LoomEffectHost {
    var isPiece: Bool { get }
    var nativeKinds: Set<NodeKind> { get }
    var shaderLibrary: Int? { get set }
    var portableShaders: Set<String> { get set }
}

extension LoomShaderHost {
    func loadShaders(of document: Document, ready: @escaping () -> Void) {
        var meta = document.meta
        var shaders = LoomShaderCode.shaders(in: meta)
        let portableOnly = trust != .app || !LoomShaders.allowsDocumentPrograms
        if portableOnly {
            shaders = shaders.compactMap(LoomShaderCode.portable)
            meta["shaderLibrary"] = nil
        }
        portableShaders = trust == .app ? [] : Set(shaders.map(\.name))
        shaderLibrary = shaders.isEmpty || !LoomShaders.isAvailable ? nil : LoomShaders.library(for: meta, shaders: shaders, portableOnly: portableOnly, ready: ready)
    }

    func shadedFrameInRoot(_ l: CALayer, frame: CGRect) -> CGRect? {
        var x: CALayer? = l
        while let c = x, !(c is LoomShaderSource) { x = c.superlayer }
        guard let source = x as? LoomShaderSource, let owner = source.owner, owner.superlayer != nil else { return nil }
        let r = source === l ? frame : l.convert(frame, to: source)
        return (shadedFrameInRoot(owner, frame: owner.bounds).map { CGRect(origin: CGPoint(x: $0.minX + r.minX, y: $0.minY + r.minY), size: r.size) }) ?? owner.convert(r, to: root)
    }

    func bindShader(_ l: LoomLayer, _ kind: NodeKind, _ v: Value, packed: [Float]? = nil) {
        guard v != .null else { return l.endShading() }
        let spec = LoomShaderSpec(v), name = spec.name, trusted = trust == .app
        let library = trusted || portableShaders.contains(name) ? shaderLibrary : nil
        let hasTextures = spec.textures != .null, textures = hasTextures ? LoomShaderTextureSpec.list(spec.textures) : nil
        if hasTextures && (!trusted || textures == nil) { return l.endShading() }
        let software = LoomShaders.softwarePasses && LoomSoftwarePasses.accepts(v, name: name)
        guard !(l is ScrollLayer), !nativeKinds.contains(kind),
              trusted || LoomShaderCode.curated.contains(name) || portableShaders.contains(name),
              software || LoomShaders.isAvailable && !LoomShaders.shared.tripped.contains("\(library ?? 0):\(name)")
                && (spec.instances != .null ? LoomShaders.shared.instancePipeline(name, library: library, place: spec.place) : LoomShaders.shared.pipeline(name, library: library)) != nil
        else { return l.endShading() }
        let s = l.beginShading()
        if s.software != software { s.software = software; s.dropStill(); s.dropFrames() }
        #if DEBUG || LOOM_TEST_CLOCK
        if let clock = (hostView as? LoomView)?.frameClock, clock.manual { s.useManualTime(clock) }
        #endif
        s.library = library
        let sameHost = s.shaderHost === self
        if s.inputs?.specs != textures || (!sameHost && s.inputs != nil) {
            s.inputs = textures.map { LoomShaderTextures($0, state: s, replacing: sameHost ? s.inputs : nil) }
            s.invalidateInputs()
        }
        s.budget = trusted ? 0.008 : 0.002
        s.trusted = trusted
        s.host = hostView as? LoomView; s.shaderHost = self
        let curve = l.animating && !CATransaction.disableActions() ? l.curve : nil
        if !s.update(v, theme: theme, bounded: !trusted, pointer: l.surface?.pointer, curve: curve, uniforms: trusted ? packed : nil) { l.endShading() }
    }
}

final class LoomShaderTicker: NSObject {
    static let shared = LoomShaderTicker()
    private let states = LoomShaderSet()
    private var timer: Timer?
    private var link: LoomDisplayLink?
    private var observers: [NSObjectProtocol] = []
    private var displayMonitor: LoomEventMonitor?

    func add(_ s: LoomShaderState) {
        states.add(s)
        observe()
        wake()
    }

    func remove(_ s: LoomShaderState) {
        states.remove(s)
        if states.isEmpty {
            stop()
            unobserve()
        }
    }

    var isRunning: Bool { timer != nil || link != nil }

    private var systemPaused: Bool {
        ProcessInfo.processInfo.loomLowPowerMode || LoomMotionPreferences.reduceMotion
    }

    private func eligible(_ s: LoomShaderState) -> Bool {
        guard s.owner != nil, !systemPaused else { return false }
        if LoomShaders.ignoresVisibility { return true }
        return LoomLayerWindow.isShown(s.owner)
    }

    func wake() {
        guard !isRunning, states.all.contains(where: eligible) else { return }
        link = LoomPlatformScreens.main?.makeDisplayLink { [weak self] tick in self?.step(tick.timestamp) }
        if link == nil {
            let t = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in self?.step(CACurrentMediaTime()) }
            RunLoop.main.add(t, forMode: .common)
            timer = t
        }
    }

    private func stop() {
        timer?.invalidate()
        timer = nil
        link?.invalidate()
        link = nil
    }

    func step(_ now: Double) {
        var any = false
        var cap: Double? = 0
        autoreleasepool {
            LoomLayerTransaction.begin(animated: false)
            for s in states.all {
                if eligible(s) {
                    s.resume()
                    any = true
                    cap = s.maxFps > 0 ? cap.map { max($0, s.maxFps) } : nil
                    if s.maxFps > 0 {
                        guard now + 0.25 / s.maxFps >= s.nextTick else { continue }
                        s.nextTick = now + 1 / s.maxFps
                    }
                    s.tick()
                } else {
                    s.pause()
                }
            }
            LoomLayerTransaction.commit()
        }
        if !any { stop() } else { link?.setRate(cap.flatMap { $0 > 0 ? .steady(Float($0)) : nil }) }
    }

    private func observe() {
        guard observers.isEmpty else { return }
        let wakeUp: (Notification) -> Void = { [weak self] _ in self?.wake() }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: LoomWindowActivity.occlusionChange, object: nil, queue: .main, using: wakeUp))
        if #available(macOS 12.0, *) {
            observers.append(center.addObserver(forName: NSNotification.Name.NSProcessInfoPowerStateDidChange, object: nil, queue: .main, using: wakeUp))
        }
        displayMonitor = LoomView.input.onAccessibilityChange { [weak self] in self?.wake() }
    }

    private func unobserve() {
        for o in observers { NotificationCenter.default.removeObserver(o) }
        observers.removeAll()
        displayMonitor?.cancel()
        displayMonitor = nil
    }
}

extension LoomView {
    package var shaderLibraryKey: Int? { renderer.shaderLibrary }
}
