import CLoomBridge
import Foundation
import LoomCore
import LoomSIMD
import LoomUI

struct P2Configuration: Equatable {
    var scale: Float = 50, gravity = V2(0, 1500), bounds = true
    var paused = false, pauseAnimations = false
    var substeps = 4, hz: Float = 120, displayHz: Double = 0
    var seed: UInt64 = 1, maxBodies = 4000
    var inertia: Float = 0, continuous = false

    init() {}

    init(_ v: Value, trust: LoomTrust, budget: LoomEffectBudget?) {
        let game = budget?.continuous
        let limits = LoomPhysicsLimits(cap: Loom2D.maxBodies[trust] ?? 200, bodies: budget?.bodies ?? 0,
                                       fps: budget?.framesPerSecond ?? 0, steps: budget?.stepHz ?? 0,
                                       gameBodies: game?.bodies ?? 0, gameFPS: game?.framesPerSecond ?? 0,
                                       gameSteps: game?.stepHz ?? 0, limited: budget != nil, games: game != nil)
        let bytes = LoomRustPacket(v).bytes
        let c = loom_physics_settings(bytes, bytes.count, limits)
        guard c.scale > 0 else {
            maxBodies = 0
            return
        }
        (scale, gravity, bounds) = (c.scale, V2(c.gx, c.gy), c.bounds)
        (paused, pauseAnimations) = (c.paused, c.animations)
        (substeps, hz, displayHz) = (c.substeps, c.hz, c.display)
        (seed, maxBodies) = (c.seed, c.count)
        (inertia, continuous) = (c.inertia, c.continuous)
    }
}

struct P2BodyPlan {
    let type: P2BodyType, isPlatformer: Bool, drag: Bool, breakImpulse: Float
    let body: P2BodyDef, shape: P2ShapeDef, geometry: P2Geometry

    static func isLetters(_ body: Value) -> Bool {
        guard case let .record(r) = body else { return false }
        return r["letters"]?.isTruthy == true
    }

    let collider: LoomPhysicsCollider

    init(_ e: Element, _ r: LoomRecord, at start: CGPoint, scale s: Float, bits: (Value?) -> UInt32?) {
        let place = LoomPhysicsPlacement(width: e.frame.width, height: e.frame.height, corner: e.style.cornerRadius,
                                         rotation: Float(e.style.rotation), scale: s, x: Float(start.x), y: Float(start.y),
                                         category: bits(r["layer"]) ?? LoomPhysicsMaterial.bits(r["category"], default: 1),
                                         mask: bits(r["collidesWith"]) ?? LoomPhysicsMaterial.bits(r["mask"], default: .max),
                                         circle: e.kind == .circle)
        let bytes = LoomRustPacket(.record(r)).bytes
        let p = loom_physics_plan(bytes, bytes.count, place)
        (isPlatformer, drag, breakImpulse, collider) = (p.platformer, p.drag, p.breakImpulse, p.collider)
        type = P2BodyType(rawValue: p.kind) ?? .static
        var d = P2BodyDef(type: type, position: V2(p.x, p.y), angle: p.angle)
        (d.bullet, d.fixedRotation) = (p.bullet, p.fixedRotation)
        (d.linearDamping, d.angularDamping, d.gravityScale) = (p.linear, p.angular, p.gravity)
        (d.linearVelocity, d.angularVelocity) = (V2(p.vx, p.vy), p.spin)
        body = d
        var sd = P2ShapeDef(density: p.density, friction: p.friction, restitution: p.restitution)
        (sd.sensor, sd.oneWay, sd.events) = (p.collider.sensor, p.oneWay, p.events)
        (sd.categoryBits, sd.maskBits, sd.rollingResistance) = (p.category, p.mask, p.rolling)
        shape = sd
        switch p.geometry {
        case 1: geometry = .circle(center: .zero, radius: p.radius)
        case 2: geometry = .capsule(V2(p.ax, p.ay), V2(p.bx, p.by), radius: p.radius)
        default: geometry = .box(halfWidth: p.ax, halfHeight: p.ay, center: .zero, angle: 0, radius: p.radius)
        }
    }

    static func geometry(_ e: Element, _ r: LoomRecord, scale s: Float) -> P2Geometry {
        P2BodyPlan(e, r, at: .zero, scale: s, bits: { _ in nil }).geometry
    }
}
