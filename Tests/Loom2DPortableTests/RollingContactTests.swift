import XCTest
@testable import Loom2D

final class RollingContactTests: XCTestCase {
    private func roll(radius: Float, speed: Float, hz: Float = 60, steps: Int = 300, reverseBodies: Bool = false) -> (minimumHeight: Float, distance: Float, speed: Float) {
        var worldDefinition = P2WorldDef()
        worldDefinition.workers = 1
        let world = P2World(worldDefinition)
        var definition = P2BodyDef(type: .dynamic, position: V2(0, radius))
        definition.linearVelocity = V2(speed, 0)
        definition.angularVelocity = -speed / radius
        let first = world.createBody(reverseBodies ? definition : P2BodyDef(type: .static, position: V2(0, -0.5)))
        let second = world.createBody(reverseBodies ? P2BodyDef(type: .static, position: V2(0, -0.5)) : definition)
        let ball = reverseBodies ? first : second
        let ground = reverseBodies ? second : first
        if reverseBodies {
            world.addShape(ball, .circle(radius))
            world.addShape(ground, .box(1000, 1))
        } else {
            world.addShape(ground, .box(1000, 1))
            world.addShape(ball, .circle(radius))
        }
        var minimumHeight = radius
        for _ in 0..<steps {
            world.step(1 / hz)
            minimumHeight = min(minimumHeight, world.position(ball).y)
        }
        return (minimumHeight, world.position(ball).x, world.linearVelocity(ball).x)
    }

    func testFastRollingCircleStaysOnTheFloor() {
        let result = roll(radius: 0.1, speed: 20, steps: 60)
        XCTAssertGreaterThanOrEqual(result.minimumHeight, 0.099)
    }

    func testRollingCirclesInBothDirectionsAndContactOrdersKeepHeight() {
        for (radius, speed): (Float, Float) in [(0.06, 10), (0.1, 10), (0.1, 20), (0.16, 20), (0.4, 20)] {
            for direction: Float in [-1, 1] {
                for reverseBodies in [false, true] {
                    let result = roll(radius: radius, speed: speed * direction, reverseBodies: reverseBodies)
                    XCTAssertGreaterThanOrEqual(result.minimumHeight, radius - 0.001)
                    XCTAssertLessThanOrEqual(abs(result.speed), speed + 0.001)
                    if speed / radius < 180 {
                        XCTAssertEqual(result.distance, speed * direction * 5, accuracy: 0.05)
                        XCTAssertEqual(result.speed, speed * direction, accuracy: 0.01)
                    }
                }
            }
        }
    }

    func testRestingCircleAndHigherRateRollingCircleKeepHeight() {
        for speed: Float in [0, 1, 10, 20] {
            let result = roll(radius: 0.1, speed: speed, hz: 120, steps: 600)
            XCTAssertGreaterThanOrEqual(result.minimumHeight, 0.099)
        }
    }

    func testOffCentreCompoundCirclesStillSupportTheBody() {
        var definition = P2WorldDef()
        definition.workers = 1
        let world = P2World(definition)
        let floor = world.createBody(P2BodyDef(type: .static, position: V2(0, -0.5)))
        world.addShape(floor, .box(10, 1))
        let body = world.createBody(P2BodyDef(position: V2(0, 1), angle: 0.2))
        for x: Float in [-0.3, 0.3] {
            world.addShape(body, .circle(center: V2(x, 0), radius: 0.1))
        }
        for _ in 0..<300 { world.step(1 / 60) }
        XCTAssertEqual(world.position(body).y, 0.1, accuracy: 0.01)
        XCTAssertEqual(world.angle(body), 0, accuracy: 0.01)
        XCTAssertLessThan(length(world.linearVelocity(body)), 0.01)
        XCTAssertFalse(world.isAwake(body))
    }

}
