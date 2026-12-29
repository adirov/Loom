import XCTest
@testable import Loom2D

final class RayAndSweepTests: XCTestCase {
    private struct Numbers: RandomNumberGenerator {
        var state: UInt64
        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 31)
        }
        mutating func point(_ size: Float) -> V2 {
            V2(.random(in: -size...size, using: &self), .random(in: -size...size, using: &self))
        }
    }

    private func world(_ workers: Int = 1) -> P2World {
        var definition = P2WorldDef()
        definition.gravity = .zero
        definition.workers = workers
        let world = P2World(definition)
        return world
    }

    func testRayFindsTheNearestOfManyShapes() {
        var numbers = Numbers(state: 7)
        let all = world()
        var alone: [P2World] = []
        for i in 0..<120 {
            let place = P2BodyDef(type: i % 3 == 0 ? .dynamic : .static, position: numbers.point(8))
            let shape: P2Geometry = i % 2 == 0 ? .circle(0.2) : i % 4 == 1 ? .box(0.5, 0.3) : .capsule(V2(-0.2, 0), V2(0.2, 0), radius: 0.15)
            alone.append(world())
            for target in [all, alone[i]] { target.addShape(target.createBody(place), shape) }
        }
        var hits = 0
        for _ in 0..<800 {
            let start = numbers.point(10), end = numbers.point(10)
            let expected = alone.compactMap { $0.rayCastClosest(from: start, to: end) }.min { $0.fraction < $1.fraction }
            let found = all.rayCastClosest(from: start, to: end)
            XCTAssertEqual(found?.fraction, expected?.fraction)
            XCTAssertEqual(found?.point, expected?.point)
            XCTAssertEqual(found?.normal, expected?.normal)
            if found != nil { hits += 1 }
        }
        XCTAssertGreaterThan(hits, 100)
    }

    func testFastBodyWithASensorStopsAtAThinPlate() {
        let world = world()
        world.addShape(world.createBody(P2BodyDef(type: .static)), .box(0.1, 6))
        let body = world.createBody(P2BodyDef(type: .dynamic, position: V2(-2, 0)))
        world.addShape(body, .circle(0.1))
        var sensor = P2ShapeDef(density: 0)
        sensor.sensor = true
        world.addShape(body, .circle(1), sensor)
        world.setLinearVelocity(body, V2(300, 0))
        world.step(1 / 60)
        XCTAssertEqual(world.position(body).x, -0.15, accuracy: 0.02)
    }

    private let gaps: [Float] = [0.099, 0.101, 0.103, 0.105, 0.11]
    private let stop: Float = -0.148

    private func wallAndBody(gap: Float, speed: Float, bullet: Bool = false) -> (P2World, Int32) {
        let world = world()
        world.addShape(world.createBody(P2BodyDef(type: .static)), .box(0.1, 6))
        var definition = P2BodyDef(type: .dynamic, position: V2(-0.15 - gap, 0))
        definition.bullet = bullet
        definition.linearVelocity = V2(speed, 0)
        let body = world.createBody(definition)
        world.addShape(body, .circle(0.1))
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
            world.setLinearVelocity(body, V2(30, 0))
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

    private func passing(_ shape: P2Geometry, velocity: V2, spin: Float = 0) -> Int {
        var numbers = Numbers(state: 5)
        return (0..<200).filter { _ in
            let world = world()
            world.addShape(world.createBody(P2BodyDef(type: .static)), .box(0.1, 60))
            var definition = P2BodyDef(type: .dynamic, position: V2(-0.6 + numbers.point(0.3).x, 0), angle: numbers.point(.pi).x)
            definition.linearVelocity = velocity
            definition.angularVelocity = spin
            let body = world.createBody(definition)
            world.addShape(body, shape)
            for _ in 0..<30 { world.step(1 / 60) }
            return world.center(body).x > 0
        }.count
    }

    func testTurnedBodiesDoNotSwingThroughAThinWall() {
        XCTAssertEqual(passing(.box(0.2, 0.2), velocity: V2(60, 0)), 0)
        XCTAssertEqual(passing(.capsule(V2(-0.2, 0), V2(0.2, 0), radius: 0.05), velocity: V2(60, 0)), 0)
        XCTAssertEqual(passing(.polygon([V2(-0.15, -0.1), V2(0.2, -0.05), V2(0, 0.2)], radius: 0), velocity: V2(60, 0)), 0)
    }

    func testSpinningCapsuleDoesNotTurnThroughAThinWall() {
        let capsule = P2Geometry.capsule(V2(-0.2, 0), V2(0.2, 0), radius: 0.05)
        XCTAssertEqual(passing(capsule, velocity: V2(60, 24), spin: 20), 0)
        XCTAssertEqual(passing(capsule, velocity: V2(90, 0), spin: 20), 0)
    }

    private func bullets(_ workers: Int) throws -> [V2] {
        var numbers = Numbers(state: 3)
        let world = world(workers)
        for axis in 0..<2 {
            for side in [Float(-10.5), 10.5] {
                var center = V2.zero, half = V2(repeating: 11)
                center[axis] = side
                half[axis] = 0.5
                world.addShape(world.createBody(P2BodyDef(type: .static, position: center)), .box(2 * half.x, 2 * half.y))
            }
        }
        for _ in 0..<20 { world.addShape(world.createBody(P2BodyDef(type: .static, position: numbers.point(8))), .box(0.8, 0.8)) }
        let bodies = (0..<160).map { _ -> Int32 in
            var definition = P2BodyDef(type: .dynamic, position: numbers.point(9))
            definition.bullet = true
            definition.linearVelocity = numbers.point(40)
            let body = world.createBody(definition)
            world.addShape(body, .circle(0.1), P2ShapeDef(friction: 0, restitution: 1))
            return body
        }
        var fastest = 0
        for _ in 0..<240 {
            world.step(1 / 60)
            fastest = max(fastest, try XCTUnwrap(world.listed(.fast)).numbers().count)
        }
        XCTAssertGreaterThan(fastest, 64)
        return bodies.map(world.position)
    }

    func testBulletsStopAtWallsTheSameWithAnyNumberOfWorkers() throws {
        let positions = try bullets(1)
        XCTAssertEqual(positions.filter { max(abs($0.x), abs($0.y)) < 10 }.count, 160)
        XCTAssertEqual(positions, try bullets(4))
    }
}
