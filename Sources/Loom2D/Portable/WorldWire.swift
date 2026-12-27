import CLoomBridge
import LoomBridge

enum P2Command: UInt32 {
    case configure, createBody, addShape, createJoint, ground, destroyBody, destroyJoint, step
    case setLinearVelocity, setAngularVelocity, setTransform
    case applyImpulse, applyAngularImpulse, applyForce, applyTorque
    case wake, sleep, restartTurns, setTarget, setAnchor, setMotorSpeed
    case bodies, events, ray, point, region, shapeCast, boxCast, contactImpulse, contactImpulses
    case shape, body, joint, outline, profile, counts
    case setProfiling, updatePairs, sleepIslands, island, setIsland
}

enum P2Listing: UInt32 {
    case refusal, memory, contacts, joints, sleepTimes, awake, fast, solvedContacts
}

enum P2Count: Int, CaseIterable {
    case slots, bodies, awake, sleeping, steps, contacts, joints, begun, ended, sensorBegun, sensorEnded
}

extension Array where Element == UInt32 {
    @inline(__always) mutating func add(_ command: P2Command) { append(command.rawValue) }
    @inline(__always) mutating func add(_ id: Int32) { append(UInt32(bitPattern: id)) }
    @inline(__always) mutating func add(_ number: Float) { append(number.bitPattern) }
    @inline(__always) mutating func add(_ v: V2) { add(v.x); add(v.y) }

    mutating func add(_ point: V2?) {
        append(point == nil ? 0 : 1)
        if let point { add(point) }
    }

    mutating func add(flags: Bool...) {
        append(flags.reversed().reduce(0) { $0 << 1 | ($1 ? 1 : 0) })
    }

    @inline(__always) func id(_ at: Int) -> Int32 { Int32(bitPattern: self[at]) }
    @inline(__always) func number(_ at: Int) -> Float { Float(bitPattern: self[at]) }
    @inline(__always) func vector(_ at: Int) -> V2 { V2(number(at), number(at + 1)) }
}

extension P2WorldDef {
    init(_ words: [UInt32], at start: Int) {
        gravity = words.vector(start + 1)
        contactHertz = words.number(start + 3)
        contactDampingRatio = words.number(start + 4)
        jointHertz = words.number(start + 5)
        jointDampingRatio = words.number(start + 6)
        contactPushMaxVelocity = words.number(start + 7)
        restitutionThreshold = words.number(start + 8)
        maxLinearSpeed = words.number(start + 9)
        sleepThreshold = words.number(start + 10)
        timeToSleep = words.number(start + 11)
        maxBodies = Int(words[start + 12])
        workers = Int(words[start + 13])
        enableSleep = words[start] & 1 != 0
        enableContinuous = words[start] & 2 != 0
    }

    func write(to words: inout [UInt32]) {
        words.add(flags: enableSleep, enableContinuous)
        words.add(gravity)
        for number in [contactHertz, contactDampingRatio, jointHertz, jointDampingRatio, contactPushMaxVelocity,
                       restitutionThreshold, maxLinearSpeed, sleepThreshold, timeToSleep] {
            words.add(number)
        }
        words.add(Int32(clamping: maxBodies))
        words.add(Int32(clamping: workers))
    }
}

extension P2BodyDef {
    func write(to words: inout [UInt32]) {
        words.add(flags: bullet, fixedRotation, awake, sleepEnabled)
        words.append(UInt32(type.rawValue))
        words.add(position)
        words.add(angle)
        words.add(linearVelocity)
        words.add(angularVelocity)
        words.add(linearDamping)
        words.add(angularDamping)
        words.add(gravityScale)
        words.add(userData)
    }
}

extension P2ShapeDef {
    func write(to words: inout [UInt32]) {
        words.add(flags: sensor, oneWay, events)
        words.add(density)
        words.add(friction)
        words.add(restitution)
        words.add(rollingResistance)
        words.append(categoryBits)
        words.append(maskBits)
        words.add(userData)
    }
}

extension P2Geometry {
    func write(to words: inout [UInt32]) {
        switch self {
        case let .circle(center, radius):
            words.append(0)
            words.add(radius)
            words.add(center)
        case let .capsule(a, b, radius):
            words.append(1)
            words.add(radius)
            words.add(a)
            words.add(b)
        case let .box(halfWidth, halfHeight, center, angle, radius):
            words.append(2)
            words.add(radius)
            words.add(halfWidth)
            words.add(halfHeight)
            words.add(center)
            words.add(angle)
        case let .polygon(points, radius):
            let points = points.prefix(257)
            words.append(3)
            words.add(radius)
            words.append(UInt32(points.count))
            for point in points { words.add(point) }
        case let .segment(a, b):
            words.append(4)
            words.add(Float(0))
            words.add(a)
            words.add(b)
        }
    }
}

extension P2JointDef {
    func write(to words: inout [UInt32]) {
        words.add(flags: collideConnected, enableSpring, enableLimit, enableMotor)
        words.append(UInt32(type.rawValue))
        words.add(bodyA)
        words.add(bodyB)
        words.add(localAnchorA)
        words.add(localAnchorB)
        for number in [referenceAngle, length, minLength, maxLength, hertz, dampingRatio, lower, upper, motorSpeed,
                       maxMotorTorque, maxForce, maxTorque] {
            words.add(number)
        }
        words.add(target)
        words.add(linearOffset)
        words.add(angularOffset)
        words.add(linearHertz)
        words.add(angularHertz)
        words.add(localAxisA)
    }
}

extension P2ContactEvent {
    static let words = 7

    init(_ words: [UInt32], at start: Int) {
        shapeA = words.id(start)
        shapeB = words.id(start + 1)
        bodyA = words.id(start + 2)
        bodyB = words.id(start + 3)
        point = words.vector(start + 4)
        speed = words.number(start + 6)
    }
}
