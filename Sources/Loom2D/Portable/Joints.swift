public enum P2JointType: UInt8 {
    case distance, revolute, weld, mouse, motor, prismatic, wheel
}

public struct P2JointDef {
    public var type: P2JointType
    public var bodyA: Int32
    public var bodyB: Int32
    public var localAnchorA: V2 = .zero
    public var localAnchorB: V2 = .zero
    public var referenceAngle: Float = 0
    public var collideConnected = false
    public var length: Float = 1
    public var minLength: Float = 0
    public var maxLength: Float = .greatestFiniteMagnitude
    public var enableSpring = false
    public var hertz: Float = 0
    public var dampingRatio: Float = 0
    public var enableLimit = false
    public var lower: Float = 0
    public var upper: Float = 0
    public var enableMotor = false
    public var motorSpeed: Float = 0
    public var maxMotorTorque: Float = 0
    public var maxForce: Float = 0
    public var maxTorque: Float = 0
    public var target: V2 = .zero
    public var linearOffset: V2 = .zero
    public var angularOffset: Float = 0
    public var linearHertz: Float = 0
    public var angularHertz: Float = 0
    public var localAxisA: V2 = V2(1, 0)
    public init(type: P2JointType, bodyA: Int32, bodyB: Int32) {
        self.type = type
        self.bodyA = bodyA
        self.bodyB = bodyB
    }
}
