import LoomWorkers
@testable import Loom2DCore

private func readBox(_ input: inout Input) -> P2AABB {
    P2AABB(lower: input.v2(), upper: input.v2())
}

private func runTree(_ input: inout Input, _ out: inout Output) {
    let n = Int(input.u32()), rounds = Int(input.u32())
    var tree = P2Tree()
    var ids: [Int32] = []
    var hits = PhysicsBuffer<Int32>()
    defer { hits.free() }
    for i in 0..<n {
        let proxy = tree.insert(readBox(&input), data: Int32(i))
        ids.append(proxy)
        out.i32(proxy)
    }
    for _ in 0..<rounds {
        let moving = Int(input.u32())
        tree.move(ids[moving], readBox(&input))
        let enlarging = Int(input.u32())
        tree.enlarge(ids[enlarging], readBox(&input))
        tree.rebuild()
        let replacing = Int(input.u32())
        tree.remove(ids[replacing])
        ids[replacing] = tree.insert(readBox(&input), data: Int32(replacing))
        out.i32(ids[replacing])
        out.i32(tree.root)
        out.u32(UInt32(tree.leafCount))
        hits.removeAll()
        tree.query(readBox(&input), into: &hits)
        for i in 0..<n { out.i32(i < hits.count ? hits[i] : -1) }
        let from = input.v2(), to = input.v2(), limit = input.f32(), mode = input.u32()
        var count = 0
        tree.rayCast(from: from, to: to, maxFraction: limit) { id, fraction in
            count += 1
            out.i32(id)
            out.f32(fraction)
            switch mode {
            case 0: return -1
            case 1: return 0
            case 2: return fraction * 0.5
            case 3: return 0.5
            default: return .nan
            }
        }
        for _ in count..<n {
            out.i32(-1)
            out.f32(0)
        }
    }
    for node in tree.nodes {
        out.box(node.box)
        out.i32(node.parent)
        out.i32(node.child1)
        out.i32(node.child2)
        out.i32(node.height)
        out.i32(node.data)
        out.bool(node.enlarged)
    }
}

private func runPairMap(_ input: inout Input, _ out: inout Output) {
    var pairs = PairMap(capacity: Int(input.u32()))
    let count = Int(input.u32()), operations = Int(input.u32())
    var keys: [UInt64] = []
    for _ in 0..<count {
        let a = input.i32(), b = input.i32()
        let key = a < 0 ? UInt64.max : pairKey(a, b)
        keys.append(key)
        out.u32(UInt32(key >> 32))
        out.u32(UInt32(truncatingIfNeeded: key))
    }
    for _ in 0..<operations {
        let op = input.u32(), key = keys[Int(input.u32())], value = input.i32()
        out.i32(pairs.find(key))
        switch op {
        case 0: pairs.insert(key, value)
        case 1: pairs.update(key, value)
        default: pairs.remove(key)
        }
        out.i32(pairs.find(key))
        out.u32(UInt32(pairs.bytes))
    }
    for key in keys { out.i32(pairs.find(key)) }
}

private func runBuffer(_ input: inout Input, _ out: inout Output) {
    var buffer = PhysicsBuffer<Int32>(capacity: Int(input.u32()))
    defer { buffer.free() }
    let operations = Int(input.u32())
    for _ in 0..<operations {
        let op = input.u32(), n = Int(input.u32()), value = input.i32()
        var popped: Int32 = -1
        switch op {
        case 0: buffer.append(value)
        case 1: buffer.resize(n, value)
        case 2: buffer.reserve(n)
        case 3: popped = buffer.popSlot() ?? -1
        case 4: if buffer.count > 0 { buffer.swapRemove(n % buffer.count) }
        case 5: buffer.list(n) { $0 & Int(value) == 0 }
        case 6: buffer.removeAll()
        default: if buffer.count > 0 { buffer.removeLast() }
        }
        out.u32(UInt32(buffer.count))
        out.u32(UInt32(buffer.bytes))
        out.i32(popped)
        out.i32(buffer.count == 0 ? -1 : buffer[n % buffer.count])
        out.i32(buffer.count == 0 ? -1 : buffer[buffer.count - 1])
    }
}

private struct TrialState: IslandState {
    var flags: UInt32
    var isMoving: Bool

