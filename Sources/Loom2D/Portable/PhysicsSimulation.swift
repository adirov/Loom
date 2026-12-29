import CLoomBridge
import LoomBridge
import Foundation
import LoomCore
import LoomDeformables
import LoomGame
import LoomSIMD
import LoomUI

public struct LoomBodyPose: Equatable {
    public var dx: CGFloat, dy: CGFloat, cos: CGFloat, sin: CGFloat
}

public struct LoomChainLine {
    public let points: [CGPoint], width: CGFloat, color: Value?
}

public class LoomPhysicsSimulation {
    typealias Config = P2Configuration

    struct Body {
        var id: Int32
        let element: Element
        var spec: Value, size: CGSize, layoutCenter: CGPoint, layoutStart = CGPoint.zero
        let collider: LoomPhysicsCollider
        var dynamic: Bool, drag: Bool, shown: Bool
        var joint: Value = .null, jointsBuilt = true, plain = true
        var category: UInt32 = 1, mask: UInt32 = .max
        var gravityScale: Float = 1, breakImpulse: Float = 0
        var awakeLast = true
        var brokenJoints: Set<Int> = []
        var facing: Float = 1, walking = false
        var stamp: UInt32 = 0, isMirrored = false, syncedAt = 0
    }

    struct JointRecord {
        var owner: Int32, target: Int32
        var anchorId: String, follows: Bool, origin: V2
        var joints: [Int32], links: [Int32] = [], linkHalf: Float = 0, linkWidth: Float = 0
        var color: Value?, drawing: P2RopeDrawing?
        var localA: V2 = .zero, base: V2 = .zero
        var breakImpulse: Float = 0
        var coupling: LoomBridgeObject?
        var impulse: Float = 0
        var slot: Int = 0
        var count: Int { joints.count + (coupling == nil ? 0 : 1) }
    }

    struct Watcher {
        var name: String, id: String
        var everyMs: Double, last: Double
        var emit: (Value) -> Void
    }

    static let frameBudgetMs: [LoomTrust: Double] = [.untrusted: 4, .user: 8, .app: 12]
    static let slowFramesToPause = 30
    static let maxStepsPerFrame = 4
    static let maxEventsPerFrame = 16

    public static func applies(to document: Document) -> Bool {
        document.uses(.physics, .game)
    }

    var pageCall: ((String, [Value], Bool) -> Value?)?
    weak var host: LoomPhysicsHost?
    public private(set) lazy var world: P2World = {
        let world = P2World()
        world.def.enableSleep = true
        return world
    }()
    private let rules: LoomGameRules2D
    var game: LoomGameRules2D { rules }
    var config = Config(), configValue: Value = .null
    public internal(set) weak var container: Element?
    var containerSize = CGSize.zero, boundsBody: Int32 = -1
    var bodies: [Body] = []
    private var syncs = 0
    var index: [ObjectIdentifier: Int] = [:], byBody: [Int32: Int] = [:]
    var fields: [LoomPhysicsField] = []
    var eventPairs: [(UInt32, UInt32)] = []
    var brokenBodies: [ObjectIdentifier: Value] = [:]
    var pendingPhysicsNotes: [(String, [Value])] = []
    var stopFrames: (() -> Void)?
    var mouseJoint: Int32 = -1
    var pressed: (element: Element, start: CGPoint, moved: Bool)?, dragSamples: (CGPoint, Double, CGPoint, Double)?
    var pointerActions: UInt64 = 0
    weak var pressedWorld: LoomPhysicsSimulation?
    var rng: UInt64 = 1
    let handlers: Set<String>
    let ticking: Bool, usesJoints: Bool, usesBodies: Bool, usesGame: Bool
    var wasAwake = false
    var slowFrames = 0
    var records: [JointRecord] = []
    var pendingJoints = false, hasBreakableJoints = false, hasBreakableBodies = false, hasCouplings = false
    var anchors: [String: CGPoint] = [:]
    var watchers: [Int: Watcher] = [:], watcherOrder: [Int] = [], nextWatcher = 0
    var clock: Double = 0, lastTick: Double = 0
    var motions: [LoomDrive] = []
    var driveCount = 0, steerCount = 0, movingCount = 0
    var arrivals: [String] = []
    var scrollOffsets: [ObjectIdentifier: CGPoint] = [:]
    public let gameKeys: LoomGameKeys
    var deformables: [P2Deformable] = [], deformableTime = 0.0, deformableAlpha: Float = 1
    var grabbedDeformable: (model: P2Deformable, offset: SIMD3<Float>)?
    var deformableSeen = Set<ObjectIdentifier>()
    enum ContinuousPause: String {
        case idle, cpu, focus
    }

    struct ContinuousRun {
        var active = false, seenActions: UInt64 = 0
        var idleSeconds: Double = 0, windowSeconds: Double = 0, windowMilliseconds: Double = 0, overSeconds = 0
        var paused: ContinuousPause?, pausedActions: UInt64 = 0
    }

    struct BoundedRun {
        var active = false, seconds: Double = 0, frames = 0, steps = 0, milliseconds: Double = 0, slowFrames = 0
    }

    #if DEBUG
    static let unoptimizedSlowdown: Double = 16
    #else
    static let unoptimizedSlowdown: Double = 1
    #endif

    var particles: P2Particles?
    var run = BoundedRun()
    var live = ContinuousRun()
    var runGate = LoomUserActionGate(runsPerAction: 1)
    var portableLetterHosts: [ObjectIdentifier: PortableLetterHost] = [:], portableLetterSets: [PortableLetterSet] = []
    private var shownAlpha: Float = 1
    private var tilemapSeen = Set<ObjectIdentifier>()
    weak var owner: LoomPhysicsSimulation?
    var followers: [LoomPhysicsSimulation] = []
    var lastAnswered = 0
    var assigned: Element?
    var containerOrder: [ObjectIdentifier] = []
    var appliedBudget: LoomEffectBudget?
    var uptimeNanoseconds: () -> UInt64 = LoomTraceClock.uptimeNanoseconds
    var pointerTime: () -> Double = LoomTraceClock.uptime
    public var drivesDocumentClock: Bool {
        worlds.contains { world in
            world.stopFrames != nil && (world.ticking || world.game.fixedTicking && world.game.clock.timeScale > 0)
        }
    }

