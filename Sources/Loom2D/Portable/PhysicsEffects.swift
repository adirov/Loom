import CLoomBridge
import Foundation
import LoomCore
import LoomSIMD
import LoomUI

public struct P2ParticleSample: Equatable {
    public var px: Float
    public var py: Float
    public var axx: Float
    public var axy: Float
    public var ayx: Float
    public var ayy: Float
    public var rgb: UInt32
    public var alpha: Float
    public var shape: UInt32
}

public struct P2LetterTransform: Equatable {
    public var dx: CGFloat
    public var dy: CGFloat
    public var cos: CGFloat
    public var sin: CGFloat

    public init(dx: CGFloat, dy: CGFloat, cos: CGFloat, sin: CGFloat) {
        self.dx = dx
        self.dy = dy
        self.cos = cos
        self.sin = sin
    }
}

public protocol LoomPhysicsLetters: AnyObject {
    var frames: [CGRect] { get }
    var isActive: Bool { get }
    func setTransform(_ index: Int, _ transform: P2LetterTransform)
    func end()
}

struct PortableLetterHost {
    unowned let element: Element
    var origin: CGPoint
}

struct PortableLetterSet {
    unowned let element: Element
    let letters: LoomPhysicsLetters
    var ids: [Int32]
    var joints: [Int32]
    var rest: [CGPoint]
    var origin: CGPoint
    var started: Double
    var spring: P2Letters.Spring
    var snap: [P2Letters.Pose]?
    var snapStart: Double = 0
}

extension LoomPhysicsSimulation {
    public var activePortableLetterSets: Int { portableLetterSets.count }

    public var portableLetterBodies: Int { portableLetterSets.reduce(0) { $0 + $1.ids.count } }

    public var portableParticleCount: Int { particles?.count ?? 0 }

    public func particleSamples(in container: Element) -> [P2ParticleSample] {
        guard let target = worlds.first(where: { $0.container === container }),
              let particles = target.particles,
              particles.count > 0 else { return [] }
        return particles.samples()
    }

    func emitParticles(_ n: Int, colors: [UInt32] = [], start: LoomConfettiEmission) {
        guard let host, canEmitParticles() else { return }
        if host.effectBudget != nil, !admitRun() { return }
        let limit = Loom2D.particleLimit(trust: host.trust, budget: host.effectBudget)
        guard limit > 0 else { return }
        var room = n
        if host.effectBudget != nil {
            let used = worlds.reduce(0) { $0 + ($1.particles?.count ?? 0) }
            room = min(n, max(0, limit - used))
        }
        guard room > 0 else { return }
        let p = particles ?? P2Particles(limit: limit)
        p.emit(room, colors: colors, start: start, seed: &rng)
        stats.particles = p.count
        guard p.count > 0 else {
            particles = nil
            return
        }
        particles = p
        didEmitParticles(p)
        startIfNeeded()
    }

    func stepParticles(_ dt: Float) {
        guard let particles else { return }
        particles.step(dt, gravity: config.gravity, floor: config.bounds ? Float(containerSize.height) : nil)
        stats.particles = particles.count
        didStepParticles(particles)
        if particles.count == 0 { self.particles = nil }
    }

    func releaseParticles() {
        let had = (particles?.count ?? 0) > 0
        particles?.clear()
        particles = nil
        stats.particles = 0
        didReleaseParticles(hadParticles: had)
    }

    func performConfetti(_ name: String, _ args: [Value]) -> Bool {
        guard let host else { return false }
        switch name {
        case "p2d.burst":
            guard let x = P2Confetti.point(args, at: 0), let y = P2Confetti.point(args, at: 1) else { return true }
            let n = P2Confetti.count(args, at: 2, fallback: P2Confetti.burstCount)
            let power = P2Confetti.burstPower(args)
            let colors = P2Confetti.palette(args.count > 4 ? args[4] : .null, theme: host.physicsTheme)
            emitParticles(n, colors: colors, start: .init(x: x, y: y, power: power, burst: 1))
        case "p2d.confetti":
            let n = P2Confetti.count(args, at: 0, fallback: P2Confetti.confettiCount)
            emitParticles(n, start: .init(x: Float(containerSize.width), y: 0, power: 0, burst: 0))
        default:
            return false
        }
        return true
    }

    func portableLetterSet(_ id: String) -> Int? {
        if let k = portableLetterSets.firstIndex(where: { $0.element.style.id == id }) { return k }
        guard let host, let letterHost = portableLetterHosts.values.first(where: { $0.element.style.id == id }) else { return nil }
        let e = letterHost.element
        guard case let .record(r) = e.style.body, let letters = host.beginPhysicsLetters(e) else { return nil }
        guard !letters.frames.isEmpty,
              P2Letters.canBegin(currentBodies: bodies.count + portableLetterBodies, letterCount: letters.frames.count, maxBodies: config.maxBodies) else {
            letters.end()
            return nil
        }
        let s = config.scale
        let spec = P2Letters.Config(r)
        let sd = spec.shapeDef
        var bd = spec.bodyDef
        var ids: [Int32] = []
        var rest: [CGPoint] = []
        ids.reserveCapacity(letters.frames.count)
        rest.reserveCapacity(letters.frames.count)
        for f in letters.frames {
            let c = P2Letters.restCenter(for: f, origin: letterHost.origin)
            bd.position = V2(Float(c.x), Float(c.y)) / s
            let id = world.createBody(bd)
            world.addShape(id, P2Letters.boxGeometry(for: f, scale: s), sd)
            ids.append(id)
            rest.append(c)
        }
        portableLetterSets.append(PortableLetterSet(
            element: e,
            letters: letters,
            ids: ids,
            joints: [Int32](repeating: -1, count: ids.count),
            rest: rest,
            origin: letterHost.origin,
            started: clock,
            spring: spec.spring
        ))
        return portableLetterSets.count - 1
    }

