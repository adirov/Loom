import LoomCore

struct LoomMoveTemplate<Origin, Animation, Basic: AnyObject> {
    private let key: String
    private let make: (String, Origin, LoomCurve) -> Animation
    private let reuse: (Basic, Origin) -> Animation
    private var curve: LoomCurve?
    private var shared: Basic?

    init(
        _ key: String,
        make: @escaping (String, Origin, LoomCurve) -> Animation,
        reuse: @escaping (Basic, Origin) -> Animation
    ) {
        self.key = key
        self.make = make
        self.reuse = reuse
    }

    mutating func animation(from: Origin, curve: LoomCurve) -> Animation {
        if let shared, self.curve == curve { return reuse(shared, from) }
        let made = make(key, from, curve)
        self.curve = curve
        shared = made as? Basic
        return made
    }
}