    public internal(set) var stats = LoomPhysicsStats()
    public var onFrame: ((LoomPhysicsStats) -> Void)?

    public convenience init(host: LoomPhysicsHost, document: Document, pointerTime: @escaping () -> Double) {
        self.init(host: host, document: document, rules: LoomGameRules2D())
        self.pointerTime = pointerTime
    }

    init(host: LoomPhysicsHost, document: Document, rules: LoomGameRules2D) {
        self.host = host
        self.rules = rules
        handlers = Set(document.handlers.map { $0.name })
        gameKeys = LoomGameKeys(document, hearsKeyUp: true)
        ticking = handlers.contains("tick")
        usesJoints = document.uses(.joint)
        usesBodies = document.uses(.body)
        usesGame = document.uses(.game)
    }

    deinit {
        stopFrames?()
        endAllPortableLetters()
    }

    func makeSecondary(_ host: LoomPhysicsHost) -> LoomPhysicsSimulation {
        let made = LoomPhysicsSimulation(host: host, document: host.runtime.document, rules: LoomGameRules2D())
        made.pointerTime = pointerTime
        made.uptimeNanoseconds = uptimeNanoseconds
        return made
    }

    var hasExtras: Bool { deformablesAwake || (particles?.count ?? 0) > 0 || !portableLetterSets.isEmpty }
    var extraBodies: Int { deformables.count + portableLetterBodies }
    var userActions: UInt64 { (host?.runtime.userActions ?? 0) &+ pointerActions }
    func isHostFocused() -> Bool { host?.isPhysicsFocused ?? false }
    func hasHostWindow() -> Bool { host?.hasPhysicsWindow ?? false }
    func observeHostFocus() {}
    func dropHostFocusObservers() {}
    func canEmitParticles() -> Bool { host?.usesPortableEffects == true }
    func didEmitParticles(_ particles: P2Particles) { host?.physicsPictureChanged() }
    func didStepParticles(_ particles: P2Particles) { host?.physicsPictureChanged() }
    func didReleaseParticles(hadParticles: Bool) { if hadParticles { host?.physicsPictureChanged() } }

    func admitRun() -> Bool {
        guard let host else { return false }
        guard host.effectBudget != nil else { return true }
        if config.continuous { return admitContinuous(fromFrame: false) }
        if run.active && !runGate.isFresh(userActions) { return true }
        guard runGate.take(userActions) else {
            stats.refusedRuns = runGate.refused
            return false
        }
        run = BoundedRun(active: true)
        stats.runs = runGate.granted
        stats.runSeconds = 0
        stats.frozen = false
        return true
    }

    func admitsFrame() -> Bool {
        guard let host else { return false }
        if config.continuous { return live.active && live.paused == nil && isHostFocused() || admitContinuous(fromFrame: true) }
        return host.effectBudget == nil || run.active && !runGate.isFresh(userActions) || admitRun()
    }

    func budgetChanged() {
        run = BoundedRun()
        live = ContinuousRun()
    }

    func configurationChanges(to next: Config) {
        guard next.continuous != config.continuous else { return }
        stop()
        live = ContinuousRun()
        run = BoundedRun()
    }

