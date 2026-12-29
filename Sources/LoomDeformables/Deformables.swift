import CLoomBridge
import Foundation
import LoomSIMD

private enum DeformOp {
    static let step: UInt8 = 0x01
    static let setParams: UInt8 = 0x02
    static let rotate: UInt8 = 0x03
    static let wake: UInt8 = 0x04
    static let moveBy: UInt8 = 0x05
    static let kick: UInt8 = 0x06
    static let beginGrab: UInt8 = 0x07
    static let updateGrab: UInt8 = 0x08
    static let raycast: UInt8 = 0x09
    static let getSnapshot: UInt8 = 0x0A
    static let clone: UInt8 = 0x0B
    static let getVelocities: UInt8 = 0x0F
}

private enum StatelessOp {
    static let colliderProject: UInt8 = 0x01
    static let surfaceCreate: UInt8 = 0x03
    static let surfaceProject: UInt8 = 0x04
}

private struct DeformEncoder {
    var bytes: [UInt8]

    init(capacity: Int = 256) {
        bytes = []
        bytes.reserveCapacity(capacity)
    }

    mutating func u8(_ v: UInt8) {
        bytes.append(v)
    }

    mutating func bool(_ v: Bool) {
        bytes.append(v ? 1 : 0)
    }

    mutating func u32(_ v: UInt32) {
        bytes.append(UInt8(truncatingIfNeeded: v))
        bytes.append(UInt8(truncatingIfNeeded: v >> 8))
        bytes.append(UInt8(truncatingIfNeeded: v >> 16))
        bytes.append(UInt8(truncatingIfNeeded: v >> 24))
    }

    mutating func i32(_ v: Int32) {
        u32(UInt32(bitPattern: v))
    }

    mutating func u64(_ v: UInt64) {
        u32(UInt32(truncatingIfNeeded: v))
        u32(UInt32(truncatingIfNeeded: v >> 32))
    }

    mutating func f32(_ v: Float) {
        u32(v.bitPattern)
    }

    mutating func v3(_ v: SIMD3<Float>) {
        f32(v.x)
        f32(v.y)
        f32(v.z)
    }

    mutating func quat(_ q: simd_quatf) {
        let v = q.vector
        f32(v.x)
        f32(v.y)
        f32(v.z)
        f32(v.w)
    }

    mutating func string(_ s: String) {
        let utf8 = s.utf8
        u32(UInt32(utf8.count))
        bytes.append(contentsOf: utf8)
    }

    mutating func collider(_ c: ParticleCollider) {
        v3(c.center)
        v3(c.half)
        quat(c.rotation)
        f32(c.rounded)
        u32(c.category)
        u32(c.mask)
        var flags: UInt8 = 0
        if c.oneWay { flags |= 1 }
        if c.is3D { flags |= 2 }
        u8(flags)
    }

    mutating func surfaceSource(_ s: ParticleSurface) {
        if let handle = s.liveHandle() {
            u8(0)
            u64(handle)
            return
        }
        u8(1)
        bool(s.is3D)
        u32(s.category)
        u32(s.mask)
        u32(UInt32(s.positions.count))
        for p in s.positions { v3(p) }
        u32(UInt32(s.triangles.count))
        for t in s.triangles {
            u32(UInt32(t.x))
            u32(UInt32(t.y))
            u32(UInt32(t.z))
        }
    }
}

private struct DeformDecoder {
    let bytes: [UInt8]
    let count: Int
    var pos = 0

    mutating func u8() -> UInt8 {
        let v = bytes[pos]
        pos += 1
        return v
    }

    mutating func bool() -> Bool { u8() != 0 }

    private static func word(_ source: [UInt8], _ at: Int) -> UInt32 {
        UInt32(source[at]) | UInt32(source[at + 1]) << 8 | UInt32(source[at + 2]) << 16 | UInt32(source[at + 3]) << 24
    }

    mutating func u32() -> UInt32 {
        defer { pos += 4 }
        return Self.word(bytes, pos)
    }

    mutating func i32() -> Int32 { Int32(bitPattern: u32()) }

    mutating func u64() -> UInt64 {
        UInt64(u32()) | UInt64(u32()) << 32
    }

