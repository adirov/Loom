import CLoomBridge
import Foundation
import LoomCore
import LoomSIMD

protocol P2RopeDrawing: AnyObject {
    func remove()
}

extension LoomPhysicsSimulation {
    var jointLimit: Int {
        min(Loom2D.maxJointsPerWorld[host?.trust ?? .untrusted] ?? 100, host?.effectBudget?.joints ?? .max)
    }

    func syncJoints() -> Bool {
        if !records.isEmpty {
            for k in records.indices where !records[k].anchorId.isEmpty && records[k].target < 0 {
                guard let a = anchors[records[k].anchorId] else { continue }
                let p = records[k].base + (V2(Float(a.x), Float(a.y)) - records[k].origin) / config.scale
                guard p != records[k].localA else { continue }
                records[k].localA = p
                for j in anchorJoints(records[k]) { world.setJointAnchorA(j, p) }
            }
        }
        guard pendingJoints else { return false }
        pendingJoints = false
        var byId: [String: Int32] = [:]
        for b in bodies where !b.element.style.id.isEmpty { byId[b.element.style.id] = b.id }
        var existing: [Int32: Set<Int>] = [:]
        for r in records { existing[r.owner, default: []].insert(r.slot) }
        let limit = jointLimit
        var built = false
        for i in bodies.indices where !bodies[i].jointsBuilt {
            guard case let .list(items) = bodies[i].joint else { bodies[i].jointsBuilt = true; continue }
            var targets: [Int: (Int32, String)] = [:]
            var complete = true
            for (slot, item) in items.prefix(16).enumerated() where !bodies[i].brokenJoints.contains(slot) {
                guard case let .record(r) = item else { continue }
                let to = r["to"]?.asString ?? ""
                if to.isEmpty { targets[slot] = (-1, "") }
                else if let t = byId[to], t != bodies[i].id { targets[slot] = (t, "") }
                else if anchors[to] != nil { targets[slot] = (-1, to) }
                else { complete = false }
            }
            bodies[i].jointsBuilt = complete
            if !complete { pendingJoints = true }
            for (slot, item) in items.prefix(16).enumerated() {
                guard stats.joints < limit else { break }
                guard case let .record(r) = item, let (target, anchorId) = targets[slot],
                      existing[bodies[i].id]?.contains(slot) != true else { continue }
                if build(owner: bodies[i], r, target: target, anchorId: anchorId, slot: slot) {
                    built = true
                    existing[bodies[i].id, default: []].insert(slot)
                }
            }
        }
        return built
    }

    func dropJoints(owner: Int32) {
        var k = records.count - 1
        while k >= 0 {
            if records[k].owner == owner { destroy(at: k) }
            k -= 1
        }
    }

    func dropJoints(touching body: Int32) {
        var rebuild = Set<Int32>()
        var k = records.count - 1
        while k >= 0 {
            let r = records[k]
            if r.owner == body || r.target == body {
                if r.owner != body { rebuild.insert(r.owner) }
                destroy(at: k)
            }
            k -= 1
        }
        guard !rebuild.isEmpty else { return }
        for i in bodies.indices where rebuild.contains(bodies[i].id) {
            bodies[i].jointsBuilt = false
        }
        pendingJoints = true
    }

    func anchorJoints(_ r: JointRecord) -> ArraySlice<Int32> { r.joints.prefix(r.links.isEmpty ? 1 : 2) }

    func destroy(at k: Int) {
        let r = records[k]
        for j in r.joints { world.destroyJoint(j) }
        for l in r.links { world.destroyBody(l) }
        if let drawing = r.drawing { ropeReleased(drawing) }
        stats.joints -= r.count
        records.remove(at: k)
    }

    func followLayout(_ owner: Int32, _ start: CGPoint) {
        let p = V2(Float(start.x), Float(start.y))
        for k in records.indices where records[k].owner == owner && records[k].follows {
            let a = records[k].base + (p - records[k].origin) / config.scale
            guard a != records[k].localA else { continue }
            records[k].localA = a
            for j in anchorJoints(records[k]) { world.setJointAnchorA(j, a) }
        }
    }

    func isRound(_ body: Int32) -> Bool {
        guard let i = byBody[body], bodies.indices.contains(i) else { return false }
        if case let .record(r) = bodies[i].spec, let shape = r["shape"]?.asString { return shape == "circle" }
        return bodies[i].element.kind == .circle
    }

    func build(owner b: Body, _ r: LoomRecord, target: Int32, anchorId: String, slot: Int) -> Bool {
        let anchor = target < 0 && !anchorId.isEmpty ? anchors[anchorId] : nil
        let point = anchor ?? CGPoint(x: b.layoutCenter.x + b.element.style.offsetX, y: b.layoutCenter.y + b.element.style.offsetY)
        let setup = LoomLinkAttachment(owner: b.id, target: target, scale: config.scale, point: (Float(point.x), Float(point.y)),
                                       freeJoints: max(0, jointLimit - stats.joints), limit: config.maxBodies, anchored: anchor != nil,
                                       round: isRound(b.id), targetRound: isRound(target))
        guard let (result, handle, joints, links) = world.connect(setup, LoomRustPacket(.record(r)).bytes) else { return false }
        let origin = V2(result.origin.0, result.origin.1)
        let base = V2(result.base.0, result.base.1)
        var record = JointRecord(owner: b.id, target: target, anchorId: target < 0 ? anchorId : "", follows: result.follows,
                                 origin: origin, joints: joints, links: links, linkHalf: result.half, linkWidth: result.width,
                                 localA: base, base: base, breakImpulse: result.strength, coupling: result.coupled ? handle : nil, slot: slot)
        if !links.isEmpty {
            record.color = r["color"]
            record.drawing = ropeDrawing(record)
        }
        stats.joints += record.count
        hasBreakableJoints = hasBreakableJoints || record.breakImpulse > 0
        hasCouplings = hasCouplings || result.coupled
        records.append(record)
        return true
    }

    func solveCouplings(_ h: Float) {
        for i in records.indices {
            guard let handle = records[i].coupling else { continue }
            records[i].impulse = world.couple(handle, records[i].owner, records[i].target, h)
        }
    }

    func linePoints(_ r: JointRecord, alpha: Float) -> [CGPoint] {
        let s = CGFloat(config.scale)
        let first = world.interpolatedTransform(r.target >= 0 ? r.target : world.groundBody, alpha: alpha).apply(r.localA)
        let ends = r.links.map { world.interpolatedTransform($0, alpha: alpha).apply(V2(r.linkHalf, 0)) }
        return ([first] + ends).map { CGPoint(x: CGFloat($0.x) * s, y: CGFloat($0.y) * s) }
    }
}
