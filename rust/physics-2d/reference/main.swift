import Foundation
import LoomWorkers
@testable import Loom2DCore

struct Input {
    let words: [UInt32]
    var index = 0

    mutating func u32() -> UInt32 {
        defer { index += 1 }
        return UInt32(littleEndian: words[index])
    }

    mutating func i32() -> Int32 { Int32(bitPattern: u32()) }
    mutating func f32() -> Float { Float(bitPattern: u32()) }
    mutating func v2() -> V2 { V2(f32(), f32()) }
    mutating func fw() -> FW { FW(f32(), f32(), f32(), f32()) }
    mutating func transform() -> P2Transform { P2Transform(p: v2(), q: rotation(f32())) }

    mutating func geometry() -> P2Geometry {
        let kind = u32(), radius = f32()
        switch kind {
        case 0: return .circle(center: v2(), radius: radius)
        case 1: return .capsule(v2(), v2(), radius: radius)
        case 2: return .box(halfWidth: f32(), halfHeight: f32(), center: v2(), angle: f32(), radius: radius)
        case 3:
            let count = Int(u32())
            return .polygon((0..<count).map { _ in v2() }, radius: radius)
        default: return .segment(v2(), v2())
        }
    }
}

struct Output {
    var words: [UInt32] = []

    mutating func u32(_ value: UInt32) { words.append(value.littleEndian) }
    mutating func i32(_ value: Int32) { u32(UInt32(bitPattern: value)) }
    mutating func bool(_ value: Bool) { u32(value ? 1 : 0) }
    mutating func f32(_ value: Float) { u32(value.isNaN ? 0x7FC0_0000 : value.bitPattern) }
    mutating func v2(_ v: V2) { f32(v.x); f32(v.y) }
    mutating func fw(_ v: FW) { v2(v.lowHalf); v2(v.highHalf) }
    mutating func box(_ b: P2AABB) { v2(b.lower); v2(b.upper) }
}

func runMath(_ input: inout Input, _ out: inout Output) {
    let a = input.v2(), b = input.v2(), c = input.v2(), d = input.v2(), t = input.f32()
    out.f32(min(a.x, b.x))
    out.f32(max(a.x, b.x))
    out.v2(vmin(a, b))
    out.v2(vmax(a, b))
    out.f32(dot(a, b))
    out.f32(cross(a, b))
    out.v2(cross(t, a))
    out.v2(cross(a, t))
    out.f32(lengthSquared(a))
    out.f32(length(a))
    out.v2(leftPerp(a))
    out.v2(rightPerp(a))
    out.v2(normalize(a))
    out.v2(rotate(a, b))
    out.v2(invRotate(a, b))
    out.v2(mulRot(a, b))
    out.v2(invMulRot(a, b))
    out.v2(rotation(t))
    out.f32(angle(of: a))
    out.v2(integrateRotation(a, t))
    out.f32(relativeAngle(b, a))
    out.v2(nlerpRotation(a, b, t))
    out.v2(evenRotation(a, b, t))
    let x = P2Transform(p: c, q: a), y = P2Transform(p: d, q: b)
    out.f32(x.angle)
    out.v2(x.apply(d))
    out.v2(x.invApply(d))
    let z = invMulTransforms(x, y)
    out.v2(z.p)
    out.v2(z.q)
    let box = P2AABB(lower: a, upper: b), other = P2AABB(lower: c, upper: d)
    out.bool(box.overlaps(other))
    out.bool(box.contains(other))
    out.box(box.union(other))
    out.f32(box.cost)
    out.box(box.inflated(t))
    let sd = P2Collide.segmentDistance(a, b, c, d)
    out.v2(sd.c1)
    out.v2(sd.c2)
    out.f32(sd.f1)
    out.f32(sd.f2)
    out.f32(sd.distanceSquared)
}