    mutating func f32() -> Float { Float(bitPattern: u32()) }

    mutating func v3() -> SIMD3<Float> { SIMD3(f32(), f32(), f32()) }

    mutating func string() -> String {
        let len = Int(u32())
        let start = pos
        pos += len
        return String(decoding: bytes[start..<pos], as: UTF8.self)
    }

    mutating func points() -> [SIMD3<Float>] {
        var result: [SIMD3<Float>] = []
        points(into: &result)
        return result
    }

    mutating func points(into result: inout [SIMD3<Float>]) {
        let n = Int(u32())
        let source = bytes
        let start = pos
        pos += n * 12
        result.replaceSubrange(result.indices, with: (0..<n).lazy.map { i in
            let at = start + i * 12
            return SIMD3(Float(bitPattern: Self.word(source, at)), Float(bitPattern: Self.word(source, at + 4)),
                         Float(bitPattern: Self.word(source, at + 8)))
        })
    }

    mutating func edges() -> [ParticleEdge] {
        let n = Int(u32())
        var result: [ParticleEdge] = []
        result.reserveCapacity(n)
        for _ in 0..<n { result.append(ParticleEdge(a: Int(u32()), b: Int(u32()), length: f32(), intact: bool())) }
        return result
    }

    mutating func triangles() -> [SIMD3<Int>] {
        let n = Int(u32())
        var result: [SIMD3<Int>] = []
        result.reserveCapacity(n)
        for _ in 0..<n {
            let a = Int(u32())
            let b = Int(u32())
            let c = Int(u32())
            result.append(SIMD3(a, b, c))
        }
        return result
    }
}

private enum DeformFFI {
    static let errBufferTooSmall = Int32(LOOM_PHYSICS_ERR_BUFFER_TOO_SMALL)

    static func create(input: [UInt8], initialCap: Int = 8192) -> (handle: UInt64, bytes: [UInt8], count: Int) {
        var out = [UInt8](repeating: 0, count: initialCap)
        var outLen = 0
        let handle = loom_physics_deformable_create(input, input.count, &out, out.count, &outLen)
        precondition(handle != 0, "loom_physics_deformable_create failed")
        if outLen > out.count {
            out = [UInt8](repeating: 0, count: outLen)
            let rc = loom_physics_deformable_read_out(handle, &out, out.count, &outLen)
            precondition(rc == 0, "loom_physics_deformable_read_out failed")
        }
        return (handle, out, outLen)
    }

    static func exec(handle: UInt64, input: [UInt8], initialCap: Int = 4096) -> (bytes: [UInt8], count: Int) {
        var out = [UInt8](repeating: 0, count: initialCap)
        let count = exec(handle: handle, input: input, into: &out)
        return (out, count)
    }

    static func exec(handle: UInt64, input: [UInt8], into out: inout [UInt8]) -> Int {
        var outLen = 0
        var rc = loom_physics_deformable_exec(handle, input, input.count, &out, out.count, &outLen)
        if rc == errBufferTooSmall {
            out = [UInt8](repeating: 0, count: outLen)
            rc = loom_physics_deformable_read_out(handle, &out, out.count, &outLen)
        }
        precondition(rc == 0, "loom_physics_deformable_exec failed")
        return outLen
    }

    static func stateless(input: [UInt8], initialCap: Int = 256) -> (bytes: [UInt8], count: Int) {
        var out = [UInt8](repeating: 0, count: initialCap)
        var outLen = 0
        var rc = loom_physics_stateless_exec(input, input.count, &out, out.count, &outLen)
        if rc == errBufferTooSmall {
            out = [UInt8](repeating: 0, count: outLen)
            rc = loom_physics_stateless_exec(input, input.count, &out, out.count, &outLen)
        }
        precondition(rc == 0, "loom_physics_stateless_exec failed")
        return (out, outLen)
    }
}

enum SoftStep {
    static let interval: Float = 1 / 240
}

public enum ParticleKind: String {
    case soft, rope, chain, cloth, fluid, particles

    fileprivate var wireCode: UInt8 {
        switch self {
        case .soft: return 0
        case .rope: return 1
        case .chain: return 2
        case .cloth: return 3
        case .fluid: return 4
        case .particles: return 5
        }
    }
}

