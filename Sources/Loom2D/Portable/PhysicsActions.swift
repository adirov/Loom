import Foundation
import LoomCore
import LoomGame
import LoomSIMD

extension LoomPhysicsSimulation {
    func body(named id: String) -> Int? {
        let all = bodies
        for i in all.indices where all[i].element.style.id == id { return i }
        return nil
    }

    static let everyWorld: Set<String> = ["p2d.gravity", "p2d.shake", "p2d.wake", "p2d.reset"]
    static let containerArgument: [String: Int] = ["p2d.burst": 5, "p2d.confetti": 1]

    func knows(_ id: String) -> Bool { body(named: id) != nil || knowsExtra(id) }

    var containerOnScreen: Bool {
        guard let host, let c = container else { return false }
        return LoomLazyAnchor.isAttached(c, in: host.runtime)
    }

    func world(for name: String, _ args: [Value]) -> LoomPhysicsSimulation {
        let ordered = orderedWorlds
        if let k = Self.containerArgument[name], k < args.count, let id = args[k].asString,
           let named = ordered.first(where: { $0.container?.style.id == id }) {
            return named
        }
        if let id = args.first?.asString, let holder = ordered.first(where: { $0.knows(id) }) { return holder }
        return ordered.first(where: { $0.containerOnScreen }) ?? ordered.first ?? self
    }

    public func perform(_ name: String, _ args: [Value]) {
        if pageCall?(name, args, true) != nil { return }
        guard owner == nil, !followers.isEmpty else { return performHere(name, args) }
        if Self.everyWorld.contains(name) {
            for w in worlds.reversed() { w.performHere(name, args) }
            return
        }
        world(for: name, args).performHere(name, args)
    }

