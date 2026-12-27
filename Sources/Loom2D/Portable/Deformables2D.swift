import Foundation
import LoomCore
import LoomDeformables
import LoomSIMD
import LoomUI

protocol P2DeformableDrawing: AnyObject {
    func remove(opacity: Float?)
}

public struct LoomDeformableLook {
    public enum Form {
        case body([CGPoint])
        case edges([(CGPoint, CGPoint)], width: CGFloat)
        case particles([CGPoint], radius: CGFloat)
    }

    public let element: Element
    public let form: Form
}

final class P2Deformable {
    weak var element: Element?
    var drawing: P2DeformableDrawing?
    let spec: Value
    let size: CGSize
    let drag: Bool
    var layout: CGPoint
    var body: ParticleBody
    var displayedCenter: SIMD3<Float>
    var shown: [CGPoint] = []
    var dirty = true

    init(element: Element, spec: Value, layout: CGPoint, body: ParticleBody, drag: Bool) {
        self.element = element
        self.spec = spec
        size = element.frame.size
        self.layout = layout
        self.body = body
        displayedCenter = body.center
        self.drag = drag
    }

    var shift: CGPoint { CGPoint(x: CGFloat(displayedCenter.x) - layout.x, y: CGFloat(displayedCenter.y) - layout.y) }

    var form: LoomDeformableLook.Form {
        switch body.kind {
        case .soft: return .body(shown)
        case .rope, .chain, .cloth:
            return .edges(body.edges.filter(\.intact).map { (shown[$0.a], shown[$0.b]) }, width: body.kind == .cloth ? 2 : CGFloat(body.radius * 2))
        case .fluid, .particles: return .particles(shown, radius: CGFloat(body.radius * (body.kind == .fluid ? 1.45 : 1)))
        }
    }

    func settle(alpha: Float) {
        let fraction: Float = body.sleeping ? 1 : alpha
        let positions = body.positions.indices.map { body.sample($0, alpha: fraction) }
        displayedCenter = positions.reduce(.zero, +) / Float(positions.count)
        shown = positions.map { CGPoint(x: CGFloat($0.x), y: CGFloat($0.y)) }
    }

    func contains(_ point: CGPoint) -> Bool {
        guard var a = shown.last else { return false }
        var winding = 0
        for b in shown {
            let side = (b.x - a.x) * (point.y - a.y) - (point.x - a.x) * (b.y - a.y)
            if a.y <= point.y, b.y > point.y, side > 0 { winding += 1 }
            if a.y > point.y, b.y <= point.y, side < 0 { winding -= 1 }
            a = b
        }
        return winding != 0
    }

    func intersects(_ rect: CGRect) -> Bool {
        let points: [CGPoint], reach: CGFloat
        switch form {
        case let .body(outline): (points, reach) = (outline, 0)
        case let .edges(edges, _): (points, reach) = (edges.flatMap { [$0.0, $0.1] }, 0)
        case let .particles(centers, radius): (points, reach) = (centers, radius)
        }
        guard let first = points.first else { return false }
        var low = first, high = first
        for p in points {
            low = CGPoint(x: min(low.x, p.x), y: min(low.y, p.y))
            high = CGPoint(x: max(high.x, p.x), y: max(high.y, p.y))
        }
        return CGRect(x: low.x, y: low.y, width: high.x - low.x, height: high.y - low.y).insetBy(dx: -reach, dy: -reach).intersects(rect)
    }
}

