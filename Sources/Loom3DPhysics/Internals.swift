import LoomSIMD

struct P3Indexable<Element> {
    let items: [Element]

    var count: Int { items.count }

    subscript(_ index: Int) -> Element { items[index] }
    subscript(_ index: Int32) -> Element { items[Int(index)] }
}

struct P3BodyState {
    var v4 = SIMD4<Float>(0, 0, 0, 1)
    var w4 = SIMD4<Float>()

    var v: V3 {
        @inline(__always) get { V3(v4.x, v4.y, v4.z) }
        @inline(__always) set { v4 = SIMD4(newValue.x, newValue.y, newValue.z, v4.w) }
    }

    var w: V3 {
        @inline(__always) get { V3(w4.x, w4.y, w4.z) }
        @inline(__always) set { w4 = SIMD4(newValue.x, newValue.y, newValue.z, 0) }
    }

    var flags: UInt32 {
        @inline(__always) get { v4.w.bitPattern & 0x7F_FFFF }
        @inline(__always) set { v4.w = Float(bitPattern: 0x3F80_0000 | newValue) }
    }
}

struct P3BodySim {
    var c: V3 = .zero
    var q: Quat = p3Identity
    var c0: V3 = .zero
    var localCenter: V3 = .zero
    var invInertiaLocal = M3(0)
    var mass: Float = 0
    var invMass: Float = 0
    var sleepTime: Float = 0
    var minExtent: Float = 0
    var maxExtent: Float = 0
    var type: P3BodyType = .static
    var firstShape: Int32 = -1
}

struct P3ShapeData {
    var next: Int32
    var kind: P3ShapeKind
    var flags: UInt8
    var poly: Int32
    var density: Float
    var fat: P3AABB
    var worldTransform: P3Transform
    var tight: P3AABB
}

struct P3PolyData {
    var vStart: Int32
    var vCount: Int32
    var planeStart: Int32
    var fCount: Int32
    var faceStart: Int32
    var eStart: Int32
    var eCount: Int32
    var flat: Bool
    var isBox: Bool
    var centerAndRadius: SIMD4<Float>
    var polyIndex: Int32

    var centroid: V3 { V3(centerAndRadius.x, centerAndRadius.y, centerAndRadius.z) }
}

struct P3ManifoldPoint {
    var anchorB: V3 = .zero
    var separation: Float = 0
    var normalImpulse: Float = 0
    var id: UInt32 = 0
}

struct P3Manifold {
    var points: [P3ManifoldPoint] = []
    var count: Int32 = 0

    @inline(__always) func point(_ i: Int) -> P3ManifoldPoint {
        i >= 0 && i < points.count ? points[i] : P3ManifoldPoint()
    }
}

struct P3Contact {
    var shapeA: Int32
    var shapeB: Int32
    var bodyA: Int32
    var bodyB: Int32
    var flags: UInt8
    var manifold: P3Manifold
}

struct P3Joint {
    var alive: Bool
    var bodyA: Int32
    var bodyB: Int32
    var motorEnabled: Bool
}

struct P3JointBundle {
    var joint: SIMD4<Int32>
    var lanes: Int32
}

struct P3HeightfieldBounds {
    var bounds: P3AABB
}

struct P3ContactEnds {
    unowned let world: P3World

    func contacts(of body: Int32, limit: Int) -> [Int32]? {
        guard limit >= 0 else { return nil }
        let wireLimit: UInt32 = limit == Int.max ? UInt32.max : UInt32(min(limit, Int(UInt32.max - 1)))
        let len = world.execScratch { w in
            w.u8(P3WireOp.contactEndsContacts)
            w.i32(body)
            w.u32(wireLimit)
        }
        guard len >= 5 else { return nil }
        var r = P3WireReader(world.scratchOut, start: 4, end: len)
        guard r.bool() else { return nil }
        let n = Int(r.u32())
        var out: [Int32] = []
        out.reserveCapacity(n)
        for _ in 0..<n { out.append(r.i32()) }
        return out
    }
}

struct P3Islands {
    unowned let world: P3World

    subscript(_ body: Int32) -> Int32 {
        get {
            let parents = world.inspect().islandParents
            return body >= 0 && Int(body) < parents.count ? parents[Int(body)] : -1
        }
        nonmutating set {
            world.queueVoid { w in
                w.u8(P3WireOp.mutateTestState)
                w.u8(1)
                w.i32(body)
                w.i32(newValue)
            }
        }
    }
}

