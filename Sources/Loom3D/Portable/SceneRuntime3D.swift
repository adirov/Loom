import Foundation
import LoomCore
import LoomGame
import LoomSIMD

struct SceneConfig3D {
    var camera = SceneCamera3D(), background: UInt32 = 0
    var fog: (near: Float, far: Float)?, fogColor: UInt32?
    var shadows = SceneShadows3D(), paused = false, linear = false, ticks = true, contactShadows = true, hoverPaused = false
    var idleFps = 0.0, tickFps = 0.0
    var gravity = F3(0, -9.81, 0), fieldSpec = Value.null, fields: [LoomPhysicsField] = []
    var seed: UInt64 = 1
    var ascii: Ascii3DConfig?
    var vignette: Float = 0, frost: Float = 0, gust: Float = 1, wetness: Float = 0, atmosphere = SceneAtmosphere3D()

    init() {}

    init(_ value: Value, ambientFps: Double = 60) {
        guard case let .record(r) = value else { return }
        camera = SceneCamera3D(r["camera"])
        background = Scene3DModel.color(r["background"], 0)
        if let f = r["fog"]?.asList, f.count == 2 { fog = (Scene3DModel.float(f[0], 10), Scene3DModel.float(f[1], 40)) }
        if let fc = r["fogColor"] { fogColor = Scene3DModel.color(fc, 0xFFFF_FFFF) }
        gravity = Scene3DModel.vec(r["gravity"], F3(0, -9.81, 0))
        fieldSpec = r["fields"] ?? .null
        fields = LoomPhysicsField.parse(r["fields"], dimensions: 3)
        if let s = r["seed"]?.asDouble, s.isFinite { seed = UInt64(max(1, min(abs(s), 9_007_199_254_740_991))) }
        shadows = SceneShadows3D(r)
        paused = r["paused"]?.isTruthy ?? false
        if let fps = r["idleFps"]?.asDouble, fps.isFinite, fps > 0 { idleFps = min(fps, ambientFps).rounded() }
        ascii = Ascii3DConfig(r["ascii"])
        linear = r["linear"]?.isTruthy ?? false
        ticks = r["ticks"]?.isTruthy ?? true
        tickFps = ScenePluginPolicy.tickFps(r["tickFps"])
        vignette = SceneVignette3D.intensity(Scene3DModel.float(r["vignette"], 0))
        contactShadows = r["contactShadows"]?.isTruthy ?? true
        hoverPaused = r["hoverPaused"]?.isTruthy ?? false
        frost = Scene3DModel.float(r["frost"], 0).clamped(0...1)
        gust = Scene3DModel.float(r["gust"], 1).clamped(0...6)
        wetness = Scene3DModel.float(r["wetness"], 0).clamped(0...1)
        atmosphere = SceneAtmosphere3D(r)
    }

    var resolvedFogColor: UInt32 { fogColor ?? background }
    var effectiveAscii: Ascii3DConfig? { linear ? nil : ascii }
    var effectiveContactShadows: Bool { !linear && contactShadows }
    var effectiveAtmosphere: SceneAtmosphere3D { linear ? SceneAtmosphere3D() : atmosphere }
    var effectiveVignette: Float { SceneVignette3D.intensity(vignette, linear: linear, ascii: effectiveAscii != nil) }
}

struct SceneProjection3D {
    let eye, target, right, up: F3
    let viewProj: M4, planes: [F4]
    let lighting: SceneLighting3D?, shadow: SceneShadows3D.Projection?
}

final class SceneRuntime3D {
    enum PointerPressResult { case ignored, grabbed, tap }

    static let maxScenes = 4
    static let tapSlop: CGFloat = 4
    static let nothingHovered = eventArguments("", .zero)

    let scene = Scene3DModel(), game = Scene3DGame()
    weak var container: Element?
    var config = SceneConfig3D(), configValue = Value.null
    var physics: ScenePhysics?, physicsAwake = false
    var handlers: Set<String> = [], animationEventParameters: Int?
    var lastTick = 0.0, size = CGSize.zero
    var pressing = false, pendingTap: (point: CGPoint, travel: CGFloat)?, hoveredID = ""

