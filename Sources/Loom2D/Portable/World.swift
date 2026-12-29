import CLoomBridge
import LoomBridge

public enum P2BodyType: UInt8 {
    case `static` = 0
    case kinematic = 1
    case dynamic = 2
}

public struct P2BodyDef {
    public var type: P2BodyType = .dynamic
    public var position: V2 = .zero
    public var angle: Float = 0
    public var linearVelocity: V2 = .zero
    public var angularVelocity: Float = 0
    public var linearDamping: Float = 0
    public var angularDamping: Float = 0
    public var gravityScale: Float = 1
    public var bullet = false
    public var fixedRotation = false
    public var awake = true
    public var sleepEnabled = true
    public var userData: Int32 = 0
    public init(type: P2BodyType = .dynamic, position: V2 = .zero, angle: Float = 0) {
        self.type = type
        self.position = position
        self.angle = angle
    }
}

public struct P2ShapeDef {
    public var density: Float = 1
    public var friction: Float = 0.6
    public var restitution: Float = 0
    public var rollingResistance: Float = 0
    public var oneWay = false
    public var sensor = false
    public var categoryBits: UInt32 = 1
    public var maskBits: UInt32 = 0xFFFF_FFFF
    public var events = true
    public var userData: Int32 = 0
    public init(density: Float = 1, friction: Float = 0.6, restitution: Float = 0) {
        self.density = density
        self.friction = friction
        self.restitution = restitution
    }
}

public struct P2ContactEvent: Equatable {
    public var shapeA: Int32
    public var shapeB: Int32
    public var bodyA: Int32
    public var bodyB: Int32
    public var point: V2
    public var speed: Float
}

public struct P2RayHit: Equatable {
    public var shape: Int32
    public var body: Int32
    public var point: V2
    public var normal: V2
    public var fraction: Float
}

public struct P2WorldDef {
    public var gravity = V2(0, -10)
    public var contactHertz: Float = 30
    public var contactDampingRatio: Float = 10
    public var jointHertz: Float = 60
    public var jointDampingRatio: Float = 2
    public var contactPushMaxVelocity: Float = 3
    public var restitutionThreshold: Float = 1
    public var maxLinearSpeed: Float = 400
    public var sleepThreshold: Float = 0.05
    public var timeToSleep: Float = 0.5
    public var enableSleep = true
    public var enableContinuous = true
    public var maxBodies = 1 << 20
    public var workers = 4
    public init(gravity: V2 = V2(0, -10)) { self.gravity = gravity }
}

public struct P2Profile {
    public var pairs: Double = 0
    public var collide: Double = 0
    public var solve: Double = 0
    public var finalize: Double = 0
    public var continuous: Double = 0
    public var sleep: Double = 0
    public var total: Double = 0
    public init(pairs: Double = 0, collide: Double = 0, solve: Double = 0, finalize: Double = 0, continuous: Double = 0, sleep: Double = 0, total: Double = 0) {
        self.pairs = pairs; self.collide = collide; self.solve = solve; self.finalize = finalize; self.continuous = continuous; self.sleep = sleep; self.total = total
    }
}

struct P2Border {
    static let start = P2Count.allCases.count

    let kept = try? LoomBridgeObject(loom_physics_2d_open())
    var hasFailed = false
    var isCurrent = true
    var isCounted = false
    var commands: [UInt32] = []
    var answer = [UInt32](repeating: 0, count: start + 21)

    @inline(__always) mutating func ask(_ length: Int = 0, _ write: (inout [UInt32]) -> Void = { _ in }) -> [UInt32] {
        write(&commands)
        let room = Self.start + length
        if answer.count < room { answer = [UInt32](repeating: 0, count: max(room, 2 * answer.count)) }
        run(room)
        return answer
    }

