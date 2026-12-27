import Foundation
import LoomCore
import LoomSIMD

extension LoomPhysicsSimulation {
    static let bodyShape = LoomShape.builder(["x", "y", "angle", "vx", "vy", "spin", "mass"])
    static let castShape = LoomShape.builder(["id", "x", "y", "fraction", "nx", "ny", "vx", "vy", "oneWay"])
    static let coordinateQueries: Set<String> = ["p2d.pointQuery", "p2d.raycast", "p2d.shapeCast", "p2d.boxCast"]

    public func query(_ name: String, _ args: [Value]) -> Value {
        if let answer = pageCall?(name, args, false) { return answer }
        guard owner == nil, !followers.isEmpty, name != "p2d.keys" else { return queryHere(name, args) }
        if Self.coordinateQueries.contains(name) {
            for w in orderedWorlds where w.containerOnScreen {
                let v = w.queryHere(name, args)
                if v != .null { return v }
            }
            return .null
        }
        return world(for: name, args).queryHere(name, args)
    }

    func queryHere(_ name: String, _ args: [Value]) -> Value {
        if let result = queryExtra(name, args) { return result }
        let s = config.scale
        func num(_ i: Int) -> Float? { args.clampedFloat(at: i, limit: 1e9) }
        switch name {
        case "p2d.pointQuery":
            guard let x = num(0), let y = num(1), let id = world.queryPoint(V2(x, y) / s), let i = byBody[id] else { return .null }
            return .string(bodies[i].element.style.id)
        case "p2d.raycast":
            guard let x1 = num(0), let y1 = num(1), let x2 = num(2), let y2 = num(3) else { return .null }
            let a = V2(x1, y1) / s, b = V2(x2, y2) / s
            guard length(b - a) > 0 else { return .null }
            let mask = layerMask(args, 4)
            let rigid = world.rayCastClosest(from: a, to: b, mask: mask)
            var nearest = rigid?.fraction ?? 1
            var normal = rigid?.normal ?? .zero
            var id = rigid.map { eventID($0.body) } ?? ""
            if let hit = nearestExtra(from: V2(x1, y1), to: V2(x2, y2), mask: mask, within: nearest) { (nearest, normal, id) = hit }
            guard nearest < 1 else { return .null }
            let point = (a + nearest * (b - a)) * s
            func r1(_ v: Float) -> Value { .double((Double(v) * 10).rounded() / 10) }
            func r3(_ v: Float) -> Value { .double((Double(v) * 1000).rounded() / 1000) }
            return .record(["id": .string(id), "x": r1(point.x), "y": r1(point.y), "nx": r3(normal.x), "ny": r3(normal.y)])
        case "p2d.shapeCast":
            guard let r = num(0), let x1 = num(1), let y1 = num(2), let x2 = num(3), let y2 = num(4) else { return .null }
            let radius = min(max(r, 0.5), 2000) / s
            let a = V2(x1, y1) / s, b = V2(x2, y2) / s
            guard length(b - a) > 0, length(b - a) < 100_000 / s else { return .null }
            guard let hit = world.shapeCast(.circle(center: .zero, radius: radius), from: P2Transform(p: a, q: V2(1, 0)), translation: b - a, mask: layerMask(args, 5)) else { return .null }
            let point = (a + hit.fraction * (b - a)) * s
            func r1(_ v: Float) -> Value { .double((Double(v) * 10).rounded() / 10) }
            return .record(["id": .string(eventID(hit.body)), "x": r1(point.x), "y": r1(point.y), "fraction": .double((Double(hit.fraction) * 1000).rounded() / 1000)])
        case "p2d.boxCast":
            guard let w = num(0), let h = num(1), let x1 = num(2), let y1 = num(3), let x2 = num(4), let y2 = num(5) else { return .null }
            let a = V2(x1, y1) / s, b = V2(x2, y2) / s
            guard length(b - a) > 0, length(b - a) < 100_000 / s else { return .null }
            let half = V2(min(max(w, 0.5), 4000), min(max(h, 0.5), 4000)) / (2 * s)
            let ignore = (args.count > 7 ? args[7].asString : nil).flatMap { body(named: $0) }.map { bodies[$0].id } ?? -1
            guard let hit = world.castBox(halfSize: half, from: a, translation: b - a, ignore: ignore, category: .max, mask: layerMask(args, 6), oneWay: args.count > 8 && args[8].isTruthy) else { return .null }
            let point = (a + hit.fraction * (b - a)) * s
            func r1(_ v: Float) -> Value { .double((Double(v) * 10).rounded() / 10) }
            func r3(_ v: Float) -> Value { .double((Double(v) * 1000).rounded() / 1000) }
            return Self.castShape.make([.string(eventID(hit.body)), r1(point.x), r1(point.y), r3(hit.fraction), r3(hit.normal.x), r3(hit.normal.y), r1(hit.velocity.x * s), r1(hit.velocity.y * s), .bool(hit.oneWay)])
        case "p2d.keys":
            return gameKeys.list
        case "p2d.body":
            guard let id = args.first?.asString, let i = body(named: id) else { return .null }
            func r1(_ v: Float) -> Value { .double((Double(v) * 10).rounded() / 10) }
            let b = bodies[i].id, p = world.position(b) * s, v = world.linearVelocity(b) * s
            return Self.bodyShape.make([r1(p.x), r1(p.y), r1(world.angle(b) * 180 / .pi), r1(v.x), r1(v.y), r1(world.angularVelocity(b) * 180 / .pi), .double(Double(world.mass(b)))])
        case "p2d.regionQuery":
            func number(_ i: Int) -> Float? {
                guard let v = args.finiteFloat(at: i), abs(v) <= 100_000 else { return nil }
                return v
            }
            guard let x = number(0), let y = number(1), let x2 = number(2), let y2 = number(3) else { return .null }
            let a = V2(x, y), b = V2(x2, y2)
            var result = world.region(a / s, b / s).map(eventID).filter { !$0.isEmpty }
            appendExtraIDs(from: a, to: b, into: &result)
            return .list(Set(result).sorted().prefix(64).map(Value.string))
        case "p2d.controller":
            guard let id = args.first?.asString, let b = body(named: id), let i = game.controllerIndex(bodies[b].id) else { return .null }
            return game.controllers[i].record(in: world, scale: s)
        case "p2d.time":
            return .double((game.clock.time * 10_000).rounded() / 10_000)
        default:
            return .null
        }
    }