    deinit { physics?.removeAll() }

    var isAsciiAnimating: Bool { config.effectiveAscii.map { $0.animate && ($0.animatesWithoutNodes || scene.hasAnimatedAsciiNodes) } ?? false }
    var isSceneLively: Bool { scene.moving || scene.tweening || scene.animatingModels || scene.swaying || !game.followSettled }

    static func holdsPanels(_ document: Document) -> Bool { document.uses(.panel3d) }

    func configure(trust: LoomTrust, allowsPhysics: Bool) {
        scene.trust = trust
        scene.limits = SceneLimits.forTrust(trust)
        scene.allowsPhysics = allowsPhysics
    }

    func configureHandlers(_ handlers: Set<String>, animationEventParameters: Int = 1) {
        self.handlers = handlers
        self.animationEventParameters = handlers.contains("animationEvent") ? animationEventParameters : nil
    }

    func configureHandlers(of document: Document) {
        configureHandlers(Set(document.handlers.map(\.name)), animationEventParameters: document.handlers.first { $0.name == "animationEvent" }?.parameters ?? 1)
    }

    func dispatchModelEvents(_ handle: (String, [Value]) -> Void) {
        scene.dispatchModelEvents(parameters: animationEventParameters, to: handle)
    }

    static func containers(in root: Element, keeping primary: Element? = nil, limit: Int = maxScenes) -> [Element] {
        guard limit > 0 else { return [] }
        var found: [Element] = []
        if let primary, primary.kind == .scene3D, primary.style.scene3d != .null, isAttached(primary, to: root) { found.append(primary) }
        if found.count < limit, root.kind == .scene3D, root.style.scene3d != .null, root !== found.first { found.append(root) }
        if found.count < limit {
            root.forEachDescendant {
                if found.count < limit, $0 !== found.first, $0.kind == .scene3D, $0.style.scene3d != .null { found.append($0) }
            }
        }
        return found
    }

    static func eventArguments(_ id: String, _ point: F3) -> [Value] {
        [.string(id), Scene3DModel.rounded(point.x), Scene3DModel.rounded(point.y), Scene3DModel.rounded(point.z)]
    }

    static func isAttached(_ element: Element, to root: Element) -> Bool {
        element === root || element.isDescendant(of: root)
    }

    static func selectTarget<T>(for name: String, _ args: [Value], in targets: [T], scene: (T) -> Scene3DModel) -> T? {
        guard targets.count > 1, let id = Scene3DModel.targetID(name, args), !id.isEmpty else { return targets.first }
        return targets.first { scene($0).node(id) != nil } ?? targets.first
    }

    func panel(for element: Element, stoppingAt container: Element? = nil) -> (element: Element, hoverable: Bool)? {
        var cursor: Element? = element
        while let current = cursor, current !== container {
            if current.style.panel3d != .null {
                let hoverable = scene.panelNodes[ObjectIdentifier(current)]?.hoverable ?? (current.style.node3d.asRecord?["hoverable"]?.isTruthy != false)
                return (current, hoverable)
            }
            cursor = current.parent
        }
        return nil
    }

    func letsPointerThrough(_ element: Element, stoppingAt container: Element? = nil) -> Bool { panel(for: element, stoppingAt: container)?.hoverable == false }

    func isCovered(by top: Element?, container: Element) -> Bool {
        guard let top, top !== container else { return false }
        return !letsPointerThrough(top, stoppingAt: container) && !container.isDescendant(of: top)
    }