    private mutating func run(_ room: Int) {
        let isDone = !hasFailed && kept.map { loom_physics_2d_run($0.id, commands, commands.count, &answer, room) } == LOOM_BRIDGE_DONE
        commands.removeAll(keepingCapacity: true)
        isCounted = true
        guard !isDone else { return }
        hasFailed = true
        isCurrent = false
        answer = [UInt32](repeating: 0, count: answer.count)
    }
}

public final class P2World {
    static let start = P2Border.start
    private static let alive: UInt32 = 1, awake: UInt32 = 2, isPushed: UInt32 = 1 << 31

    private var border = P2Border()
    private var change: UInt32 = 1
    private var bodies: [LoomPhysicsBody] = []
    private var types: [P2BodyType] = []
    private var ground: Int32?
    private var events = [(change: UInt32, list: [P2ContactEvent])](repeating: (0, []), count: 4)

    public var def: P2WorldDef {
        didSet { def = configured(def) }
    }
    public var gravity: V2 { get { def.gravity } set { def.gravity = newValue } }
    public var profile = P2Profile()
    public var profiling = false {
        didSet {
            write(.setProfiling) { $0.append(profiling ? 1 : 0) }
        }
    }

    public init(_ def: P2WorldDef = P2WorldDef()) {
        self.def = def
        self.def = configured(def)
    }

    private func configured(_ def: P2WorldDef) -> P2WorldDef {
        let answer = ask(.configure, 14, def.write)
        return border.hasFailed ? def : P2WorldDef(answer, at: Self.start)
    }

    // MARK: border

    @discardableResult
    @inline(__always) func ask(_ length: Int = 0, _ write: (inout [UInt32]) -> Void = { _ in }) -> [UInt32] {
        border.ask(length, write)
    }

    @inline(__always) func ask(_ command: P2Command, _ length: Int, _ more: (inout [UInt32]) -> Void = { _ in }) -> [UInt32] {
        border.ask(length) { $0.add(command); more(&$0) }
    }

    private func useWorld<Output>(_ action: (UInt64) -> Output) -> Output? {
        if !border.commands.isEmpty { ask() }
        guard !border.hasFailed, let world = border.kept else { return nil }
        return world.use(action)
    }

    func control(_ body: Int32, step: (UInt64) -> LoomControllerState) -> LoomControllerState {
        guard let state = useWorld(step) else { return .init() }
        changed(body)
        return state
    }

    func plan(_ request: LoomDrivePlan, _ old: LoomDrive) -> LoomDrive {
        let result = useWorld { loom_drive_plan($0, old, request) }
        changed(request.body)
        return result ?? old
    }

    func advance(_ entries: inout [LoomDrive], scale: Float, step: Float, gliding: Bool) -> Bool {
        let changed = useWorld { loom_drive_step($0, &entries, entries.count, scale, step, gliding) } ?? false
        if changed { changedAll() }
        return changed
    }

    func connect(_ attachment: LoomLinkAttachment, _ bytes: [UInt8]) -> (LoomLinkInstalled, LoomBridgeObject, [Int32], [Int32])? {
        if attachment.target < 0 { _ = groundBody }
        guard let link = useWorld({ loom_link_install($0, attachment, bytes, bytes.count) }),
              let handle = try? LoomBridgeObject(link.handle) else { return nil }
        var ids = [Int32](repeating: 0, count: link.handle.length)
        guard handle.use({ loom_link_ids($0, &ids, ids.count) }) == LOOM_BRIDGE_DONE else { return nil }
        changedAll()
        ask()
        let links = Array(ids.suffix(link.links))
        for id in links { added(id, .dynamic) }
        return (link, handle, Array(ids.prefix(link.joints)), links)
    }

    func couple(_ tie: LoomBridgeObject, _ owner: Int32, _ target: Int32, _ step: Float) -> Float {
        guard let impulse = useWorld({ world in tie.use { loom_link_solve(world, $0, step) } }) else { return 0 }
        changed(owner)
        changed(target)
        return impulse
    }