    func performHere(_ name: String, _ args: [Value]) {
        if performExtra(name, args) || performController(name, args) { return }
        let s = config.scale
        func num(_ i: Int) -> Float? { args.clampedFloat(at: i, limit: 1e9) }
        func target() -> Int32? { args.first?.asString.flatMap { body(named: $0) }.map { bodies[$0].id } }
        func targets() -> [Int32] {
            guard let id = args.first?.asString else { return [] }
            return extraTargets(id) ?? target().map { [$0] } ?? []
        }
        func takenOver() -> [Int32] {
            if let i = args.first?.asString.flatMap({ body(named: $0) }) { endGlide(i) }
            return targets()
        }
        switch name {
        case "p2d.force":
            guard let b = target(), let fx = num(1), let fy = num(2) else { return }
            let at = num(3).flatMap { x in num(4).map { V2(x, $0) / s } }
            world.applyForce(b, V2(fx, fy) / s, at: at)
            startIfNeeded()
        case "p2d.torque":
            guard let b = target(), let t = num(1) else { return }
            world.applyTorque(b, t / (s * s))
            startIfNeeded()
        case "p2d.push":
            guard let dx = num(1), let dy = num(2) else { return }
            for b in takenOver() { world.setLinearVelocity(b, world.linearVelocity(b) + V2(dx, dy) / s) }
        case "p2d.velocity":
            guard let vx = num(1), let vy = num(2) else { return }
            for b in takenOver() { world.setLinearVelocity(b, V2(vx, vy) / s) }
        case "p2d.glide":
            guard let id = args.first?.asString, let i = body(named: id),
                  case let .record(spec) = bodies[i].spec, spec["type"]?.asString == "kinematic",
                  let x = num(1), let y = num(2), let seconds = num(3),
                  abs(x) <= 100_000, abs(y) <= 100_000 else { return }
            let b = bodies[i].id
            let destination = V2(x, y) / s
            let delta = destination - world.position(b)
            let duration = max(min(seconds, 60), length(delta) * s / 20_000)
            guard let count = Int(exactly: (duration * config.hz).rounded(.up)) else { return }
            let steps = max(1, count)
            endSteering(i)
            if bodies[i].drive == nil { driveCount += 1 }
            bodies[i].drive = Drive(destination: destination, steps: steps)
            world.setLinearVelocity(b, delta * (config.hz / Float(steps)))
        case "p2d.steer":
            guard let id = args.first?.asString, let i = body(named: id), world.bodyType(bodies[i].id) != .static, let x = num(1), abs(x) <= 100_000 else { return }
            let y = num(2).map { min(max($0, -100_000), 100_000) }
            let speed = min(max(num(3) ?? 0, 0), 2000)
            if endGlide(i) { world.setLinearVelocity(bodies[i].id, .zero) }
            guard speed > 0 else {
                if endSteering(i) {
                    let v = world.linearVelocity(bodies[i].id)
                    world.setLinearVelocity(bodies[i].id, V2(0, y == nil ? v.y : 0))
                }
                return
            }
            let acceleration = min(max(num(4) ?? speed * 4, 1), 20_000)
            if bodies[i].steering == nil { steerCount += 1 }
            let here = world.position(bodies[i].id)
            bodies[i].steering = Steering(target: V2(x / s, y.map { $0 / s } ?? .nan), speed: speed / s, acceleration: acceleration / s)
            if world.linearVelocity(bodies[i].id) == .zero, length(V2(x / s, y.map { $0 / s } ?? here.y) - here) > 0 { world.wake(bodies[i].id) }
        case "p2d.spin":
            guard let w = num(1) else { return }
            for b in targets() { world.setAngularVelocity(b, world.angularVelocity(b) + w * .pi / 180) }
        case "p2d.jump":
            let power = max(0, min(num(1) ?? 520, 5000)), spin = max(0, min(num(2) ?? 540, 7200))
            for b in takenOver() {
                world.setLinearVelocity(b, world.linearVelocity(b) + V2((random() - 0.5) * 0.4 * power, -(0.55 + 0.45 * random()) * power) / s)
                world.setAngularVelocity(b, world.angularVelocity(b) + (random() - 0.5) * 2 * spin * .pi / 180)
            }
        case "p2d.place":
            guard let b = target(), let x = num(1), let y = num(2) else { return }
            let a = num(3).map { $0 * .pi / 180 }
            world.setTransform(b, position: V2(x, y) / s, angle: a ?? world.angle(b))
            if let a { world.restartTurns(of: b, at: a) }
        case "p2d.toss":
            for b in takenOver() {
                world.setLinearVelocity(b, V2((random() - 0.5) * 600, -700 - random() * 400) / s)
                world.setAngularVelocity(b, (random() - 0.5) * 12)
            }
        case "p2d.shake":
            let strength = num(0) ?? 600
            for b in bodies where b.dynamic {
                let a = random() * 2 * .pi
                world.setLinearVelocity(b.id, world.linearVelocity(b.id) + V2(cos(a), sin(a) - 0.5) * strength / s)
            }
        case "p2d.gravity":
            guard let x = num(0), let y = num(1) else { return }
            world.gravity = V2(x, y) / s
            wakeExtras()
            for b in bodies where b.dynamic { world.wake(b.id) }
        case "p2d.motor":
            guard let b = target(), let speed = num(1) else { return }
            let v = max(-7200, min(7200, speed))
            for r in records where r.owner == b && r.links.isEmpty {
                for j in r.joints {
                    let prismatic = world.jointType(j) == .prismatic
                    world.setMotorSpeed(j, prismatic ? v / s : v * .pi / 180)
                }
            }
        case "p2d.wake":
            wakeExtras()
            for b in bodies where b.dynamic { world.wake(b.id) }
        case "p2d.reset":
            rebuildAll()
        default:
            return
        }
        startIfNeeded()
    }

    func performController(_ name: String, _ args: [Value]) -> Bool {
        guard ["p2d.input", "p2d.velocity", "p2d.push"].contains(name) else { return false }
        guard let i = args.first?.asString.flatMap({ body(named: $0) }).flatMap({ game.controllerIndex(bodies[$0].id) }) else { return name == "p2d.input" }
        if name == "p2d.input" {
            game.controllers[i].input = LoomPlatformerInput(move: max(-1, min(1, args.finiteFloat(at: 1) ?? 0)), jump: args.count > 2 && args[2].isTruthy, down: args.count > 3 && args[3].isTruthy)
            world.wake(game.controllers[i].body)
        } else {
            guard let x = args.finiteFloat(at: 1), let y = args.finiteFloat(at: 2) else { return false }
            let v = V2(max(-20_000, min(20_000, x)), max(-20_000, min(20_000, y))) / config.scale
            game.controllers[i].state.velocity = name == "p2d.push" ? game.controllers[i].state.velocity + v : v
            if game.controllers[i].state.velocity.y < 0 { game.controllers[i].state.grounded = false }
        }
        startIfNeeded()
        return true
    }
}