    func sync(_ element: Element, configure: (Value) -> Void, syncPhysics: () -> Void) -> (changed: Bool, needsDraw: Bool, synced: Bool) {
        var needsDraw = false
        if container !== element {
            (container, scene.structureDirty, needsDraw) = (element, true, true)
        }
        let configured = element.style.scene3d != configValue
        if configured { configure(element.style.scene3d) }
        var synced = scene.sync(element)
        if synced { scene.dropEventsOfReplacedModels() }
        if scene.hasPendingModels, scene.refreshPendingModels() { synced = true }
        syncPhysics()
        if element.frame.size != size { (size, needsDraw) = (element.frame.size, true) }
        return (configured || synced, needsDraw || configured || synced, synced)
    }

    func applyConfig(_ value: Value, trust: LoomTrust, ambientFps: Double = 60, applyTiming: (ScenePhysics) -> Void) {
        let previous = config
        (configValue, config) = (value, SceneConfig3D(value, ambientFps: ambientFps))
        if config.camera.follow != previous.camera.follow { game.forgetTarget() }
        if config.ticks, !previous.ticks { lastTick = scene.time }
        (scene.linear, scene.wind) = (config.linear, Scene3DModel.wind(config.fieldSpec))
        let record = value.asRecord
        game.configureRig(record, smoothing: config.camera.smoothing, seed: config.seed)
        game.budget.configure(record, trust: trust)
        let blowsDifferently = config.fieldSpec != previous.fieldSpec
        physicsAwake = physicsAwake || blowsDifferently
        guard let physics else { return }
        applyTiming(physics)
        (physics.fields, physics.seed) = (config.fields, config.seed)
        physics.setGravity(config.gravity)
        physics.resume()
        if blowsDifferently { physics.wakeAll() }
        physicsAwake = physicsAwake || !physics.sleeping
    }

    func configureTiming(_ physics: ScenePhysics, trust: LoomTrust, fixedTicking: Bool,
                         handle: @escaping (String, [Value]) -> Void, onFreeze: ((String) -> Void)? = nil,
                         beforeTick: (() -> Void)? = nil, afterTick: (() -> Void)? = nil) {
        physics.applyTiming(configValue.asRecord, trust: trust, fixedTicking: fixedTicking, ticksPerSecond: scene.limits.ticksPerSecond)
        guard fixedTicking else { physics.fixedTick = nil; return }
        guard physics.fixedTick == nil else { return }
        let handlers = self.handlers
        physics.fixedTick = { [weak game, weak physics] in
            guard let game, let physics, !game.budget.frozen else { return }
            beforeTick?()
            let start = LoomTickBudget.threadMilliseconds()
            handle("fixedTick", [.double(Double(min(physics.tickEvery, physics.clock.hz)) / Double(physics.clock.hz))])
            if let start, let end = LoomTickBudget.threadMilliseconds(), game.budget.record(max(0, end - start)) {
                onFreeze?(game.budget.diagnostic)
                if handlers.contains("budget3d") { physics.notes.append(("budget3d", [.string(game.budget.diagnostic)])) }
            }
            afterTick?()
        }
    }

    func syncPhysics(trust: LoomTrust, fixedTicking: Bool, applyTiming: (ScenePhysics) -> Void) {
        guard scene.bodiesChanged || (fixedTicking && physics == nil) else { return }
        scene.bodiesChanged = false
        if physics == nil {
            guard scene.hasBodies || fixedTicking else { return }
            let created = ScenePhysics(trust: trust, gravity: config.gravity, handlers: handlers)
            applyTiming(created)
            physics = created
        }
        guard let physics else { return }
        (physics.fields, physics.seed) = (config.fields, config.seed)
        physics.setGravity(config.gravity)
        scene.update()
        physics.sync(scene)
        physicsAwake = !physics.sleeping
    }

    func stepTerrain(syncPhysics: () -> Void) -> Bool {
        let ready = scene.prepareTerrainHeights()
        syncPhysics()
        guard ready else { return false }
        scene.buildTerrainChunks()
        return true
    }