extension LoomPhysicsSimulation {
    func syncDeformable(_ e: Element, origin: CGPoint, kind: ParticleKind, spec: LoomRecord) -> Bool {
        let key = ObjectIdentifier(e)
        let (layout, start) = center(of: e, origin: origin)
        if let model = deformables.first(where: { $0.element === e }), model.spec == e.style.body, model.size == e.frame.size {
            model.layout = layout
            model.dirty = true
            return true
        }
        if let index = deformables.firstIndex(where: { $0.element === e }) { removeDeformable(index) }
        let limit = host?.trust == .untrusted ? 96 : 384
        let used = deformables.reduce(0) { $0 + $1.body.positions.count }
        guard used + 8 <= limit, e.frame.width > 0, e.frame.height > 0 else { return false }
        let maximum = min(limit - used, ParticleBody.maxParticles)
        let count = Int(P2Spec.float(spec["particles"], Float(min(24, maximum)), 4...Float(maximum)))
        let initial = SIMD3(Float(start.x), Float(start.y), 0)
        let dimensions = SIMD3(Float(e.frame.width), Float(e.frame.height), 0)
        let velocity = LoomPhysicsMaterial.vector(spec["velocity"], dimensions: 2, limit: 20_000) ?? .zero
        var seed = config.seed
        for byte in e.style.id.utf8 { seed = (seed ^ UInt64(byte)) &* 1099511628211 }
        var body = ParticleBody(kind: kind, center: initial, size: dimensions, count: count,
                                pressure: P2Spec.float(spec["pressure"], 1, 0.1...2), compressibility: P2Spec.float(spec["compressibility"], 0.05, 0...20),
                                minimumMeasure: P2Spec.float(spec["minArea"], 0.55, 0.1...1), stiffness: P2Spec.float(spec["stiffness"], 0.65, 0.05...1),
                                tearRatio: P2Spec.float(spec["tear"], 0, 0...20), damping: P2Spec.float(spec["linearDamping"], 4, 0...60),
                                pinned: spec["pinned"]?.isTruthy ?? false, velocity: velocity, seed: seed)
        body.gravityScale = P2Spec.float(spec["gravityScale"], 1, -10...10)
        body.category = game.bits(spec["layer"]) ?? LoomPhysicsMaterial.bits(spec["category"], default: 1)
        body.mask = spec["collide"]?.isTruthy == false ? 0 : game.bits(spec["collidesWith"]) ?? LoomPhysicsMaterial.bits(spec["mask"], default: .max)
        let model = P2Deformable(element: e, spec: e.style.body, layout: layout, body: body, drag: spec["drag"]?.isTruthy ?? false)
        deformables.append(model)
        if let i = index[key] { remove(at: i) }
        return true
    }

    func removeDeformable(_ index: Int) {
        let model = deformables.remove(at: index)
        model.drawing?.remove(opacity: model.element.map { Float($0.style.opacity) })
        if grabbedDeformable?.model === model { grabbedDeformable = nil }
    }

    func removeDeformables() {
        while !deformables.isEmpty { removeDeformable(deformables.count - 1) }
    }

    func pruneDeformables() {
        for i in deformables.indices.reversed() {
            guard let e = deformables[i].element, deformableSeen.contains(ObjectIdentifier(e)) else { removeDeformable(i); continue }
        }
    }

    func showDeformables(alpha: Float) {
        for model in deformables where model.dirty {
            model.settle(alpha: alpha)
            model.dirty = !drawDeformable(model)
        }
    }

    func deformable(for element: Element) -> P2Deformable? {
        deformables.isEmpty ? nil : deformables.first { $0.element === element }
    }

    public func deformableLooks(in container: Element) -> [LoomDeformableLook] {
        guard let w = worlds.first(where: { $0.container === container }) else { return [] }
        return w.deformables.compactMap { model in model.element.map { LoomDeformableLook(element: $0, form: model.form) } }
    }

    public func deformableLook(of element: Element) -> LoomDeformableLook? {
        world(of: element)?.deformable(for: element).map { LoomDeformableLook(element: element, form: $0.form) }
    }

    var deformablesAwake: Bool { deformables.contains { !$0.body.sleeping } }

