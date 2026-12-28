import Foundation
import LoomSIMD

public typealias V3 = SIMD3<Float>
public typealias Quat = simd_quatf

struct M3: Equatable {
    var columns: (V3, V3, V3)

    init(_ diagonal: Float) {
        columns = (V3(diagonal, 0, 0), V3(0, diagonal, 0), V3(0, 0, diagonal))
    }

    init(columns: (V3, V3, V3)) {
        self.columns = columns
    }

    init(rows: [V3]) {
        let r0 = rows[0], r1 = rows[1], r2 = rows[2]
        columns = (V3(r0.x, r1.x, r2.x), V3(r0.y, r1.y, r2.y), V3(r0.z, r1.z, r2.z))
    }

    subscript(_ col: Int) -> V3 {
        get {
            switch col {
            case 0: return columns.0
            case 1: return columns.1
            default: return columns.2
            }
        }
        set {
            switch col {
            case 0: columns.0 = newValue
            case 1: columns.1 = newValue
            default: columns.2 = newValue
            }
        }
    }

    var transpose: M3 {
        let a = columns.0, b = columns.1, c = columns.2
        return M3(columns: (V3(a.x, b.x, c.x), V3(a.y, b.y, c.y), V3(a.z, b.z, c.z)))
    }

    var determinant: Float {
        dot3(columns.0, cross3(columns.1, columns.2))
    }

    var inverse: M3 {
        let a = columns.0, b = columns.1, c = columns.2
        let scale = 1 / determinant
        return M3(columns: (cross3(b, c) * scale, cross3(c, a) * scale, cross3(a, b) * scale)).transpose
    }

    static func == (lhs: M3, rhs: M3) -> Bool {
        lhs.columns.0 == rhs.columns.0 && lhs.columns.1 == rhs.columns.1 && lhs.columns.2 == rhs.columns.2
    }

    static func += (lhs: inout M3, rhs: M3) {
        lhs.columns.0 += rhs.columns.0
        lhs.columns.1 += rhs.columns.1
        lhs.columns.2 += rhs.columns.2
    }

    static func * (lhs: M3, rhs: Float) -> M3 {
        M3(columns: (lhs.columns.0 * rhs, lhs.columns.1 * rhs, lhs.columns.2 * rhs))
    }

    static func * (lhs: M3, rhs: V3) -> V3 {
        lhs.columns.0 * rhs.x + lhs.columns.1 * rhs.y + lhs.columns.2 * rhs.z
    }
}

extension simd_quatf {
    init(_ m: M3) {
        self.init(simd_float3x3(columns: m.columns))
    }
}

let p3LinearSlop: Float = 0.005
let p3Identity = Quat(ix: 0, iy: 0, iz: 0, r: 1)
let p3MaxMagnitude: Float = 1e12
let p3MaxWorkers = 64

@inline(__always) func p3Valid(_ x: Float) -> Bool { abs(x) <= p3MaxMagnitude }
@inline(__always) func p3Valid(_ v: V3) -> Bool { all(simd_abs(v) .<= V3(repeating: p3MaxMagnitude)) }
@inline(__always) func p3Valid(_ q: Quat) -> Bool { all(simd_abs(q.vector) .<= SIMD4(repeating: p3MaxMagnitude)) }

@inline(__always) func dot3(_ a: V3, _ b: V3) -> Float { a.x * b.x + a.y * b.y + a.z * b.z }
@inline(__always) func cross3(_ a: V3, _ b: V3) -> V3 { V3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x) }
@inline(__always) func lenSq3(_ a: V3) -> Float { dot3(a, a) }
@inline(__always) func len3(_ a: V3) -> Float { lenSq3(a).squareRoot() }
@inline(__always) func vmin3(_ a: V3, _ b: V3) -> V3 { simd_min(a, b) }
@inline(__always) func vmax3(_ a: V3, _ b: V3) -> V3 { simd_max(a, b) }

@inline(__always) func norm3(_ v: V3) -> V3 {
    let l = len3(v)
    return l < 1e-12 ? V3(0, 0, 0) : V3(v.x / l, v.y / l, v.z / l)
}

@inline(__always) func rotate(_ q: Quat, _ v: V3) -> V3 {
    let u = q.imag
    let t = 2 * simd_cross(u, v)
    return v + q.real * t + simd_cross(u, t)
}