    func containerFound(_ c: Element) {
        if config.continuous, live.paused != nil, stopFrames == nil, !config.paused { startIfNeeded() }
    }
    func spriteDrawing() -> P2GameDrawing? { nil }
    func tilemapDrawing() -> P2GameDrawing? { nil }
    func showSprite(_ i: Int) {}
    func showTilemap(_ i: Int) {}
    func loadAtlas(_ key: String, _ image: String, _ pixels: LoomPixelArt?) { game.arts[key] = pixels }
    @discardableResult func showCamera(_ view: P2CameraView?) -> Bool { true }
    func takesExtraBody(_ e: Element, spec: LoomRecord, parent: CGPoint, at origin: CGPoint, changed: inout Bool) -> Bool {
        if P2BodyPlan.isLetters(e.style.body) {
            portableLetterHosts[ObjectIdentifier(e)] = PortableLetterHost(element: e, origin: CGPoint(x: origin.x + e.style.offsetX, y: origin.y + e.style.offsetY))
            return true
        }
        guard let kind = spec["type"]?.asString.flatMap(ParticleKind.init(rawValue:)) else { return false }
        if syncDeformable(e, origin: parent, kind: kind, spec: spec) { changed = true }
        deformableSeen.insert(ObjectIdentifier(e))
        return true
    }
    func drawDeformable(_ model: P2Deformable) -> Bool { true }
    func finishSync() {
        if cameraView == nil { applyCamera(1) }
        if !portableLetterSets.isEmpty { syncPortableLetters() }
    }
    func restingFrameChanged() { applyCamera(1) }
    func isPlain(_ e: Element) -> Bool { true }
    func bodyAdded(_ e: Element) {}
    func bodyReleased(_ b: Body) {}
    func bodyPlaced(_ e: Element) {}
    func hideBrokenBody(_ e: Element) {}
    func willStart() { deformableTime = 0 }
    func didStop() {}
    func stopExtras() { endAllPortableLetters() }
    func releaseExtras() {
        removeDeformables()
        releaseParticles()
    }
    func detachExtras() {
        dropHostFocusObservers()
        endAllPortableLetters()
        removeDeformables()
        releaseParticles()
    }
    func wakeExtras() {
        wakeDeformables()
        wakePortableLetters()
    }
    func advanceExtras(_ elapsed: Double) -> [(String, [Value])] {
        let deformation = stepDeformables(elapsed)
        deformableAlpha = deformation.alpha
        if let particles, particles.count > 0 { stepParticles(Float(min(elapsed, 0.05))) }
        return deformation.events
    }
    func accountsFrame(_ ms: Double, dt: Double, steps: Int) -> Bool {
        if config.continuous { return false }
        guard let budget = host?.effectBudget else { return overBudget(ms, trust: host?.trust ?? .untrusted) }
        return accountRun(budget, dt: dt, steps: steps, ms: ms)
    }
    func accountsHandlers(_ ms: () -> Double, dt: Double) -> Bool {
        guard config.continuous, let game = host?.effectBudget?.continuous else { return false }
        return accountContinuous(game, dt: dt, ms: ms())
    }
    func didRest(stopped: Bool) {
        if stopped || (particles?.count ?? 0) == 0 { releaseParticles() }
    }
    func contentPoint(_ q: CGPoint) -> CGPoint { cameraView?.content(q) ?? q }
    func pressPoint(_ p: CGPoint) -> CGPoint? {
        guard let c = container, let q = host?.physicsPoint(p, in: c), CGRect(origin: .zero, size: c.frame.size).contains(q) else { return nil }
        return contentPoint(q)
    }
    func pointerWillPress() {}
    func grabsExtra(at q: CGPoint) -> Bool { grabDeformable(at: q) }
    func dragExtra(to q: CGPoint) { dragDeformable(to: q) }
    func releaseExtra() { releaseDeformable() }
    func knowsExtra(_ id: String) -> Bool {
        portableLetterSet(id) != nil || deformables.contains { $0.element?.style.id == id } || game.sprites.contains { $0.element.style.id == id }
    }
    func extraTargets(_ id: String) -> [Int32]? {
        portableLetterSet(id).map { portableLetterSets[$0].snap == nil ? portableLetterSets[$0].ids : [] }
    }
    func performExtra(_ name: String, _ args: [Value]) -> Bool {
        guard performDeformable(name, args) else {
            return performGame(name, args) || performConfetti(name, args)
        }
        startIfNeeded()
        return true
    }
    func queryExtra(_ name: String, _ args: [Value]) -> Value? { queryDeformable(name, args) ?? queryGame(name, args) }
    func appendExtraIDs(from a: V2, to b: V2, into result: inout [String]) { appendDeformableIDs(from: a, to: b, into: &result) }
    func nearestExtra(from a: V2, to b: V2, mask: UInt32, within fraction: Float) -> (fraction: Float, normal: V2, id: String)? {
        nearestDeformable(from: a, to: b, mask: mask, within: fraction)
    }
    func ropeDrawing(_ record: JointRecord) -> P2RopeDrawing? { nil }
    func ropeReleased(_ rope: P2RopeDrawing) {}

    func beginSync() {
        deformableSeen.removeAll(keepingCapacity: true)
        portableLetterHosts.removeAll(keepingCapacity: true)
        tilemapSeen.removeAll(keepingCapacity: true)
        guard usesGame, let host else { return }
        if owner == nil {
            syncSprites(host.runtime.root, skipping: Set(followers.compactMap { $0.assigned.map(ObjectIdentifier.init) }))
        } else if let c = assigned {
            syncSprites(c)
        }
    }

    func finishElements() {
        if !game.tilemaps.isEmpty { pruneTilemaps(tilemapSeen) }
        guard !deformables.isEmpty else { return }
        pruneDeformables()
        showDeformables(alpha: 1)
    }

    func stepExtras(_ h: Double) {
        if !game.sprites.isEmpty { stepSprites(h) }
        if game.camera != nil { stepCamera(Float(h)) }
    }

    func scaleChanged() {
        for i in game.tilemaps.indices {
            game.tilemaps[i].spec = .null
            game.tilemaps[i].scale = 0
        }
    }

    func tileOwner(_ body: Int32) -> String? {
        guard let t = game.tileBodies[body], t < game.tilemaps.count else { return nil }
        return game.tilemaps[t].element?.style.id ?? ""
    }

    func tileSensorID(_ shape: Int32, _ body: Int32) -> String? {
        guard let i = game.tileBodies[body], i < game.tilemaps.count else { return nil }
        let u = Int(world.shapeUserData(shape))
        if u > 0, u <= game.tilemaps[i].triggers.count { return game.tilemaps[i].triggers[u - 1] }
        return game.tilemaps[i].element?.style.id
    }

    func containerLeft() {
        scrollOffsets.removeAll()
        pruneTilemaps([])
        if !game.sprites.isEmpty { startIfNeeded() }
        guard world.bodyCount > 0 else { return }
        let gravity = world.gravity
        world = P2World()
        world.def.enableSleep = true
        world.gravity = gravity
        boundsBody = -1
        containerSize = .zero
    }

    func showBodies(moved: Bool, settling: Bool, alpha: Float) -> Int {
        shownAlpha = settling ? 1 : alpha
        applyCamera(alpha)
        showDeformables(alpha: deformableAlpha)
        var awake = deformables.reduce(0) { $0 + ($1.body.sleeping ? 0 : 1) }
        if moved || settling { awake = bodies.reduce(awake) { $0 + ($1.dynamic && world.isAwake($1.id) ? 1 : 0) } }
        if !portableLetterSets.isEmpty { awake += stepPortableLetters(alpha: alpha) }
        return awake
    }

    public func pose(of element: Element) -> LoomBodyPose? {
        guard let w = world(of: element) else { return nil }
        if let i = w.index[ObjectIdentifier(element)] { return w.pose(w.bodies[i].id, w.bodies[i].layoutCenter, alpha: w.shownAlpha) }
        return w.deformable(for: element).map { LoomBodyPose(dx: $0.shift.x, dy: $0.shift.y, cos: 1, sin: 0) }
    }