public struct ParticleEdge {
    public let a: Int
    public let b: Int
    public let length: Float
    public fileprivate(set) var intact = true

    init(a: Int, b: Int, length: Float, intact: Bool = true) {
        self.a = a
        self.b = b
        self.length = length
        self.intact = intact
    }
}

final class ParticleBodyStorage {
    let handle: UInt64
    var version: UInt64 = 0
    var reply = [UInt8](repeating: 0, count: 8192)

    init(handle: UInt64) {
        self.handle = handle
    }

    deinit {
        if handle != 0 {
            _ = loom_physics_deformable_destroy(handle)
        }
    }
}

public struct ParticleBody {
    public static let interval: Float = SoftStep.interval
    public static let maxParticles = 96
    public static let maxEdges = 512

    public let kind: ParticleKind
    public let radius: Float
    public let triangles: [SIMD3<Int>]
    public let restMeasure: Float
    public let is3D: Bool
    public private(set) var positions: [SIMD3<Float>]
    public private(set) var previous: [SIMD3<Float>]
    public private(set) var edges: [ParticleEdge]
    public private(set) var activeTriangles: [SIMD3<Int>]
    public private(set) var center: SIMD3<Float>
    public private(set) var bounds: (lower: SIMD3<Float>, upper: SIMD3<Float>)
    public private(set) var measure: Float
    public private(set) var sleeping = false
    public private(set) var torn = 0
    public var gravityScale: Float = 1 {
        didSet { paramsDirty = true }
    }
    public var category: UInt32 = 1 {
        didSet { paramsDirty = true }
    }
    public var mask: UInt32 = .max {
        didSet { paramsDirty = true }
    }

    fileprivate var storage: ParticleBodyStorage
    fileprivate var paramsDirty = false
    private var cachedVelocities: [SIMD3<Float>]?

    public init(kind: ParticleKind, center: SIMD3<Float>, size: SIMD3<Float>, count: Int, is3D: Bool = false,
                pressure: Float = 1, compressibility: Float = 0.001, minimumMeasure: Float = 0.55,
                stiffness: Float = 0.6, tearRatio: Float = 0, damping: Float = 3,
                pinned: Bool = false, velocity: SIMD3<Float> = .zero, seed: UInt64 = 1) {
        var enc = DeformEncoder(capacity: 80)
        enc.u8(kind.wireCode)
        enc.v3(center)
        enc.v3(size)
        enc.u32(UInt32(max(0, count)))
        var flags: UInt8 = 0
        if is3D { flags |= 1 }
        if pinned { flags |= 2 }
        enc.u8(flags)
        enc.f32(pressure)
        enc.f32(compressibility)
        enc.f32(minimumMeasure)
        enc.f32(stiffness)
        enc.f32(tearRatio)
        enc.f32(damping)
        enc.v3(velocity)
        enc.u64(seed)
        let created = DeformFFI.create(input: enc.bytes)
        storage = ParticleBodyStorage(handle: created.handle)
        var dec = DeformDecoder(bytes: created.bytes, count: created.count)
        _ = dec.u8()
        let snapFlags = dec.u8()
        self.kind = kind
        self.is3D = (snapFlags & 1) != 0
        sleeping = (snapFlags & 2) != 0
        radius = dec.f32()
        restMeasure = dec.f32()
        measure = dec.f32()
        torn = Int(dec.u32())
        gravityScale = dec.f32()
        category = dec.u32()
        mask = dec.u32()
        self.center = dec.v3()
        let lower = dec.v3()
        let upper = dec.v3()
        bounds = (lower, upper)
        positions = dec.points()
        previous = dec.points()
        edges = dec.edges()
        triangles = dec.triangles()
        activeTriangles = dec.triangles()
        paramsDirty = false
    }