    func layerMask(_ args: [Value], _ i: Int) -> UInt32 {
        guard i < args.count, args[i] != .null else { return ~UInt32(0x4000_0000) }
        return (game.bits(args[i]) ?? .max) & ~UInt32(0x4000_0000)
    }

    public func watch(_ name: String, _ args: [Value], _ emit: @escaping (Value) -> Void) -> () -> Void {
        let id = name == "p2d.positions" ? "" : (args.first?.asString ?? "")
        let msIndex = name == "p2d.positions" ? 0 : 1
        let floor = Loom2D.minReadBackMs[host?.trust ?? .untrusted] ?? 100
        let requested = msIndex < args.count ? (args[msIndex].asDouble ?? -1) : -1
        let every = max(floor, requested.isFinite && requested >= 0 ? requested : (name == "p2d.positions" ? 250 : 100))
        let key = nextWatcher
        nextWatcher += 1
        watchers[key] = Watcher(name: name, id: id, everyMs: every, last: -.infinity, emit: emit)
        watcherOrder.append(key)
        if let v = value(for: watchers[key]!) { emit(v) }
        return { [weak self] in
            guard let self, self.watchers.removeValue(forKey: key) != nil else { return }
            if let index = self.watcherOrder.firstIndex(of: key) {
                self.watcherOrder.remove(at: index)
            }
        }
    }

    func value(for w: Watcher) -> Value? {
        func r1(_ v: Float) -> Value { .double((Double(v) * 10).rounded() / 10) }
        switch w.name {
        case "p2d.positions":
            var out = LoomRecord()
            for physics in worlds {
                let s = physics.config.scale
                for b in physics.bodies where !b.element.style.id.isEmpty {
                    let p = physics.world.position(b.id) * s
                    out[b.element.style.id] = .list([r1(p.x), r1(p.y), r1(physics.world.angle(b.id) * 180 / .pi)])
                }
            }
            return .record(out)
        default:
            for physics in worlds {
                guard let i = physics.bodies.firstIndex(where: { $0.element.style.id == w.id }) else { continue }
                if w.name == "p2d.angle" { return r1(physics.world.angle(physics.bodies[i].id) * 180 / .pi) }
                let p = physics.world.position(physics.bodies[i].id) * physics.config.scale
                return .list([r1(p.x), r1(p.y)])
            }
            return nil
        }
    }

    func readBack(final: Bool) {
        let now = (followers.isEmpty ? clock : worlds.map(\.clock).max() ?? clock) * 1000
        for key in watcherOrder {
            guard var w = watchers[key] else { continue }
            guard final || now - w.last >= w.everyMs else { continue }
            w.last = now
            watchers[key] = w
            if let v = value(for: w) {
                stats.readBacks += 1
                w.emit(v)
            }
        }
    }
}