    func world(of element: Element) -> LoomPhysicsSimulation? {
        if followers.isEmpty { return self }
        if lastAnswered < followers.count, followers[lastAnswered].holds(element) { return followers[lastAnswered] }
        if holds(element) { return self }
        guard let i = followers.firstIndex(where: { $0.holds(element) }) else { return nil }
        lastAnswered = i
        return followers[i]
    }

    private func holds(_ element: Element) -> Bool {
        let key = ObjectIdentifier(element)
        return index[key] != nil || brokenBodies[key] != nil || deformable(for: element) != nil
    }

    public func chainLines(in container: Element) -> [LoomChainLine] {
        guard let w = worlds.first(where: { $0.container === container }) else { return [] }
        return w.records.compactMap { $0.links.isEmpty ? nil : LoomChainLine(points: w.linePoints($0, alpha: w.shownAlpha), width: CGFloat($0.linkWidth), color: $0.color) }
    }

    public func isBroken(_ element: Element) -> Bool {
        world(of: element)?.brokenBodies[ObjectIdentifier(element)] != nil
    }

    @inline(__always) func pose(_ b: Body, alpha: Float) -> LoomBodyPose { pose(b.id, b.layoutCenter, alpha: alpha) }

    @inline(__always) func pose(_ body: Int32, _ center: CGPoint, alpha: Float) -> LoomBodyPose {
        let xf = world.interpolatedTransform(body, alpha: alpha)
        let s = CGFloat(config.scale)
        return LoomBodyPose(dx: CGFloat(xf.p.x) * s - center.x, dy: CGFloat(xf.p.y) * s - center.y, cos: CGFloat(xf.q.x), sin: CGFloat(xf.q.y))
    }

    public func detach() {
        for s in followers {
            s.detach()
            s.removeAll()
        }
        followers.removeAll()
        stopFrames?()
        stopFrames = nil
        detachExtras()
    }

    var worlds: [LoomPhysicsSimulation] {
        if let owner { return owner.worlds }
        return followers.isEmpty ? [self] : [self] + followers
    }

    var orderedWorlds: [LoomPhysicsSimulation] {
        let all = worlds
        guard all.count > 1 else { return all }
        let order = (owner ?? self).containerOrder
        func rank(_ w: LoomPhysicsSimulation) -> Int {
            guard let c = w.container else { return Int.max }
            return order.firstIndex(of: ObjectIdentifier(c)) ?? Int.max
        }
        return all.sorted { rank($0) < rank($1) }
    }

    func physicsContainers(_ root: Element, limit: Int) -> [Element] {
        if root.style.physics != .null { return [root] }
        var found: [Element] = []
        func visit(_ e: Element) {
            for child in e.children {
                guard found.count < limit else { return }
                if child.style.physics != .null { found.append(child) } else if child.kind != .scene3D { visit(child) }
            }
        }
        visit(root)
        return found
    }

    func assignContainers(_ found: [Element], _ host: LoomPhysicsHost) {
        var free = found
        for w in [self] + followers {
            if let c = w.container, c.style.physics != .null, let k = free.firstIndex(where: { $0 === c }) {
                w.assigned = c
                free.remove(at: k)
            } else {
                w.assigned = nil
            }
        }
        if assigned == nil, !free.isEmpty { assigned = free.removeFirst() }
        for w in followers where w.assigned == nil && !free.isEmpty { w.assigned = free.removeFirst() }
        for c in free {
            let w = makeSecondary(host)
            w.owner = self
            w.assigned = c
            followers.append(w)
        }
        for w in followers where w.assigned == nil {
            w.detach()
            w.removeAll()
        }
        followers.removeAll { $0.assigned == nil }
        containerOrder = found.map(ObjectIdentifier.init)
        stats.worlds = 1 + followers.count
    }

    public func sync() {
        guard owner == nil, let host else { return }
        assignContainers(physicsContainers(host.runtime.root, limit: host.effectBudget?.containers ?? 16), host)
        for w in [self] + followers { w.syncContainer(w.assigned) }
    }

    func syncContainer(_ found: Element?) {
        beginSync()
        guard let c = found, let host else {
            removeAll()
            containerLeft()
            return
        }
        if container !== c { game.cameraShown = CGPoint(x: CGFloat.nan, y: CGFloat.nan) }
        container = c
        if c.style.physics != configValue || appliedBudget != host.effectBudget { applyConfig(c.style.physics, host) }
        containerFound(c)
        if c.frame.size != containerSize {
            containerSize = c.frame.size
            resizeCamera()
            wakeExtras()
            rebuildBounds()
        }
        syncs &+= 1
        if usesJoints { anchors.removeAll(keepingCapacity: true) }
        var walk = BodyWalk(known: bodies)
        syncBodies(in: c, at: .zero, &walk)
        finishElements()
        brokenBodies = walk.broken
        var changed = walk.changed
        if walk.first > 0 || walk.seen > 0 || walk.next < bodies.count {
            markSeen(&walk)
            var i = walk.seen == bodies.count ? -1 : bodies.count - 1
            while i >= 0 {
                if bodies[i].syncedAt != syncs { remove(at: i); changed = true }
                i -= 1
            }
        }
        if usesJoints && (changed || pendingJoints || !records.isEmpty) {
            if syncJoints() { changed = true }
        }
        finishSync()
        if changed || ((ticking || game.wantsClock) && stopFrames == nil) { startIfNeeded() }
        if stopFrames == nil { restingFrameChanged() }
    }

    private struct BodyWalk {
        var known: [Body]
        var first = 0
        var next = 0
        var seen = 0
        var changed = false
        var broken: [ObjectIdentifier: Value] = [:]
    }