@inline(__always) func anyPerpendicular(_ n: V3) -> V3 {
    let a = abs(n.x) < 0.57735 ? V3(1, 0, 0) : (abs(n.y) < 0.57735 ? V3(0, 1, 0) : V3(0, 0, 1))
    return simd_normalize(simd_cross(n, a))
}

@inline(__always) func tangentBasis(_ n: V3) -> (V3, V3) {
    let t1 = anyPerpendicular(n)
    return (t1, simd_cross(n, t1))
}

public struct P3Transform: Equatable {
    public var p: V3
    public var q: Quat
    public init(p: V3 = .zero, q: Quat = Quat(ix: 0, iy: 0, iz: 0, r: 1)) {
        self.p = p
        self.q = q
    }
    @inline(__always) func apply(_ v: V3) -> V3 { p + rotate(q, v) }
    @inline(__always) func mul(_ b: P3Transform) -> P3Transform { P3Transform(p: apply(b.p), q: q * b.q) }
}

public struct P3AABB: Equatable {
    public var lower: V3
    public var upper: V3
    public init(lower: V3, upper: V3) {
        self.lower = lower
        self.upper = upper
    }
    @usableFromInline @inline(__always) package func overlaps(_ b: P3AABB) -> Bool {
        let a = simd_max(lower, b.lower), c = simd_min(upper, b.upper)
        return a.x <= c.x && a.y <= c.y && a.z <= c.z
    }
    @usableFromInline @inline(__always) package func contains(_ b: P3AABB) -> Bool {
        lower.x <= b.lower.x && lower.y <= b.lower.y && lower.z <= b.lower.z && b.upper.x <= upper.x && b.upper.y <= upper.y && b.upper.z <= upper.z
    }
    @usableFromInline @inline(__always) package func union(_ b: P3AABB) -> P3AABB {
        P3AABB(lower: simd_min(lower, b.lower), upper: simd_max(upper, b.upper))
    }
    @usableFromInline @inline(__always) package var cost: Float {
        let d = upper - lower
        return 2 * (d.x * d.y + d.y * d.z + d.z * d.x)
    }
    @inline(__always) func inflated(_ m: Float) -> P3AABB {
        P3AABB(lower: lower - V3(repeating: m), upper: upper + V3(repeating: m))
    }
    @inline(__always) var center: V3 { (lower + upper) * 0.5 }
    @inline(__always) var extents: V3 { (upper - lower) * 0.5 }
}

public enum P3BodyType: UInt8 {
    case `static` = 0
    case kinematic = 1
    case dynamic = 2
}

public enum P3ShapeKind: UInt8 {
    case sphere = 0
    case capsule = 1
    case poly = 2
    case triangle = 3
    case heightfield = 4
}

public enum P3Geometry {
    case sphere(radius: Float)
    case box(halfExtents: V3)
    case capsule(halfHeight: Float, radius: Float)
    case hull(points: [V3])
    case mesh(vertices: [V3], indices: [Int32])
    case heightfield(heights: [Float], rows: Int, columns: Int, cellSize: V3)
}

public enum P3QueryShape {
    case sphere(radius: Float)
    case box(halfExtents: V3)
    case capsule(halfHeight: Float, radius: Float)
}

public enum P3JointType: UInt8 {
    case ball = 0
    case hinge = 1
    case fixed = 2
    case slider = 3
    case distance = 4
    case wheel = 5
}

public struct P3BodyDef {
    public var type: P3BodyType = .dynamic
    public var position: V3 = .zero
    public var rotation: Quat = Quat(ix: 0, iy: 0, iz: 0, r: 1)
    public var linearVelocity: V3 = .zero
    public var angularVelocity: V3 = .zero
    public var linearDamping: Float = 0
    public var angularDamping: Float = 0.05
    public var gravityScale: Float = 1
    public var bullet = false
    public var fixedRotation = false
    public var awake = true
    public var sleepEnabled = true
    public var userData: Int32 = 0
    public init(type: P3BodyType = .dynamic, position: V3 = .zero, rotation: Quat = Quat(ix: 0, iy: 0, iz: 0, r: 1)) {
        self.type = type
        self.position = position
        self.rotation = rotation
    }
}

