import Foundation
import LoomSIMD
import LoomCore
import LoomUI
import Loom3DPhysics
import LoomModelPayload
import LoomGame

public extension Loom3D {
    private static var installed = false

    static func install() {
        guard !installed else { return }
        installed = true
        LoomPlugins.register { view, document in
            LoomScenePlugin.applies(to: document) ? LoomScenePlugin(view: view) : nil
        }
        for f in LoomStandardLibrary.g3d.functions {
            let name = f.name
            switch f.kind {
            case .action:
                LoomStandardLibrary.pluginActions[name] = { args, call in
                    guard let view = call.origin as? LoomView, let p = view.plugin(LoomScenePlugin.self) else { return }
                    p.perform(name, args)
                }
            default:
                LoomStandardLibrary.scopedPluginQueries[name] = { args, origin in
                    (origin as? LoomView)?.plugin(LoomScenePlugin.self)?.query(name, args) ?? .null
                }
            }
        }
    }

    static var headless = false
}

public struct LoomSceneStats {
    public var nodes = 0, frames = 0, draws = 0, ticks = 0, lastFrameMs: Double = 0, maxFrameMs: Double = 0
    public var totalFrameMs: Double = 0, gpuMs: Double = 0, drawCalls = 0, instances = 0, triangles = 0
    public var culled = 0, skipped = 0
    public var drawableBytes = 0, drawableWaitMs: Double = 0, panelTextureBytes = 0
    public var running = false, paused = false, metal = false
}

public final class LoomScenePlugin: LoomPage3D {
    package let usesPageScene: Bool
    typealias Camera = SceneCamera3D

    public static func applies(to document: Document) -> Bool { document.uses(.scene3d) }

    weak var view: LoomView?
    private(set) var legacyScene: SceneRuntime3D?
    var core: SceneRuntime3D {
        if let legacyScene { return legacyScene }
        let core = SceneRuntime3D()
        legacyScene = core
        guard let view else { return core }
        core.configureHandlers(of: view.runtime.document)
        handlesTick = index == 0 && core.handlers.contains("tick")
        core.game.fixedTicking = index == 0 && core.handlers.contains("fixedTick")
        core.configure(trust: view.trust, allowsPhysics: view.trust == .app || view.models == nil)
        core.scene.modelResolver = { [weak self] name, trust in self?.resolveModel(named: name, trust: trust) }
        return core
    }
    public var scene: Scene3DModel { core.scene }
    public internal(set) var container: Element? { get { legacyScene?.container } set { core.container = newValue } }
    var config: SceneConfig3D { get { core.config } set { core.config = newValue } }
    var tiltShift: TiltShift3D?
    var configValue: Value { get { core.configValue } set { core.configValue = newValue } }
    lazy var renderer: SceneRenderer? = Loom3D.headless ? nil : SceneRenderer()
    let hostStorage = ScenePluginHostStorage()
    var triedMetal = false, stopFrames: (() -> Void)?
    var handlers: Set<String> { get { core.handlers } set { core.handlers = newValue } }
    private var handlesTick = false
    var ticking: Bool { handlesTick && config.ticks }
    var asciiAnimating: Bool { core.isAsciiAnimating }
    var hoverPoint: CGPoint?, slowFrames = 0, needsDraw = true, skippedFrames: UInt32 = 0
    static let sustainedSkips = 8
    var followSettled: Bool { game.followSettled }
    let gameKeys: LoomGameKeys
    var focused = false, uniforms = Uniforms3D(), planes: [F4] = Array(repeating: F4(0, 0, 0, 0), count: 6)
    var viewProj = M4(diagonal: F4(1, 1, 1, 1)), eye = F3(0, 0, 0), lookTarget = F3(0, 0, -1)
    var size: CGSize { get { core.size } set { core.size = newValue } }
    var physics: ScenePhysics? { get { core.physics } set { core.physics = newValue } }
    var physicsAwake: Bool { get { core.physicsAwake } set { core.physicsAwake = newValue } }
    var game: Scene3DGame { core.game }
    private lazy var requestedModels = ModelRequests3D { [weak self] in
        guard let self else { return }
        for scene in [self] + self.extras where scene.scene.refreshPendingModels() {
            scene.needsDraw = true
            scene.schedule()
        }
    }
    public var physicsStats: ScenePhysicsStats? { physics?.stats }
    public internal(set) var stats = LoomSceneStats()
    public var onFrame: ((LoomSceneStats) -> Void)?
    static let slowFramesToPause = 30