    private func markSeen(_ walk: inout BodyWalk) {
        walk.known = []
        for i in walk.first..<walk.next { bodies[i].syncedAt = syncs }
        walk.seen += walk.next - walk.first
        walk.first = walk.next
    }

    private func syncBodies(in e: Element, at origin: CGPoint, _ walk: inout BodyWalk) {
        for child in e.children {
            let next = walk.next, frame = child.frame
            if next < walk.known.count, walk.known[next].element === child, walk.known[next].stamp == child.styleStamp,
               walk.known[next].isMirrored == child.mirroredInParent, walk.known[next].size == frame.size,
               walk.known[next].layoutCenter == CGPoint(x: origin.x + frame.midX, y: origin.y + frame.midY),
               walk.known[next].dynamic || isInPlace(walk.known[next].id, walk.known[next].layoutStart) {
                walk.next += 1
                continue
            }
            let o = CGPoint(x: origin.x + frame.minX, y: origin.y + frame.minY)
            if usesGame, !child.style.hidden, child.style.body == .null, case let .record(g) = child.style.game, g["kind"]?.asString == "tilemap" {
                if syncTilemap(child, origin: o) { tilemapSeen.insert(ObjectIdentifier(child)) }
                continue
            }
            if child.style.body != .null {
                guard !child.style.hidden, case let .record(spec) = child.style.body else { continue }
                markSeen(&walk)
                syncBody(child, spec, parent: origin, at: o, &walk)
                walk.known = bodies
            } else {
                if usesJoints, !child.style.id.isEmpty { anchors[child.style.id] = CGPoint(x: o.x + frame.width / 2 + child.style.offsetX, y: o.y + frame.height / 2 + child.style.offsetY) }
                syncBodies(in: child, at: o, &walk)
            }
        }
    }

    private func syncBody(_ e: Element, _ spec: LoomRecord, parent: CGPoint, at origin: CGPoint, _ walk: inout BodyWalk) {
        let key = ObjectIdentifier(e), existing = index[key]
        if let i = existing, bodies[i].spec == e.style.body, bodies[i].size == e.frame.size {
            updateBody(at: i, element: e, origin: parent)
            walk.next = i
        } else {
            if takesExtraBody(e, spec: spec, parent: parent, at: origin, changed: &walk.changed) { return }
            if brokenBodies[key] == e.style.body {
                walk.broken[key] = e.style.body
                hideBrokenBody(e)
                return
            }
            if let i = existing { remove(at: i) }
            guard addBody(e, origin: parent, spec: spec) else { return }
            walk.next = bodies.count - 1
            walk.changed = true
        }
        bodies[walk.next].stamp = e.styleStamp
        bodies[walk.next].isMirrored = e.mirroredInParent
        walk.first = walk.next
        walk.next += 1
    }

    func applyConfig(_ v: Value, _ host: LoomPhysicsHost) {
        configValue = v
        if appliedBudget != host.effectBudget {
            appliedBudget = host.effectBudget
            stop()
            budgetChanged()
            if appliedBudget != nil { removeAll() }
        }
        var record: LoomRecord?
        if case let .record(r) = v { record = r }
        fields = LoomPhysicsField.parse(record?["fields"], dimensions: 2)
        eventPairs = LoomPhysicsMaterial.pairs(record?["eventPairs"])
        let c = Config(v, trust: host.trust, budget: host.effectBudget)
        configurationChanges(to: c)
        stats.continuous = c.continuous
        let rescale = c.scale != config.scale
        if c.displayHz != config.displayHz { stop() }
        let oldWorld = game.worldSize
        let oldBounds = config.bounds
        config = c
        applyGameConfig(record, host)
        if (oldWorld != game.worldSize || oldBounds != c.bounds) && containerSize != .zero { rebuildBounds() }
        rng = c.seed
        world.gravity = c.gravity / c.scale
        if rescale {
            scaleChanged()
            rebuildAll()
        }
        for b in bodies where b.dynamic { world.wake(b.id) }
        wakeExtras()
        if !c.paused {
            startIfNeeded()
        } else {
            stopExtras()
            stop()
        }
    }

    func applyGameConfig(_ r: LoomRecord?, _ host: LoomPhysicsHost) {
        let g = game
        let declared = (r?["layers"]?.asList ?? []).prefix(29).compactMap { $0.asString }
        if declared != g.declaredLayers {
            g.declaredLayers = declared
            g.layerNames = declared
        }
        g.clock.setHz(Int(config.hz.rounded()))
        let timeScale = r?["timeScale"]?.asDouble ?? 1
        let bounded = host.trust == .untrusted || host.effectBudget != nil
        g.clock.setTimeScale(bounded ? min(1, timeScale) : timeScale)
        g.clock.maxSteps = min(host.effectBudget?.stepsPerFrame ?? 16, Self.maxStepsPerFrame * max(1, Int(g.clock.timeScale.rounded(.up))))
        let cap = Loom2D.maxTicksPerSecond[host.trust] ?? 15
        let wanted = min(r?["tickHz"]?.asDouble ?? 60, cap)
        g.tickEvery = LoomFixedClock.ticksEvery(hz: g.clock.hz, tickHz: wanted)
        g.fixedTicking = handlers.contains("fixedTick")
        g.worldSize = P2Spec.worldSize(r?["world"])
        applyCameraConfig(r?["camera"])
    }

    var boundsSize: CGSize { game.worldSize ?? containerSize }