    func listed(_ what: P2Listing) -> LoomBridgeAnswer? {
        useWorld { loom_physics_2d_list($0, what.rawValue) }
    }

    private func count(_ what: P2Count) -> Int {
        if what != .slots && !border.isCounted { ask() }
        return Int(border.answer[what.rawValue])
    }

    @inline(__always) private func tell(_ command: P2Command, _ id: Int32, _ more: (inout [UInt32]) -> Void = { _ in }) {
        if border.commands.count > 4096 { ask() }
        write(command) { $0.add(id); more(&$0) }
    }

    @inline(__always) func write(_ command: P2Command, _ more: (inout [UInt32]) -> Void = { _ in }) {
        func add(_ words: inout [UInt32]) { words.add(command); more(&words) }
        add(&border.commands)
    }

    private func changed(_ body: Int32) {
        border.isCounted = false
        if bodies.indices.contains(Int(body)) { bodies[Int(body)].flags |= Self.isPushed }
    }

    func changedAll() {
        border.isCounted = false
        border.isCurrent = false
        change &+= 1
    }

    private func created(_ command: P2Command, _ more: (inout [UInt32]) -> Void = { _ in }) -> Int32 {
        let answer = ask(command, 1, more)
        return border.hasFailed ? -1 : answer.id(Self.start)
    }

    private func added(_ body: Int32, _ type: P2BodyType) {
        while types.count < count(.slots) { types.append(.static) }
        types[Int(body)] = type
        border.isCurrent = false
    }

    @inline(__always) private func isKnown(_ body: Int32) -> Bool { body >= 0 && Int(body) < count(.slots) }

    @inline(__always) private func read<T>(_ body: Int32, _ none: T, moving: Bool = false, _ take: (LoomPhysicsBody) -> T) -> T {
        let place = Int(UInt32(bitPattern: body))
        if border.isCurrent, place < bodies.count {
            let known = bodies[place]
            if !moving || known.flags & Self.isPushed == 0 { return take(known) }
        }
        guard isKnown(body) else { return none }
        load()
        return border.hasFailed ? none : take(bodies[place])
    }

    private func load() {
        guard !border.hasFailed, let kept = border.kept else { return }
        let missing = count(.slots) - bodies.count
        if missing > 0 { bodies += repeatElement(LoomPhysicsBody(), count: missing) }
        border.isCurrent = loom_physics_2d_bodies(kept.id, border.commands, border.commands.count, &bodies, bodies.count) == LOOM_BRIDGE_DONE
        border.hasFailed = !border.isCurrent
        border.commands.removeAll(keepingCapacity: true)
    }

    // MARK: counts

    public var lastAdmissionError: String? {
        guard !border.hasFailed else { return "The physics world has failed" }
        guard let text = try? listed(.refusal)?.bytes(), !text.isEmpty else { return nil }
        return String(decoding: text, as: UTF8.self)
    }

    public var bodyCount: Int { count(.bodies) }
    public var awakeBodyCount: Int { count(.awake) }
    public var isSleeping: Bool { count(.sleeping) != 0 || border.hasFailed }
    public var stepCount: Int { count(.steps) }
    public var contactCount: Int { count(.contacts) }
    public var jointCount: Int { count(.joints) }
    public var touchingContactCount: Int { solverStats.touching }

    public var solverStats: (touching: Int, onePoint: Int, bundles: Int, bundleLanes: Int) {
        let counts = statistics
        return (counts[0], counts[1], counts[2], counts[3])
    }

    var geometryRows: Int { statistics[4] }

    private var statistics: [Int] {
        let answer = ask(.counts, 5)
        return (0..<5).map { Int(answer[Self.start + $0]) }
    }