func runLanes(_ input: inout Input, _ out: inout Output) {
    let a = input.fw(), b = input.fw(), c = input.fw(), d = input.fw()
    out.fw(a + b)
    out.fw(a - b)
    out.fw(a * b)
    out.fw(a / b)
    out.fw(-a)
    out.fw(vmin(a, b))
    out.fw(vmax(a, b))
    out.fw(vstep(a, b))
    out.fw(clampW(a, b, c))
    out.fw(mad(a, b, c))
    out.fw(nmad(a, b, c))
    let (x, y, z, w) = transpose(a, b, c, d)
    out.fw(x)
    out.fw(y)
    out.fw(z)
    out.fw(w)
    let s = ContactSoftness(hertz: a.x, zeta: b.x, h: c.x)
    out.f32(s.biasRate)
    out.f32(s.massScale)
    out.f32(s.impulseScale)
}

func runAdmission(_ input: inout Input, _ out: inout Output) {
    var d = P2WorldDef(gravity: input.v2())
    out.bool(p2Valid(d.gravity.x))
    out.bool(p2Valid(d.gravity))
    d.contactHertz = input.f32()
    d.contactDampingRatio = input.f32()
    d.jointHertz = input.f32()
    d.jointDampingRatio = input.f32()
    d.contactPushMaxVelocity = input.f32()
    d.restitutionThreshold = input.f32()
    d.maxLinearSpeed = input.f32()
    d.sleepThreshold = input.f32()
    d.timeToSleep = input.f32()
    d.maxBodies = Int(input.i32())
    d.workers = Int(input.i32())
    d.enableSleep = input.u32() != 0
    d.enableContinuous = input.u32() != 0
    let v = d.validated
    out.v2(v.gravity)
    out.f32(v.contactHertz)
    out.f32(v.contactDampingRatio)
    out.f32(v.jointHertz)
    out.f32(v.jointDampingRatio)
    out.f32(v.contactPushMaxVelocity)
    out.f32(v.restitutionThreshold)
    out.f32(v.maxLinearSpeed)
    out.f32(v.sleepThreshold)
    out.f32(v.timeToSleep)
    out.i32(Int32(v.maxBodies))
    out.i32(Int32(v.workers))
    out.bool(v.enableSleep)
    out.bool(v.enableContinuous)
}

func runGeometry(_ input: inout Input, _ out: inout Output) {
    let g = input.geometry(), density = input.f32(), local = input.v2()
    if case .polygon(let points, _) = g {
        let raw = P2GeometryBuilder.convexHull(points)
        out.u32(UInt32(raw.count))
        for p in raw { out.v2(p) }
    }
    let hull = P2GeometryBuilder.hull(g)
    out.bool(hull != nil)
    guard let h = hull else { return }
    out.u32(UInt32(h.points.count))
    out.f32(h.radius)
    out.v2(h.centroid)
    let mass = P2GeometryBuilder.mass(h, density: density)
    out.f32(mass.mass)
    out.v2(mass.center)
    out.f32(mass.inertia)
    let extents = P2GeometryBuilder.extents(h, localCenter: local)
    out.f32(extents.min)
    out.f32(extents.max)
    for i in h.points.indices {
        out.v2(h.points[i])
        out.v2(h.normals[i])
    }
}

let data = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))
var input = data.withUnsafeBytes { Input(words: Array($0.bindMemory(to: UInt32.self))) }
var output = Output()
while input.index < input.words.count {
    let tag = input.u32(), count = Int(input.u32())
    let end = input.index + count
    let start = output.words.count
    output.u32(0)
    switch tag {
    case 1: runMath(&input, &output)
    case 2: runLanes(&input, &output)
    case 3: runAdmission(&input, &output)
    case 4: runGeometry(&input, &output)
    case 5: runPair(&input, &output)
    default: runWorkers(tag, &input, &output)
    }
    precondition(input.index == end)
    output.words[start] = UInt32(output.words.count - start - 1).littleEndian
}
let bytes = output.words.withUnsafeBufferPointer { Data(buffer: $0) }
try bytes.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
