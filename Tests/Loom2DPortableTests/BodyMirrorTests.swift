import XCTest
@testable import Loom2D

final class BodyMirrorTests: XCTestCase {
    private struct Dice {
        var state: UInt64

        mutating func pick(_ count: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(count))
        }

        mutating func point(_ reach: Float) -> V2 {
            V2(Float(pick(2001)) - 1000, Float(pick(2001)) - 1000) * reach / 1000
        }
    }

    private struct Pair {
        let kept = P2World(), fresh = P2World()

        @discardableResult func run<T>(_ command: (P2World) -> T) -> T {
            _ = command(fresh)
            return command(kept)
        }

        func read(_ values: (P2World) -> [Float]) -> (kept: [UInt32], fresh: [UInt32]) {
            fresh.destroyJoint(-1)
            return (values(kept).map(\.bitPattern), values(fresh).map(\.bitPattern))
        }
    }

    private func firstDifference(seed: UInt64) -> String? {
        var dice = Dice(state: seed)
        let pair = Pair()
        var joints: [Int32] = []
        func add(_ type: P2BodyType, _ position: V2, _ geometry: P2Geometry) -> Int32 {
            pair.run { world in
                let body = world.createBody(P2BodyDef(type: type, position: position))
                world.addShape(body, geometry)
                return body
            }
        }
        var bodies = [add(.static, V2(0, -1), .box(halfWidth: 20, halfHeight: 1, center: .zero, angle: 0, radius: 0))]
        for i in 0..<70 {
            let type: P2BodyType = i % 9 == 0 ? .kinematic : .dynamic
            bodies.append(add(type, V2(Float(i % 14) - 7, 0.5 + Float(i / 14)), i % 2 == 0 ? .circle(center: V2(0.1, 0), radius: 0.4)
                : .box(halfWidth: 0.4, halfHeight: 0.4, center: .zero, angle: 0, radius: 0)))
        }
        for step in 0..<40 {
            for _ in 0..<40 {
                let body = bodies[dice.pick(bodies.count)], command = dice.pick(16), v = dice.point(4), turn = dice.point(5).x
                switch command {
                case 0: pair.run { $0.setLinearVelocity(body, v) }
                case 1: pair.run { $0.setAngularVelocity(body, turn) }
                case 2: pair.run { $0.applyLinearImpulse(body, v, at: turn > 0 ? nil : v) }
                case 3: pair.run { $0.applyAngularImpulse(body, turn) }
                case 4: pair.run { $0.applyForce(body, v * 5, at: turn > 0 ? nil : v) }
                case 5: pair.run { $0.applyTorque(body, turn) }
                case 6: pair.run { $0.wake(body) }
                case 7: pair.run { $0.sleep(body) }
                case 8 where dice.pick(6) == 0: pair.run { $0.setTransform(body, position: v + V2(0, 5), angle: turn) }
                case 9 where joints.count < 30:
                    var joint = P2JointDef(type: [.revolute, .distance, .weld, .mouse][dice.pick(4)], bodyA: bodies[dice.pick(bodies.count)], bodyB: body)
                    joint.target = v
                    joint.maxForce = 100
                    let made = pair.run { $0.createJoint(joint) }
                    if made >= 0 { joints.append(made) }
                case 10 where !joints.isEmpty:
                    let joint = joints[dice.pick(joints.count)]
                    pair.run { $0.setJointTarget(joint, v) }
                case 11 where joints.count > 10:
                    let joint = joints.remove(at: dice.pick(joints.count))
                    pair.run { $0.destroyJoint(joint) }
                case 12 where dice.pick(8) == 0 && bodies.count > 40:
                    let gone = bodies.remove(at: dice.pick(bodies.count))
                    pair.run { $0.destroyBody(gone) }
                case 13 where dice.pick(4) == 0: bodies.append(add(.dynamic, v + V2(0, 6), .circle(center: .zero, radius: 0.3)))
                case 14: pair.run { _ = $0.rayCastClosest(from: v, to: V2(v.x, -8)) }
                default: break
                }
                let other = dice.pick(20) == 0 ? Int32(dice.pick(200)) - 1 : dice.pick(2) == 0 ? body : bodies[dice.pick(bodies.count)]
                let kind = dice.pick(8), joint = joints.last ?? -1
                let answer = pair.read { world in
                    switch kind {
                    case 0:
                        let pose = world.transform(other), center = world.center(other)
                        return [pose.p.x, pose.p.y, pose.q.x, pose.q.y, center.x, center.y]
                    case 1: return [world.linearVelocity(other).x, world.linearVelocity(other).y, world.angularVelocity(other)]
                    case 2: return [world.isAwake(other) ? 1 : 0, world.isValid(other) ? 1 : 0, Float(world.bodyType(other).rawValue)]
                    case 3:
                        let pose = world.interpolatedTransform(other, alpha: 0.3)
                        return [pose.p.x, pose.p.y, pose.q.x, pose.q.y]
                    case 4: return [Float(world.awakeBodyCount), world.isSleeping ? 1 : 0, Float(world.stepCount)]
                    case 5: return [Float(world.jointCount), Float(world.bodyCount), Float(world.contactCount)]
                    case 6: return [world.mass(other), world.inertia(other), world.jointImpulse(joint)]
                    default: return (world.contactBeginEvents + world.contactEndEvents).flatMap { [Float($0.bodyA), Float($0.bodyB), $0.point.x, $0.speed] }
                    }
                }
                if answer.kept != answer.fresh { return "seed \(seed), step \(step), command \(command), read \(kind), body \(other)" }
            }
            pair.run { $0.step(1 / 60) }
        }
        return nil
    }

    func testWhatTheWorldKeepsIsWhatRustAnswers() {
        for seed in 1...12 as ClosedRange<UInt64> { XCTAssertNil(firstDifference(seed: seed)) }
    }

    func testWaitingCommandsArriveInOrder() {
        let world = P2World(P2WorldDef(gravity: .zero))
        let body = world.createBody(P2BodyDef())
        world.addShape(body, .circle(center: .zero, radius: 0.5))
        for i in 0..<5000 { world.setLinearVelocity(body, V2(Float(i), 0)) }
        world.applyLinearImpulse(body, V2(0, 2) * world.mass(body))
        XCTAssertEqual(world.linearVelocity(body).x, 4999)
        XCTAssertEqual(world.linearVelocity(body).y, 2, accuracy: 1e-5)
        world.setLinearVelocity(body, V2(3, 0))
        world.step(0.5)
        XCTAssertEqual(world.position(body).x, 1.5, accuracy: 1e-4)
    }
}