    public var memoryReport: [(String, Int)] {
        let text = (try? listed(.memory)?.bytes()) ?? []
        let rows = String(decoding: text, as: UTF8.self).split(separator: "\n").compactMap { line -> (String, Int)? in
            let parts = line.split(separator: " ")
            return parts.count == 2 ? Int(parts[1]).map { (String(parts[0]), $0) } : nil
        }
        let words = border.commands.capacity + border.answer.capacity + bodies.capacity * 18
        let events = events.reduce(0) { $0 + $1.list.capacity * MemoryLayout<P2ContactEvent>.stride }
        return rows + [("border", words * 4 + types.capacity + events)]
    }

    public var memoryBytes: Int { memoryReport.reduce(0) { $0 + $1.1 } }

    // MARK: bodies

    @discardableResult
    public func createBody(_ d: P2BodyDef) -> Int32 {
        let id = created(.createBody, d.write)
        if id >= 0 { added(id, d.type) }
        return id
    }

    public func isValid(_ body: Int32) -> Bool { read(body, false) { $0.flags & Self.alive != 0 } }

    public func destroyBody(_ body: Int32) {
        tell(.destroyBody, body)
        changedAll()
    }

    public func bodyType(_ body: Int32) -> P2BodyType { isKnown(body) ? types[Int(body)] : .static }

    public func userData(_ body: Int32) -> Int32 {
        ask(.body, 2) { $0.add(body) }.id(Self.start)
    }

    public func shapeCount(_ body: Int32) -> Int {
        Int(ask(.body, 2) { $0.add(body) }[Self.start + 1])
    }

    @inline(__always) private static func pose(_ body: LoomPhysicsBody) -> P2Transform {
        P2Transform(p: V2(body.origin), q: V2(body.turn))
    }

    public func transform(_ body: Int32) -> P2Transform { read(body, P2Transform()) { Self.pose($0) } }
    public func position(_ body: Int32) -> V2 { transform(body).p }
    public func center(_ body: Int32) -> V2 { read(body, .zero) { V2($0.center) } }
    public func angle(_ body: Int32) -> Float { isKnown(body) ? transform(body).angle : 0 }
    public func linearVelocity(_ body: Int32) -> V2 { read(body, .zero, moving: true) { V2($0.velocity) } }
    public func angularVelocity(_ body: Int32) -> Float { read(body, 0, moving: true) { $0.spin } }
    public func mass(_ body: Int32) -> Float { read(body, 0) { $0.mass } }
    public func inertia(_ body: Int32) -> Float { read(body, 0) { $0.inertia } }
    public func isAwake(_ body: Int32) -> Bool { read(body, false, moving: true) { $0.flags & Self.awake != 0 } }

    public func interpolatedTransform(_ body: Int32, alpha: Float) -> P2Transform {
        read(body, P2Transform(), moving: true) { body in
            guard body.flags & Self.awake != 0, alpha < 1 else { return Self.pose(body) }
            let alpha = max(0, alpha)
            let q = nlerpRotation(V2(body.turn_before), V2(body.turn), alpha)
            let before = V2(body.center_before)
            let c = before + (V2(body.center) - before) * alpha
            return P2Transform(p: c - rotate(q, V2(body.local_center)), q: q)
        }
    }

    public func setLinearVelocity(_ body: Int32, _ v: V2) {
        tell(.setLinearVelocity, body) { $0.add(v) }
        if bodyType(body) == .kinematic { changedAll() } else { changed(body) }
    }

    public func setAngularVelocity(_ body: Int32, _ w: Float) {
        tell(.setAngularVelocity, body) { $0.add(w) }
        if bodyType(body) == .kinematic { changedAll() } else { changed(body) }
    }

    public func applyLinearImpulse(_ body: Int32, _ impulse: V2, at point: V2? = nil) {
        tell(.applyImpulse, body) { $0.add(impulse); $0.add(point) }
        changed(body)
    }

    public func applyAngularImpulse(_ body: Int32, _ impulse: Float) {
        tell(.applyAngularImpulse, body) { $0.add(impulse) }
        changed(body)
    }

    public func applyForce(_ body: Int32, _ force: V2, at point: V2? = nil) {
        tell(.applyForce, body) { $0.add(force); $0.add(point) }
        changed(body)
    }

