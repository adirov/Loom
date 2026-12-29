import XCTest
import LoomSIMD
@testable import Loom3DPhysics

final class Loom3DPhysicsTests: XCTestCase {
    func world(_ workers: Int = 1) -> P3World {
        var d = P3WorldDef()
        d.workers = workers
        let w = P3World(d)
        w.watchdog.enabled = false
        return w
    }

    func run(_ w: P3World, _ steps: Int, hz: Float = 60) {
        for _ in 0..<steps { w.step(1 / hz) }
    }

    func testRepeatedBoxesShareGeometryWithIndependentShapes() throws {
        let w = world()
        let box = P3Geometry.box(halfExtents: V3(0.5, 0.25, 0.75))
        let first = w.createBody(.init(position: V3(0, 5, 0)))
        let firstShape = w.addShape(first, box)
        XCTAssertGreaterThanOrEqual(firstShape, 0)
        let geometryBytes = try XCTUnwrap(w.memoryReport.first { $0.0 == "polys" }?.1)
        w.destroyBody(first)

        var bodies: [Int32] = []
        for i in 0..<32 {
            let x = Float(i) * 4
            let body = w.createBody(.init(position: V3(x, 5, 0)))
            var shape = P3ShapeDef(density: i == 0 ? 2 : 1)
            shape.position = V3(0.5, 0, 0)
            shape.userData = Int32(i)
            let id = w.addShape(body, box, shape)
            XCTAssertGreaterThanOrEqual(id, 0)
            XCTAssertEqual(w.shapeUserData(id), Int32(i))
            XCTAssertEqual(w.rayCastClosest(from: V3(x + 0.5, 6, 0), to: V3(x + 0.5, 4, 0))?.body, body)
            bodies.append(body)
        }
        XCTAssertEqual(w.memoryReport.first { $0.0 == "polys" }?.1, geometryBytes)
        XCTAssertEqual(w.mass(bodies[0]), 1.5, accuracy: 1e-6)
        XCTAssertEqual(w.mass(bodies[1]), 0.75, accuracy: 1e-6)
        XCTAssertEqual(w.center(bodies[0]), V3(0.5, 5, 0))

        let support = w.createBody(.init(type: .static, position: V3(0, -0.5, 0)))
        w.addShape(support, .box(halfExtents: V3(3, 0.5, 3)))
        run(w, 120)
        XCTAssertEqual(w.position(bodies[0]).y, 0.25, accuracy: 0.02)
        let hit = try XCTUnwrap(w.rayCastClosest(from: V3(2, 1, 0), to: V3(2, -1, 0)))
        XCTAssertEqual(hit.body, support)
        XCTAssertEqual(hit.point.y, 0, accuracy: 1e-6)
    }

    func testDestroyedHullGeometryIsReusedOnceNoShapeUsesIt() throws {
        let w = world()
        let shared = P3Geometry.box(halfExtents: V3(repeating: 0.5))
        let removed = w.createBody(.init(position: V3(0, 0, 0)))
        let kept = w.createBody(.init(position: V3(4, 0, 0)))
        w.addShape(removed, shared)
        w.addShape(kept, shared)
        w.destroyBody(removed)

        func top(_ x: Float) throws -> Float {
            try XCTUnwrap(w.rayCastClosest(from: V3(x, 10, 0), to: V3(x, -10, 0))).point.y
        }
        func respawn(_ h: Float) throws {
            let box = w.createBody(.init(position: V3(8, 0, 0)))
            let prism = w.createBody(.init(position: V3(16, 0, 0)))
            XCTAssertGreaterThanOrEqual(w.addShape(box, .box(halfExtents: V3(repeating: h))), 0)
            let corners = [V3(-h, -h, -h), V3(h, -h, -h), V3(0, -h, h)]
            XCTAssertGreaterThanOrEqual(w.addShape(prism, .hull(points: corners + corners.map { V3($0.x, h, $0.z) })), 0)
            XCTAssertEqual(try top(4), 0.5, accuracy: 1e-4)
            XCTAssertEqual(try top(8), h, accuracy: 1e-4)
            XCTAssertEqual(try top(16), h, accuracy: 1e-4)
            w.destroyBody(box)
            w.destroyBody(prism)
        }
        try respawn(1)
        let geometryBytes = try XCTUnwrap(w.memoryReport.first { $0.0 == "polys" }?.1)
        for i in 0..<64 { try respawn(i % 2 == 0 ? 2 : 1) }
        XCTAssertEqual(w.memoryReport.first { $0.0 == "polys" }?.1, geometryBytes)
    }