    mutating func stop() {
        flags &= ~BodyFlags.awake
        isMoving = false
    }
}

private struct TrialSim: IslandSim {
    var sleepTime: Float
}

private struct TrialContact: PhysicsContact {
    let bodyA: Int32
    let bodyB: Int32
    var flags: UInt8
    let points: Int
    var color: UInt8 = 255
    var shapeA: Int32 { bodyA }
    var shapeB: Int32 { bodyB }
}

private struct TrialJoint: PhysicsJoint {
    let bodyA: Int32
    let bodyB: Int32
    var alive: Bool
    let driven: Bool
    var collideConnected = false
    var nextA: Int32 = -1
    var nextB: Int32 = -1
}

private func writeList(_ buffer: PhysicsBuffer<Int32>, _ out: inout Output) {
    out.u32(UInt32(buffer.count))
    for i in 0..<buffer.count { out.i32(buffer[i]) }
}

private func runIslands(_ input: inout Input, _ out: inout Output) {
    let n = Int(input.u32()), nc = Int(input.u32()), nj = Int(input.u32()), threshold = input.f32()
    var states = PhysicsBuffer<TrialState>(), sims = PhysicsBuffer<TrialSim>()
    var contacts = PhysicsBuffer<TrialContact>(), joints = PhysicsBuffer<TrialJoint>()
    var awake = PhysicsBuffer<Int32>(), solved = PhysicsBuffer<Int32>(), active = PhysicsBuffer<Int32>()
    defer {
        states.free()
        sims.free()
        contacts.free()
        joints.free()
        awake.free()
        solved.free()
        active.free()
    }
    for _ in 0..<n {
        states.append(TrialState(flags: input.u32(), isMoving: input.u32() != 0))
        sims.append(TrialSim(sleepTime: input.f32()))
    }
    for _ in 0..<nc {
        contacts.append(TrialContact(bodyA: input.i32(), bodyB: input.i32(),
                                     flags: UInt8(input.u32()), points: Int(input.u32())))
    }
    for _ in 0..<nj {
        joints.append(TrialJoint(bodyA: input.i32(), bodyB: input.i32(),
                                 alive: input.u32() != 0, driven: input.u32() != 0))
    }
    var coloring = ContactColoring(mostPoints: 2)
    var islands = BodyIslands()
    for _ in 0..<2 {
        awake.list(n) { states[$0].flags & BodyFlags.awake != 0 }
        active.list(nj) {
            let j = joints[$0]
            return j.alive && (states[j.bodyA].flags | states[j.bodyB].flags) & BodyFlags.awake != 0
        }
        let layout = coloring.color(contacts: contacts, states: states, solved: &solved, bodies: n, activeMask: 11) {
            $1 == ContactColoring.overflow ? 2 : contacts[$0].points
        }
        out.u32(UInt32(layout.bundles))
        out.u32(UInt32(layout.points))
        for i in 0..<nc { out.u32(UInt32(contacts[i].color)) }
        writeList(solved, &out)
        for i in 0..<layout.bundles {
            let span = coloring.span(i)
            out.u32(UInt32(span.point))
            out.u32(UInt32(span.count))
            for lane in 0..<4 { out.i32(coloring.slots[i * 4 + lane]) }
        }
        let count = islands.sleepWorld(
            awake: &awake, states: states, sims: sims, contacts: contacts, solvedContacts: &solved,
            contactMask: 3, joints: joints, activeJoints: &active, after: threshold,
            platform: { states[$0].stop() }
        ) { id in
            let joint = joints[id]
            if joint.driven { sims[joint.bodyB].sleepTime = 0 }
            return (joint.bodyA, joint.bodyB)
        }
        out.u32(UInt32(count))
        writeList(awake, &out)
        writeList(solved, &out)
        writeList(active, &out)
        for i in 0..<n {
            out.i32(islands[Int32(i)])
            out.u32(states[i].flags)
            out.bool(states[i].isMoving)
            out.f32(sims[i].sleepTime)
        }
    }
}

func runWorkers(_ tag: UInt32, _ input: inout Input, _ out: inout Output) {
    switch tag {
    case 10: runTree(&input, &out)
    case 11: runPairMap(&input, &out)
    case 12: runBuffer(&input, &out)
    default: runIslands(&input, &out)
    }
}