    private mutating func ensureUnique() {
        if !isKnownUniquelyReferenced(&storage) {
            var enc = DeformEncoder(capacity: 8)
            enc.u32(1)
            enc.u8(DeformOp.clone)
            let res = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 16)
            var dec = DeformDecoder(bytes: res.bytes, count: res.count)
            _ = dec.u32()
            storage = ParticleBodyStorage(handle: dec.u64())
        }
        storage.version &+= 1
    }

    private mutating func applyFullSnapshot(_ dec: inout DeformDecoder) {
        _ = dec.u8()
        let snapFlags = dec.u8()
        sleeping = (snapFlags & 2) != 0
        _ = dec.f32()
        _ = dec.f32()
        measure = dec.f32()
        torn = Int(dec.u32())
        _ = dec.f32()
        _ = dec.u32()
        _ = dec.u32()
        center = dec.v3()
        let lower = dec.v3()
        let upper = dec.v3()
        bounds = (lower, upper)
        positions = dec.points()
        previous = dec.points()
        edges = dec.edges()
        _ = dec.triangles()
        activeTriangles = dec.triangles()
    }

    private mutating func applyStepSnapshot(_ dec: inout DeformDecoder) -> [(String, Bool)] {
        let snapFlags = dec.u8()
        sleeping = (snapFlags & 2) != 0
        torn = Int(dec.u32())
        measure = dec.f32()
        center = dec.v3()
        let lower = dec.v3()
        let upper = dec.v3()
        bounds = (lower, upper)
        dec.points(into: &positions)
        dec.points(into: &previous)
        let edgeCount = Int(dec.u32())
        let byteLen = Int(dec.u32())
        let bitStart = dec.pos
        dec.pos += byteLen
        let count = min(edgeCount, edges.count)
        for i in 0..<count {
            edges[i].intact = ((dec.bytes[bitStart + (i >> 3)] >> (i & 7)) & 1) != 0
        }
        activeTriangles = dec.triangles()
        let eventCount = Int(dec.u32())
        var sensorEvents: [(String, Bool)] = []
        if eventCount > 0 {
            sensorEvents.reserveCapacity(eventCount)
            for _ in 0..<eventCount {
                _ = dec.i32()
                let name = dec.string()
                let entered = dec.bool()
                sensorEvents.append((name, entered))
            }
        }
        return sensorEvents
    }

    private mutating func appendSetParamsIfNeeded(_ enc: inout DeformEncoder) -> UInt32 {
        guard paramsDirty else { return 0 }
        enc.u8(DeformOp.setParams)
        enc.f32(gravityScale)
        enc.u32(category)
        enc.u32(mask)
        paramsDirty = false
        return 1
    }

    public func sample(_ index: Int, alpha: Float) -> SIMD3<Float> {
        previous[index] + (positions[index] - previous[index]) * alpha
    }

    public mutating func particleVelocities() -> [SIMD3<Float>] {
        if let cached = cachedVelocities { return cached }
        var enc = DeformEncoder(capacity: 8)
        enc.u32(1)
        enc.u8(DeformOp.getVelocities)
        let res = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: positions.count * 12 + 16)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        _ = dec.u32()
        let vels = dec.points()
        cachedVelocities = vels
        return vels
    }

    public mutating func wake() {
        ensureUnique()
        var enc = DeformEncoder(capacity: 24)
        enc.u32(paramsDirty ? 2 : 1)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.wake)
        _ = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 16)
        sleeping = false
    }

    public mutating func move(by delta: SIMD3<Float>) {
        ensureUnique()
        var enc = DeformEncoder(capacity: 40)
        enc.u32(paramsDirty ? 3 : 2)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.moveBy)
        enc.v3(delta)
        enc.u8(DeformOp.getSnapshot)
        let res = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 8192)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        _ = dec.u32()
        applyFullSnapshot(&dec)
    }

    public mutating func kick(_ velocity: SIMD3<Float>, replacing: Bool = false) {
        ensureUnique()
        var enc = DeformEncoder(capacity: 40)
        enc.u32(paramsDirty ? 2 : 1)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.kick)
        enc.v3(velocity)
        enc.bool(replacing)
        _ = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 16)
        sleeping = false
        cachedVelocities = nil
    }

    public mutating func beginGrab(at point: SIMD3<Float>, reach: Float = .greatestFiniteMagnitude) -> SIMD3<Float>? {
        ensureUnique()
        var enc = DeformEncoder(capacity: 40)
        enc.u32(paramsDirty ? 2 : 1)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.beginGrab)
        enc.v3(point)
        enc.f32(reach)
        let res = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 32)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        _ = dec.u32()
        guard dec.bool() else { return nil }
        sleeping = false
        return dec.v3()
    }

    public mutating func updateGrab(_ point: SIMD3<Float>?) {
        ensureUnique()
        var enc = DeformEncoder(capacity: 40)
        enc.u32(paramsDirty ? 2 : 1)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.updateGrab)
        if let point {
            enc.bool(true)
            enc.v3(point)
        } else {
            enc.bool(false)
        }
        _ = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 16)
        sleeping = false
    }

    public mutating func rotate(by rotation: simd_quatf, around center: SIMD3<Float>) {
        ensureUnique()
        var enc = DeformEncoder(capacity: 56)
        enc.u32(paramsDirty ? 3 : 2)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.rotate)
        enc.quat(rotation)
        enc.v3(center)
        enc.u8(DeformOp.getSnapshot)
        let res = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 8192)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        _ = dec.u32()
        applyFullSnapshot(&dec)
    }

    public func raycast(from origin: SIMD3<Float>, to end: SIMD3<Float>) -> (fraction: Float, normal: SIMD3<Float>)? {
        var enc = DeformEncoder(capacity: 32)
        enc.u32(1)
        enc.u8(DeformOp.raycast)
        enc.v3(origin)
        enc.v3(end)
        let res = DeformFFI.exec(handle: storage.handle, input: enc.bytes, initialCap: 32)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        _ = dec.u32()
        guard dec.bool() else { return nil }
        let fraction = dec.f32()
        let normal = dec.v3()
        return (fraction, normal)
    }

    @discardableResult
    public mutating func stepBatch(substeps: Int, gravity: SIMD3<Float>, accelerations: [SIMD3<Float>]? = nil,
                                   obstacles: [ParticleCollider], surfaces: [ParticleSurface],
                                   filterMasks: Bool = false, rectClamp: (Float, Float, Float, Float)? = nil,
                                   trackSensors: Bool = false, sensors: [ParticleSensor] = []) -> [(String, Bool)] {
        let clampedSteps = max(0, substeps)
        if sleeping && !trackSensors { return [] }
        if clampedSteps == 0 && !trackSensors { return [] }
        ensureUnique()
        let fetchVelocities = accelerations != nil
        var cmdCount: UInt32 = 1
        if paramsDirty { cmdCount += 1 }
        if fetchVelocities { cmdCount += 1 }
        var enc = DeformEncoder(capacity: 128 + obstacles.count * 53 + sensors.count * 80)
        enc.u32(cmdCount)
        _ = appendSetParamsIfNeeded(&enc)
        enc.u8(DeformOp.step)
        enc.u32(UInt32(clampedSteps))
        enc.v3(gravity)
        if let accelerations {
            enc.bool(true)
            enc.u32(UInt32(accelerations.count))
            for a in accelerations { enc.v3(a) }
        } else {
            enc.bool(false)
        }
        enc.u32(UInt32(obstacles.count))
        for obs in obstacles { enc.collider(obs) }
        enc.u32(UInt32(surfaces.count))
        for surf in surfaces { enc.surfaceSource(surf) }
        enc.bool(filterMasks)
        if let rectClamp {
            enc.bool(true)
            enc.f32(rectClamp.0)
            enc.f32(rectClamp.1)
            enc.f32(rectClamp.2)
            enc.f32(rectClamp.3)
        } else {
            enc.bool(false)
        }
        enc.bool(trackSensors)
        if trackSensors {
            enc.u32(UInt32(sensors.count))
            for s in sensors {
                enc.i32(s.key)
                enc.string(s.name)
                enc.collider(s.shape)
            }
        } else {
            enc.u32(0)
        }
        if fetchVelocities {
            enc.u8(DeformOp.getVelocities)
        }
        let count = DeformFFI.exec(handle: storage.handle, input: enc.bytes, into: &storage.reply)
        var dec = DeformDecoder(bytes: storage.reply, count: count)
        _ = dec.u32()
        let sensorEvents = applyStepSnapshot(&dec)
        if fetchVelocities {
            cachedVelocities = dec.points()
        } else {
            cachedVelocities = nil
        }
        return sensorEvents
    }

    public mutating func step(gravity: SIMD3<Float>) {
        _ = stepBatch(substeps: 1, gravity: gravity, obstacles: [], surfaces: [])
    }

    public mutating func step(gravity: SIMD3<Float>, acceleration: (SIMD3<Float>, SIMD3<Float>) -> SIMD3<Float>) {
        guard !sleeping else { return }
        let vels = particleVelocities()
        var accels = [SIMD3<Float>](repeating: .zero, count: positions.count)
        for i in positions.indices {
            accels[i] = acceleration(positions[i], vels[i])
        }
        _ = stepBatch(substeps: 1, gravity: gravity, accelerations: accels, obstacles: [], surfaces: [])
    }
}