    func testFallingSphereRestsOnGround() {
        let w = world()
        P3Scenes.ground(w)
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 3, 0)))
        w.addShape(b, .sphere(radius: 0.5))
        run(w, 180)
        XCTAssertEqual(w.position(b).y, 0.5, accuracy: 0.02)
        XCTAssertFalse(w.isAwake(b))
    }

    func testFixedRotationBodyIgnoresAngularVelocity() {
        let w = world()
        var def = P3BodyDef(type: .dynamic, position: V3(0, 3, 0))
        def.gravityScale = 0
        def.fixedRotation = true
        def.angularVelocity = V3(0, 2, 0)
        let b = w.createBody(def)
        w.addShape(b, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        XCTAssertEqual(w.angularVelocity(b), .zero)
        w.setAngularVelocity(b, V3(3, 0, 0))
        XCTAssertEqual(w.angularVelocity(b), .zero)
        run(w, 30)
        XCTAssertEqual(w.rotation(b).vector, p3Identity.vector)
    }

    func testCrateBalancesOnTheRidgeUnderAnyOfItsEdges() {
        let half = V3(0.5, 0.4, 0.3)
        let corners = [V3(-1, -1, -1), V3(1, -1, -1), V3(1, 1, -1), V3(-1, 1, -1), V3(-1, -1, 1), V3(1, -1, 1), V3(1, 1, 1), V3(-1, 1, 1)].map { $0 * half }
        let edges = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)]
        let mesh = P3Geometry.mesh(vertices: [V3(0, 0, -3), V3(0, 0, 3), V3(-3, -3, 0), V3(3, -3, 0)], indices: [0, 1, 2, 0, 3, 1])
        let heightfield = P3Geometry.heightfield(heights: [-3, 0, -3, -3, 0, -3], rows: 2, columns: 3, cellSize: V3(3, 1, 6))
        for (name, ridge, origin) in [("mesh", mesh, V3.zero), ("heightfield", heightfield, V3(-3, 0, -3))] {
            for shape in [P3Geometry.box(halfExtents: half), .hull(points: corners)] {
                for (i, edge) in edges.enumerated() {
                    let label = "\(name), edge \(i)"
                    let a = corners[edge.0], b = corners[edge.1]
                    let along = norm3(b - a), up = -norm3(a + b)
                    let w = world()
                    w.addShape(w.createBody(.init(type: .static, position: origin)), ridge)
                    let body = w.createBody(.init(position: V3(0, 0.01 + len3(a + b) / 2, 0), rotation: Quat(M3(rows: [along, up, cross3(along, up)]))))
                    w.addShape(body, shape, P3ShapeDef(enableEvents: true))
                    run(w, 1)
                    XCTAssertFalse(w.beginContactEvents.isEmpty, label)
                    for event in w.beginContactEvents { XCTAssertLessThan(len3(event.point), 0.01, label) }
                    run(w, 30)
                    XCTAssertGreaterThan(w.touchingContactCount, 0, label)
                    w.visitTouching(body) { _, _, point, _ in XCTAssertLessThan(len3(point), 0.01, label) }
                    XCTAssertLessThan(len3(w.angularVelocity(body)), 0.01, label)
                }
            }
        }
    }

    func testTipThatMeetsAnEdgeIsTheContactPoint() throws {
        let fin = P3Geometry.mesh(vertices: [.zero, V3(0, -1, 1), V3(0, -1, 3)], indices: [0, 1, 2])
        let ridge = P3Geometry.mesh(vertices: [V3(0, 0, -3), V3(0, 0, 3), V3(3, -3, 0)], indices: [0, 1, 2])
        let crate = P3Geometry.box(halfExtents: V3(repeating: 0.5))
        let spike = P3Geometry.hull(points: [.zero, V3(0.5, 1, -1), V3(1, 1, -1), V3(0.5, 1, 1), V3(1, 1, 1)])
        let onItsEdge = P3BodyDef(position: V3(0, 0.01 + Float(0.5).squareRoot(), 0), rotation: Quat(angle: .pi / 4, axis: V3(1, 0, 0)))
        let onItsTip = P3BodyDef(position: V3(0, 0.01, 0))
        for (ground, shape, body) in [(fin, crate, onItsEdge), (ridge, spike, onItsTip)] {
            let w = world()
            w.addShape(w.createBody(.init(type: .static)), ground)
            w.addShape(w.createBody(body), shape, P3ShapeDef(enableEvents: true))
            run(w, 1)
            let event = try XCTUnwrap(w.beginContactEvents.first)
            XCTAssertEqual(abs(event.normal.y), 1, accuracy: 1e-4)
            XCTAssertLessThan(len3(event.point), 0.01)
        }
    }

    func testATippingCrateStaysOutsideTheBoxUnderIt() {
        let floors: [(Float, Float)] = [(2.273314, 1.2300987), (2.7111936, -1.1510997), (2.0005965, 2.8902035), (1.2506356, 1.9340639)]
        let blocks: [(Float, Float)] = [(0.35, 0.75), (0.35, 1), (0.4, 0.75), (0.4, 1)]
        let starts = floors.map { (V3(50, 0.5, 50), V3(0, $0, 0), $1, V3(1, 0, 0)) } + blocks.map { (V3(repeating: 0.5), V3($0, $1, 0), Float(2.6), V3(1, 0, 1)) }
        for (ground, at, angle, axis) in starts {
            let w = world()
            w.addShape(w.createBody(.init(type: .static, position: V3(0, -0.5, 0))), .box(halfExtents: ground))
            let crate = w.createBody(.init(position: at, rotation: Quat(angle: angle, axis: norm3(axis))))
            w.addShape(crate, .box(halfExtents: V3(repeating: 0.2)))
            var nearest = Float.infinity
            for _ in 0..<240 {
                run(w, 1)
                nearest = min(nearest, len3(vmax3(simd_abs(w.position(crate) - V3(0, -0.5, 0)) - ground, .zero)))
            }
            XCTAssertGreaterThan(nearest, 0.1, "\(ground), \(at), \(angle)")
        }
    }

    func testHeightfieldCastsAcrossTilesAndAlongOuterEdges() throws {
        let w = world()
        let ground = w.createBody(P3BodyDef(type: .static, position: V3(-16, 1, -16)))
        let columns = 36, rows = 37
        let heights = (0..<(rows * columns)).map { Float($0 % columns) * 0.25 }
        w.addShape(ground, .heightfield(heights: heights, rows: rows, columns: columns, cellSize: V3(repeating: 1)))
        for x in [0, 32, columns - 1] {
            for z in [0, 32, rows - 1] {
                let p = V3(Float(x - 16), Float(x) * 0.25 + 1, Float(z - 16))
                let dy = V3(0, 10, 0)
                let hit = try XCTUnwrap(w.rayCastClosest(from: p + dy, to: p - dy))
                XCTAssertEqual(hit.point.y, p.y, accuracy: 0.0001)
            }
        }
        let direction = V3(32, -8, 32)
        let center = V3(1, 5.25, 1)
        let from = center - direction * 0.5
        let ray = try XCTUnwrap(w.rayCastClosest(from: from, to: from + direction))
        XCTAssertEqual(ray.fraction, 0.5, accuracy: 0.0001)
        let normal = simd_normalize(V3(-0.25, 1, 0))
        for (shape, support) in [(P3QueryShape.sphere(radius: 0.25), Float(0.25)),
                                 (.capsule(halfHeight: 0.5, radius: 0.25), 0.25 + 0.5 * normal.y),
                                 (.box(halfExtents: V3(repeating: 0.5)), 0.5 * (normal.y - normal.x))] {
            let hit = try XCTUnwrap(w.shapeCast(shape, from: P3Transform(p: from), translation: direction))
            XCTAssertEqual(hit.fraction, 0.5 + support / simd_dot(direction, normal), accuracy: 0.001)
            XCTAssertGreaterThan(simd_dot(hit.normal, normal), 0.995)
        }
    }

    func testSmallBodiesRotateAndLandOnAFace() {
        for size: Float in [0.05, 0.1, 0.2, 1] {
            for density: Float in [1, 1200] {
                let w = world()
                P3Scenes.ground(w)
                let tilt = simd_quatf(angle: 0.7, axis: simd_normalize(V3(1, 0.3, 0.6)))
                let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, size * 1.5, 0), rotation: tilt))
                w.addShape(b, .box(halfExtents: V3(repeating: size / 2)), P3ShapeDef(density: density))
                XCTAssertGreaterThan(w.inverseAngularMass(b, along: V3(0, 1, 0)), 0, "size \(size) density \(density)")
                run(w, 600)
                let q = w.rotation(b)
                let upright = max(abs(rotate(q, V3(1, 0, 0)).y), abs(rotate(q, V3(0, 1, 0)).y), abs(rotate(q, V3(0, 0, 1)).y))
                XCTAssertGreaterThan(upright, 0.99, "size \(size) density \(density)")
            }
        }
    }

    func testBoxTowerOf20Stands() {
        let w = world()
        P3Scenes.ground(w)
        let boxes = P3Scenes.tower(w, height: 20)
        run(w, 300)
        for (i, b) in boxes.enumerated() {
            let p = w.position(b)
            XCTAssertEqual(p.y, 0.5 + Float(i), accuracy: 0.15)
            XCTAssertLessThan(abs(p.x) + abs(p.z), 0.05)
        }
        XCTAssertTrue(w.isSleeping)
    }

    func testPyramidOf20RowsStands() {
        let w = world()
        P3Scenes.ground(w)
        let boxes = P3Scenes.pyramid(w, rows: 20)
        var start: [V3] = []
        for b in boxes { start.append(w.position(b)) }
        run(w, 240)
        var worst: Float = 0
        for (k, b) in boxes.enumerated() {
            let d = w.position(b) - start[k]
            worst = max(worst, max(abs(d.x), abs(d.z)))
            XCTAssertEqual(w.position(b).y, start[k].y, accuracy: 0.15)
        }
        XCTAssertLessThan(worst, 0.05)
        XCTAssertTrue(w.isSleeping)
    }

    func mixedPositions(workers: Int) -> [Float] {
        var d = P3WorldDef()
        d.workers = workers
        d.parallelSolveBundles = 1
        let w = P3World(d)
        w.watchdog.enabled = false
        P3Scenes.ground(w)
        P3Scenes.walls(w, half: 4, height: 3)
        let bodies = P3Scenes.mixed(w, count: 300, seed: 3)
        run(w, 90)
        var out: [Float] = []
        for b in bodies {
            let p = w.position(b), q = w.rotation(b).vector
            out += [p.x, p.y, p.z, q.x, q.y, q.z, q.w]
        }
        return out
    }

    func testDeterminism() {
        XCTAssertEqual(mixedPositions(workers: 1), mixedPositions(workers: 1))
    }

    func testSameResultForAnyThreadCount() {
        let one = mixedPositions(workers: 1)
        XCTAssertEqual(one, mixedPositions(workers: 2))
        XCTAssertEqual(one, mixedPositions(workers: 4))
    }

    func energy(_ w: P3World, _ bodies: [Int32]) -> Float {
        var e: Float = 0
        for b in bodies {
            let m = w.mass(b)
            let v = w.linearVelocity(b)
            e += 0.5 * m * simd_length_squared(v) + m * 9.81 * w.center(b).y
        }
        return e
    }

    func testEnergyNeverGrows() {
        let w = world()
        P3Scenes.ground(w)
        var bodies: [Int32] = []
        var rng = P3Scenes.Random(11)
        for i in 0..<40 {
            let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(rng.range(-3, 3), 1 + Float(i) * 0.6, rng.range(-3, 3))))
            if i % 2 == 0 { w.addShape(b, .box(halfExtents: V3(0.3, 0.2, 0.4))) } else { w.addShape(b, .sphere(radius: 0.3)) }
            bodies.append(b)
        }
        let e0 = energy(w, bodies)
        var maxE = e0
        for _ in 0..<240 {
            w.step(1 / 60.0)
            maxE = max(maxE, energy(w, bodies))
        }
        XCTAssertLessThanOrEqual(maxE, e0 * 1.01)
        XCTAssertLessThan(energy(w, bodies), e0 * 0.9)
    }

    func testBouncingBallNeverGainsHeight() {
        let w = world()
        P3Scenes.ground(w)
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 5, 0)))
        w.addShape(b, .sphere(radius: 0.25), P3ShapeDef(restitution: 0.8))
        var peak: Float = 0
        var falling = true
        var last: Float = 5
        var peaks: [Float] = []
        for _ in 0..<600 {
            w.step(1 / 60.0)
            let y = w.position(b).y
            peak = max(peak, y)
            if !falling && y < last { peaks.append(last); falling = true }
            if falling && y > last { falling = false }
            last = y
        }
        XCTAssertLessThanOrEqual(peak, 5.001)
        XCTAssertGreaterThan(peaks.count, 2)
        for k in 1..<peaks.count { XCTAssertLessThanOrEqual(peaks[k], peaks[k - 1] + 0.01) }
    }

    func testEveryShapeSettlesOnBoxAndMesh() {
        for useMesh in [false, true] {
            let w = world()
            if useMesh {
                let g = w.createBody(P3BodyDef(type: .static))
                let v: [V3] = [V3(-10, 0, -10), V3(10, 0, -10), V3(10, 0, 10), V3(-10, 0, 10)]
                XCTAssertGreaterThanOrEqual(w.addShape(g, .mesh(vertices: v, indices: [0, 2, 1, 0, 3, 2])), 0)
            } else {
                P3Scenes.ground(w)
            }
            var rng = P3Scenes.Random(5)
            let shapes: [P3Geometry] = [.sphere(radius: 0.4), .box(halfExtents: V3(0.4, 0.3, 0.5)), .capsule(halfHeight: 0.3, radius: 0.2), .hull(points: P3Scenes.hullPoints(&rng, radius: 0.5))]
            var bodies: [Int32] = []
            for (i, g) in shapes.enumerated() {
                let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(Float(i) * 2 - 3, 2, 0), rotation: simd_quatf(angle: 0.3, axis: V3(0, 0, 1))))
                XCTAssertGreaterThanOrEqual(w.addShape(b, g), 0)
                bodies.append(b)
            }
            run(w, 360)
            for b in bodies {
                XCTAssertGreaterThan(w.center(b).y, 0.1, "mesh \(useMesh)")
                XCTAssertLessThan(w.center(b).y, 0.8, "mesh \(useMesh)")
                XCTAssertLessThan(simd_length(w.linearVelocity(b)), 0.1, "mesh \(useMesh)")
            }
        }
    }

    func testBoxOnHeightfieldStays() {
        let w = world()
        _ = P3Scenes.heightfieldGround(w, cells: 16, size: 16)
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0.3, 2, 0.2)))
        w.addShape(b, .box(halfExtents: V3(0.4, 0.4, 0.4)))
        run(w, 300)
        XCTAssertGreaterThan(w.center(b).y, -0.6)
        XCTAssertLessThan(w.center(b).y, 1.2)
    }

    func testBallJointPendulumKeepsLength() {
        let w = world()
        let anchor = w.createBody(P3BodyDef(type: .static, position: V3(0, 5, 0)))
        let bob = w.createBody(P3BodyDef(type: .dynamic, position: V3(2, 5, 0)))
        w.addShape(bob, .sphere(radius: 0.2))
        var jd = P3JointDef(type: .ball, bodyA: anchor, bodyB: bob)
        jd.worldAnchor = V3(0, 5, 0)
        XCTAssertGreaterThanOrEqual(w.createJoint(jd), 0)
        var maxErr: Float = 0
        for _ in 0..<300 {
            w.step(1 / 60.0)
            maxErr = max(maxErr, abs(simd_length(w.position(bob) - V3(0, 5, 0)) - 2))
        }
        XCTAssertLessThan(maxErr, 0.03)
        XCTAssertLessThan(w.position(bob).y, 5)
    }

    func testJointHertzSetsHowFastAJointCloses() {
        func gap(_ configure: (inout P3WorldDef) -> Void) -> Float {
            let w = world()
            w.def.gravity = .zero
            configure(&w.def)
            let a = w.createBody(P3BodyDef(type: .static))
            let b = w.createBody(P3BodyDef(type: .dynamic))
            w.addShape(b, .sphere(radius: 0.2))
            w.createJoint(P3JointDef(type: .ball, bodyA: a, bodyB: b))
            w.setTransform(b, position: V3(0.5, 0, 0), rotation: w.rotation(b))
            run(w, 10)
            return simd_length(w.position(b))
        }
        XCTAssertLessThan(gap { _ in }, 0.02)
        XCTAssertGreaterThan(gap { $0.jointHertz = 2 }, 0.3)
        XCTAssertLessThan(gap { $0.contactHertz = 2 }, 0.02)
    }

    func testHingeLimitAndMotor() {
        let w = world()
        let anchor = w.createBody(P3BodyDef(type: .static, position: V3(0, 5, 0)))
        let arm = w.createBody(P3BodyDef(type: .dynamic, position: V3(1, 5, 0)))
        w.addShape(arm, .box(halfExtents: V3(1, 0.1, 0.1)))
        var jd = P3JointDef(type: .hinge, bodyA: anchor, bodyB: arm)
        jd.worldAnchor = V3(0, 5, 0)
        jd.worldAxis = V3(0, 0, 1)
        jd.enableLimit = true
        jd.lower = -0.5
        jd.upper = 0.5
        let j = w.createJoint(jd)
        var minAngle: Float = 0
        for _ in 0..<240 {
            w.step(1 / 60.0)
            minAngle = min(minAngle, w.hingeAngle(j))
            let axis = rotate(w.rotation(arm), V3(0, 0, 1))
            XCTAssertGreaterThan(axis.z, 0.999)
        }
        XCTAssertEqual(minAngle, -0.5, accuracy: 0.05)
        XCTAssertEqual(simd_length(w.center(arm) - V3(0, 5, 0)), 1, accuracy: 0.02)

        let w2 = world()
        let base = w2.createBody(P3BodyDef(type: .static))
        let wheel = w2.createBody(P3BodyDef(type: .dynamic, position: V3(0, 3, 0)))
        w2.addShape(wheel, .box(halfExtents: V3(0.5, 0.5, 0.1)))
        var md = P3JointDef(type: .hinge, bodyA: base, bodyB: wheel)
        md.worldAnchor = V3(0, 3, 0)
        md.worldAxis = V3(0, 0, 1)
        md.enableMotor = true
        md.motorSpeed = 3
        md.maxMotorForce = 1000
        w2.createJoint(md)
        run(w2, 120)
        XCTAssertEqual(w2.angularVelocity(wheel).z, 3, accuracy: 0.05)
        XCTAssertEqual(simd_length(w2.center(wheel) - V3(0, 3, 0)), 0, accuracy: 0.01)
    }

    func testFixedJointHoldsBodiesTogether() {
        let w = world()
        let a = w.createBody(P3BodyDef(type: .static, position: V3(0, 5, 0)))
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(1.5, 5, 0)))
        w.addShape(b, .box(halfExtents: V3(0.5, 0.2, 0.2)))
        var jd = P3JointDef(type: .fixed, bodyA: a, bodyB: b)
        jd.worldAnchor = V3(1, 5, 0)
        w.createJoint(jd)
        run(w, 240)
        XCTAssertEqual(w.position(b).y, 5, accuracy: 0.05)
        XCTAssertGreaterThan(abs(w.rotation(b).real), 0.995)
    }

    func testShapeAddedAfterAJointKeepsTheAnchorOnTheBody() {
        for type in [P3JointType.ball, .hinge, .fixed, .slider] {
            let w = world()
            w.def.gravity = .zero
            let a = w.createBody(P3BodyDef(type: .static, position: V3(0, 5, 0)))
            let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(1, 5, 0)))
            w.addShape(b, .box(halfExtents: V3(repeating: 0.2)))
            var jd = P3JointDef(type: type, bodyA: a, bodyB: b)
            jd.worldAnchor = V3(0, 5, 0)
            let joint = w.createJoint(jd)
            var side = P3ShapeDef()
            side.position = V3(2, 1, 0)
            w.addShape(b, .box(halfExtents: V3(repeating: 0.2)), side)
            XCTAssertEqual(w.sliderTranslation(joint), 0, accuracy: 1e-5, "\(type)")
            run(w, 60)
            XCTAssertLessThan(simd_length(w.position(b) - V3(1, 5, 0)), 1e-3, "\(type)")
        }
    }

    func testSliderStaysOnAxisWithinLimits() {
        let w = world()
        let a = w.createBody(P3BodyDef(type: .static, position: V3(0, 5, 0)))
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 5, 0)))
        w.addShape(b, .box(halfExtents: V3(0.2, 0.2, 0.2)))
        var jd = P3JointDef(type: .slider, bodyA: a, bodyB: b)
        jd.worldAnchor = V3(0, 5, 0)
        jd.worldAxis = norm3(V3(1, -1, 0))
        jd.enableLimit = true
        jd.lower = -1
        jd.upper = 2
        let j = w.createJoint(jd)
        w.setLinearVelocity(b, V3(0, 0, 3))
        run(w, 240)
        XCTAssertEqual(w.sliderTranslation(j), 2, accuracy: 0.05)
        XCTAssertEqual(w.position(b).z, 0, accuracy: 0.02)
        let expected = V3(0, 5, 0) + 2 * norm3(V3(1, -1, 0))
        XCTAssertLessThan(simd_length(w.position(b) - expected), 0.06)
    }

    func testDistanceJointAndSpring() {
        let w = world()
        let a = w.createBody(P3BodyDef(type: .static, position: V3(0, 5, 0)))
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 3, 1)))
        w.addShape(b, .sphere(radius: 0.2))
        var jd = P3JointDef(type: .distance, bodyA: a, bodyB: b)
        jd.worldAnchor = V3(0, 5, 0)
        jd.worldAnchorB = V3(0, 3, 1)
        w.createJoint(jd)
        let length = simd_length(V3(0, -2, 1))
        var maxErr: Float = 0
        for _ in 0..<240 {
            w.step(1 / 60.0)
            maxErr = max(maxErr, abs(simd_length(w.position(b) - V3(0, 5, 0)) - length))
        }
        XCTAssertLessThan(maxErr, 0.02)

        let w2 = world()
        w2.def.gravity = .zero
        let s = w2.createBody(P3BodyDef(type: .static))
        let m = w2.createBody(P3BodyDef(type: .dynamic, position: V3(3, 0, 0)))
        w2.addShape(m, .sphere(radius: 0.2))
        var sd = P3JointDef(type: .distance, bodyA: s, bodyB: m)
        sd.worldAnchor = .zero
        sd.worldAnchorB = V3(3, 0, 0)
        sd.length = 2
        sd.enableSpring = true
        sd.hertz = 1
        sd.dampingRatio = 0.1
        w2.createJoint(sd)
        var minX: Float = 10, maxX: Float = 0
        for _ in 0..<120 {
            w2.step(1 / 60.0)
            minX = min(minX, w2.position(m).x)
            maxX = max(maxX, w2.position(m).x)
        }
        XCTAssertLessThan(minX, 1.6)
        XCTAssertGreaterThan(maxX, 2.9)
        run(w2, 900)
        XCTAssertEqual(w2.position(m).x, 2, accuracy: 0.1)
    }

    func testRayInsideCapsuleSkipsInternalCapSurfaces() throws {
        let w = world()
        let body = w.createBody(P3BodyDef(type: .static, position: .zero))
        w.addShape(body, .capsule(halfHeight: 2, radius: 0.5))
        for sign: Float in [-1, 1] {
            let end = V3(0, sign * 4, 0)
            XCTAssertNil(w.rayCastClosest(from: .zero, to: end))
            let hit = try XCTUnwrap(w.rayCastClosest(from: end, to: .zero))
            XCTAssertEqual(hit.point.y, sign * 2.5, accuracy: 1e-5)
            XCTAssertEqual(hit.normal.y, sign, accuracy: 1e-5)
        }
    }

    func testLongRaysResolveSphereAndCapsuleSilhouettes() throws {
        for (geometry, centerY): (P3Geometry, Float) in [(.sphere(radius: 1), 0), (.capsule(halfHeight: 2, radius: 1), 2)] {
            let w = world()
            let body = w.createBody(.init(type: .static))
            w.addShape(body, geometry)
            func cast(_ y: Float, _ z: Float) -> P3RayHit? {
                w.rayCastClosest(from: V3(-1024, y, z), to: V3(1024, y, z))
            }
            XCTAssertNil(cast(centerY + 0.75, 0.75))
            let hit = try XCTUnwrap(cast(centerY + 0.75, 0.5))
            let x = -Float(0.1875).squareRoot()
            XCTAssertEqual(hit.point.x, x, accuracy: 1e-5)
            XCTAssertEqual(hit.normal.x, x, accuracy: 1e-5)
            if centerY > 0 {
                let side = try XCTUnwrap(cast(0, 0.875))
                let sideX = -(1 - Float(0.875 * 0.875)).squareRoot()
                XCTAssertEqual(side.point.x, sideX, accuracy: 1e-5)
                XCTAssertEqual(side.normal.x, sideX, accuracy: 1e-5)
            }
        }
    }

    func testRoundRaysKeepStartAndEndConventions() {
        for shape: P3Geometry in [.sphere(radius: 1), .capsule(halfHeight: 2, radius: 1)] {
            let w = world()
            w.addShape(w.createBody(.init(type: .static)), shape)
            XCTAssertNil(w.rayCastClosest(from: .zero, to: V3(2, 0, 0)))
            XCTAssertNil(w.rayCastClosest(from: V3(-2, 0, 0), to: V3(-1, 0, 0)))
            XCTAssertEqual(w.rayCastClosest(from: V3(-1, 0, 0), to: .zero)?.fraction, 0)
            XCTAssertEqual(w.rayCastClosest(from: V3(-2, 0, 1), to: V3(2, 0, 1))?.fraction, 0.5)
        }
    }

    func testBoxAndHullRaysKeepStartAndEndConventions() {
        let wedge = [V3(-1, -1, -1), V3(-1, 1, -1), V3(-1, 0, 1), V3(1, -1, -1), V3(1, 1, -1), V3(1, 0, 1)]
        for shape: P3Geometry in [.box(halfExtents: V3(1, 1, 1)), .hull(points: wedge)] {
            let w = world()
            w.addShape(w.createBody(.init(type: .static)), shape)
            XCTAssertNil(w.rayCastClosest(from: .zero, to: V3(2, 0, 0)))
            XCTAssertNil(w.rayCastClosest(from: V3(-2, 0, 0), to: V3(-1, 0, 0)))
            XCTAssertNil(w.rayCastClosest(from: V3(-1, 0, 0), to: V3(-2, 0, 0)))
            XCTAssertNil(w.rayCastClosest(from: V3(-1, 0, 0), to: V3(-1, 0.25, 0)))
            let hit = w.rayCastClosest(from: V3(-1, 0, 0), to: V3(2, 0, 0))
            XCTAssertEqual(hit?.fraction, 0)
            XCTAssertEqual(hit?.point, V3(-1, 0, 0))
            XCTAssertEqual(hit?.normal, V3(-1, 0, 0))
        }
    }

    func testRayFromTheTopOfATiledFloorStopsAtTheFloor() {
        let w = world()
        for x: Float in [-1, 1] {
            let tile = w.createBody(P3BodyDef(type: .static, position: V3(x, -0.5, 0)))
            w.addShape(tile, .box(halfExtents: V3(1, 0.5, 1)))
        }
        let buried = w.createBody(P3BodyDef(type: .static, position: V3(0, -4, 0)))
        w.addShape(buried, .sphere(radius: 2))
        for x: Float in [-1, 0, 1] {
            let down = w.rayCastClosest(from: V3(x, 0, 0), to: V3(x, -5, 0))
            XCTAssertEqual(down?.fraction, 0)
            XCTAssertEqual(down?.normal, V3(0, 1, 0))
            XCTAssertNil(w.rayCastClosest(from: V3(x, 0, 0), to: V3(x, 5, 0)))
        }
        XCTAssertNil(w.rayCastClosest(from: V3(-2, 0, 0), to: V3(0, 2, 0)))
    }

    func testRayCastHitsClosest() {
        let w = world()
        P3Scenes.ground(w)
        let near = w.createBody(P3BodyDef(type: .static, position: V3(0, 1, 3)))
        w.addShape(near, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        let far = w.createBody(P3BodyDef(type: .static, position: V3(0, 1, 6)))
        w.addShape(far, .sphere(radius: 0.5))
        let cap = w.createBody(P3BodyDef(type: .static, position: V3(4, 1, 0)))
        w.addShape(cap, .capsule(halfHeight: 0.5, radius: 0.25))
        w.step(1 / 60.0)
        let hit = w.rayCastClosest(from: V3(0, 1, 0), to: V3(0, 1, 10))
        XCTAssertEqual(hit?.body, near)
        XCTAssertEqual(hit?.point.z ?? 0, 2.5, accuracy: 1e-3)
        XCTAssertEqual(hit?.normal.z ?? 0, -1, accuracy: 1e-3)
        let down = w.rayCastClosest(from: V3(10, 5, 10), to: V3(10, -5, 10))
        XCTAssertEqual(down?.point.y ?? 9, 0, accuracy: 1e-3)
        let side = w.rayCastClosest(from: V3(0, 1.2, 0), to: V3(8, 1.2, 0))
        XCTAssertEqual(side?.body, cap)
        XCTAssertEqual(side?.point.x ?? 0, 3.75, accuracy: 1e-3)
        XCTAssertNil(w.rayCastClosest(from: V3(0, 5, 0), to: V3(0, 9, 0)))
    }

    func testOverlapReusesResultsAndSortsBothTrees() {
        let w = P3World(P3WorldDef(gravity: .zero))
        var expected: [Int32] = []
        for (index, type) in [P3BodyType.static, .dynamic, .static].enumerated() {
            let b = w.createBody(P3BodyDef(type: type, position: V3(Float(index) - 1, 0, 0)))
            var def = P3ShapeDef()
            def.category = index == 1 ? 2 : 1
            expected.append(w.addShape(b, .sphere(radius: 0.25), def))
        }
        let query = P3QueryShape.sphere(radius: 2)
        var results: [Int32] = [999]
        w.overlap(query, at: P3Transform(p: .zero), &results)
        XCTAssertEqual(results, expected)
        w.overlap(query, at: P3Transform(p: .zero), mask: 1, &results)
        XCTAssertEqual(results, [expected[0], expected[2]])
        w.overlap(query, at: P3Transform(p: V3(0, 10, 0)), &results)
        XCTAssertTrue(results.isEmpty)
    }

    func testShapeCastAndOverlap() {
        let w = world()
        P3Scenes.ground(w)
        let box = w.createBody(P3BodyDef(type: .static, position: V3(0, 0.5, 5)))
        w.addShape(box, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        w.step(1 / 60.0)
        let hit = w.shapeCast(.sphere(radius: 0.25), from: P3Transform(p: V3(0, 0.5, 0)), translation: V3(0, 0, 10))
        XCTAssertEqual(hit?.body, box)
        XCTAssertEqual(hit?.fraction ?? 0, 0.425, accuracy: 0.002)
        let drop = w.shapeCast(.box(halfExtents: V3(0.5, 0.5, 0.5)), from: P3Transform(p: V3(10, 5, 10)), translation: V3(0, -10, 0))
        XCTAssertEqual(drop?.fraction ?? 0, 0.45, accuracy: 0.002)
        var found: [Int32] = []
        w.overlap(.sphere(radius: 0.2), at: P3Transform(p: V3(0, 0.9, 5)), &found)
        XCTAssertEqual(found.map { w.shapeBody($0) }, [box])
        w.overlap(.sphere(radius: 0.2), at: P3Transform(p: V3(0, 3, 0)), &found)
        XCTAssertTrue(found.isEmpty)
    }

    func testFastBodiesDoNotTunnel() {
        let w = world()
        let wall = w.createBody(P3BodyDef(type: .static, position: V3(0, 0, 10)))
        w.addShape(wall, .box(halfExtents: V3(5, 5, 0.05)))
        let tri = w.createBody(P3BodyDef(type: .static))
        w.addShape(tri, .mesh(vertices: [V3(-5, -5, -10), V3(5, -5, -10), V3(0, 5, -10)], indices: [0, 1, 2]))
        w.def.gravity = .zero
        let ball = w.createBody(P3BodyDef(type: .dynamic, position: .zero))
        w.addShape(ball, .sphere(radius: 0.1))
        w.setLinearVelocity(ball, V3(0, 0, 300))
        let box = w.createBody(P3BodyDef(type: .dynamic, position: V3(1, 0, 0)))
        w.addShape(box, .box(halfExtents: V3(0.1, 0.1, 0.1)))
        w.setLinearVelocity(box, V3(0, 0, -250))
        for _ in 0..<60 {
            w.step(1 / 60.0)
            XCTAssertLessThan(w.position(ball).z, 10)
            XCTAssertGreaterThan(w.position(box).z, -10)
        }
    }

    func testContactAndSensorEvents() {
        let w = world()
        P3Scenes.ground(w)
        let sensorBody = w.createBody(P3BodyDef(type: .static, position: V3(0, 2, 0)))
        w.addShape(sensorBody, .box(halfExtents: V3(1, 0.5, 1)), P3ShapeDef(isSensor: true))
        let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 4, 0)))
        w.addShape(b, .sphere(radius: 0.3), P3ShapeDef(enableEvents: true))
        var begins = 0, sensorBegins = 0, sensorEnds = 0
        var speed: Float = 0
        for _ in 0..<180 {
            w.step(1 / 60.0)
            for e in w.beginContactEvents { begins += 1; speed = max(speed, e.speed) }
            sensorBegins += w.sensorBeginEventsList.count
            sensorEnds += w.sensorEndEventsList.count
        }
        XCTAssertEqual(begins, 1)
        XCTAssertGreaterThan(speed, 5)
        XCTAssertEqual(sensorBegins, 1)
        XCTAssertEqual(sensorEnds, 1)
    }

    func testStaticShapeAddedOverASleepingBodyTouchesIt() {
        for sensor in [false, true] {
            let w = world()
            P3Scenes.ground(w)
            let b = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 0.5, 0)))
            w.addShape(b, .sphere(radius: 0.5))
            run(w, 240)
            XCTAssertFalse(w.isAwake(b))
            let area = w.createBody(P3BodyDef(type: .static, position: V3(0, 0.5, 0)))
            w.addShape(area, .box(halfExtents: V3(0.25, 0.25, 0.25)), P3ShapeDef(isSensor: sensor, enableEvents: true))
            w.step(1 / 60.0)
            XCTAssertEqual(sensor ? w.sensorBeginEventsList.count : w.beginContactEvents.count, 1, "sensor \(sensor)")
        }
    }

    func testStaticSensorMovedOverASleepingBodyReportsItsEntryAndExit() {
        let w = world()
        P3Scenes.ground(w)
        let ball = w.createBody(P3BodyDef(type: .dynamic, position: V3(0, 0.5, 0)))
        w.addShape(ball, .sphere(radius: 0.5))
        let zone = w.createBody(P3BodyDef(type: .static, position: V3(20, 0.5, 0)))
        w.addShape(zone, .box(halfExtents: V3(0.25, 0.25, 0.25)), P3ShapeDef(isSensor: true))
        run(w, 240)
        XCTAssertFalse(w.isAwake(ball))
        w.setTransform(zone, position: V3(0, 0.5, 0), rotation: p3Identity)
        run(w, 1)
        XCTAssertEqual(w.sensorBeginEventsList.map(\.bodyA), [ball])
        run(w, 240)
        XCTAssertFalse(w.isAwake(ball))
        w.setTransform(zone, position: V3(20, 0.5, 0), rotation: p3Identity)
        run(w, 1)
        XCTAssertEqual(w.sensorEndEventsList.map(\.bodyA), [ball])
    }

    func testCapsuleRestsOnANearlyParallelCapsuleWithoutSinkingOrDrifting() {
        for degrees: Float in [-5, -3, 0, 3, 5, 8] {
            let w = world()
            let sideways = Quat(angle: .pi / 2, axis: V3(0, 0, 1))
            let lower = w.createBody(P3BodyDef(type: .static, rotation: sideways))
            w.addShape(lower, .capsule(halfHeight: 1, radius: 0.1))
            let turned = Quat(angle: degrees * .pi / 180, axis: V3(0, 1, 0)) * sideways
            let upper = w.createBody(P3BodyDef(position: V3(0, 0.201, 0), rotation: turned))
            w.addShape(upper, .capsule(halfHeight: 1, radius: 0.1))
            run(w, 30)
            XCTAssertEqual(w.position(upper).y, 0.2, accuracy: 0.002, "\(degrees) degrees")
            XCTAssertEqual(w.position(upper).z, 0, accuracy: 0.0005, "\(degrees) degrees")
        }
    }

    func testPlatformPutToSleepWhileMovingStillHoldsItsRiderAtTheSurface() {
        let w = world()
        let platform = w.createBody(.init(type: .kinematic))
        w.addShape(platform, .box(halfExtents: V3(5, 0.5, 5)))
        let rider = w.createBody(.init(position: V3(0, 1, 0)))
        w.addShape(rider, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        w.setLinearVelocity(platform, V3(0, -2, 0))
        run(w, 30)
        w.sleep(platform)
        run(w, 240)
        XCTAssertEqual(w.position(rider).y, w.position(platform).y + 1, accuracy: 0.005)
    }

    func testContactAndSensorEndEventsRespectThePerStepLimit() {
        let w = world()
        w.def.gravity = .zero
        w.def.limits.maxEventsPerStep = 1
        let sensor = w.createBody(.init(type: .static))
        w.addShape(sensor, .box(halfExtents: V3(1.5, 1.5, 1.5)), P3ShapeDef(isSensor: true))
        let solid = w.createBody(.init(type: .static, position: V3(10, 0, 0)))
        w.addShape(solid, .box(halfExtents: V3(1.5, 1.5, 1.5)), P3ShapeDef(enableEvents: true))
        for x: Float in [-1, 0, 1] {
            let a = w.createBody(.init(position: V3(x, 0, 0)))
            w.addShape(a, .sphere(radius: 0.2))
            let b = w.createBody(.init(position: V3(10 + x, 0, 0)))
            w.addShape(b, .sphere(radius: 0.2))
        }
        w.step(1 / 60.0)
        XCTAssertEqual(w.sensorBeginEventsList.count, 1)
        XCTAssertEqual(w.beginContactEvents.count, 1)
        w.setTransform(sensor, position: V3(100, 0, 0), rotation: simd_quatf(ix: 0, iy: 0, iz: 0, r: 1))
        w.setTransform(solid, position: V3(100, 0, 0), rotation: simd_quatf(ix: 0, iy: 0, iz: 0, r: 1))
        w.step(1 / 60.0)
        XCTAssertEqual(w.sensorEndEventsList.count, 1)
        XCTAssertEqual(w.endContactEvents.count, 1)
    }

    func testMovingPlatformWakesItsSleepingRider() {
        let w = world()
        let platform = w.createBody(.init(type: .kinematic))
        w.addShape(platform, .box(halfExtents: V3(2, 0.5, 2)))
        let rider = w.createBody(.init(position: V3(0, 1, 0)))
        w.addShape(rider, .sphere(radius: 0.5))
        run(w, 120)
        XCTAssertFalse(w.isAwake(rider))
        w.setLinearVelocity(platform, .zero)
        XCTAssertFalse(w.isAwake(rider))
        w.setLinearVelocity(platform, V3(0, 1, 0))
        run(w, 12)
        XCTAssertTrue(w.isAwake(rider))
        XCTAssertEqual(w.position(rider).y, w.position(platform).y + 1, accuracy: 0.03)
    }

    func testRotatingSupportWakesItsJointPartnerButNotSensors() {
        let w = world()
        let support = w.createBody(.init(type: .kinematic))
        w.addShape(support, .box(halfExtents: V3(1, 1, 1)))
        let partner = w.createBody(.init(position: V3(3, 0, 0)))
        w.addShape(partner, .sphere(radius: 0.5))
        _ = w.createJoint(.init(type: .ball, bodyA: support, bodyB: partner))
        let sensor = w.createBody(.init())
        w.addShape(sensor, .sphere(radius: 0.5), P3ShapeDef(isSensor: true))
        w.sleep(partner)
        w.sleep(sensor)
        w.setAngularVelocity(support, V3(0, 1, 0))
        XCTAssertTrue(w.isAwake(partner))
        XCTAssertFalse(w.isAwake(sensor))
    }

    func testMovedFloorWakesOldAndNewContactsButNotBodiesInBetween() {
        let w = world()
        let floor = w.createBody(.init(type: .static))
        w.addShape(floor, .box(halfExtents: V3(1, 0.5, 1)))
        let balls = [0, 5, 10].map { x in
            let body = w.createBody(.init(position: V3(Float(x), 1, 0)))
            w.addShape(body, .sphere(radius: 0.5))
            w.sleep(body)
            return body
        }
        w.setTransform(floor, position: V3(10, 0, 0), rotation: p3Identity)
        XCTAssertTrue(w.isAwake(balls[0]))
        XCTAssertFalse(w.isAwake(balls[1]))
        XCTAssertTrue(w.isAwake(balls[2]))
    }

    func testDestroyingAJointRestoresTheContactBetweenItsBodies() {
        let w = world()
        let ground = w.createBody(.init(type: .static))
        w.addShape(ground, .box(halfExtents: V3(2, 0.5, 2)))
        let crate = w.createBody(.init(position: V3(0, 0.99, 0)))
        w.addShape(crate, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        let joint = w.createJoint(P3JointDef(type: .ball, bodyA: ground, bodyB: crate))
        run(w, 10)
        XCTAssertEqual(w.contactCount, 0)
        w.destroyJoint(joint)
        run(w, 1)
        XCTAssertEqual(w.contactCount, 1)
    }

    func testCrateMovedFromUnderASleepingCrateLetsItFall() {
        let w = world()
        P3Scenes.ground(w)
        let crates = P3Scenes.tower(w, height: 2)
        run(w, 120)
        XCTAssertFalse(w.isAwake(crates[1]))
        w.setTransform(crates[0], position: V3(5, 0.5, 0), rotation: p3Identity)
        run(w, 60)
        XCTAssertEqual(w.position(crates[1]).y, 0.5, accuracy: 0.03)
    }

    func testRemovingTheSupportOfASleepingWorldLetsTheCrateFall() {
        let w = world()
        let ground = w.createBody(.init(type: .static))
        w.addShape(ground, .box(halfExtents: V3(2, 0.5, 2)))
        let crate = w.createBody(.init(position: V3(0, 1, 0)))
        w.addShape(crate, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        run(w, 120)
        XCTAssertTrue(w.isSleeping)
        w.destroyBody(ground)
        XCTAssertFalse(w.isSleeping)
        run(w, 30)
        XCTAssertLessThan(w.position(crate).y, 0.5)
    }

    func testMovingHookPullsARestingCrateWhenItsSlackRopeTightens() {
        let w = world()
        P3Scenes.ground(w)
        let crate = w.createBody(.init(position: V3(0, 0.5, 0)))
        w.addShape(crate, .box(halfExtents: V3(0.5, 0.5, 0.5)))
        let hook = w.createBody(.init(type: .kinematic, position: V3(2, 0.5, 0)))
        var rope = P3JointDef(type: .distance, bodyA: hook, bodyB: crate)
        rope.enableLimit = true
        rope.upper = 4
        w.createJoint(rope)
        w.setLinearVelocity(hook, V3(1, 0, 0))
        run(w, 180)
        XCTAssertEqual(w.position(crate).x, w.position(hook).x - 4, accuracy: 0.05)
    }

    func testIslandsSleepAndWake() {
        let w = world()
        P3Scenes.ground(w)
        let a = P3Scenes.tower(w, height: 3, x: -3)
        let b = P3Scenes.tower(w, height: 3, x: 3)
        run(w, 120)
        XCTAssertTrue(w.isSleeping)
        w.applyLinearImpulse(a[0], V3(5, 0, 0))
        w.step(1 / 60.0)
        w.step(1 / 60.0)
        XCTAssertTrue(w.isAwake(a[2]))
        XCTAssertFalse(w.isAwake(b[0]))
    }

    #if canImport(Darwin)
    func testNoAllocationsOnceWarm() {
        for workers in [1, 4] {
            var d = P3WorldDef()
            d.workers = workers
            d.parallelSolveBundles = 1
            let w = P3World(d)
            P3Scenes.ground(w)
            _ = P3Scenes.pyramid(w, rows: 10)
            P3Scenes.walls(w, half: 6, height: 2)
            _ = P3Scenes.mixed(w, count: 60, seed: 9)
            var jd = P3JointDef(type: .hinge, bodyA: 0, bodyB: 1)
            jd.worldAnchor = w.position(1)
            w.createJoint(jd)
            run(w, 120)
            var before = malloc_statistics_t()
            malloc_zone_statistics(nil, &before)
            run(w, 60)
            var after = malloc_statistics_t()
            malloc_zone_statistics(nil, &after)
            XCTAssertLessThanOrEqual(Int(after.blocks_in_use) - Int(before.blocks_in_use), 0, "workers \(workers)")
        }
    }
    #endif

    func testLimitsAndWatchdog() {
        var d = P3WorldDef()
        d.limits = .untrusted
        let w = P3World(d)
        for _ in 0..<200 { XCTAssertGreaterThanOrEqual(w.createBody(P3BodyDef()), 0) }
        XCTAssertEqual(w.createBody(P3BodyDef()), -1)
        XCTAssertEqual(w.createBody(P3BodyDef(type: .dynamic, position: V3(.nan, 0, 0))), -1)
        XCTAssertEqual(w.addShape(0, .sphere(radius: .infinity)), -1)
        XCTAssertEqual(w.addShape(0, .hull(points: [V3(0, 0, 0), V3(1, 0, 0)])), -1)
        w.setLinearVelocity(0, V3(.nan, 0, 0))
        XCTAssertTrue(w.linearVelocity(0).x.isFinite)

        let slow = P3World()
        P3Scenes.ground(slow)
        let b = slow.createBody(P3BodyDef(type: .dynamic, position: V3(0, 5, 0)))
        slow.addShape(b, .sphere(radius: 0.5))
        slow.watchdog.clock = { 100 }
        for _ in 0..<59 { slow.step(1 / 60.0) }
        XCTAssertFalse(slow.watchdog.paused)
        slow.step(1 / 60.0)
        XCTAssertTrue(slow.watchdog.paused)
        let y = slow.position(b).y
        slow.step(1 / 60.0)
        XCTAssertEqual(slow.position(b).y, y)
    }

    func testAwakeBodyCountTracksCreateSleepWakeAndDestroy() {
        let w = world()
        let b = w.createBody(P3BodyDef(type: .dynamic))
        XCTAssertEqual(w.awakeBodyCount, 1)
        XCTAssertFalse(w.isSleeping)
        _ = w.createBody(P3BodyDef(type: .static))
        XCTAssertEqual(w.awakeBodyCount, 1)
        w.sleep(b)
        XCTAssertEqual(w.awakeBodyCount, 0)
        XCTAssertTrue(w.isSleeping)
        w.sleep(b)
        XCTAssertEqual(w.awakeBodyCount, 0)
        w.wake(b)
        XCTAssertEqual(w.awakeBodyCount, 1)
        XCTAssertFalse(w.isSleeping)
        w.destroyBody(b)
        XCTAssertEqual(w.awakeBodyCount, 0)
        XCTAssertTrue(w.isSleeping)
    }

    func testZeroVelocityDoesNotWakeSleepingBody() {
        let w = world()
        let b = w.createBody(P3BodyDef(type: .dynamic))
        w.sleep(b)
        XCTAssertFalse(w.isAwake(b))
        w.setLinearVelocity(b, .zero)
        w.setAngularVelocity(b, .zero)
        XCTAssertFalse(w.isAwake(b))
        XCTAssertEqual(w.awakeBodyCount, 0)
        XCTAssertTrue(w.isSleeping)
    }
}