    func rebuildBounds() {
        if boundsBody >= 0 { world.destroyBody(boundsBody); boundsBody = -1 }
        let size = boundsSize
        guard config.bounds, size.width > 0, size.height > 0 else { return }
        let s = config.scale
        let w = Float(size.width) / s, h = Float(size.height) / s
        let t: Float = 2
        let b = world.createBody(P2BodyDef(type: .static))
        world.addShape(b, .box(halfWidth: w / 2 + t, halfHeight: t / 2, center: V2(w / 2, h + t / 2), angle: 0, radius: 0))
        world.addShape(b, .box(halfWidth: w / 2 + t, halfHeight: t / 2, center: V2(w / 2, -t / 2), angle: 0, radius: 0))
        world.addShape(b, .box(halfWidth: t / 2, halfHeight: h / 2 + t, center: V2(-t / 2, h / 2), angle: 0, radius: 0))
        world.addShape(b, .box(halfWidth: t / 2, halfHeight: h / 2 + t, center: V2(w + t / 2, h / 2), angle: 0, radius: 0))
        boundsBody = b
        for b in bodies where b.dynamic { world.wake(b.id) }
        startIfNeeded()
    }

    func recordAdmissionFailure(_ name: String, _ reason: String) {
        #if DEBUG || LOOM_DIAGNOSTICS
        host?.runtime.diagnostics?.record("invalid input", name, value: .string(reason))
        #endif
    }

    func center(of e: Element, origin: CGPoint) -> (layout: CGPoint, start: CGPoint) {
        let layout = CGPoint(x: origin.x + e.frame.midX, y: origin.y + e.frame.midY)
        return (layout, CGPoint(x: layout.x + e.style.offsetX, y: layout.y + e.style.offsetY))
    }

    private func isInPlace(_ body: Int32, _ start: CGPoint) -> Bool {
        world.position(body) == V2(Float(start.x), Float(start.y)) / config.scale
    }

    private func updateBody(at i: Int, element e: Element, origin: CGPoint) {
        let (layout, start) = center(of: e, origin: origin)
        if bodies[i].joint != e.style.joint {
            dropJoints(owner: bodies[i].id)
            bodies[i].joint = e.style.joint
            bodies[i].brokenJoints.removeAll()
            bodies[i].jointsBuilt = e.style.joint == .null
            if !bodies[i].jointsBuilt { pendingJoints = true }
        }
        if bodies[i].layoutCenter != layout, bodies[i].joint != .null { followLayout(bodies[i].id, start) }
        bodies[i].layoutCenter = layout
        let type = world.bodyType(bodies[i].id)
        let p = V2(Float(start.x), Float(start.y)) / config.scale
        let moved = type == .static ? world.position(bodies[i].id) != p : type == .kinematic && bodies[i].layoutStart != start && game.controllerIndex(bodies[i].id) == nil
        bodies[i].layoutStart = start
        guard moved else { return }
        world.setTransform(bodies[i].id, position: p, angle: world.angle(bodies[i].id))
        wakeExtras()
        bodyPlaced(e)
        startIfNeeded()
    }

    private func addBody(_ e: Element, origin: CGPoint, spec r: LoomRecord) -> Bool {
        guard bodies.count < config.maxBodies, e.frame.width > 0, e.frame.height > 0 else { return false }
        let key = ObjectIdentifier(e)
        let (layout, start) = center(of: e, origin: origin)
        let layers = game.layerNames
        let plan = P2BodyPlan(e, r, at: start, scale: config.scale, bits: game.bits)
        guard admitsBody(moving: plan.type != .static) else {
            game.layerNames = layers
            stats.refusedBodies += 1
            return false
        }
        let id = world.createBody(plan.body)
        guard id >= 0 else {
            recordAdmissionFailure("Physics body", world.lastAdmissionError ?? "Invalid body")
            return false
        }
        guard world.addShape(id, plan.geometry, plan.shape) >= 0 else {
            world.destroyBody(id)
            recordAdmissionFailure("Physics body", world.lastAdmissionError ?? "Invalid shape")
            return false
        }
        if plan.isPlatformer { addController(body: id, element: e, spec: r, size: e.frame.size) }
        let i = bodies.count
        bodies.append(Body(id: id, element: e, spec: e.style.body, size: e.frame.size, layoutCenter: layout, layoutStart: start, collider: plan.collider, dynamic: plan.type != .static, drag: plan.drag, shown: false, joint: e.style.joint, jointsBuilt: e.style.joint == .null, plain: isPlain(e),
                           category: plan.shape.categoryBits, mask: plan.shape.maskBits, gravityScale: plan.body.gravityScale,
                           breakImpulse: plan.breakImpulse,
                           awakeLast: world.isAwake(id)))
        hasBreakableBodies = hasBreakableBodies || bodies[i].breakImpulse > 0
        if plan.type != .static { movingCount += 1 }
        stats.movingBodies = movingCount
        if e.style.joint != .null { pendingJoints = true }
        index[key] = i
        byBody[id] = i
        bodyAdded(e)
        return true
    }

    func admitsBody(moving: Bool) -> Bool {
        guard let budget = host?.effectBudget else { return true }
        let all = worlds
        guard all.count > 1 || config.continuous else { return true }
        var total = 0, movingTotal = 0
        for w in all {
            total += w.bodies.count
            movingTotal += w.movingCount
        }
        guard config.continuous, let game = budget.continuous else { return total < budget.bodies }
        guard total < max(budget.bodies, game.bodies) else { return false }
        return moving ? movingTotal < game.movingBodies : total - movingTotal < game.staticBodies
    }

    func setMotion(_ i: Int, _ next: LoomDrive) {
        let old = motions[i]
        driveCount += Int(next.gliding) - Int(old.gliding)
        steerCount += Int(next.active) - Int(next.gliding) - Int(old.active) + Int(old.gliding)
        motions[i] = next
        bodies[i].walking = next.active != 0 && next.gliding == 0
    }

