import Foundation
import LoomCore
import LoomSIMD

extension LoomPhysicsSimulation {
    func eventID(_ body: Int32) -> String {
        if let i = byBody[body] { return bodies[i].element.style.id }
        return tileOwner(body) ?? ""
    }

    func reportsContact(_ a: Int32, _ b: Int32) -> Bool {
        guard !eventPairs.isEmpty else { return true }
        let ca = byBody[a].map { bodies[$0].category } ?? 1, cb = byBody[b].map { bodies[$0].category } ?? 1
        return LoomPhysicsMaterial.pairMatches(eventPairs, ca, cb)
    }

    func fieldAcceleration(_ point: SIMD3<Float>, velocity: SIMD3<Float>, gravity: SIMD3<Float>, category: UInt32) -> SIMD3<Float> {
        fields.reduce(.zero) { $0 + $1.acceleration(at: point, velocity: velocity, gravity: gravity, category: category) }
    }

    func applyFields() {
        let s = config.scale
        for b in bodies where world.bodyType(b.id) == .dynamic && world.isAwake(b.id) {
            let p = world.position(b.id) * s, v = world.linearVelocity(b.id) * s, g = world.gravity * (s * b.gravityScale)
            let a = fieldAcceleration(SIMD3(p.x, p.y, 0), velocity: SIMD3(v.x, v.y, 0), gravity: SIMD3(g.x, g.y, 0), category: b.category)
            if simd_length_squared(a) > 0.0001 { world.applyForce(b.id, V2(a.x, a.y) * (world.mass(b.id) / s)) }
        }
    }

    func collectPhysicsNotes(_ notes: inout [(String, [Value])]) {
        func append(_ event: String, _ args: @autoclosure () -> [Value]) {
            if notes.count < Self.maxEventsPerFrame && handlers.contains(event) { notes.append((event, args())) }
        }
        if handlers.contains("physicsContactEnd") {
            for event in world.contactEndEvents where reportsContact(event.bodyA, event.bodyB) {
                append("physicsContactEnd", [.string(eventID(event.bodyA)), .string(eventID(event.bodyB))])
            }
        }
        if handlers.contains("physicsSensorExit") || handlers.contains("physicsSensorEnter") {
            for (name, list) in [("physicsSensorEnter", world.sensorBeginEventsList), ("physicsSensorExit", world.sensorEndEventsList)] {
                for event in list {
                    let (sensor, visitor) = sensorNames(event)
                    append(name, [.string(sensor), .string(visitor)])
                }
            }
        }
        if handlers.contains("physicsContactBegin") {
            let reported = world.contactBeginEvents.lazy.filter { self.reportsContact($0.bodyA, $0.bodyB) }
            let events = Array(reported.prefix(max(0, Self.maxEventsPerFrame - notes.count)))
            for (event, impulse) in zip(events, world.contactImpulses(events)) {
                append("physicsContactBegin", [.string(eventID(event.bodyA)), .string(eventID(event.bodyB)), .double(Double(impulse))])
            }
        }
        if handlers.contains("physicsContactImpulse") || hasBreakableBodies {
            var broken: [Int32: Float] = [:]
            world.visitContactImpulses { a, b, impulse in
                if reportsContact(a, b) { append("physicsContactImpulse", [.string(eventID(a)), .string(eventID(b)), .double(Double(impulse))]) }
                for id in [a, b] {
                    guard let i = byBody[id], bodies[i].breakImpulse > 0, impulse >= bodies[i].breakImpulse else { continue }
                    broken[id] = max(broken[id] ?? 0, impulse)
                }
            }
            for (id, impulse) in broken.sorted(by: { $0.key < $1.key }) {
                guard let i = byBody[id] else { continue }
                let element = bodies[i].element
                append("physicsBreak", [.string(element.style.id), .string("body"), .double(Double(impulse))])
                brokenBodies[ObjectIdentifier(element)] = element.style.body
                remove(at: i)
                hideBrokenBody(element)
            }
        }
        if handlers.contains("physicsWake") || handlers.contains("physicsSleep") {
            for i in bodies.indices where bodies[i].dynamic {
                let now = world.isAwake(bodies[i].id)
                if now != bodies[i].awakeLast {
                    append(now ? "physicsWake" : "physicsSleep", [.string(bodies[i].element.style.id)])
                    bodies[i].awakeLast = now
                }
            }
        }
        if hasBreakableJoints {
            let breakable = records.indices.reversed().filter { records[$0].breakImpulse > 0 }
            var impulses = world.jointImpulses(breakable.flatMap { records[$0].joints })[...]
            for i in breakable {
                let record = records[i]
                let impulse = impulses.prefix(record.joints.count).max() ?? record.coupling?.impulse ?? 0
                impulses.removeFirst(record.joints.count)
                if impulse >= record.breakImpulse {
                    append("physicsBreak", [.string(eventID(record.owner)), .string("joint"), .double(Double(impulse))])
                    if let owner = byBody[record.owner] { bodies[owner].brokenJoints.insert(record.slot) }
                    destroy(at: i)
                }
            }
        }
    }

    func sensorNames(_ e: P2ContactEvent) -> (sensor: String, visitor: String) {
        let first = world.isSensor(e.shapeA)
        let sensor = tileSensorID(first ? e.shapeA : e.shapeB, first ? e.bodyA : e.bodyB) ?? eventID(first ? e.bodyA : e.bodyB)
        return (sensor, eventID(first ? e.bodyB : e.bodyA))
    }

    func addController(body: Int32, element e: Element, spec r: LoomRecord, size: CGSize) {
        game.setController(P2Controller(body: body, id: e.style.id, spec: r, size: size, scale: config.scale, position: world.position(body),
                                        category: game.bits(r["layer"]) ?? LoomPhysicsMaterial.bits(r["category"], default: 1),
                                        mask: game.bits(r["collidesWith"]) ?? LoomPhysicsMaterial.bits(r["mask"], default: .max)))
    }

    func stepControllers(_ h: Float) {
        let held = game.heldInput
        for i in game.controllers.indices where world.isValid(game.controllers[i].body) {
            game.controllers[i].step(h, held: held, in: world)
            let c = game.controllers[i]
            if c.state.landed, handlers.contains("land"), game.notes.count < Self.maxEventsPerFrame {
                game.notes.append(("land", [.string(c.id), .double(Double((c.state.landingSpeed * config.scale).rounded()))]))
            }
            if c.state.jumped, handlers.contains("jump"), game.notes.count < Self.maxEventsPerFrame {
                game.notes.append(("jump", [.string(c.id)]))
            }
        }
    }
}