public struct P3ShapeDef {
    public var density: Float = 1
    public var friction: Float = 0.6
    public var restitution: Float = 0
    public var isSensor = false
    public var enableEvents = false
    public var category: UInt32 = 1
    public var mask: UInt32 = 0xFFFF_FFFF
    public var position: V3 = .zero
    public var rotation: Quat = Quat(ix: 0, iy: 0, iz: 0, r: 1)
    public var userData: Int32 = 0
    public init(density: Float = 1, friction: Float = 0.6, restitution: Float = 0, isSensor: Bool = false, enableEvents: Bool = false) {
        self.density = density
        self.friction = friction
        self.restitution = restitution
        self.isSensor = isSensor
        self.enableEvents = enableEvents
    }
}

public struct P3JointDef {
    public var type: P3JointType
    public var bodyA: Int32
    public var bodyB: Int32
    public var worldAnchor: V3?
    public var worldAnchorB: V3?
    public var worldAxis: V3?
    public var localAnchorA = V3.zero
    public var localAnchorB = V3.zero
    public var localAxisA = V3(0, 1, 0)
    public var collideConnected = false
    public var enableLimit = false
    public var lower: Float = 0
    public var upper: Float = 0
    public var enableMotor = false
    public var motorSpeed: Float = 0
    public var maxMotorForce: Float = 0
    public var enableSpring = false
    public var hertz: Float = 0
    public var dampingRatio: Float = 0
    public var length: Float = -1
    public init(type: P3JointType, bodyA: Int32, bodyB: Int32) {
        self.type = type
        self.bodyA = bodyA
        self.bodyB = bodyB
    }
}

public struct P3Limits: Equatable {
    public var maxBodies: Int
    public var maxJoints: Int
    public var maxTriangles: Int
    public var maxHullPoints: Int
    public var maxExtent: Float
    public var maxRestitution: Float
    public var maxEventsPerStep: Int
    public var stepBudgetMs: Double
    public var watchdogSteps: Int

    public init(
        maxBodies: Int,
        maxJoints: Int,
        maxTriangles: Int,
        maxHullPoints: Int,
        maxExtent: Float,
        maxRestitution: Float,
        maxEventsPerStep: Int,
        stepBudgetMs: Double,
        watchdogSteps: Int
    ) {
        self.maxBodies = maxBodies
        self.maxJoints = maxJoints
        self.maxTriangles = maxTriangles
        self.maxHullPoints = maxHullPoints
        self.maxExtent = maxExtent
        self.maxRestitution = maxRestitution
        self.maxEventsPerStep = maxEventsPerStep
        self.stepBudgetMs = stepBudgetMs
        self.watchdogSteps = watchdogSteps
    }

    public static let untrusted = P3Limits(maxBodies: 200, maxJoints: 100, maxTriangles: 2000, maxHullPoints: 32, maxExtent: 100, maxRestitution: 1, maxEventsPerStep: 16, stepBudgetMs: 2, watchdogSteps: 60)
    public static let user = P3Limits(maxBodies: 1000, maxJoints: 1000, maxTriangles: 20000, maxHullPoints: 64, maxExtent: 1000, maxRestitution: 1.5, maxEventsPerStep: 64, stepBudgetMs: 4, watchdogSteps: 60)
    public static let app = P3Limits(maxBodies: 16000, maxJoints: 8000, maxTriangles: 200_000, maxHullPoints: 64, maxExtent: 10000, maxRestitution: 1.5, maxEventsPerStep: 256, stepBudgetMs: 8, watchdogSteps: 60)

    var validated: P3Limits {
        let cap = P3Limits.app
        var l = self
        l.maxBodies = min(max(l.maxBodies, 0), cap.maxBodies)
        l.maxJoints = min(max(l.maxJoints, 0), cap.maxJoints)
        l.maxTriangles = min(max(l.maxTriangles, 0), cap.maxTriangles)
        l.maxHullPoints = min(max(l.maxHullPoints, 0), cap.maxHullPoints)
        l.maxExtent = l.maxExtent > 0 && l.maxExtent <= cap.maxExtent ? l.maxExtent : cap.maxExtent
        l.maxRestitution = l.maxRestitution >= 0 && l.maxRestitution <= cap.maxRestitution ? l.maxRestitution : 1
        l.maxEventsPerStep = min(max(l.maxEventsPerStep, 0), cap.maxEventsPerStep)
        l.stepBudgetMs = l.stepBudgetMs.isFinite && l.stepBudgetMs > 0 ? min(l.stepBudgetMs, 1000) : cap.stepBudgetMs
        l.watchdogSteps = min(max(l.watchdogSteps, 1), 1 << 20)
        return l
    }
}