    func moveBodies(_ step: Float, gliding: Bool) {
        guard world.advance(&motions, scale: config.scale, step: step, gliding: gliding) else { return }
        for i in motions.indices {
            let motion = motions[i]
            if motion.arrived != 0 {
                if gliding { driveCount -= 1 } else { steerCount -= 1 }
                motions[i] = .init()
                bodies[i].walking = false
                if handlers.contains("arrive") { arrivals.append(bodies[i].element.style.id) }
            } else if !gliding, motion.facing != 0 {
                bodies[i].facing = motion.facing
            }
        }
    }

    func remove(at i: Int) {
        let b = bodies[i]
        if i < motions.count {
            setMotion(i, .init())
            let moved = motions.count == bodies.count ? motions.removeLast() : LoomDrive()
            if i < motions.count { motions[i] = moved }
        }
        if b.dynamic { movingCount -= 1 }
        stats.movingBodies = movingCount
        if !records.isEmpty { dropJoints(touching: b.id) }
        if !game.controllers.isEmpty { game.removeController(b.id) }
        if mouseJoint >= 0, pressed?.element === b.element {
            world.destroyJoint(mouseJoint)
            mouseJoint = -1
        }
        world.destroyBody(b.id)
        index[ObjectIdentifier(b.element)] = nil
        byBody[b.id] = nil
        bodyReleased(b)
        let last = bodies.count - 1
        if i != last {
            bodies[i] = bodies[last]
            index[ObjectIdentifier(bodies[i].element)] = i
            byBody[bodies[i].id] = i
        }
        bodies.removeLast()
    }

    func removeAll() {
        stopExtras()
        while !bodies.isEmpty { remove(at: bodies.count - 1) }
        brokenBodies.removeAll()
        stop()
        releaseExtras()
    }

    func rebuildAll() {
        removeAll()
        containerSize = .zero
        sync()
    }

    func startIfNeeded() {
        guard stopFrames == nil, !config.paused, let host, !bodies.isEmpty || mouseJoint >= 0 || ticking || game.wantsClock || hasExtras else { return }
        guard !world.isSleeping || mouseJoint >= 0 || ticking || driveCount > 0 || steerCount > 0 || !pendingPhysicsNotes.isEmpty || game.wantsClock || hasExtras else { return }
        guard admitRun() else { return }
        stats.running = true
        willStart()
        stopFrames = host.loomFrames(maxFps: config.displayHz) { [weak self] dt in self?.tick(dt) }
    }

    func stop() {
        stopFrames?()
        stopFrames = nil
        stats.running = false
        didStop()
    }

    public func tick(_ dt: Double) {
        guard let host, !config.paused else { stopExtras(); stop(); return }
        guard admitsFrame() else { stop(); return }
        let t0 = uptimeNanoseconds()
        let h = 1 / Double(game.clock.hz)
        clock += min(max(dt, 0), 0.25)
        let due = game.clock.advance(dt)
        let scaled = min(max(dt, 0), 0.25) * game.clock.timeScale
        var steps = 0
        var begins: [(String, String, Float)] = []
        var enters: [(String, String)] = []
        var notes = pendingPhysicsNotes
        pendingPhysicsNotes.removeAll(keepingCapacity: true)
        arrivals.removeAll(keepingCapacity: true)
        while steps < due {
            if game.fixedTicking && (game.clock.steps - Int64(due - steps)) % Int64(game.tickEvery) == 0 {
                host.handlePhysics("fixedTick", [.double(Double(game.tickEvery) / Double(game.clock.hz))])
            }
            if !game.controllers.isEmpty { stepControllers(Float(h)) }
            if !fields.isEmpty { applyFields() }
            if hasCouplings { solveCouplings(Float(h)) }
            world.step(Float(h), substeps: config.substeps)
            if driveCount > 0 { moveBodies(Float(h), gliding: true) }
            if steerCount > 0 { moveBodies(Float(h), gliding: false) }
            stepExtras(h)
            steps += 1
            if handlers.contains("sensor") {
                for e in world.sensorBeginEventsList where enters.count < Self.maxEventsPerFrame {
                    let (sensor, visitor) = sensorNames(e)
                    if !sensor.isEmpty || !visitor.isEmpty { enters.append((sensor, visitor)) }
                }
            }
            if handlers.contains("collide") {
                for e in world.contactBeginEvents where begins.count < Self.maxEventsPerFrame && reportsContact(e.bodyA, e.bodyB) {
                    let a = eventID(e.bodyA), b = eventID(e.bodyB)
                    if !a.isEmpty || !b.isEmpty { begins.append((a, b, e.speed * config.scale)) }
                }
            }
            collectPhysicsNotes(&notes)
        }
        stats.drawableWaitMs = 0
        notes.append(contentsOf: advanceExtras(scaled).prefix(max(0, Self.maxEventsPerFrame - notes.count)))
        let sleeping = world.isSleeping && mouseJoint < 0 && driveCount == 0 && steerCount == 0 && !hasExtras
        let settling = sleeping && (wasAwake || !ticking)
        stats.awake = showBodies(moved: steps > 0, settling: settling, alpha: game.clock.alpha)
        stats.frames += 1
        stats.steps += steps
        stats.bodies = bodies.count + extraBodies
        func spent() -> Double { max(0, Double(uptimeNanoseconds() - t0) / 1e6 - stats.drawableWaitMs) }
        let ms = spent()
        stats.lastFrameMs = ms
        stats.maxFrameMs = max(stats.maxFrameMs, ms)
        stats.totalFrameMs += ms
        if accountsFrame(ms, dt: dt, steps: steps) { return }
        for (a, b, speed) in begins {
            host.handlePhysics("collide", [.string(a), .string(b), .double(Double(speed))])
        }
        for (sensor, visitor) in enters { host.handlePhysics("sensor", [.string(sensor), .string(visitor)]) }
        for (name, args) in notes { host.handlePhysics(name, args) }
        dispatchGameNotes(host)
        let group = owner ?? self
        if !group.watchers.isEmpty { group.readBack(final: sleeping && wasAwake) }
        if ticking { runTick(host) }
        if accountsHandlers(spent, dt: dt) { return }
        onFrame?(stats)
        if sleeping {
            let stops = !ticking && !game.wantsClock
            if stops { stop() }
            didRest(stopped: stops)
            if P2Letters.shouldEmitSettle(sleeping: sleeping, wasAwake: wasAwake, hasHandler: handlers.contains("settle")) {
                host.handlePhysics("settle", [])
            }
            wasAwake = false
        } else {
            wasAwake = true
        }
        for id in arrivals { host.handlePhysics("arrive", [.string(id)]) }
    }