    func syncPortableLetters() {
        var k = portableLetterSets.count - 1
        while k >= 0 {
            let set = portableLetterSets[k]
            if !set.letters.isActive || portableLetterHosts[ObjectIdentifier(set.element)]?.origin != set.origin {
                endPortableLetters(at: k)
            }
            k -= 1
        }
    }

    func stepPortableLetters(alpha: Float) -> Int {
        let s = CGFloat(config.scale)
        var awake = 0
        var changed = false
        var k = portableLetterSets.count - 1
        while k >= 0 {
            defer { k -= 1 }
            guard portableLetterSets[k].letters.isActive else {
                endPortableLetters(at: k)
                changed = true
                continue
            }
            if let from = portableLetterSets[k].snap {
                switch P2Letters.snapStep(started: portableLetterSets[k].snapStart, clock: clock) {
                case .finished:
                    endPortableLetters(at: k)
                    changed = true
                    continue
                case let .active(left):
                    let letters = portableLetterSets[k].letters
                    for (i, f) in from.enumerated() {
                        let pose = P2Letters.snapPose(f, left: left)
                        letters.setTransform(i, P2LetterTransform(dx: pose.dx, dy: pose.dy, cos: cos(pose.angle), sin: sin(pose.angle)))
                    }
                    awake += from.count
                    changed = true
                    continue
                }
            }
            let age = clock - portableLetterSets[k].started
            for (i, id) in portableLetterSets[k].ids.enumerated() where portableLetterSets[k].joints[i] < 0 {
                let y = CGFloat(world.position(id).y) * s
                if P2Letters.shouldCatch(velocityY: world.linearVelocity(id).y, y: y, restY: portableLetterSets[k].rest[i].y, age: age, catchAfter: portableLetterSets[k].spring.catchAfter) {
                    let rest = portableLetterSets[k].rest[i]
                    let spring = portableLetterSets[k].spring
                    portableLetterSets[k].joints[i] = world.createJoint(
                        P2Letters.catchJoint(body: id, ground: world.groundBody, rest: rest, scale: config.scale, gravity: world.gravity, spring: spring)
                    )
                }
            }
            let set = portableLetterSets[k]
            var motion = P2Letters.Motion()
            for (i, id) in set.ids.enumerated() {
                let xf = world.interpolatedTransform(id, alpha: alpha)
                let dx = CGFloat(xf.p.x) * s - set.rest[i].x
                let dy = CGFloat(xf.p.y) * s - set.rest[i].y
                set.letters.setTransform(i, P2LetterTransform(dx: dx, dy: dy, cos: CGFloat(xf.q.x), sin: CGFloat(xf.q.y)))
                motion.record(caught: set.joints[i] >= 0, dx: dx, dy: dy, cos: xf.q.x, sin: xf.q.y,
                              velocity: world.linearVelocity(id), angularVelocity: world.angularVelocity(id))
            }
            awake += set.ids.count
            changed = true
            if motion.shouldBeginSnap(age: age, scale: config.scale) {
                beginPortableSnap(k)
            }
        }
        if changed { host?.physicsPictureChanged() }
        return awake
    }

    func beginPortableSnap(_ k: Int) {
        let s = CGFloat(config.scale)
        var from: [P2Letters.Pose] = []
        from.reserveCapacity(portableLetterSets[k].ids.count)
        for (i, id) in portableLetterSets[k].ids.enumerated() {
            let p = world.position(id)
            from.append(P2Letters.Pose(dx: CGFloat(p.x) * s - portableLetterSets[k].rest[i].x,
                                       dy: CGFloat(p.y) * s - portableLetterSets[k].rest[i].y,
                                       angle: CGFloat(world.angle(id))))
            world.destroyBody(id)
        }
        portableLetterSets[k].ids = []
        portableLetterSets[k].snap = from
        portableLetterSets[k].snapStart = clock
    }

    func wakePortableLetters() {
        for set in portableLetterSets {
            for id in set.ids { world.wake(id) }
        }
    }

    func endPortableLetters(at k: Int) {
        let set = portableLetterSets.remove(at: k)
        for id in set.ids { world.destroyBody(id) }
        set.letters.end()
        host?.physicsPictureChanged()
    }

    func endAllPortableLetters() {
        while !portableLetterSets.isEmpty { endPortableLetters(at: portableLetterSets.count - 1) }
    }
}