    func stepDeformables(_ elapsed: Double) -> (alpha: Float, events: [(String, [Value])]) {
        guard !deformables.isEmpty else { return (1, []) }
        let h = 1.0 / 240
        deformableTime += min(max(elapsed, 0), 0.1)
        guard deformableTime >= h, deformablesAwake else { return (1, []) }
        let steps = min(8, Int(deformableTime / h))
        deformableTime = (deformableTime - Double(steps) * h).truncatingRemainder(dividingBy: h)
        let tracksSensors = handlers.contains("physicsSensorEnter") || handlers.contains("physicsSensorExit")
        var colliders: [ParticleCollider] = []
        var sensors: [ParticleSensor] = []
        for body in bodies where colliders.count + sensors.count < 64 {
            guard case let .record(r) = body.spec else { continue }
            let isSensor = r["type"]?.asString == "sensor" || r["sensor"]?.isTruthy == true
            if isSensor && !tracksSensors { continue }
            let geometry = P2BodyPlan.geometry(body.element, r, scale: config.scale)
            var half = SIMD3<Float>.zero
            var rounded: Float = 0
            switch geometry {
            case let .circle(_, radius): rounded = radius * config.scale
            default:
                guard let hull = world.outline(of: geometry) else { continue }
                for vertex in hull.points {
                    half.x = max(half.x, abs(vertex.x * config.scale))
                    half.y = max(half.y, abs(vertex.y * config.scale))
                }
                rounded = hull.radius * config.scale
            }
            let position = world.position(body.id) * config.scale
            let collider = ParticleCollider(center: SIMD3(position.x, position.y, 0), half: half,
                                            rotation: simd_quatf(angle: world.angle(body.id), axis: SIMD3(0, 0, 1)), rounded: rounded,
                                            category: body.category, mask: body.mask, oneWay: !isSensor && r["oneWay"]?.isTruthy == true)
            if isSensor {
                sensors.append(ParticleSensor(key: body.id, name: body.element.style.id, shape: collider))
            } else {
                colliders.append(collider)
            }
        }
        let xmax = Float(containerSize.width), ymax = Float(containerSize.height)
        let gravity = world.gravity * config.scale
        let g = SIMD3(gravity.x, gravity.y, 0)
        var events: [(String, [Value])] = []
        let rectClamp: (Float, Float, Float, Float)? = config.bounds ? (0, 0, xmax, ymax) : nil
        let surfaces: [(P2Deformable, ParticleSurface)] = deformables.count > 1 ? deformables.compactMap {
            guard let surface = ParticleSurface($0.body) else { return nil }
            return ($0, surface)
        } : []
        for model in deformables where !model.body.sleeping {
            let category = model.body.category, mask = model.body.mask, scale = model.body.gravityScale
            let bounds = model.body.bounds
            let neighborSurfaces = surfaces.filter { other, surface in
                other !== model && surface.category & mask != 0 && surface.mask & category != 0 &&
                    surface.overlaps(lower: bounds.lower, upper: bounds.upper, radius: model.body.radius + 16)
            }.map { $0.1 }
            let filteredColliders = colliders.filter { $0.category & mask != 0 && $0.mask & category != 0 }
            let id = Value.string(model.element?.style.id ?? "")
            if fields.isEmpty {
                let wasSleeping = model.body.sleeping
                let sensorEvents = model.body.stepBatch(
                    substeps: steps,
                    gravity: g,
                    obstacles: filteredColliders,
                    surfaces: neighborSurfaces,
                    filterMasks: false,
                    rectClamp: rectClamp,
                    trackSensors: tracksSensors,
                    sensors: sensors
                )
                for (sensor, entered) in sensorEvents {
                    let event = entered ? "physicsSensorEnter" : "physicsSensorExit"
                    if handlers.contains(event) && events.count < Self.maxEventsPerFrame {
                        events.append((event, [.string(sensor), id]))
                    }
                }
                if model.body.torn > 0 && handlers.contains("physicsBreak") && events.count < Self.maxEventsPerFrame {
                    events.append(("physicsBreak", [id, .string("edge"), .double(Double(model.body.torn))]))
                }
                if model.body.sleeping && !wasSleeping && handlers.contains("physicsSleep") && events.count < Self.maxEventsPerFrame {
                    events.append(("physicsSleep", [id]))
                }
            } else {
                let fg = g * scale
                for _ in 0..<steps {
                    let wasSleeping = model.body.sleeping
                    let positions = model.body.positions
                    let velocities = model.body.particleVelocities()
                    var accels = [SIMD3<Float>](repeating: .zero, count: positions.count)
                    for i in positions.indices {
                        accels[i] = fieldAcceleration(positions[i], velocity: velocities[i], gravity: fg, category: category)
                    }
                    let sensorEvents = model.body.stepBatch(
                        substeps: 1,
                        gravity: g,
                        accelerations: accels,
                        obstacles: filteredColliders,
                        surfaces: neighborSurfaces,
                        filterMasks: false,
                        rectClamp: rectClamp,
                        trackSensors: tracksSensors,
                        sensors: sensors
                    )
                    for (sensor, entered) in sensorEvents {
                        let event = entered ? "physicsSensorEnter" : "physicsSensorExit"
                        if handlers.contains(event) && events.count < Self.maxEventsPerFrame {
                            events.append((event, [.string(sensor), id]))
                        }
                    }
                    if model.body.torn > 0 && handlers.contains("physicsBreak") && events.count < Self.maxEventsPerFrame {
                        events.append(("physicsBreak", [id, .string("edge"), .double(Double(model.body.torn))]))
                    }
                    if model.body.sleeping && !wasSleeping && handlers.contains("physicsSleep") && events.count < Self.maxEventsPerFrame {
                        events.append(("physicsSleep", [id]))
                    }
                    if model.body.sleeping { break }
                }
            }
            model.dirty = true
        }
        return (Float(deformableTime / h), events)
    }

