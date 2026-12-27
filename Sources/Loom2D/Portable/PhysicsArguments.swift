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
        if case let .record(r) = v {
            if let s = r["scale"]?.asDouble, s.isFinite, s >= 1, s <= 1000 { scale = Float(s) }
            if let g = r["gravity"]?.asList, g.count == 2 {
                gravity = V2(P2Spec.float(g[0], gravity.x, -1e6...1e6), P2Spec.float(g[1], gravity.y, -1e6...1e6))
            }
            if let b = r["bounds"] { bounds = b.isTruthy }
            if let p = r["paused"] { paused = p.isTruthy }
            if let p = r["pauseAnimations"] { pauseAnimations = p.isTruthy }
            if let s = r["substeps"]?.asDouble, s.isFinite { substeps = Int(max(1, min(8, s))) }
            if let h = r["hz"]?.asDouble, h.isFinite {
                displayHz = max(30, min(240, h))
                hz = Float(displayHz)
            }
            if let s = r["seed"]?.asDouble, s.isFinite { seed = UInt64(max(1, min(abs(s), 9_007_199_254_740_991))) }
            if let m = r["maxBodies"]?.asDouble, m.isFinite { maxBodies = Int(max(0, min(4000, m))) }
            if let k = r["inertia"]?.asDouble, k.isFinite { inertia = Float(max(0, min(1, k))) }
            continuous = r["continuous"]?.isTruthy ?? false
        }
        maxBodies = min(maxBodies, Loom2D.maxBodies[trust] ?? 200)
        guard let budget else {
            continuous = false
            return
        }
        maxBodies = min(maxBodies, budget.bodies)
        if continuous, let game = budget.continuous {
            maxBodies = min(maxBodies, game.bodies)
            displayHz = displayHz > 0 ? min(displayHz, game.framesPerSecond) : game.framesPerSecond
            hz = min(hz, Float(game.stepHz))
        } else {
            continuous = false
            displayHz = displayHz > 0 ? min(displayHz, budget.framesPerSecond) : budget.framesPerSecond
            hz = min(hz, Float(budget.stepHz))
        }
        substeps = min(substeps, 4)
    }
}

struct P2BodyPlan {
    let type: P2BodyType, isPlatformer: Bool, drag: Bool, breakImpulse: Float
    let body: P2BodyDef, shape: P2ShapeDef, geometry: P2Geometry

    static func isLetters(_ body: Value) -> Bool {
        guard case let .record(r) = body else { return false }
        return r["letters"]?.isTruthy == true
    }

    static func moves(_ r: LoomRecord) -> Bool { type(r["type"]?.asString ?? "dynamic") != .static }

    private static func type(_ name: String) -> P2BodyType {
        switch name {
        case "static", "sensor": return .static
        case "kinematic", "platformer": return .kinematic
        default: return .dynamic
        }
    }

    init(_ e: Element, _ r: LoomRecord, at start: CGPoint, scale s: Float, bits: (Value?) -> UInt32?) {
        let name = r["type"]?.asString ?? "dynamic"
        type = Self.type(name)
        isPlatformer = name == "platformer"
        drag = r["drag"]?.isTruthy ?? false
        breakImpulse = P2Spec.float(r["breakImpulse"], name == "breakable" ? 1 : 0, 0...1_000_000)
        var d = P2BodyDef(type: type, position: V2(Float(start.x), Float(start.y)) / s, angle: Float(e.style.rotation) * .pi / 180)
        d.bullet = r["bullet"]?.isTruthy ?? false
        d.fixedRotation = isPlatformer || (r["fixedRotation"]?.isTruthy ?? false)
        d.linearDamping = P2Spec.float(r["linearDamping"], 0, 0...1000)
        d.angularDamping = P2Spec.float(r["angularDamping"], 0.05, 0...1000)
        d.gravityScale = P2Spec.float(r["gravityScale"], 1, -100...100)
        if let v = r["velocity"]?.asList, v.count == 2 { d.linearVelocity = V2(P2Spec.float(v[0], 0, -20_000...20_000), P2Spec.float(v[1], 0, -20_000...20_000)) / s }
        d.angularVelocity = P2Spec.float(r["spin"], 0, -7200...7200) * .pi / 180
        body = d
        var sd = P2ShapeDef()
        let material = LoomPhysicsMaterial(r["material"]?.asString)
        sd.density = P2Spec.float(r["density"], material.density, 0.001...1000)
        sd.friction = P2Spec.float(r["friction"], material.friction, 0...10)
        sd.restitution = P2Spec.float(r["restitution"], material.restitution, 0...1.5)
        sd.sensor = name == "sensor" || r["sensor"]?.isTruthy == true
        sd.oneWay = type == .static && r["oneWay"]?.isTruthy == true
        sd.categoryBits = bits(r["layer"]) ?? LoomPhysicsMaterial.bits(r["category"], default: 1)
        sd.maskBits = bits(r["collidesWith"]) ?? LoomPhysicsMaterial.bits(r["mask"], default: .max)
        sd.events = r["events"]?.isTruthy ?? true
        sd.rollingResistance = P2Spec.float(r["rolling"], 0, 0...10)
        if let collide = r["collide"], !collide.isTruthy { sd.categoryBits = 0x4000_0000; sd.maskBits = 0 }
        shape = sd
        geometry = isPlatformer ? .box(halfWidth: Float(e.frame.width) / (2 * s), halfHeight: Float(e.frame.height) / (2 * s), center: .zero, angle: 0, radius: 0) : Self.geometry(e, r, scale: s)
    }

    static func geometry(_ e: Element, _ r: LoomRecord, scale s: Float) -> P2Geometry {
        let w = Float(e.frame.width) / s, h = Float(e.frame.height) / s
        let shape = r["shape"]?.asString ?? (e.kind == .circle ? "circle" : (e.style.cornerRadius > 0 ? "rounded" : "box"))
        switch shape {
        case "circle":
            let radius = r["radius"]?.asDouble.map { Float($0) / s } ?? min(w, h) / 2
            return .circle(center: .zero, radius: max(radius, 0.001))
        case "capsule":
            if w >= h {
                let rr = h / 2
                return .capsule(V2(-(w / 2 - rr), 0), V2(w / 2 - rr, 0), radius: rr)
            }
            let rr = w / 2
            return .capsule(V2(0, -(h / 2 - rr)), V2(0, h / 2 - rr), radius: rr)
        case "rounded":
            let rr = min(Float(r["radius"]?.asDouble ?? Double(e.style.cornerRadius)) / s, min(w, h) / 2 - 0.001)
            if rr <= 0 { return .box(halfWidth: w / 2, halfHeight: h / 2, center: .zero, angle: 0, radius: 0) }
            return .box(halfWidth: max(w / 2 - rr, 0.001), halfHeight: max(h / 2 - rr, 0.001), center: .zero, angle: 0, radius: rr)
        default:
            return .box(halfWidth: w / 2, halfHeight: h / 2, center: .zero, angle: 0, radius: 0)
        }
    }
}