    let usesPanels: Bool, index: Int, hostsSeveralScenes: Bool
    private(set) var extras: [LoomScenePlugin] = []
    private weak var group: LoomScenePlugin?
    private weak var pressedScene: LoomScenePlugin?
    public static var maxScenes: Int { SceneRuntime3D.maxScenes }
    var placements: [ObjectIdentifier: PanelPlacement] = [:], panelTextures: [ObjectIdentifier: PanelTexture] = [:]
    var panelRastersDeferred = false, panelsBehind = false
    public var needs: LoomPluginNeeds { usesPanels ? [.transforms, .hitMapping] : [] }
    public var transformOrder: Int { 200 }

    init(view: LoomView, index: Int = 0) {
        self.view = view
        self.index = index
        let doc = view.runtime.document
#if os(macOS)
        let nativeSceneAvailable = !Loom3D.headless
#else
        let nativeSceneAvailable = false
#endif
        usesPageScene = view.presentsPageScenes && (view.trust == .app || !doc.uses(.panel3d)) &&
            !doc.handlers.contains { $0.name == "animationEvent" } &&
            !LoomSceneDocument.routesToNativeMetal(doc, nativeSceneAvailable: nativeSceneAvailable)
        usesPanels = !usesPageScene && index == 0 && doc.uses(.panel3d)
        hostsSeveralScenes = !usesPageScene && index == 0 && LoomSceneDocument.hostsSeveralScenes(doc)
        gameKeys = LoomGameKeys(doc, hearsKeyUp: false)
        if !usesPageScene { _ = core }
        if usesPanels {
            LoomPanelContents.watch()
            hostStorage.panelContentsObserver = NotificationCenter.default.addObserver(forName: LoomPanelContents.changed, object: nil, queue: .main) { [weak self] _ in
                self?.panelContentsChanged()
            }
        }
    }

    package func sceneModel(_ name: String, _ complete: @escaping (Data?) -> Void) {
        guard let view else { return complete(nil) }
        if let source = view.models { return complete(source.modelPayloadData(named: name)) }
        guard view.trust == .app else { return complete(nil) }
        if let data = ModelLibrary.payload(name) { complete(data) } else { Loom3D.modelLoader?(name, complete) }
    }

    private func resolveModel(named name: String, trust: LoomTrust) -> Model3DAsset? {
        if let lead = group { return lead.resolveModel(named: name, trust: trust) }
        if let source = view?.models { return ModelLibrary.asset(named: name, from: source, trust: trust) }
        return requestedModels.asset(named: name, trust: trust)
    }

    public static func hostsSeveralScenes(_ document: Document) -> Bool { LoomSceneDocument.hostsSeveralScenes(document) }
    public static func pluginEngine190Feature(_ document: Document) -> String? { LoomSceneDocument.pluginEngine190Feature(document) }

    static let releaseHiddenAfter: Double = 3
    static var trimModelsAfter: Double = 10
    private(set) static var liveScenes = 0
    private static var trimModels: DispatchWorkItem?
    private var countsAsLive = false

    func enterLive() {
        guard !countsAsLive else { return }
        countsAsLive = true
        Self.liveScenes += 1
        Self.trimModels?.cancel()
        Self.trimModels = nil
    }