public struct P3WorldDef {
    public var gravity = V3(0, -9.81, 0)
    public var contactHertz: Float = 30
    public var contactDampingRatio: Float = 10
    public var jointHertz: Float = 60
    public var jointDampingRatio: Float = 5
    public var contactPushMaxVelocity: Float = 3
    public var restitutionThreshold: Float = 1
    public var maxLinearSpeed: Float = 400
    public var sleepThreshold: Float = 0.05
    public var timeToSleep: Float = 0.5
    public var enableSleep = true
    public var enableContinuous = true
    public var workers = 4
    public var parallelSolveBundles = 512
    public var limits = P3Limits.app
    public init(gravity: V3 = V3(0, -9.81, 0)) { self.gravity = gravity }

    var validated: P3WorldDef {
        let base = P3WorldDef()
        var d = self
        func number(_ value: Float, _ fallback: Float, _ range: ClosedRange<Float>) -> Float {
            p3Valid(value) ? min(max(value, range.lowerBound), range.upperBound) : fallback
        }
        if !p3Valid(d.gravity) { d.gravity = base.gravity }
        d.contactHertz = number(d.contactHertz, base.contactHertz, 0...1000)
        d.contactDampingRatio = number(d.contactDampingRatio, base.contactDampingRatio, 0...1000)
        d.jointHertz = number(d.jointHertz, base.jointHertz, 0...1000)
        d.jointDampingRatio = number(d.jointDampingRatio, base.jointDampingRatio, 0...1000)
        d.contactPushMaxVelocity = number(d.contactPushMaxVelocity, base.contactPushMaxVelocity, 0...1e6)
        d.restitutionThreshold = number(d.restitutionThreshold, base.restitutionThreshold, 0...1e6)
        d.maxLinearSpeed = number(d.maxLinearSpeed, base.maxLinearSpeed, 0...1e6)
        d.sleepThreshold = number(d.sleepThreshold, base.sleepThreshold, 0...1e6)
        d.timeToSleep = number(d.timeToSleep, base.timeToSleep, 0...1e6)
        d.workers = min(max(d.workers, 1), p3MaxWorkers)
        d.parallelSolveBundles = max(d.parallelSolveBundles, 1)
        d.limits = d.limits.validated
        return d
    }
}

public struct P3Watchdog {
    public var enabled = true
    public private(set) var overBudget = 0
    public private(set) var paused = false
    public var clock: (() -> Double)?

    public init() {}

    mutating func record(_ ms: Double, budget: Double, steps: Int) {
        let measured = clock?() ?? ms
        if measured > budget {
            overBudget += 1
        } else {
            overBudget = 0
        }
        if overBudget >= steps { paused = true }
    }

    public mutating func resume() {
        paused = false
        overBudget = 0
    }
}

public struct P3ContactEvent: Equatable {
    public var shapeA: Int32
    public var shapeB: Int32
    public var bodyA: Int32
    public var bodyB: Int32
    public var point: V3
    public var normal: V3
    public var speed: Float

    public init(shapeA: Int32, shapeB: Int32, bodyA: Int32, bodyB: Int32, point: V3, normal: V3, speed: Float) {
        self.shapeA = shapeA
        self.shapeB = shapeB
        self.bodyA = bodyA
        self.bodyB = bodyB
        self.point = point
        self.normal = normal
        self.speed = speed
    }
}

public struct P3RayHit: Equatable {
    public var shape: Int32
    public var body: Int32
    public var point: V3
    public var normal: V3
    public var fraction: Float

    public init(shape: Int32, body: Int32, point: V3, normal: V3, fraction: Float) {
        self.shape = shape
        self.body = body
        self.point = point
        self.normal = normal
        self.fraction = fraction
    }
}

public typealias P3ShapeCastHit = P3RayHit

