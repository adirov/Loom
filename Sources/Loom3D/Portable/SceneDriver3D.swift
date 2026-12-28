import Foundation
import LoomCore
import LoomGame
import LoomSIMD
import protocol LoomUI.LoomModelAssetSource

public final class SceneDriver3D {
    public enum GlyphStyle {
        case ascii(bold: Bool)
        case surface(weight: Int)
    }

    public typealias GlyphProvider = (_ text: String, _ width: Int, _ height: Int, _ style: GlyphStyle) -> [UInt8]?

    public static var maxScenes: Int { SceneRuntime3D.maxScenes }
    static let longestStep = 0.1

    let core = SceneRuntime3D()
    var scene: Scene3DModel { core.scene }
    let raster = SceneRaster3D()
    private(set) var panels: PanelPictures3D?
    private var asciiPass: AsciiPass3D?
    public var glyphProvider: GlyphProvider? {
        get { raster.glyphProvider }
        set {
            raster.glyphProvider = newValue
            asciiPass = nil
            needsDraw = true
        }
    }

    public var glyphMask: SceneGlyph3D? {
        get { raster.glyphMask }
        set {
            raster.glyphMask = newValue
            asciiPass = nil
            needsDraw = true
        }
    }
    private var sprites: [String: SceneSprite3D] = [:]
    private var elements: [String: SceneSprite3D] = [:]
    private var imageMaterials: [Node3D] = []
    private let tick: ((Double) -> Void)?
    private var primary = true
    private var handle: (String, [Value]) -> Void = { _, _ in }
    var physics: ScenePhysics? { core.physics }
    var game: Scene3DGame { core.game }
    var camera: SceneCamera3D { core.config.camera }
    private(set) var view = SceneView3D()
    private(set) var looked: (eye: F3, target: F3)?
    private var stirred = false
    private var unseen = 0.0
    private var needsUpdate = true
    private var commandsPending = false
    public internal(set) var needsDraw = true
    public var modelsArrived: (() -> Void)?
    public private(set) var drawMs = 0.0
    public var hoverPaused: Bool { core.config.hoverPaused }

    public init(trust: LoomTrust, materials: [String: LoomShaderProgram] = [:], models: LoomModelAssetSource? = nil, tick: ((Double) -> Void)? = nil) {
        self.tick = tick
        scene.settlesPanels = true
        scene.portableMaterials = materials
        core.configure(trust: trust, allowsPhysics: trust == .app || models == nil)
        if let models {
            scene.modelResolver = { ModelLibrary.asset(named: $0, from: models, trust: $1) }
        } else {
            let requests = ModelRequests3D { [weak self] in
                guard let self, let container = core.container, scene.refreshPendingModels() else { return }
                sync(container, primary: primary)
                modelsArrived?()
            }
            scene.modelResolver = { requests.asset(named: $0, trust: $1) }
        }
    }

    public convenience init(trust: LoomTrust, materials: [String: LoomShaderProgram] = [:], models: LoomModelAssetSource? = nil,
                            handlers: Set<String>, animationEventParameters: Int = 1, handle: @escaping (String, [Value]) -> Void) {
        self.init(trust: trust, materials: materials, models: models, tick: handlers.contains("tick") ? { handle("tick", [.double($0)]) } : nil)
        core.configureHandlers(handlers, animationEventParameters: animationEventParameters)
        self.handle = handle
    }

    public static func installingPhysics(in libraries: LoomLibraries, for document: Document,
                                         scenes: @escaping () -> [SceneDriver3D], redraw: @escaping () -> Void) -> LoomLibraries {
        let actions = ScenePhysics.actionNames.union(Scene3DGame.actionNames), queries = ScenePhysics.queryNames.union(Scene3DGame.queryNames)
        let names = document.functions.filter { actions.contains($0) || queries.contains($0) }
        guard !names.isEmpty else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        func target(_ name: String, _ args: [Value]) -> SceneDriver3D? {
            SceneRuntime3D.selectTarget(for: name, args, in: scenes(), scene: \.scene)
        }
        for name in names {
            if actions.contains(name), result.function(name, kind: .action) != nil {
                result.implementAction(name) { args, _ in
                    if target(name, args)?.perform(name, args) == true { redraw() }
                }
            } else if queries.contains(name), result.function(name, kind: .pure) != nil {
                result.implement(name) { args in
                    guard let driver = target(name, args) else { return ScenePhysics.emptyQuery(name) }
                    return driver.answer(name, args)
                }
            }
        }
        return result
    }

    public static func materials(in document: Document) -> [String: LoomShaderProgram] {
        var out: [String: LoomShaderProgram] = [:]
        for info in LoomShaderCode.shaders(in: document.meta) {
            if let program = LoomShaderCode.program(info), [.material, .instance, .place].contains(program.kind) { out[info.name] = program }
        }
        return out
    }

