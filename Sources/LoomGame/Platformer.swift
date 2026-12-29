public struct LoomCastHit: Equatable {
    public var fraction: Float
    public var normal: SIMD2<Float>
    public var body: Int32
    public var velocity: SIMD2<Float>
    public var oneWay: Bool

    public init(fraction: Float, normal: SIMD2<Float>, body: Int32 = -1, velocity: SIMD2<Float> = .zero, oneWay: Bool = false) {
        self.fraction = fraction
        self.normal = normal
        self.body = body
        self.velocity = velocity
        self.oneWay = oneWay
    }
}

public protocol LoomPlatformerWorld {
    func cast(halfSize: SIMD2<Float>, from: SIMD2<Float>, by: SIMD2<Float>, oneWay: Bool) -> LoomCastHit?
}

public struct LoomPlatformerInput: Equatable {
    public var move: Float
    public var jump: Bool
    public var down: Bool

    public init(move: Float = 0, jump: Bool = false, down: Bool = false) {
        self.move = move
        self.jump = jump
        self.down = down
    }
}

public enum LoomPlatformerMode: UInt8, Equatable {
    case idle, run, jump, fall

    public var name: String {
        switch self {
        case .idle: return "idle"
        case .run: return "run"
        case .jump: return "jump"
        case .fall: return "fall"
        }
    }
}