public struct ParticleCollider {
    public var center: SIMD3<Float>
    public var half: SIMD3<Float>
    public var rotation: simd_quatf
    public var rounded: Float
    public var category: UInt32
    public var mask: UInt32
    public var oneWay: Bool
    public var is3D: Bool

    public init(center: SIMD3<Float>, half: SIMD3<Float>, rotation: simd_quatf,
                rounded: Float = 0, category: UInt32 = 1, mask: UInt32 = .max,
                oneWay: Bool = false, is3D: Bool = false) {
        self.center = center
        self.half = half
        self.rotation = rotation
        self.rounded = rounded
        self.category = category
        self.mask = mask
        self.oneWay = oneWay
        self.is3D = is3D
    }

    public func project(_ point: SIMD3<Float>, previous: SIMD3<Float>, radius: Float) -> SIMD3<Float> {
        var enc = DeformEncoder(capacity: 84)
        enc.u8(StatelessOp.colliderProject)
        enc.collider(self)
        enc.v3(point)
        enc.v3(previous)
        enc.f32(radius)
        let res = DeformFFI.stateless(input: enc.bytes, initialCap: 16)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        return dec.v3()
    }
}

public struct ParticleSensor {
    public let key: Int32
    public let name: String
    public let shape: ParticleCollider

