import XCTest
import LoomSIMD
@testable import Loom3DPhysics

final class JointLanesTests: XCTestCase {
    private static let kinds = 48

    private func world(_ workers: Int = 1) -> P3World {
        let world = P3World(P3WorldDef())
        world.def.workers = workers
        world.def.enableSleep = false
        return world
    }

    private func joint(_ kind: Int, _ a: Int32, _ b: Int32) -> P3JointDef {
        var joint = P3JointDef(type: P3JointType(rawValue: UInt8(kind % 6))!, bodyA: a, bodyB: b)
        joint.worldAxis = V3(0.2, 1, 0.3)
        joint.enableLimit = kind / 6 & 1 != 0
        joint.lower = -0.3
        joint.upper = 0.4
        joint.enableMotor = kind / 6 & 2 != 0
        joint.motorSpeed = 3
        joint.maxMotorForce = 20
        joint.enableSpring = kind / 6 & 4 != 0
        joint.hertz = 4
        joint.dampingRatio = 0.5
        return joint
    }

    private func body(_ world: P3World, _ type: P3BodyType, _ position: V3, density: Float = 1) -> Int32 {
        let body = world.createBody(P3BodyDef(type: type, position: position))
        var shape = P3ShapeDef(density: density)
        shape.mask = 0
        world.addShape(body, .box(halfExtents: V3(0.3, 0.1, 0.2)), shape)
        return body
    }

    private func hang(_ world: P3World, _ kind: Int, _ variant: Int) -> [Int32] {
        let places = [V3(0, 3, 0), V3(0.7, 2.8, 0.1), V3(1.4, 2.6, 0.2)].map { $0 + V3(0, 0, Float(variant)) }
        let bodies = places.indices.map { body(world, $0 == 0 ? .static : .dynamic, places[$0], density: Float(1 + variant)) }
        for k in 1..<bodies.count {
            var joint = joint(kind, bodies[k - 1], bodies[k])
            joint.lower -= 0.1 * Float(variant)
            joint.motorSpeed += Float(variant)
            joint.hertz += Float(variant)
            joint.worldAnchor = (places[k - 1] + places[k]) * 0.5
            XCTAssertGreaterThanOrEqual(world.createJoint(joint), 0)
        }
        return Array(bodies.dropFirst())
    }

    private func motion(_ world: P3World, _ bodies: [Int32]) -> [UInt32] {
        bodies.flatMap { body -> [UInt32] in
            let p = world.position(body), q = world.rotation(body).vector, v = world.linearVelocity(body), w = world.angularVelocity(body)
            return [p.x, p.y, p.z, q.x, q.y, q.z, q.w, v.x, v.y, v.z, w.x, w.y, w.z].map(\.bitPattern)
        }
    }

    func testJointsSolvedTogetherMoveLikeJointsSolvedAlone() {
        let links = (0..<Self.kinds * 3).map { ($0 % Self.kinds, $0 / Self.kinds) }
        let alone = links.map { kind, variant -> [UInt32] in
            let world = world(), bodies = hang(world, kind, variant)
            for _ in 0..<20 { world.step(1 / 60, substeps: 2) }
            return motion(world, bodies)
        }
        XCTAssertGreaterThan(Set(alone).count, 60)
        for workers in [1, 4] {
            let world = world(workers), bodies = links.map { hang(world, $0, $1) }
            for _ in 0..<20 { world.step(1 / 60, substeps: 2) }
            for k in links.indices { XCTAssertEqual(motion(world, bodies[k]), alone[k], "\(links[k]), \(workers) workers") }
        }
    }
}