    func runTick(_ host: LoomPhysicsHost) {
        let interval = 1 / (Loom2D.maxTicksPerSecond[host.trust] ?? 15)
        guard clock - lastTick >= interval * 0.999 else { return }
        let elapsed = min(clock - lastTick, 0.25)
        lastTick = clock
        stats.ticks += 1
        host.handlePhysics("tick", [.double((elapsed * 1000).rounded() / 1000)])
    }

    func accountRun(_ budget: LoomEffectBudget, dt: Double, steps: Int, ms: Double) -> Bool {
        let slowdown = Self.unoptimizedSlowdown
        run.seconds += min(max(dt, 0), 0.25)
        run.frames += 1
        run.steps += steps
        run.milliseconds += ms
        run.slowFrames = ms > budget.frameMilliseconds * slowdown ? run.slowFrames + 1 : 0
        stats.runSeconds = run.seconds
        guard run.seconds >= budget.runSeconds || run.frames >= budget.runFrames || run.steps >= budget.runSteps
                || run.milliseconds >= budget.runMilliseconds * slowdown || run.slowFrames >= budget.slowFramesToStop else { return false }
        freezeRun()
        return true
    }

    func admitContinuous(fromFrame: Bool) -> Bool {
        observeHostFocus()
        guard isHostFocused() || !fromFrame && !hasHostWindow() else {
            pauseContinuous(.focus)
            return false
        }
        switch live.paused {
        case .idle?, .cpu?:
            guard userActions != live.pausedActions else { return false }
        case .focus?, nil:
            break
        }
        if live.paused != nil || !live.active {
            let resumedFromFocus = live.paused == .focus
            live = ContinuousRun(active: true, seenActions: userActions)
            if !resumedFromFocus { stats.runs += 1 }
            stats.pause = ""
            stats.frozen = false
        }
        return true
    }

    func pauseContinuous(_ reason: ContinuousPause) {
        guard live.paused == nil || reason != .focus else { return }
        live.paused = reason
        live.active = false
        live.pausedActions = userActions
        stats.pause = reason.rawValue
        stats.frozen = reason != .focus
        stop()
        if reason != .focus {
            endAllPortableLetters()
            releaseParticles()
        }
    }

    func accountContinuous(_ game: LoomContinuousBudget, dt: Double, ms: Double) -> Bool {
        let slowdown = Self.unoptimizedSlowdown
        let seconds = min(max(dt, 0), 0.25)
        if userActions != live.seenActions {
            live.seenActions = userActions
            live.idleSeconds = 0
        } else {
            live.idleSeconds += seconds
        }
        live.windowSeconds += seconds
        live.windowMilliseconds += ms
        if live.windowSeconds >= 1 {
            let perSecond = live.windowMilliseconds / live.windowSeconds
            stats.cpuMillisecondsLastSecond = perSecond
            live.overSeconds = perSecond > game.cpuMillisecondsPerSecond * slowdown ? live.overSeconds + 1 : 0
            live.windowSeconds = 0
            live.windowMilliseconds = 0
        }
        if live.overSeconds >= game.overBudgetSecondsToPause {
            pauseContinuous(.cpu)
            return true
        }
        if live.idleSeconds >= game.idleSeconds {
            pauseContinuous(.idle)
            return true
        }
        return false
    }

    func freezeRun() {
        run.active = false
        stats.frozen = true
        endAllPortableLetters()
        stop()
        releaseParticles()
    }

    func overBudget(_ ms: Double, trust: LoomTrust) -> Bool {
        guard ms > Self.frameBudgetMs[trust] ?? 4 else {
            slowFrames = 0
            return false
        }
        slowFrames += 1
        guard slowFrames >= Self.slowFramesToPause else { return false }
        config.paused = true
        stats.paused = true
        stopExtras()
        stop()
        didRest(stopped: true)
        return true
    }

    func dispatchGameNotes(_ host: LoomPhysicsHost) {
        guard !game.notes.isEmpty else { return }
        let notes = game.notes
        game.notes.removeAll(keepingCapacity: true)
        for (name, args) in notes { host.handlePhysics(name, args) }
    }

    func random() -> Float {
        rng ^= rng << 13
        rng ^= rng >> 7
        rng ^= rng << 17
        return Float(rng % 10_000) / 10_000
    }

    func scrolled(_ scroll: Element) {
        guard config.inertia > 0, let c = container else { return }
        let key = ObjectIdentifier(scroll)
        let now = scroll.scrollOffset
        guard let old = scrollOffsets[key] else {
            if c.isDescendant(of: scroll) { scrollOffsets[key] = now }
            return
        }
        scrollOffsets[key] = now
        let k = CGFloat(config.inertia)
        let dx = max(-40, min(40, (now.x - old.x) * k)), dy = max(-40, min(40, (now.y - old.y) * k))
        guard dx != 0 || dy != 0 else { return }
        let d = V2(Float(dx), Float(dy)) / config.scale
        for b in bodies where b.dynamic && b.joint != .null {
            world.setTransform(b.id, position: world.position(b.id) + d, angle: world.angle(b.id))
            world.wake(b.id)
        }
        startIfNeeded()
    }
}