struct P3WorldInspection {
    var sims: [P3BodySim]
    var states: [P3BodyState]
    var shapes: [P3ShapeData]
    var polys: [P3PolyData]
    var polyVerts: [V3]
    var polyPlanes: [SIMD4<Float>]
    var contacts: [P3Contact]
    var joints: [P3Joint]
    var jointBundles: [P3JointBundle]
    var awake: [Int32]
    var fast: [Int32]
    var moveBuffer: [Int32]
    var solvedContacts: [Int32]
    var listsContacts: Bool
    var islandParents: [Int32]
    var heightfields: [P3HeightfieldBounds?]
}

struct P3GeometryRows {
    let world: P3World

    func view(_ d: P3PolyData) -> P3PolyView {
        P3PolyView(world: world, polyIndex: d.polyIndex)
    }
}

struct P3PolyView {
    let world: P3World
    let polyIndex: Int32
}

struct P3MassData {
    var mass: Float
    var center: V3
    var inertia: M3
}

extension P3World {
    func inspect() -> P3WorldInspection {
        if let cached = inspectCache { return cached }
        let len = execScratch { w in
            w.u8(P3WireOp.inspectWorld)
        }
        var r = P3WireReader(scratchOut, start: 4, end: len)

        let simCount = Int(r.u32())
        var sims: [P3BodySim] = []
        sims.reserveCapacity(simCount)
        for _ in 0..<simCount {
            sims.append(P3BodySim(
                c: r.v3(),
                q: r.quat(),
                c0: r.v3(),
                localCenter: r.v3(),
                invInertiaLocal: r.m3(),
                mass: r.f32(),
                invMass: r.f32(),
                sleepTime: r.f32(),
                minExtent: r.f32(),
                maxExtent: r.f32(),
                type: P3BodyType(rawValue: r.u8()) ?? .static,
                firstShape: r.i32()
            ))
        }

        let stateCount = Int(r.u32())
        var states: [P3BodyState] = []
        states.reserveCapacity(stateCount)
        for _ in 0..<stateCount {
            states.append(P3BodyState(v4: r.f4(), w4: r.f4()))
        }

        let shapeCount = Int(r.u32())
        var shapes: [P3ShapeData] = []
        shapes.reserveCapacity(shapeCount)
        for _ in 0..<shapeCount {
            shapes.append(P3ShapeData(
                next: r.i32(),
                kind: P3ShapeKind(rawValue: r.u8()) ?? .sphere,
                flags: r.u8(),
                poly: r.i32(),
                density: r.f32(),
                fat: r.aabb(),
                worldTransform: r.transform(),
                tight: r.aabb()
            ))
        }

        let polyCount = Int(r.u32())
        var polys: [P3PolyData] = []
        polys.reserveCapacity(polyCount)
        for i in 0..<polyCount {
            polys.append(P3PolyData(
                vStart: r.i32(),
                vCount: r.i32(),
                planeStart: r.i32(),
                fCount: r.i32(),
                faceStart: r.i32(),
                eStart: r.i32(),
                eCount: r.i32(),
                flat: r.bool(),
                isBox: r.bool(),
                centerAndRadius: r.f4(),
                polyIndex: Int32(i)
            ))
        }

        let vertCount = Int(r.u32())
        var polyVerts: [V3] = []
        polyVerts.reserveCapacity(vertCount)
        for _ in 0..<vertCount { polyVerts.append(r.v3()) }

        let planeCount = Int(r.u32())
        var polyPlanes: [SIMD4<Float>] = []
        polyPlanes.reserveCapacity(planeCount)
        for _ in 0..<planeCount { polyPlanes.append(r.f4()) }

        let contactCount = Int(r.u32())
        var contacts: [P3Contact] = []
        contacts.reserveCapacity(contactCount)
        for _ in 0..<contactCount {
            let sA = r.i32()
            let sB = r.i32()
            let bA = r.i32()
            let bB = r.i32()
            let fl = r.u8()
            let mc = r.i32()
            var pts: [P3ManifoldPoint] = []
            pts.reserveCapacity(Int(mc))
            for _ in 0..<Int(mc) {
                pts.append(P3ManifoldPoint(anchorB: r.v3(), separation: r.f32(), normalImpulse: r.f32(), id: r.u32()))
            }
            contacts.append(P3Contact(shapeA: sA, shapeB: sB, bodyA: bA, bodyB: bB, flags: fl, manifold: P3Manifold(points: pts, count: mc)))
        }

        let jointCount = Int(r.u32())
        var joints: [P3Joint] = []
        joints.reserveCapacity(jointCount)
        for _ in 0..<jointCount {
            joints.append(P3Joint(alive: r.bool(), bodyA: r.i32(), bodyB: r.i32(), motorEnabled: r.bool()))
        }

        let bundleCount = Int(r.u32())
        var jointBundles: [P3JointBundle] = []
        jointBundles.reserveCapacity(bundleCount)
        for _ in 0..<bundleCount {
            let j0 = r.i32(), j1 = r.i32(), j2 = r.i32(), j3 = r.i32()
            jointBundles.append(P3JointBundle(joint: SIMD4(j0, j1, j2, j3), lanes: r.i32()))
        }

        func readI32s() -> [Int32] {
            let n = Int(r.u32())
            var arr: [Int32] = []
            arr.reserveCapacity(n)
            for _ in 0..<n { arr.append(r.i32()) }
            return arr
        }

        let awake = readI32s()
        let fast = readI32s()
        let moveBuffer = readI32s()
        let solvedContacts = readI32s()
        let listsContacts = r.bool()
        let islandParents = readI32s()

        let hfCount = Int(r.u32())
        var heightfields: [P3HeightfieldBounds?] = []
        heightfields.reserveCapacity(hfCount)
        for _ in 0..<hfCount {
            if r.bool() {
                heightfields.append(P3HeightfieldBounds(bounds: r.aabb()))
            } else {
                heightfields.append(nil)
            }
        }

        let result = P3WorldInspection(
            sims: sims,
            states: states,
            shapes: shapes,
            polys: polys,
            polyVerts: polyVerts,
            polyPlanes: polyPlanes,
            contacts: contacts,
            joints: joints,
            jointBundles: jointBundles,
            awake: awake,
            fast: fast,
            moveBuffer: moveBuffer,
            solvedContacts: solvedContacts,
            listsContacts: listsContacts,
            islandParents: islandParents,
            heightfields: heightfields
        )
        inspectCache = result
        return result
    }