    @discardableResult
    func advanceScene(_ step: Double, stepPhysics: Bool) -> Bool {
        scene.time += step
        var moved = false
        if let physics, stepPhysics || physics.followers > 0 {
            physicsAwake = !physics.sleeping
            moved = physics.advance(step)
        }
        scene.update(dt: Float(step))
        if let physics, physics.staticTweens > 0 { physics.placeStaticTweens() }
        return moved
    }

    func dispatchPhysicsEvents(_ handle: (String, [Value]) -> Void) {
        guard let ph = physics else { return }
        ph.dispatchEvents(in: scene, handle)
        guard let live = physics, live === ph else { return }
        let awake = !live.sleeping
        if physicsAwake && !awake, handlers.contains("settle3d") {
            physicsAwake = false
            handle("settle3d", [])
            guard let still = physics, still === ph else { return }
            physicsAwake = !still.sleeping
            return
        }
        physicsAwake = awake
    }

    func nextTickElapsed() -> Double? {
        let passed = scene.time - lastTick
        guard passed >= ScenePluginPolicy.tickInterval(limit: scene.limits.ticksPerSecond, tickFps: config.tickFps) else { return nil }
        lastTick = scene.time
        return min(passed, 0.25)
    }

    func project(after elapsed: Double, drawing: Bool, shadowsEnabled: Bool) -> SceneProjection3D {
        let (position, target, up, fov) = (drawing ? game.look : game.preview)(config.camera, scene, physics, elapsed)
        let turn = M3D.lookAt(eye: position, target: target, up: up)
        let distance = max(0.1, simd_length(position - target))
        let viewProj = config.camera.projection(distance: distance, aspect: Float(max(1, size.width)) / Float(max(1, size.height)), fov: fov) * turn
        guard drawing else {
            return SceneProjection3D(eye: position, target: target, right: .zero, up: .zero, viewProj: viewProj, planes: [], lighting: nil, shadow: nil)
        }
        let planes = M3D.frustumPlanes(viewProj)
        scene.viewPlanes = planes
        scene.particleCentre = target
        scene.sceneWindVelocity = scene.wind
        let lighting = SceneLighting3D(scene.authoredNodes, contactTarget: config.effectiveContactShadows ? target : nil)
        let shadow = shadowsEnabled && config.shadows.active(lighting, linear: config.linear)
            ? SceneShadows3D.fit(direction: lighting.direction, viewProj: viewProj, distance: distance, ortho: config.camera.ortho, fogFar: config.fog?.far)
            : nil
        return SceneProjection3D(eye: position, target: target, right: F3(turn.columns.0.x, turn.columns.1.x, turn.columns.2.x),
                                 up: F3(turn.columns.0.y, turn.columns.1.y, turn.columns.2.y), viewProj: viewProj, planes: planes, lighting: lighting, shadow: shadow)
    }

    func tapArguments(at point: CGPoint, viewProj: M4) -> [Value]? {
        guard let ray = SceneCamera3D.ray(through: point, in: size, viewProj: viewProj) else { return nil }
        if let hit = scene.pick(origin: ray.origin, direction: ray.direction) { return Self.eventArguments(hit.id, hit.point) }
        guard abs(ray.direction.y) > 1e-5, -ray.origin.y / ray.direction.y > 0 else { return nil }
        let ground = ray.origin - ray.direction * (ray.origin.y / ray.direction.y)
        return Self.eventArguments("", F3(ground.x, 0, ground.z))
    }

    func hoverHit(at point: CGPoint, viewProj: M4) -> (id: String, point: F3) {
        guard let ray = SceneCamera3D.ray(through: point, in: size, viewProj: viewProj),
              let hit = scene.pick(origin: ray.origin, direction: ray.direction, hovering: true), !hit.id.isEmpty else { return ("", .zero) }
        return hit
    }

    func hoverArguments(at point: CGPoint, viewProj: M4) -> [Value] {
        let hit = hoverHit(at: point, viewProj: viewProj)
        return hit.id.isEmpty ? Self.nothingHovered : Self.eventArguments(hit.id, hit.point)
    }

