import XCTest
import LoomSIMD
@testable import Loom3DPhysics

final class SweepTests: XCTestCase {
    private struct Numbers: RandomNumberGenerator {
        var state: UInt64
        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 31)
        }
        mutating func point(_ size: Float) -> V3 {
            V3(.random(in: -size...size, using: &self), .random(in: -size...size, using: &self), .random(in: -size...size, using: &self))
        }
    }

    private func world(_ workers: Int = 1) -> P3World {
        var definition = P3WorldDef()
        definition.gravity = .zero
        definition.workers = workers
        let world = P3World(definition)
        world.watchdog.enabled = false
        return world
    }

    private let gaps: [Float] = [0.099, 0.101, 0.103, 0.105, 0.11]
    private let stop: Float = -0.148

    private func wallAndBody(gap: Float, speed: Float, bullet: Bool = false) -> (P3World, Int32) {
        let world = world()
        world.addShape(world.createBody(P3BodyDef(type: .static)), .box(halfExtents: V3(0.05, 3, 3)))
        var definition = P3BodyDef(type: .dynamic, position: V3(-0.15 - gap, 0, 0))
        definition.bullet = bullet
        definition.linearVelocity = V3(speed, 0, 0)
        let body = world.createBody(definition)
        world.addShape(body, .sphere(radius: 0.1))
        return (world, body)
    }

    func testFastBodiesStopAtAThinWall() {
        for (speed, bullet) in [(Float(30), true), (30, false), (7, false)] {
            for gap in gaps {
                let (world, body) = wallAndBody(gap: gap, speed: speed, bullet: bullet)
                for _ in 0..<4 {
                    world.step(1 / 60)
                    XCTAssertLessThan(world.position(body).x, stop, "gap \(gap), speed \(speed), bullet \(bullet)")
                }
            }
        }
    }

    func testKickedBodyStopsAtAThinWallAfterRollingUpToIt() {
        for gap in gaps {
            let (world, body) = wallAndBody(gap: gap, speed: 0.3)
            for _ in 0..<30 where world.position(body).x < -0.156 { world.step(1 / 60) }
            world.setLinearVelocity(body, V3(30, 0, 0))
            for _ in 0..<2 { world.step(1 / 60) }
            XCTAssertLessThan(world.position(body).x, stop, "gap \(gap)")
        }
    }

    func testSlowBodyDoesNotSinkIntoAWall() {
        for gap in gaps {
            let (world, body) = wallAndBody(gap: gap, speed: 1)
            for _ in 0..<12 {
                world.step(1 / 60)
                XCTAssertLessThan(world.position(body).x, stop, "gap \(gap)")
            }
        }
    }

    private func passing(_ shapes: (P3Geometry, V3)..., speed: Float = 30) -> Int {
        var numbers = Numbers(state: 5)
        return (0..<200).filter { _ in
            let world = world()
            world.addShape(world.createBody(P3BodyDef(type: .static)), .box(halfExtents: V3(0.05, 10, 10)))
            let axis = simd_normalize(numbers.point(1)), turn = Quat(angle: numbers.point(.pi).x, axis: axis)
            var definition = P3BodyDef(type: .dynamic, position: V3(-0.6 + numbers.point(0.3).x, 0, 0), rotation: turn)
            definition.linearVelocity = V3(speed, 0, 0)
            let body = world.createBody(definition)
            for (shape, place) in shapes {
                var part = P3ShapeDef()
                part.position = place
                world.addShape(body, shape, part)
            }
            for _ in 0..<12 { world.step(1 / 60) }
            return world.center(body).x > 0
        }.count
    }

    func testTurnedBodiesDoNotSwingThroughAThinWall() {
        XCTAssertEqual(passing((.box(halfExtents: V3(0.1, 0.1, 0.1)), .zero)), 0)
        XCTAssertEqual(passing((.capsule(halfHeight: 0.2, radius: 0.05), .zero)), 0)
        XCTAssertEqual(passing((.hull(points: [V3(-0.15, -0.1, -0.1), V3(0.2, -0.05, 0), V3(0, 0.2, 0.05), V3(0, 0, 0.2)]), .zero)), 0)
    }

    func testTwoJoinedBallsDoNotSwingThroughAThinWall() {
        XCTAssertEqual(passing((.sphere(radius: 0.05), V3(0.1, 0, 0)), (.sphere(radius: 0.05), V3(-0.1, 0, 0)), speed: 60), 0)
    }

    func testRollingCapsuleIsNotHeldBackByTheFloor() {
        let world = P3World()
        world.addShape(world.createBody(P3BodyDef(type: .static, position: V3(0, -0.5, 0))), .box(halfExtents: V3(50, 0.5, 50)))
        var definition = P3BodyDef(type: .dynamic, position: V3(0, 0.02, 0), rotation: Quat(angle: .pi / 2, axis: V3(1, 0, 0)))
        definition.linearVelocity = V3(30, 0, 0)
        definition.angularVelocity = V3(0, 0, -30 / 0.02)
        let capsule = world.createBody(definition)
        world.addShape(capsule, .capsule(halfHeight: 0.5, radius: 0.02))
        for _ in 0..<60 { world.step(1 / 60) }
        XCTAssertGreaterThan(world.position(capsule).x, 24)
    }
}
