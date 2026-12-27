import Foundation
import LoomWorkers
@testable import Loom2DCore

struct Scene {
    var world = P2World()
    var bodies: [Int32] = []
    var shapes: [Int32] = []
    var joints: [Int32] = []

    mutating func run(_ op: WorldCommand, _ input: inout Input, _ out: inout Output) throws {
        switch op {
        case .world:
            world = P2World(input.settings())
            bodies.removeAll(keepingCapacity: true)
            shapes.removeAll(keepingCapacity: true)
            joints.removeAll(keepingCapacity: true)
        case .configure:
            world.def = input.settings()
        case .body:
            let id = world.createBody(try input.body())
            bodies.append(id)
            out.i32(id)
        case .ground:
            let id = world.groundBody
            bodies.append(id)
            out.i32(id)
        case .shape:
            let body = input.reference(bodies)
            let def = input.shape()
            let id = world.addShape(body, try input.geometry(), def)
            shapes.append(id)
            out.i32(id)
            out.i32(world.shapeBody(id))
            out.bool(world.isSensor(id))
            out.i32(world.shapeUserData(id))
        case .joint:
            let id = world.createJoint(try input.joint(bodies))
            joints.append(id)
            out.i32(id)
        case .destroyBody:
            let id = input.reference(bodies)
            world.destroyBody(id)
            out.bool(world.isValid(id))
        case .destroyShapeOwner:
            let id = input.reference(shapes)
            let owner = world.shapeBody(id)
            if world.shapeCount(owner) == 1 { world.destroyBody(owner) }
            out.i32(world.shapeBody(id))
        case .destroyJoint:
            let id = input.reference(joints)
            world.destroyJoint(id)
            out.bool(world.isJointAlive(id))
        case .velocity:
            world.setLinearVelocity(input.reference(bodies), input.v2())
        case .angularVelocity:
            world.setAngularVelocity(input.reference(bodies), input.f32())
        case .transform:
            world.setTransform(input.reference(bodies), position: input.v2(), angle: input.f32())
        case .impulse, .force:
            let body = input.reference(bodies)
            let vector = input.v2()
            let atPoint = input.bool()
            let point = input.v2()
            if op == .impulse {
                world.applyLinearImpulse(body, vector, at: atPoint ? point : nil)
            } else {
                world.applyForce(body, vector, at: atPoint ? point : nil)
            }
        case .angularImpulse:
            world.applyAngularImpulse(input.reference(bodies), input.f32())
        case .torque:
            world.applyTorque(input.reference(bodies), input.f32())
        case .wake:
            world.wake(input.reference(bodies))
        case .sleep:
            world.sleep(input.reference(bodies))
        case .gravity:
            world.gravity = input.v2()
        case .target:
            world.setJointTarget(input.reference(joints), input.v2())
        case .anchor:
            world.setJointAnchorA(input.reference(joints), input.v2())
        case .motor:
            world.setMotorSpeed(input.reference(joints), input.f32())
        case .turns:
            world.restartTurns(of: input.reference(bodies), at: input.f32())
        case .step:
            world.step(input.f32(), substeps: Int(input.i32()))
            out.snapshot(world)
        case .snapshot:
            out.snapshot(world)
        case .ray:
            let hit = world.rayCastClosest(from: input.v2(), to: input.v2(), mask: input.u32())
            out.bool(hit != nil)
            if let hit {
                out.i32(hit.shape)
                out.i32(hit.body)
                out.v2(hit.point)
                out.v2(hit.normal)
                out.f32(hit.fraction)
            }
        case .point:
            out.i32(world.queryPoint(input.v2(), mask: input.u32()) ?? -1)
        case .region:
            let ids = world.region(input.v2(), input.v2(), limit: Int(input.i32()))
            out.count(ids.count)
            for id in ids { out.i32(id) }
        case .cast:
            let geometry = try input.geometry()
            let from = P2Transform(p: input.v2(), q: rotation(input.f32()))
            let hit = world.shapeCast(geometry, from: from, translation: input.v2(), mask: input.u32())
            out.bool(hit != nil)
            if let hit {
                out.i32(hit.body)
                out.f32(hit.fraction)
            }
        case .interpolate:
            let xf = world.interpolatedTransform(input.reference(bodies), alpha: input.f32())
            out.v2(xf.p)
            out.v2(xf.q)
        case .boxCast:
            let hit = world.castBox(halfSize: input.v2(), radius: input.f32(), from: input.v2(), translation: input.v2(),
                                    ignore: input.reference(bodies), category: input.u32(), mask: input.u32(),
                                    oneWay: input.bool(), ignoringSeparatingInitialHits: input.bool())
            out.bool(hit != nil)
            if let hit {
                out.f32(hit.fraction)
                out.v2(hit.normal)
                out.i32(hit.body)
                out.v2(hit.velocity)
                out.bool(hit.oneWay)
            }
        }
    }
}

func replay(_ data: Data) throws -> Data {
    guard data.count.isMultiple(of: 4) else { throw ScriptError.truncated }
    var script = data.withUnsafeBytes { Input(words: Array($0.bindMemory(to: UInt32.self))[...]) }
    var scene = Scene()
    var output = Output()
    while !script.words.isEmpty {
        let offset = script.words.startIndex
        guard let op = WorldCommand(rawValue: script.u32()) else { throw ScriptError.badRecord(offset) }
        let size = Int(script.u32())
        guard !script.truncated, size <= script.words.count else { throw ScriptError.truncated }
        var input = Input(words: script.words.prefix(size))
        script.words.removeFirst(size)
        let start = output.words.count
        output.u32(0)
        try scene.run(op, &input, &output)
        guard !input.truncated, input.words.isEmpty else { throw ScriptError.badRecord(offset) }
        output.words[start] = UInt32(output.words.count - start - 1).littleEndian
    }
    return output.words.withUnsafeBufferPointer { Data(buffer: $0) }
}

guard CommandLine.arguments.count == 3 else { throw ScriptError.badDefinition }
let script = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
let result = try replay(script)
try result.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
