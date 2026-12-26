@testable import Loom2DCore

private func poly(_ hull: P2Hull) -> P2Poly {
    var shape = P2Poly(count: hull.points.count, radius: hull.radius)
    for i in hull.points.indices {
        shape.v[i] = hull.points[i]
        shape.n[i] = hull.normals[i]
    }
    return shape
}

func runPair(_ input: inout Input, _ out: inout Output) {
    let hullA = P2GeometryBuilder.hull(input.geometry())
    let hullB = P2GeometryBuilder.hull(input.geometry())
    let xfA = input.transform()
    let xfB = input.transform()
    let translation = input.v2()
    let limit = input.f32()
    let shrink = input.f32()
    let probe = input.v2()
    guard let hullA, let hullB else {
        out.bool(false)
        return
    }
    out.bool(true)
    let a = poly(hullA), b = poly(hullB)
    let m: P2Manifold
    if a.count == 1 && b.count == 1 {
        m = P2Collide.circles(a, xfA, b, xfB)
    } else if b.count == 1 {
        m = P2Collide.polygonCircle(a, xfA, b, xfB)
    } else if a.count == 1 {
        m = P2Collide.polygonCircle(b, xfB, a, xfA)
    } else {
        m = P2Collide.polygons(a, xfA, b, xfB)
    }
    out.i32(m.count)
    out.v2(m.normal)
    for p in [m.p0, m.p1] {
        out.v2(p.anchorA)
        out.v2(p.anchorB)
        out.f32(p.separation)
        out.f32(p.normalImpulse)
        out.f32(p.tangentImpulse)
        out.f32(p.maxNormalImpulse)
        out.u32(UInt32(p.id))
    }
    let va = a.v.transformed(xfA), vb = b.v.transformed(xfB)
    let near = P2Distance.distance(va, a.count, vb, b.count)
    out.v2(near.pA)
    out.v2(near.pB)
    out.f32(near.distance)
    out.u32(UInt32(P2Distance.support(va, a.count, probe)))
    out.u32(UInt32(P2Distance.support(vb, b.count, -probe)))
    let (edgeA, sepA) = P2Collide.maxSeparation(va, a.n.rotated(xfA.q), a.count, vb, b.count)
    let (edgeB, sepB) = P2Collide.maxSeparation(vb, b.n.rotated(xfB.q), b.count, va, a.count)
    out.u32(UInt32(edgeA))
    out.f32(sepA)
    out.u32(UInt32(edgeB))
    out.f32(sepB)
    let rotated = a.v.rotated(xfA.q)
    let shrunk = a.v.shrunk(to: shrink, count: a.count)
    for i in 0..<p2MaxPolygonVertices {
        out.v2(va[i])
        out.v2(rotated[i])
        out.v2(shrunk[i])
    }
    out.bool(va.encloses(probe, count: a.count))
    let cast = P2ShapeCast(rotated, count: a.count, radius: a.radius, from: xfA.p, translation: translation)
    let hit = cast.hit(b, at: xfB, limit: limit)
    out.bool(hit != nil)
    if let hit {
        out.f32(hit.fraction)
        out.v2(hit.normal)
    }
}