    public init(key: Int32, name: String, shape: ParticleCollider) {
        self.key = key
        self.name = name
        self.shape = shape
    }
}

public struct ParticleSurface {
    public let lower: SIMD3<Float>
    public let upper: SIMD3<Float>
    public let category: UInt32
    public let mask: UInt32
    let deformableHandle: UInt64
    let is3D: Bool
    let positions: [SIMD3<Float>]
    let triangles: [SIMD3<Int>]
    private weak var sourceStorage: ParticleBodyStorage?
    private let capturedVersion: UInt64

    public init?(_ body: ParticleBody) {
        guard body.kind == .soft else { return nil }
        (lower, upper) = body.bounds
        category = body.category
        mask = body.mask
        is3D = body.is3D
        positions = body.positions
        triangles = body.triangles
        if !body.paramsDirty {
            deformableHandle = body.storage.handle
            sourceStorage = body.storage
            capturedVersion = body.storage.version
        } else {
            deformableHandle = 0
            sourceStorage = nil
            capturedVersion = 0
        }
    }

    func liveHandle() -> UInt64? {
        guard deformableHandle != 0, let s = sourceStorage, s.version == capturedVersion else { return nil }
        return deformableHandle
    }

    public func overlaps(lower: SIMD3<Float>, upper: SIMD3<Float>, radius: Float) -> Bool {
        !any(self.lower - radius .> upper) && !any(self.upper + radius .< lower)
    }

    public func project(_ point: SIMD3<Float>, radius: Float) -> SIMD3<Float> {
        guard overlaps(lower: point, upper: point, radius: radius) else { return point }
        var enc = DeformEncoder(capacity: 64)
        enc.u8(StatelessOp.surfaceProject)
        enc.surfaceSource(self)
        enc.f32(radius)
        enc.u32(1)
        enc.v3(point)
        let res = DeformFFI.stateless(input: enc.bytes, initialCap: 32)
        var dec = DeformDecoder(bytes: res.bytes, count: res.count)
        guard dec.bool() else { return point }
        _ = dec.u32()
        return dec.v3()
    }
}