    public static func applies(to document: Document) -> Bool { document.uses(.scene3d) }
    public static func containers(in root: Element, keeping primary: Element? = nil, limit: Int = maxScenes) -> [Element] { SceneRuntime3D.containers(in: root, keeping: primary, limit: limit) }
    public static func holdsPanels(_ document: Document) -> Bool { SceneRuntime3D.holdsPanels(document) }

    public var wantsClock: Bool { scene.hasTerrainWork || raster.isRough || runs }

    public var movesAlone: Bool { !(ticks && core.config.ticks) && physics == nil && panels == nil && elements.isEmpty && !scene.hasTerrainWork && core.handlers.isDisjoint(with: ["animationEvent", "hover3d"]) }

    private var runs: Bool {
        !core.config.paused && (ticks && core.config.ticks || isLively || wantsPhysics || view.linear && scene.picturesSlide)
    }

    private var isLively: Bool {
        core.isSceneLively || stirred || animatingSprites || raster.animatesGrass || raster.animatesClouds || (glyphProvider != nil && core.isAsciiAnimating) || liveGlyphs || drawsParticles
    }

    private var drawsParticles: Bool { glyphProvider != nil && !view.linear && scene.particlesActive }

    private var animatingSprites: Bool {
        !sprites.isEmpty && scene.emitterNodes.contains { node in
            guard node.shown, let emitter = node.emitter, emitter.isActive else { return false }
            return sprites[emitter.spec.image] != nil
        }
    }

    private var liveGlyphs: Bool {
        guard glyphProvider != nil, !view.linear, core.config.effectiveAscii == nil else { return false }
        if scene.hasWater, scene.nodes.contains(where: { $0.visible && $0.shown && $0.glyphIndex >= 0 && $0.glyph?.water == true }) { return true }
        return scene.shimmering && scene.liveNodes.contains { node in
            guard node.visible, node.shown, let glyph = node.glyph, !glyph.water else { return false }
            return glyph.live.rate > 0 || glyph.variants.contains { $0.glyph.live.rate > 0 }
        }
    }

    var viewport: CGSize { core.size }

    public var holdsPanels: Bool {
        get { panels != nil }
        set {
            guard newValue != holdsPanels else { return }
            panels = newValue ? PanelPictures3D() : nil
            needsDraw = true
        }
    }
    public var ticks: Bool { primary && tick != nil }
    public var pixels: [UInt8] { asciiPass?.pixels ?? raster.pixels }
    public var width: Int { asciiPass?.width ?? raster.width }
    public var height: Int { asciiPass?.height ?? raster.height }

    public func sync(_ element: Element, primary: Bool = true, viewport: CGSize? = nil) {
        if let viewport { element.place(viewport) }
        if self.primary != primary {
            (self.primary, core.lastTick) = (primary, scene.time)
            if let physics { applyTiming(physics) }
        }
        let step = core.sync(element, configure: configure, syncPhysics: syncPhysics)
        if step.synced { needsUpdate = true }
        if step.needsDraw { needsDraw = true }
        if scene.batchesDirty { scene.rebuildBatches() }
        if step.changed, !scene.swayNodes.isEmpty { stirred = true }
        core.dispatchModelEvents(handle)
    }

    private func configure(_ value: Value) {
        core.applyConfig(value, trust: scene.trust) { applyTiming($0) }
        let config = core.config
        view.background = config.background
        view.fogColor = Scene3DModel.rgb(config.resolvedFogColor)
        view.fog = config.fog
        view.triangles = scene.limits.triangles
        view.shadows = config.shadows
        view.linear = config.linear
        view.atmosphere = config.effectiveAtmosphere
        if config.effectiveAscii == nil { asciiPass = nil }
        view.frost = config.frost
        view.wetness = config.wetness
        view.vignette = config.effectiveVignette
        needsDraw = true
    }

    private var fixedTicks: Bool { primary && core.handlers.contains("fixedTick") && !game.budget.frozen }

    private var wantsPhysics: Bool {
        guard let physics, !physics.clock.paused, physics.clock.timeScale > 0, !physics.world.watchdog.paused else { return false }
        return core.physicsAwake || fixedTicks || !physics.navAgents.isEmpty
    }

    private func applyTiming(_ ph: ScenePhysics) {
        core.configureTiming(ph, trust: scene.trust, fixedTicking: fixedTicks, handle: handle)
    }

    private func syncPhysics() {
        core.syncPhysics(trust: scene.trust, fixedTicking: fixedTicks) { applyTiming($0) }
    }

    func updateWorld() {
        guard needsUpdate || commandsPending else { return }
        stirred = stirred || scene.swaying
        scene.update()
        needsUpdate = false
        commandsPending = false
    }