    func press(at point: CGPoint, local: CGPoint, viewProj: M4, canTap: Bool) -> PointerPressResult {
        pendingTap = nil
        pressing = true
        guard let ray = SceneCamera3D.ray(through: local, in: size, viewProj: viewProj) else { return .ignored }
        if !config.paused, let physics, physics.beginGrab(origin: ray.origin, direction: ray.direction) {
            physicsAwake = true
            return .grabbed
        }
        guard canTap, handlers.contains("tap3d") else { return .ignored }
        pendingTap = (point, 0)
        return .tap
    }

    @discardableResult
    func drag(to point: CGPoint, local: CGPoint?, viewProj: M4) -> Bool {
        if let press = pendingTap {
            let travel: CGFloat = max(press.travel, hypot(point.x - press.point.x, point.y - press.point.y))
            pendingTap = travel > Self.tapSlop ? nil : (press.point, travel)
        }
        guard let physics, physics.grabbed != nil else { return false }
        if let local, let ray = SceneCamera3D.ray(through: local, in: size, viewProj: viewProj) {
            physics.moveGrab(origin: ray.origin, direction: ray.direction)
            physicsAwake = true
        }
        return true
    }

    func release(at point: CGPoint?, viewProj: M4, tapLocal: (CGPoint) -> CGPoint? = { _ in nil }) -> (wasPressing: Bool, tap: [Value]?, endedGrab: Bool) {
        let wasPressing = pressing, press = pendingTap
        (pressing, pendingTap) = (false, nil)
        let tap = point.flatMap { point in
            press.flatMap { hypot(point.x - $0.point.x, point.y - $0.point.y) <= Self.tapSlop ? tapLocal($0.point) : nil }
        }.flatMap { tapArguments(at: $0, viewProj: viewProj) }
        let endedGrab = physics?.grabbed != nil
        if endedGrab { physics?.endGrab() }
        return (wasPressing, tap, endedGrab)
    }

    func updateHover(viewProj: M4, blocked: Bool, local: () -> CGPoint?) -> [Value]? {
        guard handlers.contains("hover3d"), !config.hoverPaused, !pressing, !blocked else { return nil }
        let target = local().map { hoverHit(at: $0, viewProj: viewProj) } ?? ("", .zero)
        guard target.id != hoveredID else { return nil }
        hoveredID = target.id
        return Self.eventArguments(target.id, target.point)
    }

    func perform(_ name: String, _ args: [Value], beforeSculpt: () -> Void = {}, beforeModel: () -> Void = {}) -> (handled: Bool, pending: Bool, redraw: Bool) {
        if name == "g3d.sculpt" {
            beforeSculpt()
            return scene.applySculpt(args, physics: physics, awake: &physicsAwake) ? (true, false, true) : (false, false, false)
        }
        if let command = ModelCommand3D(rawValue: name) {
            beforeModel()
            return command.apply(args, in: scene) ? (true, true, true) : (false, false, false)
        }
        if let effect = game.applyCommand(name, args, in: scene, physics: physics) {
            guard effect.awake || effect.redraw else { return (false, false, false) }
            physicsAwake = physicsAwake || effect.awake
            return (true, true, effect.redraw)
        }
        guard let effect = physics?.applyBodyCommand(name, args, in: scene, gravity: &config.gravity) else { return (false, false, false) }
        physicsAwake = effect.awake
        return (true, true, effect.redraw)
    }

    func answer(_ name: String, _ args: [Value], trust: LoomTrust, keys: (() -> Value)? = nil, worldQuery: (String, [Value]) -> Value) -> Value {
        if let result = game.query(name, args, in: scene, trust: trust, now: ProcessInfo.processInfo.systemUptime) { return result }
        if name == "g3d.tickBudget" { return game.budget.value }
        if name == "g3d.keys", let keys { return keys() }
        if Scene3DModel.worldQueries.contains(name) { return worldQuery(name, args) }
        return physics?.query(name, args, in: scene) ?? ScenePhysics.emptyQuery(name)
    }
}