    public func applyTorque(_ body: Int32, _ torque: Float) {
        tell(.applyTorque, body) { $0.add(torque) }
        changed(body)
    }

    public func setTransform(_ body: Int32, position: V2, angle: Float) {
        tell(.setTransform, body) { $0.add(position); $0.add(angle) }
        changedAll()
    }

    public func wake(_ body: Int32) {
        tell(.wake, body)
        changed(body)
    }

    public func sleep(_ body: Int32) {
        tell(.sleep, body)
        changed(body)
    }

    // MARK: shapes

    @discardableResult
    public func addShape(_ body: Int32, _ geometry: P2Geometry, _ d: P2ShapeDef = P2ShapeDef()) -> Int32 {
        changedAll()
        return created(.addShape) { $0.add(body); d.write(to: &$0); geometry.write(to: &$0) }
    }

    private func shape(_ shape: Int32, _ at: Int) -> Int32 {
        ask(.shape, 3) { $0.add(shape) }.id(Self.start + at)
    }

    public func shapeBody(_ shape: Int32) -> Int32 { self.shape(shape, 0) }
    public func shapeUserData(_ shape: Int32) -> Int32 { self.shape(shape, 1) }
    public func isSensor(_ shape: Int32) -> Bool { self.shape(shape, 2) != 0 }

    func outline(of geometry: P2Geometry) -> (points: [V2], radius: Float)? {
        let answer = ask(.outline, 2 + 2 * p2MaxPolygonVertices, geometry.write)
        let count = Int(answer[Self.start])
        guard count > 0 else { return nil }
        return ((0..<count).map { answer.vector(Self.start + 2 + 2 * $0) }, answer.number(Self.start + 1))
    }

    // MARK: joints

    public var groundBody: Int32 {
        if let ground { return ground }
        let id = created(.ground)
        guard id >= 0 else { return id }
        added(id, .static)
        ground = id
        return id
    }

    @discardableResult
    public func createJoint(_ d: P2JointDef) -> Int32 {
        let bodies = d.type == .mouse && ground == nil ? bodyCount : nil
        changedAll()
        let id = created(.createJoint, d.write)
        if let bodies, bodyCount != bodies { _ = groundBody }
        return id
    }

    public func destroyJoint(_ joint: Int32) {
        tell(.destroyJoint, joint)
        changedAll()
    }

    public func setJointTarget(_ joint: Int32, _ target: V2) {
        tell(.setTarget, joint) { $0.add(target) }
        changedAll()
    }

    public func setJointAnchorA(_ joint: Int32, _ local: V2) {
        tell(.setAnchor, joint) { $0.add(local) }
        changedAll()
    }

    public func setMotorSpeed(_ joint: Int32, _ speed: Float) {
        tell(.setMotorSpeed, joint) { $0.add(speed) }
        changedAll()
    }

    func restartTurns(of body: Int32, at given: Float) {
        tell(.restartTurns, body) { $0.add(given) }
    }

    public func jointType(_ joint: Int32) -> P2JointType? {
        let answer = ask(.joint, 1) { $0.add(joint) }
        return border.hasFailed ? nil : UInt8(exactly: answer.id(Self.start)).flatMap(P2JointType.init)
    }

    public func isJointAlive(_ joint: Int32) -> Bool { jointType(joint) != nil }

    public func jointImpulse(_ id: Int32) -> Float { ask(.jointImpulse, 1) { $0.add(id) }.number(Self.start) }

    func jointImpulses(_ joints: [Int32]) -> [Float] {
        let answer = ask(joints.count) { for joint in joints { $0.add(.jointImpulse); $0.add(joint) } }
        return joints.indices.map { answer.number(Self.start + $0) }
    }

    public func jointReactionForce(_ joint: Int32) -> V2 {
        ask(.jointForce, 2) { $0.add(joint) }.vector(Self.start)
    }