    private func worldQuery(_ name: String, _ args: [Value]) -> Value {
        var projection = view.viewProj
        if name == "g3d.jointPosition" && needsUpdate || commandsPending && !wantsClock { updateWorld() }
        if name == "g3d.pick", needsDraw {
            updateWorld()
            projection = cameraProjection(after: unseen, drawing: false)
        }
        return scene.worldQuery(name, args, size: core.size, viewProj: projection)
    }

    private func answer(_ name: String, _ args: [Value]) -> Value {
        core.answer(name, args, trust: scene.trust) { worldQuery($0, $1) }
    }

    func queryGame(_ name: String, _ args: [Value]) -> Value? {
        game.query(name, args, in: scene, trust: scene.trust, now: ProcessInfo.processInfo.systemUptime)
    }

    @discardableResult
    func perform(_ name: String, _ args: [Value]) -> Bool {
        let result = core.perform(name, args, beforeSculpt: { updateWorld() }, beforeModel: { if needsUpdate { updateWorld() } })
        guard result.handled else { return false }
        if result.pending { commandsPending = true }
        needsDraw = true
        return true
    }

    public func advance(_ elapsed: Double) {
        if scene.hasTerrainWork, !mesh() { return }
        guard !core.config.paused, runs || needsDraw || !raster.isRough else { return }
        let step = min(max(elapsed.isFinite ? elapsed : 0, 0), Self.longestStep)
        needsDraw = needsDraw || isLively
        if view.linear, scene.picturesMove(from: scene.time, to: scene.time + step) { needsDraw = true }
        unseen += step
        if step > 0 { stirred = false }
        if core.advanceScene(step, stepPhysics: wantsPhysics) { needsDraw = true }
        needsUpdate = false
        commandsPending = false
        needsDraw = needsDraw || isLively
        defer {
            core.dispatchModelEvents(handle)
            core.dispatchPhysicsEvents(handle)
        }
        guard primary, core.config.ticks, let tick, let passed = core.nextTickElapsed() else { return }
        tick((passed * 10_000).rounded() / 10_000)
    }

    @discardableResult
    private func mesh() -> Bool {
        guard core.stepTerrain(syncPhysics: syncPhysics) else { return false }
        (needsUpdate, needsDraw) = (true, true)
        return true
    }

    public func finishTerrain(within seconds: Double) {
        let deadline = Date().addingTimeInterval(seconds)
        while scene.hasTerrainWork, Date() < deadline {
            mesh()
            if scene.hasTerrainWork { Thread.sleep(forTimeInterval: 0.001) }
        }
    }

    private func releaseTextures() {
        sprites.removeAll()
        elements.removeAll()
        imageMaterials.removeAll()
        guard !scene.materialTextures.isEmpty else { return }
        for node in scene.nodes { node.materialInputs = nil }
        scene.materialTextures.removeAll()
        scene.materialSourcesDirty = true
    }

    private func updateSprites(_ sprite: (String) -> SceneSprite3D?, element: (String) -> SceneSprite3D?) {
        guard scene.trust == .app, scene.usesMaterialShaders || !scene.emitterNodes.isEmpty || !sprites.isEmpty || !elements.isEmpty else { return }
        let changed = scene.materialSourcesDirty
        if changed { imageMaterials.removeAll(keepingCapacity: true) }
        scene.syncMaterialInputs(source: { node in
            guard node.kind == .mesh || node.kind == .voxels, let shader = node.materialShader,
                  scene.portableMaterials[shader.name] != nil else { return nil }
            return node.materialSource
        }) { value in
            RasterMaterialInputs3D(value) { [weak self] in self?.needsDraw = true }
        }
        if changed {
            for node in scene.nodes where (node.materialInputs as? RasterMaterialInputs3D)?.hasImages == true {
                imageMaterials.append(node)
            }
        }
        var active: [String: SceneSprite3D] = [:]
        var seen: Set<String> = []
        func load(_ name: String) -> SceneSprite3D? {
            guard !name.isEmpty, seen.insert(name).inserted else { return active[name] }
            guard let image = sprite(name) else { return nil }
            active[name] = image
            if sprites[name] !== image { needsDraw = true }
            return image
        }
        var views: [String: SceneSprite3D] = [:]
        func show(_ id: String) -> SceneSprite3D? {
            guard let image = views[id] ?? element(id) else { return nil }
            views[id] = image
            if elements[id] !== image { needsDraw = true }
            return image
        }
        for node in scene.emitterNodes where node.shown {
            guard let emitter = node.emitter, emitter.isActive || !emitter.particles.isEmpty else { continue }
            _ = load(emitter.spec.image)
        }
        if view.linear {
            for node in scene.nodes where node.shown {
                guard let gloss = node.gloss else { continue }
                for map in [gloss.texture, gloss.emissive] { _ = load(map.picture?.asset ?? "") }
            }
        } else {
            for node in imageMaterials where node.shown {
                (node.materialInputs as? RasterMaterialInputs3D)?.loadImages(load, element: show)
            }
        }
        if sprites.count != active.count || elements.count != views.count { needsDraw = true }
        (sprites, elements) = (active, views)
    }

