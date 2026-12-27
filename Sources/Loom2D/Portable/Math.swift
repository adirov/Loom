import Foundation
import LoomSIMD

public typealias V2 = SIMD2<Float>

@inline(__always) func dot(_ a: V2, _ b: V2) -> Float { a.x * b.x + a.y * b.y }
@inline(__always) func lengthSquared(_ v: V2) -> Float { v.x * v.x + v.y * v.y }
@inline(__always) func length(_ v: V2) -> Float { (v.x * v.x + v.y * v.y).squareRoot() }
@inline(__always) func vmax(_ a: V2, _ b: V2) -> V2 { simd_max(a, b) }

@inline(__always) func normalize(_ v: V2) -> V2 {
    let l = length(v)
    return l < 1e-12 ? V2(0, 0) : v / l
}

@inline(__always) func rotate(_ q: V2, _ v: V2) -> V2 { V2(q.x * v.x - q.y * v.y, q.y * v.x + q.x * v.y) }
@inline(__always) func invRotate(_ q: V2, _ v: V2) -> V2 { V2(q.x * v.x + q.y * v.y, -q.y * v.x + q.x * v.y) }

@inline(__always) func nlerpRotation(_ a: V2, _ b: V2, _ t: Float) -> V2 { normalize(a + (b - a) * t) }

public struct P2Transform: Equatable {
    public var p: V2 = .zero
    public var q: V2 = V2(1, 0)
    public var angle: Float { atan2(q.y, q.x) }
    @inline(__always) func apply(_ v: V2) -> V2 { p + rotate(q, v) }
    @inline(__always) func invApply(_ v: V2) -> V2 { invRotate(q, v - p) }
}
