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

public final class P2World {
    static let start = P2Count.allCases.count
    private static let row = 16, rows = 32
    private static let alive: UInt32 = 1, awake: UInt32 = 2, isPushed: UInt32 = 1 << 31

    private enum Place {
        static let center = 0, turn = 2, centerBefore = 4, turnBefore = 6, localCenter = 8
        static let velocity = 10, spin = 12, mass = 13, inertia = 14, flags = 15
    }

    private struct Page {
        var words = [UInt32](repeating: 0, count: P2World.start + P2World.rows * P2World.row)
        var change: UInt32 = 0
    }

    private let kept = try? LoomBridgeObject(loom_physics_2d_open())
    private var hasFailed = false
    var commands: [UInt32] = []
    private(set) var answer = [UInt32](repeating: 0, count: 32)
    private var counts = [UInt32](repeating: 0, count: P2World.start)
    private var isCounted = false
    private var change: UInt32 = 1
    private var pages: [Page] = []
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
            commands.add(.setProfiling)
            commands.append(profiling ? 1 : 0)
        }
    }

    public init(_ def: P2WorldDef = P2WorldDef()) {
        self.def = def
        self.def = configured(def)
    }

    private func configured(_ def: P2WorldDef) -> P2WorldDef {
        commands.add(.configure)
        def.write(to: &commands)
        ask(14)
        return hasFailed ? def : P2WorldDef(answer, at: Self.start)
    }

    // MARK: border

    private func run(_ room: inout [UInt32], _ length: Int) {
        let isDone = !hasFailed && kept.map { loom_physics_2d_run($0.id, commands, commands.count, &room, Self.start + length) } == LOOM_BRIDGE_DONE
        commands.removeAll(keepingCapacity: true)
        if !isDone {
            hasFailed = true
            room = [UInt32](repeating: 0, count: room.count)
        }
        for i in counts.indices { counts[i] = room[i] }
        isCounted = true
    }

    func ask(_ length: Int = 0) {
        if answer.count < Self.start + length { answer = [UInt32](repeating: 0, count: Self.start + length) }
        run(&answer, length)
    }

    func askOnce(_ length: Int) -> [UInt32] {
        var room = [UInt32](repeating: 0, count: Self.start + length)
        run(&room, length)
        return room
    }

    func listed(_ what: P2Listing) -> LoomBridgeAnswer? {
        if !commands.isEmpty { ask() }
        return hasFailed ? nil : kept.map { loom_physics_2d_list($0.id, what.rawValue) }
    }

    private func count(_ what: P2Count) -> Int {
        if what != .slots && !isCounted { ask() }
        return Int(counts[what.rawValue])
    }

    private func tell(_ command: P2Command, _ id: Int32) {
        if commands.count > 4096 { ask() }
        commands.add(command)
        commands.add(id)
    }

    private func changed(_ body: Int32) {
        isCounted = false
        let page = Int(body) / Self.rows
        if body >= 0 && page < pages.count { pages[page].words[Self.place(body) + Place.flags] |= Self.isPushed }
    }

    func changedAll() {
        isCounted = false
        change &+= 1
    }

    @inline(__always) private static func place(_ body: Int32) -> Int { start + Int(body) % rows * row }

    private func created() -> Int32 {
        ask(1)
        return hasFailed ? -1 : answer.id(Self.start)
    }

    private func added(_ body: Int32, _ type: P2BodyType) {
        while types.count < count(.slots) { types.append(.static) }
        types[Int(body)] = type
        let page = Int(body) / Self.rows
        if page < pages.count { pages[page].change = change &- 1 }
    }

    @inline(__always) private func isKnown(_ body: Int32) -> Bool { body >= 0 && Int(body) < count(.slots) }

    @inline(__always) private func read<T>(_ body: Int32, _ none: T, moving: Bool = false, _ take: ([UInt32], Int) -> T) -> T {
        guard isKnown(body) else { return none }
        let page = Int(body) / Self.rows, place = Self.place(body)
        if page < pages.count && pages[page].change == change {
            let words = pages[page].words
            if !moving || words[place + Place.flags] & Self.isPushed == 0 { return take(words, place) }
        }
        load(page)
        return hasFailed ? none : take(pages[page].words, place)
    }

    private func load(_ page: Int) {
        while pages.count <= page { pages.append(Page()) }
        commands.add(.bodies)
        commands.append(UInt32(page * Self.rows))
        run(&pages[page].words, Self.rows * Self.row)
        pages[page].change = change
    }

    // MARK: counts

    public var lastAdmissionError: String? {
        guard !hasFailed else { return "The physics world has failed" }
        guard let text = try? listed(.refusal)?.bytes(), !text.isEmpty else { return nil }
        return String(decoding: text, as: UTF8.self)
    }

    public var bodyCount: Int { count(.bodies) }
    public var awakeBodyCount: Int { count(.awake) }
    public var isSleeping: Bool { count(.sleeping) != 0 || hasFailed }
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
        commands.add(.counts)
        ask(5)
        return (0..<5).map { Int(answer[Self.start + $0]) }
    }

    public var memoryReport: [(String, Int)] {
        let text = (try? listed(.memory)?.bytes()) ?? []
        let rows = String(decoding: text, as: UTF8.self).split(separator: "\n").compactMap { line -> (String, Int)? in
            let parts = line.split(separator: " ")
            return parts.count == 2 ? Int(parts[1]).map { (String(parts[0]), $0) } : nil
        }
        let words = pages.reduce(commands.capacity + answer.capacity) { $0 + $1.words.capacity }
        let events = events.reduce(0) { $0 + $1.list.capacity * MemoryLayout<P2ContactEvent>.stride }
        return rows + [("border", words * 4 + types.capacity + events)]
    }

    public var memoryBytes: Int { memoryReport.reduce(0) { $0 + $1.1 } }

    // MARK: bodies

    @discardableResult
    public func createBody(_ d: P2BodyDef) -> Int32 {
        commands.add(.createBody)
        d.write(to: &commands)
        let id = created()
        if id >= 0 { added(id, d.type) }
        return id
    }

    public func isValid(_ body: Int32) -> Bool { read(body, false) { $0[$1 + Place.flags] & Self.alive != 0 } }

    public func destroyBody(_ body: Int32) {
        tell(.destroyBody, body)
        changedAll()
    }

    public func bodyType(_ body: Int32) -> P2BodyType { isKnown(body) ? types[Int(body)] : .static }

    public func userData(_ body: Int32) -> Int32 {
        tell(.body, body)
        ask(2)
        return answer.id(Self.start)
    }

    public func shapeCount(_ body: Int32) -> Int {
        tell(.body, body)
        ask(2)
        return Int(answer[Self.start + 1])
    }

    @inline(__always) private static func pose(_ words: [UInt32], _ at: Int) -> P2Transform {
        let q = words.vector(at + Place.turn)
        return P2Transform(p: words.vector(at + Place.center) - rotate(q, words.vector(at + Place.localCenter)), q: q)
    }

    public func transform(_ body: Int32) -> P2Transform { read(body, P2Transform()) { Self.pose($0, $1) } }
    public func position(_ body: Int32) -> V2 { transform(body).p }
    public func center(_ body: Int32) -> V2 { read(body, .zero) { $0.vector($1 + Place.center) } }
    public func angle(_ body: Int32) -> Float { isKnown(body) ? transform(body).angle : 0 }
    public func linearVelocity(_ body: Int32) -> V2 { read(body, .zero, moving: true) { $0.vector($1 + Place.velocity) } }
    public func angularVelocity(_ body: Int32) -> Float { read(body, 0, moving: true) { $0.number($1 + Place.spin) } }
    public func mass(_ body: Int32) -> Float { read(body, 0) { $0.number($1 + Place.mass) } }
    public func inertia(_ body: Int32) -> Float { read(body, 0) { $0.number($1 + Place.inertia) } }
    public func isAwake(_ body: Int32) -> Bool { read(body, false, moving: true) { $0[$1 + Place.flags] & Self.awake != 0 } }

    public func interpolatedTransform(_ body: Int32, alpha: Float) -> P2Transform {
        read(body, P2Transform(), moving: true) { words, at in
            guard words[at + Place.flags] & Self.awake != 0, alpha < 1 else { return Self.pose(words, at) }
            let alpha = max(0, alpha)
            let q = nlerpRotation(words.vector(at + Place.turnBefore), words.vector(at + Place.turn), alpha)
            let before = words.vector(at + Place.centerBefore)
            let c = before + (words.vector(at + Place.center) - before) * alpha
            return P2Transform(p: c - rotate(q, words.vector(at + Place.localCenter)), q: q)
        }
    }

    public func setLinearVelocity(_ body: Int32, _ v: V2) {
        tell(.setLinearVelocity, body)
        commands.add(v)
        if bodyType(body) == .kinematic { changedAll() } else { changed(body) }
    }

    public func setAngularVelocity(_ body: Int32, _ w: Float) {
        tell(.setAngularVelocity, body)
        commands.add(w)
        if bodyType(body) == .kinematic { changedAll() } else { changed(body) }
    }

    public func applyLinearImpulse(_ body: Int32, _ impulse: V2, at point: V2? = nil) {
        tell(.applyImpulse, body)
        commands.add(impulse)
        commands.add(point)
        changed(body)
    }

    public func applyAngularImpulse(_ body: Int32, _ impulse: Float) {
        tell(.applyAngularImpulse, body)
        commands.add(impulse)
        changed(body)
    }

    public func applyForce(_ body: Int32, _ force: V2, at point: V2? = nil) {
        tell(.applyForce, body)
        commands.add(force)
        commands.add(point)
        changed(body)
    }

    public func applyTorque(_ body: Int32, _ torque: Float) {
        tell(.applyTorque, body)
        commands.add(torque)
        changed(body)
    }

    public func setTransform(_ body: Int32, position: V2, angle: Float) {
        tell(.setTransform, body)
        commands.add(position)
        commands.add(angle)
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
        tell(.addShape, body)
        d.write(to: &commands)
        geometry.write(to: &commands)
        changedAll()
        return created()
    }

    private func shape(_ shape: Int32, _ at: Int) -> Int32 {
        tell(.shape, shape)
        ask(3)
        return answer.id(Self.start + at)
    }

    public func shapeBody(_ shape: Int32) -> Int32 { self.shape(shape, 0) }
    public func shapeUserData(_ shape: Int32) -> Int32 { self.shape(shape, 1) }
    public func isSensor(_ shape: Int32) -> Bool { self.shape(shape, 2) != 0 }

    func outline(of geometry: P2Geometry) -> (points: [V2], radius: Float)? {
        commands.add(.outline)
        geometry.write(to: &commands)
        ask(2 + 2 * p2MaxPolygonVertices)
        let count = Int(answer[Self.start])
        guard count > 0 else { return nil }
        return ((0..<count).map { answer.vector(Self.start + 2 + 2 * $0) }, answer.number(Self.start + 1))
    }

    // MARK: joints

    public var groundBody: Int32 {
        if let ground { return ground }
        commands.add(.ground)
        let id = created()
        guard id >= 0 else { return id }
        added(id, .static)
        ground = id
        return id
    }

    @discardableResult
    public func createJoint(_ d: P2JointDef) -> Int32 {
        let bodies = d.type == .mouse && ground == nil ? bodyCount : nil
        commands.add(.createJoint)
        d.write(to: &commands)
        changedAll()
        let id = created()
        if let bodies, bodyCount != bodies { _ = groundBody }
        return id
    }

    public func destroyJoint(_ joint: Int32) {
        tell(.destroyJoint, joint)
        changedAll()
    }

    public func setJointTarget(_ joint: Int32, _ target: V2) {
        tell(.setTarget, joint)
        commands.add(target)
        changedAll()
    }

    public func setJointAnchorA(_ joint: Int32, _ local: V2) {
        tell(.setAnchor, joint)
        commands.add(local)
        changedAll()
    }

    public func setMotorSpeed(_ joint: Int32, _ speed: Float) {
        tell(.setMotorSpeed, joint)
        commands.add(speed)
        changedAll()
    }

    func restartTurns(of body: Int32, at given: Float) {
        tell(.restartTurns, body)
        commands.add(given)
    }

    private func askJoint(_ joint: Int32) {
        tell(.joint, joint)
        ask(4)
    }

    public func jointType(_ joint: Int32) -> P2JointType? {
        askJoint(joint)
        return hasFailed ? nil : UInt8(exactly: answer.id(Self.start)).flatMap(P2JointType.init)
    }

    public func isJointAlive(_ joint: Int32) -> Bool { jointType(joint) != nil }

    public func jointImpulse(_ id: Int32) -> Float {
        askJoint(id)
        return answer.number(Self.start + 1)
    }

    public func jointReactionForce(_ joint: Int32) -> V2 {
        askJoint(joint)
        return answer.vector(Self.start + 2)
    }

    // MARK: step

    public func step(_ dt: Float, substeps: Int = 4) {
        commands.add(.step)
        commands.add(dt)
        commands.add(Int32(clamping: substeps))
        change &+= 1
        guard profiling else { return ask() }
        commands.add(.profile)
        ask(7)
        let times = (0..<7).map { Double(answer.number(Self.start + $0)) }
        profile = P2Profile(pairs: times[0], collide: times[1], solve: times[2], finalize: times[3], continuous: times[4],
                            sleep: times[5], total: times[6])
    }

    // MARK: events

    private func events(_ kind: Int) -> [P2ContactEvent] {
        let count = count([.begun, .ended, .sensorBegun, .sensorEnded][kind])
        guard count > 0 else { return [] }
        if events[kind].change != change {
            commands.add(.events)
            commands.append(UInt32(kind))
            let words = askOnce(count * P2ContactEvent.words)
            let list = hasFailed ? [] : (0..<count).map { P2ContactEvent(words, at: Self.start + $0 * P2ContactEvent.words) }
            events[kind] = (change, list)
        }
        return events[kind].list
    }

    public var contactBeginEvents: [P2ContactEvent] { events(0) }
    public var contactEndEvents: [P2ContactEvent] { events(1) }
    public var sensorBeginEventsList: [P2ContactEvent] { events(2) }
    public var sensorEndEventsList: [P2ContactEvent] { events(3) }

    public func contactImpulse(_ event: P2ContactEvent) -> Float {
        tell(.contactImpulse, event.shapeA)
        commands.add(event.shapeB)
        ask(1)
        return answer.number(Self.start)
    }

    public func visitContactImpulses(_ visit: (Int32, Int32, Float) -> Void) {
        guard contactCount > 0 else { return }
        commands.add(.contactImpulses)
        let words = askOnce(1 + 3 * contactCount)
        for row in 0..<Int(words[Self.start]) {
            let at = Self.start + 1 + 3 * row
            visit(words.id(at), words.id(at + 1), words.number(at + 2))
        }
    }

    // MARK: queries

    public func rayCastClosest(from p1: V2, to p2: V2, mask: UInt32 = 0xFFFF_FFFF) -> P2RayHit? {
        commands.add(.ray)
        commands.add(p1)
        commands.add(p2)
        commands.append(mask)
        ask(8)
        let at = Self.start
        guard answer[at] != 0 else { return nil }
        return P2RayHit(shape: answer.id(at + 1), body: answer.id(at + 2), point: answer.vector(at + 3),
                        normal: answer.vector(at + 5), fraction: answer.number(at + 7))
    }

    public func queryPoint(_ p: V2, mask: UInt32 = 0xFFFF_FFFF) -> Int32? {
        commands.add(.point)
        commands.add(p)
        commands.append(mask)
        let body = created()
        return body >= 0 ? body : nil
    }

    public func region(_ lower: V2, _ upper: V2, limit: Int = 64) -> [Int32] {
        let limit = min(limit, count(.slots))
        guard limit > 0 else { return [] }
        commands.add(.region)
        commands.add(lower)
        commands.add(upper)
        commands.add(Int32(limit))
        let words = askOnce(1 + limit)
        return (0..<Int(words[Self.start])).map { words.id(Self.start + 1 + $0) }
    }

    public func shapeCast(_ geometry: P2Geometry, from xf: P2Transform, translation: V2, mask: UInt32 = 0xFFFF_FFFF) -> (body: Int32, fraction: Float)? {
        commands.add(.shapeCast)
        commands.add(xf.p)
        commands.add(xf.q)
        commands.add(translation)
        commands.append(mask)
        geometry.write(to: &commands)
        ask(3)
        return answer[Self.start] != 0 ? (answer.id(Self.start + 1), answer.number(Self.start + 2)) : nil
    }
}