    private func leaveLive() {
        guard countsAsLive else { return }
        countsAsLive = false
        Self.liveScenes -= 1
        guard Self.liveScenes == 0 else { return }
        let work = DispatchWorkItem { if LoomScenePlugin.liveScenes == 0 { ModelLibrary.clearCache() } }
        Self.trimModels = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.trimModelsAfter, execute: work)
    }
    public func detach(_ view: LoomView) {
        for extra in extras { extra.detach(view) }
        extras = []
        leaveLive()
        stopObservingWindow()
        stop()
        legacyScene?.physics?.removeAll()
        legacyScene?.physics = nil
        if triedMetal { removeLayers() }
    }

    deinit {
        leaveLive()
        stopFrames?()
    }

    public func didRender(_ view: LoomView) {
        if usesPageScene && view.presentsPageScenes { return }
        let found = view.runtime.root.map {
            SceneRuntime3D.containers(in: $0, keeping: container, limit: hostsSeveralScenes ? Self.maxScenes : 1)
        } ?? []
        guard let primary = found.first else {
            container = nil
            stop()
            if !extras.isEmpty { syncExtras(view, []) }
            return
        }
        bind(primary, view)
        if hostsSeveralScenes { syncExtras(view, Array(found.dropFirst())) }
    }

    public func didPlace(_ element: Element) {
        guard let scene = ([self] + extras).first(where: { $0.container === element }) else { return }
        scene.attachLayer(element)
        scene.updateBackdrop()
    }

    func syncExtras(_ view: LoomView, _ found: [Element]) {
        var spare = extras
        var next: [LoomScenePlugin] = []
        for c in found {
            if let i = spare.firstIndex(where: { $0.container === c }) {
                next.append(spare.remove(at: i))
            } else {
                let extra = LoomScenePlugin(view: view, index: 1)
                extra.group = self
                extra.windowChanged(view)
                next.append(extra)
            }
        }
        for gone in spare { gone.detach(view) }
        extras = next
        for (extra, c) in zip(next, found) { extra.bind(c, view) }
    }

    private var materialSource: Value?

    func bind(_ c: Element, _ view: LoomView) {
        scene.trust = view.trust
        let shaders = view.trust == .app ? nil : view.runtime.document.meta["shaders"]
        if shaders != materialSource {
            materialSource = shaders
            scene.portableMaterials = shaders == nil ? [:] : SceneDriver3D.materials(in: view.runtime.document)
        }
        scene.limits = SceneLimits.forTrust(view.trust)
        attachLayer(c)
        let step = core.sync(c, configure: { value in
            let camera = config.camera
            applyConfig(value)
            if config.camera != camera { noteInteraction() }
        }, syncPhysics: syncPhysics)
        if step.needsDraw { needsDraw = true }
        if scene.usesMaterialShaders { syncMaterialTextures(view) }
        if scene.hasTerrainWork { renderer?.metal.prepareTerrainPipeline() }
        if usesPanels {
            markTouchedPanels(view)
            if panelTextures.values.contains(where: { $0.dirty }) { needsDraw = true }
        }
        focusIfNeeded(view)
        core.dispatchModelEvents { _ = view.handle($0, $1) }
        schedule()
    }

    func syncMaterialTextures(_ view: LoomView) {
        scene.shaderLibrary = view.shaderLibraryKey
        scene.scale = Float(windowScale(view))
        scene.syncMaterialInputs(source: { $0.materialSource }) { value in
            LoomMaterialTextures(value, view: view, element: container, changed: { [weak self] in
                self?.needsDraw = true
                self?.schedule()
            })
        }
    }

    func applyConfig(_ v: Value) {
        tiltShift = TiltShift3D(v.asRecord?["tiltShift"])
        core.applyConfig(v, trust: view?.trust ?? .untrusted, ambientFps: Self.ambientFps) { applyTiming($0) }
        stats.paused = config.paused
        slowFrames = 0
        needsDraw = true
    }

    func applyTiming(_ ph: ScenePhysics) {
        core.configureTiming(ph, trust: view?.trust ?? .untrusted, fixedTicking: game.fixedTicking,
                             handle: { [weak self] name, args in _ = self?.view?.handle(name, args) },
                             onFreeze: { NSLog("Loom3D: %@", $0) },
                             beforeTick: { [weak self] in self?.needsDraw = false },
                             afterTick: { [weak self] in if let self, self.needsDraw { self.scene.update() } })
    }

    var wantsClock: Bool {
        guard slowFrames < Self.slowFramesToPause else { return false }
        return scene.hasTerrainWork || !config.paused && (core.isSceneLively || ticking || game.fixedTicking || panelAnimating || physicsAwake || core.isAsciiAnimating || scene.swayingGrass || scene.hasWater || scene.shimmering || scene.particlesActive || scene.emittersActive || scene.dust.alive(at: scene.time) || renderer?.resourcesPending == true || scene.picturesSlide)
    }

    static let ambientFps: Double = 60
    static let ambientAfter: Double = 1.5
    var lastInteraction: Double = 0
    private(set) var clockFps: Double = 0
    private var lastTickAt: Double = 0

    var wantsFullRate: Bool {
        let input = ScenePluginPolicy.isInputActive(now: mediaTime(), lastInteraction: lastInteraction, ambientAfter: Self.ambientAfter, pressing: core.pressing, hasKeysDown: gameKeys.hasTaken, gesture: view?.pointerGestureActive ?? false)
        return ScenePluginPolicy.wantsFullRate(input: input, pending: scene.hasTerrainWork || renderer?.resourcesPending == true, idleFps: config.idleFps,
                                               motion: !followSettled || physicsAwake || game.fixedTicking || ticking || panelAnimating || !(physics?.navAgents.isEmpty ?? true))
    }

    var targetFps: Double {
        ScenePluginPolicy.targetFps(fullRate: wantsFullRate, idleFps: config.idleFps, ambientFps: Self.ambientFps)
    }

    func noteInteraction() {
        lastInteraction = mediaTime()
        if clockFps != 0 { resubscribe() }
    }

    func resubscribe() {
        guard let view, let previous = stopFrames else { return }
        clockFps = targetFps
        stopFrames = view.loomFrames(maxFps: clockFps) { [weak self] dt in self?.tick(dt) }
        previous()
    }

    func syncPhysics() {
        guard let view else { scene.bodiesChanged = false; return }
        core.syncPhysics(trust: view.trust, fixedTicking: game.fixedTicking) { applyTiming($0) }
    }

    func schedule() {
        guard let view else { return }
        if wantsClock {
            if stopFrames == nil {
                stats.running = true
                clockFps = targetFps
                stopFrames = view.loomFrames(maxFps: clockFps) { [weak self] dt in self?.tick(dt) }
            }
        } else {
            stop()
            if needsDraw && slowFrames < Self.slowFramesToPause {
                render(dt: 0)
                if !followSettled && wantsClock { schedule() }
            } else if needsDraw && usesPanels {
                placePausedPanels()
            }
        }
    }

    func stop() {
        stopFrames?()
        stopFrames = nil
        stats.running = false
    }

    public func tick(_ dt: Double) {
        guard let view, slowFrames < Self.slowFramesToPause else { stop(); return }
        stats.drawableWaitMs = 0
        let t0 = DispatchTime.now().uptimeNanoseconds
        let now = mediaTime()
        let gap = dt <= 0 && lastTickAt > 0 ? now - lastTickAt : dt
        lastTickAt = now
        let step = min(max(gap, 0), 0.1)
        if scene.hasTerrainWork {
            guard core.stepTerrain(syncPhysics: syncPhysics) else { return }
            needsDraw = true
        }
        if config.paused {
            if needsDraw { render(dt: 0) }
            if !scene.hasTerrainWork { stop() }
            return
        }
        core.advanceScene(step, stepPhysics: physicsAwake || game.fixedTicking || !(physics?.navAgents.isEmpty ?? true))
        if ticking, let elapsed = core.nextTickElapsed() {
            stats.ticks += 1
            needsDraw = false
            view.handleTick(elapsed)
            if needsDraw { scene.update() }
        }
        core.dispatchModelEvents { _ = view.handle($0, $1) }
        render(dt: step, updated: true)
        core.dispatchPhysicsEvents { _ = view.handle($0, $1) }
        let ms = max(0, Double(DispatchTime.now().uptimeNanoseconds - t0) / 1e6 - (renderer?.stats.drawableWaitMs ?? 0))
        stats.frames += 1
        stats.lastFrameMs = ms
        stats.maxFrameMs = max(stats.maxFrameMs, ms)
        stats.totalFrameMs += ms
        if ms > scene.limits.frameBudgetMs * LoomScenePlugin.unoptimizedSlowdown {
            slowFrames += 1
            if slowFrames >= LoomScenePlugin.slowFramesToPause {
                config.paused = true
                stats.paused = true
                stop()
                return
            }
        } else {
            slowFrames = 0
        }
        onFrame?(stats)
        if !wantsClock {
            stop()
        } else if targetFps != clockFps {
            resubscribe()
        }
    }

    func updateCamera(dt: Double) {
        let frame = core.project(after: dt, drawing: true, shadowsEnabled: renderer != nil)
        viewProj = frame.viewProj
        eye = frame.eye
        lookTarget = frame.target
        for i in 0..<6 { planes[i] = frame.planes[i] }
        uniforms.viewProj = viewProj
        uniforms.camPos = F4(frame.eye, 1)
        var ripples = 0
        for id in scene.rippleIds {
            guard let n = scene.node(id), n.shown else { continue }
            let p = F4(n.worldPosition, 1)
            switch ripples {
            case 0: uniforms.ripples.0 = p
            case 1: uniforms.ripples.1 = p
            case 2: uniforms.ripples.2 = p
            default: uniforms.ripples.3 = p
            }
            ripples += 1
        }
        var pushers = SIMD16<Float>()
        for (k, p) in scene.grassPushers.enumerated() {
            guard let n = scene.node(p.id), n.shown else { continue }
            let w = n.worldPosition
            pushers[k * 4] = w.x; pushers[k * 4 + 1] = w.y; pushers[k * 4 + 2] = w.z; pushers[k * 4 + 3] = p.radius
        }
        uniforms.pushers = pushers
        phases.advance(scene, gust: config.gust, cloudSpeed: config.atmosphere.cloudSpeed)
        let windDir = phases.direction
        scene.gust = Float(phases.gust)
        var rings: Float = 0
        for n in scene.particleNodes where n.shown { rings = max(rings, n.particles?.rings ?? 0) }
        uniforms.wind = F4(windDir.x, windDir.z, Float(phases.wind), rings)
        uniforms.weather = F4(config.atmosphere.mist, config.frost, Float(phases.gust), config.wetness)
        uniforms.clouds = config.atmosphere.clouds
        uniforms.cloudDrift = F4(Float(phases.clouds.x), Float(phases.clouds.y), 0, 0)
        let gustWraps = (phases.gustTurns / Self.clockWrap).rounded(.down)
        uniforms.phases = F4(Float((scene.time / Self.clockWrap).rounded(.down)), Float(gustWraps), Float(phases.gustTurns - gustWraps * Self.clockWrap), Float(phases.sway))
        uniforms.camRight = F4(frame.right, 0)
        uniforms.camUp = F4(frame.up, 0)
        let lights = frame.lighting ?? SceneLighting3D([])
        if config.effectiveContactShadows { uniforms.occluders = lights.contacts.packed }
        uniforms.clock = F4(Float(scene.time.truncatingRemainder(dividingBy: Self.clockWrap)), config.effectiveVignette, Float(ripples), Float(lights.contacts.count))
        uniforms.lightDir = F4(lights.direction, frame.shadow != nil ? 1 : 0)
        uniforms.lightColor = F4(lights.color, 0)
        uniforms.ambient = F4(lights.ambient, Float(lights.points))
        uniforms.pointPos = lights.pointPos
        uniforms.pointColor = lights.pointColor
        uniforms.fogColor = F4(Scene3DModel.rgb(config.resolvedFogColor), 1)
        if let (near, far) = config.fog {
            uniforms.fog = F4(near, far, 1, Float(SceneShadows3D.mapSize))
        } else {
            uniforms.fog = F4(0, 0, 0, Float(SceneShadows3D.mapSize))
        }
        if let fit = frame.shadow {
            uniforms.lightViewProj = fit.matrix
            uniforms.shadow = F4(fit.texel, fit.bias, config.shadows.strength, config.shadows.ambient)
        } else {
            uniforms.shadow = F4(0, 0, config.shadows.strength, 1)
        }
    }

    static let clockWrap = ScenePhases3D.clockWrap
    var phases = ScenePhases3D()

    func placePausedPanels() {
        guard container != nil, size.width >= 1, size.height >= 1 else { return }
        needsDraw = false
        scene.update()
        updateCamera(dt: 0)
        placePanels()
    }

    #if DEBUG
    static let unoptimizedSlowdown: Double = 16
    #else
    static let unoptimizedSlowdown: Double = 1
    #endif

    public func waitForGPU() { renderer?.waitIdle(); stats.gpuMs = renderer?.lastGPUMs ?? 0 }

    func sceneOwning(_ p: CGPoint, _ view: LoomView) -> LoomScenePlugin? {
        if let top = extras.last(where: { $0.local(p, view) != nil }) { return top }
        return local(p, view) != nil ? self : nil
    }

    func owns(_ p: CGPoint, _ view: LoomView) -> Bool {
        let lead = group ?? self
        guard !lead.extras.isEmpty else { return true }
        return lead.sceneOwning(p, view) === self
    }

    func sceneHolding(_ name: String, _ args: [Value]) -> LoomScenePlugin {
        guard !extras.isEmpty else { return self }
        return SceneRuntime3D.selectTarget(for: name, args, in: [self] + extras, scene: \.scene) ?? self
    }

    public func mouseDown(_ view: LoomView, at p: CGPoint, event: LoomInputEvent) -> Bool {
        if usesPageScene && view.presentsPageScenes {
            if view.runtime.hasHandler("key") { focusOnPress(view) }
            guard view.runtime.hasHandler("tap3d"), event.eventKind == .primaryDown, !event.eventModifiers.contains(.control), view.scenePointer(0, p) != nil else { return false }
            view.beginDragGesture(at: p)
            return true
        }
        guard !extras.isEmpty else { return press(view, at: p, event: event) }
        let target = sceneOwning(p, view) ?? self
        pressedScene = target
        return target.press(view, at: p, event: event)
    }

    func press(_ view: LoomView, at p: CGPoint, event: LoomInputEvent) -> Bool {
        noteInteraction()
        core.pendingTap = nil
        guard let c = container, let q = local(p, view), !core.isCovered(by: view.interactiveElement(at: p), container: c) else { return false }
        if handlers.contains("key") { focusOnPress(view) }
        switch core.press(at: p, local: q, viewProj: viewProj, canTap: event.eventKind == .primaryDown && !event.eventModifiers.contains(.control)) {
        case .ignored: return false
        case .grabbed:
            schedule()
            return true
        case .tap:
            view.beginDragGesture(at: p)
            return true
        }
    }

    public func mouseMoved(_ view: LoomView, at point: CGPoint?) {
        if usesPageScene && view.presentsPageScenes {
            if view.runtime.hasHandler("hover3d"), let args = view.scenePointer(3, point ?? CGPoint(x: -1e9, y: -1e9)) { _ = view.handle("hover3d", args) }
            return
        }
        guard !extras.isEmpty else { return move(view, at: point, owner: true) }
        let owner = point.flatMap { sceneOwning($0, view) }
        for scene in [self] + extras where scene !== owner { scene.move(view, at: point, owner: false) }
        owner?.move(view, at: point, owner: true)
    }

    func move(_ view: LoomView, at point: CGPoint?, owner: Bool) {
        if owner { noteInteraction() }
        guard handlers.contains("hover3d") else { return }
        hoverPoint = point
        updateHover(view)
    }

    func updateHover(_ view: LoomView, deferred: Bool = false) {
        guard let args = core.updateHover(viewProj: viewProj, blocked: view.pointerGestureActive, local: {
            guard let p = hoverPoint, let c = container, let q = local(p, view), owns(p, view),
                  !core.isCovered(by: view.interactiveElement(at: p), container: c) else { return nil }
            return q
        }) else { return }
        if deferred {
            DispatchQueue.main.async { [weak view] in _ = view?.handle("hover3d", args) }
        } else {
            _ = view.handle("hover3d", args)
        }
    }

    public func mouseDragged(_ view: LoomView, at point: CGPoint) -> Bool {
        if usesPageScene && view.presentsPageScenes { _ = view.scenePointer(1, point); return false }
        let target = pressedScene ?? self
        target.noteInteraction()
        return target.core.drag(to: point, local: target.local(point, view), viewProj: target.viewProj)
    }

    public func mouseUp(_ view: LoomView, at point: CGPoint) -> Bool {
        if usesPageScene && view.presentsPageScenes {
            if view.runtime.hasHandler("tap3d"), let args = view.scenePointer(2, point) { _ = view.handle("tap3d", args) }
            return false
        }
        let target = pressedScene ?? self
        pressedScene = nil
        target.noteInteraction()
        let result = target.core.release(at: point, viewProj: target.viewProj) { target.local($0, view) }
        if result.wasPressing, target.hoverPoint != nil, target.handlers.contains("hover3d") {
            DispatchQueue.main.async { [weak target, weak view] in
                guard let target, let view else { return }
                target.updateHover(view)
            }
        }
        if let tap = result.tap {
            _ = view.handle("tap3d", tap)
            target.schedule()
        }
        guard result.endedGrab else { return false }
        target.schedule()
        return true
    }

    static func keyName(_ event: LoomInputEvent) -> String {
        LoomPlugins.keyName(event)
    }

    public func keyDown(_ view: LoomView, event: LoomInputEvent) -> Bool {
        if usesPageScene && view.presentsPageScenes { return view.sceneKey("g3d.keys", event, down: true) }
        noteInteraction()
        guard let c = container, let root = view.runtime.root, SceneRuntime3D.isAttached(c, to: root) else { return false }
        let taken = gameKeys.press(String(event.keyCode), name: LoomScenePlugin.keyName(event), isRepeat: event.isARepeat) {
            view.handleTaking("key", $0, directInput: view.routesShortcutKeys)
        }
        if taken, !event.isARepeat { schedule() }
        return taken
    }

    public func keyUp(_ view: LoomView, event: LoomInputEvent) -> Bool {
        if usesPageScene && view.presentsPageScenes { return view.sceneKey("g3d.keys", event, down: false) }
        guard let released = gameKeys.release(String(event.keyCode)) else { return false }
        for event in released.events { _ = view.handle(event.name, event.arguments) }
        schedule()
        return true
    }

    func query(_ name: String, _ args: [Value]) -> Value {
        if usesPageScene, name == "g3d.time", let view, view.presentsPageScenes { return .double(view.pageSceneTime) }
        if usesPageScene, let answer = view?.sceneCall(name, args, false) { return answer }
        let target = sceneHolding(name, args)
        return target.core.answer(name, args, trust: target.view?.trust ?? .untrusted, keys: { target.gameKeys.list }) {
            target.scene.worldQuery($0, $1, size: target.size, viewProj: target.viewProj)
        }
    }

    public func perform(_ name: String, _ args: [Value]) {
        if usesPageScene, view?.sceneCall(name, args, true) != nil { return }
        let target = sceneHolding(name, args)
        let result = target.core.perform(name, args)
        guard result.handled else { return }
        if result.redraw { target.needsDraw = true }
        target.schedule()
    }
}