    func appendDeformableIDs(from a: V2, to b: V2, into result: inout [String]) {
        guard !deformables.isEmpty else { return }
        let bounds = CGRect(x: CGFloat(min(a.x, b.x)), y: CGFloat(min(a.y, b.y)), width: CGFloat(abs(b.x - a.x)), height: CGFloat(abs(b.y - a.y)))
        for model in deformables {
            if let id = model.element?.style.id, !id.isEmpty, model.intersects(bounds) { result.append(id) }
        }
    }

    func hitDeformable(_ point: SIMD3<Float>) -> P2Deformable? {
        deformables.reversed().first { model in
            let p = CGPoint(x: CGFloat(point.x), y: CGFloat(point.y))
            if model.body.kind == .soft, model.contains(p) { return true }
            let reach = model.body.radius + 7
            return model.body.positions.contains { simd_distance_squared($0, point) <= reach * reach }
        }
    }

    func grabDeformable(at q: CGPoint) -> Bool {
        let point = SIMD3(Float(q.x), Float(q.y), 0)
        guard let model = hitDeformable(point), model.drag, let e = model.element else { return false }
        let wasSleeping = model.body.sleeping
        guard let offset = model.body.beginGrab(at: point) else { return false }
        grabbedDeformable = (model, offset)
        if wasSleeping { queueDeformableWake(model) }
        pressed = (e, q, false)
        startIfNeeded()
        return true
    }

    func dragDeformable(to q: CGPoint) {
        if let grab = grabbedDeformable { grab.model.body.updateGrab(SIMD3(Float(q.x), Float(q.y), 0) + grab.offset) }
    }

    func releaseDeformable() {
        grabbedDeformable?.model.body.updateGrab(nil)
        grabbedDeformable = nil
    }

    func nearestDeformable(from a: V2, to b: V2, mask: UInt32, within fraction: Float) -> (fraction: Float, normal: V2, id: String)? {
        var nearest: (fraction: Float, normal: V2, id: String)?
        for model in deformables where model.body.category & mask != 0 {
            if let hit = model.body.raycast(from: SIMD3(a.x, a.y, 0), to: SIMD3(b.x, b.y, 0)), hit.fraction < nearest?.fraction ?? fraction {
                nearest = (hit.fraction, V2(hit.normal.x, hit.normal.y), model.element?.style.id ?? "")
            }
        }
        return nearest
    }

    func wakeDeformables() {
        for model in deformables where model.body.sleeping {
            queueDeformableWake(model)
            model.body.wake()
        }
    }

    func queueDeformableWake(_ model: P2Deformable) {
        guard handlers.contains("physicsWake"), pendingPhysicsNotes.count < Self.maxEventsPerFrame else { return }
        pendingPhysicsNotes.append(("physicsWake", [.string(model.element?.style.id ?? "")]))
    }

    func performDeformable(_ name: String, _ args: [Value]) -> Bool {
        guard !deformables.isEmpty, let id = args.first?.asString,
              let model = deformables.first(where: { $0.element?.style.id == id }),
              ["p2d.push", "p2d.velocity", "p2d.place"].contains(name), args.count >= 3 else { return false }
        let p = SIMD3(P2Spec.float(args[1], 0, -100_000...100_000), P2Spec.float(args[2], 0, -100_000...100_000), 0)
        if model.body.sleeping { queueDeformableWake(model) }
        if name == "p2d.place" {
            model.body.move(by: p - model.body.center)
        } else {
            model.body.kick(p, replacing: name == "p2d.velocity")
        }
        model.dirty = true
        return true
    }

    func queryDeformable(_ name: String, _ args: [Value]) -> Value? {
        func number(_ i: Int) -> Float? {
            guard let v = args.finiteFloat(at: i), abs(v) <= 100_000 else { return nil }
            return v
        }
        switch name {
        case "p2d.body":
            guard let id = args.first?.asString, let model = deformables.first(where: { $0.element?.style.id == id }) else { return nil }
            let p = model.body.center
            return .record(["x": .double(Double(p.x)), "y": .double(Double(p.y)), "measure": .double(Double(model.body.measure)),
                            "restMeasure": .double(Double(model.body.restMeasure)), "sleeping": .bool(model.body.sleeping)])
        case "p2d.pointQuery":
            guard !deformables.isEmpty, let x = number(0), let y = number(1),
                  let id = hitDeformable(SIMD3(x, y, 0))?.element?.style.id else { return nil }
            return .string(id)
        default:
            return nil
        }
    }
}