public struct P3Profile {
    public var pairs: Double = 0
    public var collide: Double = 0
    public var solve: Double = 0
    public var finalize: Double = 0
    public var continuous: Double = 0
    public var sleep: Double = 0
    public var total: Double = 0
    public init() {}
}

package final class P3HeightSamples {
    package static let patchSide = 32
    package private(set) var heights: [Float]
    package let columns: Int
    package let rows: Int
    let step: Float
    var generation: UInt64 = 0
    var edits: [(index: Int, height: Float)] = []

    package init(_ heights: [Float], columns: Int, rows: Int, step: Float = 0) {
        guard columns >= 2, rows >= 2,
              columns <= (1 << 21) / rows, heights.count == columns * rows else {
            self.heights = []
            self.columns = 0
            self.rows = 0
            self.step = 0
            return
        }
        self.heights = heights.allSatisfy({ p3Valid($0) }) ? heights : heights.map { p3Valid($0) ? $0 : 0 }
        self.columns = columns
        self.rows = rows
        self.step = step >= 1e-6 && p3Valid(step) ? step : 0
    }

    package func setHeight(_ height: Float, at index: Int) {
        guard heights.indices.contains(index), p3Valid(height) else { return }
        heights[index] = height
        if edits.count >= 4096 {
            edits.removeAll(keepingCapacity: true)
            generation &+= 1
        } else {
            edits.append((index, height))
        }
    }

    package func patchHeightRanges() -> [SIMD2<Float>] {
        guard columns >= 2, rows >= 2 else { return [] }
        var w = P3WireWriter(capacity: 17 + heights.count * 4)
        w.u8(P3WireOp.statelessHeightSamplesPatchRanges)
        w.u32(UInt32(columns))
        w.u32(UInt32(rows))
        w.f32(step)
        w.u32(UInt32(heights.count))
        for h in heights { w.f32(h) }
        let (out, len) = P3FFI.statelessExec(w.bytes)
        guard len >= 4 else { return [] }
        var r = P3WireReader(out, end: len)
        let n = Int(r.u32())
        var ranges: [SIMD2<Float>] = []
        ranges.reserveCapacity(n)
        for _ in 0..<n {
            ranges.append(SIMD2(r.f32(), r.f32()))
        }
        return ranges
    }
}

public enum P3Scenes {
    public struct Random {
        var state: UInt64
        public init(_ seed: UInt64) { state = seed }
        public mutating func next() -> Float {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Float(state >> 40) / Float(1 << 24)
        }
        public mutating func range(_ lo: Float, _ hi: Float) -> Float { lo + (hi - lo) * next() }
    }

    @discardableResult
    public static func ground(_ w: P3World, halfSize: Float = 50) -> Int32 {
        w.sceneGround(halfSize)
    }

    public static func tower(_ w: P3World, height: Int, half: Float = 0.5, x: Float = 0) -> [Int32] {
        guard height >= 0 else { return [] }
        return w.sceneTower(height: height, half: half, x: x)
    }

    public static func pyramid(_ w: P3World, rows: Int, half: Float = 0.5) -> [Int32] {
        guard rows >= 0 else { return [] }
        return w.scenePyramid(rows: rows, half: half)
    }

    public static func squarePyramid(_ w: P3World, levels: Int, half: Float = 0.5) -> [Int32] {
        guard levels >= 0 else { return [] }
        return w.sceneSquarePyramid(levels: levels, half: half)
    }

    public static func heightfieldGround(_ w: P3World, cells: Int = 32, size: Float = 40) -> Int32 {
        w.sceneHeightfieldGround(cells: max(0, cells), size: size)
    }

    public static func walls(_ w: P3World, half: Float, height: Float) {
        w.sceneWalls(half: half, height: height)
    }

    public static func hullPoints(_ rng: inout Random, radius: Float) -> [V3] {
        var pts: [V3] = []
        pts.reserveCapacity(12)
        for _ in 0..<12 {
            let d = norm3(V3(rng.range(-1, 1), rng.range(-1, 1), rng.range(-1, 1)))
            pts.append(d * radius * rng.range(0.7, 1))
        }
        return pts
    }

    public static func mixed(_ w: P3World, count: Int, seed: UInt64 = 7, area: Float = 12) -> [Int32] {
        guard count > 0 else { return [] }
        return w.sceneMixed(count: count, seed: seed, area: area)
    }
}