    var sims: P3Indexable<P3BodySim> { P3Indexable(items: inspect().sims) }
    var states: P3Indexable<P3BodyState> { P3Indexable(items: inspect().states) }
    var shapes: P3Indexable<P3ShapeData> { P3Indexable(items: inspect().shapes) }
    var polys: P3Indexable<P3PolyData> { P3Indexable(items: inspect().polys) }
    var polyVerts: [V3] { inspect().polyVerts }
    var polyPlanes: [SIMD4<Float>] { inspect().polyPlanes }
    var contacts: P3Indexable<P3Contact> { P3Indexable(items: inspect().contacts) }
    var joints: P3Indexable<P3Joint> { P3Indexable(items: inspect().joints) }
    var jointBundles: P3Indexable<P3JointBundle> { P3Indexable(items: inspect().jointBundles) }
    var awake: P3Indexable<Int32> { P3Indexable(items: inspect().awake) }
    var fast: P3Indexable<Int32> { P3Indexable(items: inspect().fast) }
    var moveBuffer: P3Indexable<Int32> { P3Indexable(items: inspect().moveBuffer) }
    var solvedContacts: P3Indexable<Int32> { P3Indexable(items: inspect().solvedContacts) }
    var heightfields: [P3HeightfieldBounds?] { inspect().heightfields }
    var contactEnds: P3ContactEnds { P3ContactEnds(world: self) }
    var islandParent: P3Islands { P3Islands(world: self) }
    var geometryRows: P3GeometryRows { P3GeometryRows(world: self) }

    func shapeMass(_ s: Int32) -> P3MassData {
        let len = execScratch { w in
            w.u8(P3WireOp.shapeMass)
            w.i32(s)
        }
        guard len >= 56 else { return P3MassData(mass: 0, center: .zero, inertia: M3(0)) }
        var r = P3WireReader(scratchOut, start: 4, end: len)
        return r.massData()
    }

    func shapeAABB(_ s: Int32, _ bodyXf: P3Transform) -> P3AABB {
        let len = execScratch { w in
            w.u8(P3WireOp.shapeAabb)
            w.i32(s)
            w.transform(bodyXf)
        }
        guard len >= 28 else { return P3AABB(lower: .zero, upper: .zero) }
        var r = P3WireReader(scratchOut, start: 4, end: len)
        return r.aabb()
    }

    func listedContacts(of body: Int32) -> [Int32]? {
        let len = execScratch { w in
            w.u8(P3WireOp.listedContacts)
            w.i32(body)
        }
        guard len >= 5 else { return nil }
        var r = P3WireReader(scratchOut, start: 4, end: len)
        guard r.bool() else { return nil }
        let n = Int(r.u32())
        var out: [Int32] = []
        out.reserveCapacity(n)
        for _ in 0..<n { out.append(r.i32()) }
        return out
    }

    func sleepIslands(_ dt: Float) {
        queueVoid { w in
            w.u8(P3WireOp.sleepIslands)
            w.f32(dt)
        }
    }
}
