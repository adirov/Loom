import Foundation

@inlinable public func simd_dot<V: SIMD>(_ a: V, _ b: V) -> V.Scalar where V.Scalar: FloatingPoint {
    (a * b).sum()
}

@inlinable public func simd_length_squared<V: SIMD>(_ v: V) -> V.Scalar where V.Scalar: FloatingPoint {
    (v * v).sum()
}

@inlinable public func simd_length<V: SIMD>(_ v: V) -> V.Scalar where V.Scalar: FloatingPoint {
    (v * v).sum().squareRoot()
}

@inlinable public func simd_distance_squared<V: SIMD>(_ a: V, _ b: V) -> V.Scalar where V.Scalar: FloatingPoint {
    simd_length_squared(a - b)
}

@inlinable public func simd_distance<V: SIMD>(_ a: V, _ b: V) -> V.Scalar where V.Scalar: FloatingPoint {
    simd_length(a - b)
}

@inlinable public func simd_normalize<V: SIMD>(_ v: V) -> V where V.Scalar: FloatingPoint {
    v / simd_length(v)
}

@inlinable public func simd_cross<Scalar: SIMDScalar & FloatingPoint>(_ a: SIMD3<Scalar>, _ b: SIMD3<Scalar>) -> SIMD3<Scalar> {
    SIMD3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}

@inlinable public func simd_min<V: SIMD>(_ a: V, _ b: V) -> V where V.Scalar: Comparable {
    pointwiseMin(a, b)
}

@inlinable public func simd_max<V: SIMD>(_ a: V, _ b: V) -> V where V.Scalar: Comparable {
    pointwiseMax(a, b)
}

@inlinable public func simd_clamp<V: SIMD>(_ x: V, _ low: V, _ high: V) -> V where V.Scalar: Comparable {
    pointwiseMin(pointwiseMax(x, low), high)
}

@inlinable public func simd_abs<V: SIMD>(_ v: V) -> V where V.Scalar: FloatingPoint {
    v.replacing(with: -v, where: v .< .zero)
}

@inlinable public func simd_sign<V: SIMD>(_ v: V) -> V where V.Scalar: FloatingPoint {
    V.zero.replacing(with: 1, where: v .> .zero).replacing(with: -1, where: v .< .zero)
}

@inlinable public func simd_step<V: SIMD>(_ edge: V, _ x: V) -> V where V.Scalar: FloatingPoint {
    V(repeating: 1).replacing(with: 0, where: x .< edge)
}

@inlinable public func simd_mix<V: SIMD>(_ x: V, _ y: V, _ t: V) -> V where V.Scalar: FloatingPoint {
    x + t * (y - x)
}

@inlinable public func simd_equal<V: SIMD>(_ a: V, _ b: V) -> Bool {
    a == b
}

@inlinable public func simd_min<Scalar: FloatingPoint>(_ a: Scalar, _ b: Scalar) -> Scalar { Swift.min(a, b) }
@inlinable public func simd_max<Scalar: FloatingPoint>(_ a: Scalar, _ b: Scalar) -> Scalar { Swift.max(a, b) }
@inlinable public func simd_clamp<Scalar: FloatingPoint>(_ x: Scalar, _ low: Scalar, _ high: Scalar) -> Scalar { Swift.min(Swift.max(x, low), high) }
@inlinable public func simd_abs<Scalar: FloatingPoint>(_ x: Scalar) -> Scalar { Swift.abs(x) }
@inlinable public func simd_mix<Scalar: FloatingPoint>(_ x: Scalar, _ y: Scalar, _ t: Scalar) -> Scalar { x + t * (y - x) }
@inlinable public func simd_sign<Scalar: FloatingPoint>(_ x: Scalar) -> Scalar { x > 0 ? 1 : (x < 0 ? -1 : 0) }
@inlinable public func simd_step<Scalar: FloatingPoint>(_ edge: Scalar, _ x: Scalar) -> Scalar { x < edge ? 0 : 1 }

public struct simd_quatf: Equatable, Sendable {
    public var vector: SIMD4<Float>

    @inlinable public init(vector: SIMD4<Float>) { self.vector = vector }

    @inlinable public init(ix: Float, iy: Float, iz: Float, r: Float) { vector = SIMD4(ix, iy, iz, r) }

    @inlinable public init(angle: Float, axis: SIMD3<Float>) {
        let half = angle / 2
        let imag = axis * Foundation.sinf(half)
        vector = SIMD4(imag.x, imag.y, imag.z, Foundation.cosf(half))
    }

    @inlinable public var imag: SIMD3<Float> { SIMD3(vector.x, vector.y, vector.z) }
    @inlinable public var real: Float { vector.w }
    @inlinable public var conjugate: simd_quatf { simd_quatf(vector: SIMD4(-vector.x, -vector.y, -vector.z, vector.w)) }
    @inlinable public var inverse: simd_quatf { simd_quatf(vector: conjugate.vector / simd_length_squared(vector)) }

    @inlinable public func act(_ v: SIMD3<Float>) -> SIMD3<Float> {
        let u = imag, s = real
        return 2 * simd_dot(u, v) * u + (s * s - simd_dot(u, u)) * v + 2 * s * simd_cross(u, v)
    }
}