    @discardableResult
    public func draw(width: Int, height: Int, element: (String) -> SceneSprite3D? = { _ in nil }, sprite: (String) -> SceneSprite3D? = { _ in nil }) -> Bool {
        let allowed = 1...SceneRaster3D.maxSide
        guard core.size.width >= 1, core.size.height >= 1, allowed.contains(width), allowed.contains(height) else { return false }
        let start = DispatchTime.now().uptimeNanoseconds
        scene.scale = min(Float(width) / Float(core.size.width), Float(height) / Float(core.size.height))
        defer { core.dispatchModelEvents(handle) }
        updateWorld()
        if core.config.effectiveAscii != nil && glyphProvider != nil { releaseTextures() } else { updateSprites(sprite, element: element) }
        if width == self.width, height == self.height, !pixels.isEmpty, !needsDraw, !raster.isRough { return false }
        let sharpens = !needsDraw && width == self.width && height == self.height
        if scene.hasGrass || drawsParticles || !scene.swayNodes.isEmpty || !scene.liveNodes.isEmpty || view.atmosphere.casts {
            view.phases.advance(scene, gust: core.config.gust, cloudSpeed: view.atmosphere.cloudSpeed)
            scene.gust = Float(view.phases.gust)
        }
        view.viewProj = cameraProjection(after: unseen, drawing: true)
        unseen = 0
        let quads = panels?.quads(scene) ?? []
        if let ascii = core.config.effectiveAscii, let glyphMask {
            let pass = asciiPass ?? AsciiPass3D()
            let scale = min(Float(width) / Float(core.size.width), Float(height) / Float(core.size.height))
            guard pass.draw(scene, view, raster, config: ascii, fogColor: core.config.resolvedFogColor,
                            width: width, height: height, scale: scale, mask: glyphMask, panels: quads) else { return false }
            asciiPass = pass
        } else {
            guard raster.draw(scene, view, width: width, height: height, panels: quads, sprites: sprites, points: SIMD2(Float(core.size.width), Float(core.size.height)), sharpens: sharpens) else { return false }
        }
        needsDraw = false
        drawMs = Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6
        return true
    }

    private func cameraProjection(after elapsed: Double, drawing: Bool) -> M4 {
        let frame = core.project(after: elapsed, drawing: drawing, shadowsEnabled: true)
        guard drawing else { return frame.viewProj }
        view.lighting = frame.lighting ?? SceneLighting3D([])
        view.shadow = frame.shadow
        view.eye = frame.eye
        looked = (frame.eye, frame.target)
        view.right = frame.right
        view.up = frame.up
        return frame.viewProj
    }

    public func release() {
        releaseTextures()
        raster.release()
        view.lighting = SceneLighting3D([])
        asciiPass = nil
        panels?.release()
        needsDraw = true
    }

    public var bufferBytes: Int { raster.bytes + (asciiPass?.bytes ?? 0) + (panels?.bytes ?? 0) }

    public func tapArguments(at point: CGPoint) -> [Value]? { core.tapArguments(at: point, viewProj: view.viewProj) }

    public static let nothingHovered = SceneRuntime3D.nothingHovered

    public func hoverArguments(at point: CGPoint) -> [Value] { core.hoverArguments(at: point, viewProj: view.viewProj) }

    public func press(at point: CGPoint, local: CGPoint, canTap: Bool) -> Bool {
        let result = core.press(at: point, local: local, viewProj: view.viewProj, canTap: canTap)
        if result == .grabbed { needsDraw = true }
        return result != .ignored
    }

    @discardableResult
    public func drag(to point: CGPoint, local: CGPoint?) -> Bool {
        guard core.drag(to: point, local: local, viewProj: view.viewProj) else { return false }
        needsDraw = true
        return true
    }

    public func release(at point: CGPoint?, tapLocal: (CGPoint) -> CGPoint? = { _ in nil }) -> (tap: [Value]?, endedGrab: Bool) {
        let result = core.release(at: point, viewProj: view.viewProj, tapLocal: tapLocal)
        if result.endedGrab { needsDraw = true }
        return (result.tap, result.endedGrab)
    }

    public func updateHover(blocked: Bool, local: () -> CGPoint?) -> [Value]? { core.updateHover(viewProj: view.viewProj, blocked: blocked, local: local) }
}