    // MARK: step

    public func step(_ dt: Float, substeps: Int = 4) {
        write(.step) { $0.add(dt); $0.add(Int32(clamping: substeps)) }
        changedAll()
        guard profiling else { ask(); return }
        let answer = ask(.profile, 7)
        let times = (0..<7).map { Double(answer.number(Self.start + $0)) }
        profile = P2Profile(pairs: times[0], collide: times[1], solve: times[2], finalize: times[3], continuous: times[4],
                            sleep: times[5], total: times[6])
    }

    // MARK: events

    private func events(_ kind: Int) -> [P2ContactEvent] {
        let count = count([.begun, .ended, .sensorBegun, .sensorEnded][kind])
        guard count > 0 else { return [] }
        if events[kind].change != change {
            let words = ask(.events, count * P2ContactEvent.words) { $0.append(UInt32(kind)) }
            let list = border.hasFailed ? [] : (0..<count).map { P2ContactEvent(words, at: Self.start + $0 * P2ContactEvent.words) }
            events[kind] = (change, list)
        }
        return events[kind].list
    }

    public var contactBeginEvents: [P2ContactEvent] { events(0) }
    public var contactEndEvents: [P2ContactEvent] { events(1) }
    public var sensorBeginEventsList: [P2ContactEvent] { events(2) }
    public var sensorEndEventsList: [P2ContactEvent] { events(3) }

    public func contactImpulse(_ event: P2ContactEvent) -> Float {
        contactImpulses([event])[0]
    }

    func contactImpulses(_ events: [P2ContactEvent]) -> [Float] {
        let answer = ask(events.count) { for event in events { $0.add(.contactImpulse); $0.add(event.shapeA); $0.add(event.shapeB) } }
        return events.indices.map { answer.number(Self.start + $0) }
    }

    public func visitContactImpulses(_ visit: (Int32, Int32, Float) -> Void) {
        let count = contactCount
        guard count > 0 else { return }
        let words = ask(.contactImpulses, 1 + 3 * count)
        for row in 0..<Int(words[Self.start]) {
            let at = Self.start + 1 + 3 * row
            visit(words.id(at), words.id(at + 1), words.number(at + 2))
        }
    }

    // MARK: queries

    public func rayCastClosest(from p1: V2, to p2: V2, mask: UInt32 = 0xFFFF_FFFF) -> P2RayHit? {
        let answer = ask(.ray, 8) { $0.add(p1); $0.add(p2); $0.append(mask) }
        let at = Self.start
        guard answer[at] != 0 else { return nil }
        return P2RayHit(shape: answer.id(at + 1), body: answer.id(at + 2), point: answer.vector(at + 3),
                        normal: answer.vector(at + 5), fraction: answer.number(at + 7))
    }

    public func queryPoint(_ p: V2, mask: UInt32 = 0xFFFF_FFFF) -> Int32? {
        let body = created(.point) { $0.add(p); $0.append(mask) }
        return body >= 0 ? body : nil
    }

    public func region(_ lower: V2, _ upper: V2, limit: Int = 64) -> [Int32] {
        let limit = min(limit, count(.slots))
        guard limit > 0 else { return [] }
        let words = ask(.region, 1 + limit) { $0.add(lower); $0.add(upper); $0.add(Int32(limit)) }
        return (0..<Int(words[Self.start])).map { words.id(Self.start + 1 + $0) }
    }

    public func shapeCast(_ geometry: P2Geometry, from xf: P2Transform, translation: V2, mask: UInt32 = 0xFFFF_FFFF) -> (body: Int32, fraction: Float)? {
        let answer = ask(.shapeCast, 3) {
            $0.add(xf.p); $0.add(xf.q); $0.add(translation); $0.append(mask)
            geometry.write(to: &$0)
        }
        return answer[Self.start] != 0 ? (answer.id(Self.start + 1), answer.number(Self.start + 2)) : nil
    }
}
