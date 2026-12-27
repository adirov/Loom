import Foundation
import LoomCore
import LoomSIMD

public struct PanelProjection3D {
    public struct Tangent: Equatable {
        public let a, b, c, d, tx, ty: Double
    }

    private let across: SIMD4<Double>, down: SIMD4<Double>, origin: SIMD4<Double>

    init(_ matrix: M4, frame: CGRect) {
        let c = matrix.columns
        let x = SIMD4<Double>(c.0), y = SIMD4<Double>(c.1)
        let middle = SIMD4<Double>(c.3) - x * Double(frame.width / 2) - y * Double(frame.height / 2)
        func moved(_ v: SIMD4<Double>) -> SIMD4<Double> { SIMD4(v.x + Double(frame.midX) * v.w, v.y + Double(frame.midY) * v.w, v.z, v.w) }
        (across, down, origin) = (moved(x), moved(y), moved(middle))
    }

    private func image(_ point: CGPoint) -> SIMD4<Double> { across * Double(point.x) + down * Double(point.y) + origin }

    func project(_ point: CGPoint) -> (point: CGPoint, weight: Double)? {
        let image = image(point)
        guard image.w > 1e-6 else { return nil }
        return (CGPoint(x: image.x / image.w, y: image.y / image.w), image.w)
    }

    public func unproject(_ point: CGPoint) -> CGPoint? {
        let x = Double(point.x), y = Double(point.y)
        let a = across.x - x * across.w, b = down.x - x * down.w, c = across.y - y * across.w, d = down.y - y * down.w
        let e = x * origin.w - origin.x, f = y * origin.w - origin.y, area = a * d - b * c
        guard abs(area) > 1e-12 else { return nil }
        let found = CGPoint(x: (e * d - b * f) / area, y: (a * f - e * c) / area)
        return found.x.isFinite && found.y.isFinite && image(found).w > 1e-6 ? found : nil
    }

    func depth(at point: CGPoint) -> Double {
        let image = image(point)
        return image.z / image.w
    }

    public func tangent(at point: CGPoint) -> Tangent? {
        guard let (place, w) = project(point) else { return nil }
        let x = Double(place.x), y = Double(place.y)
        let a = (across.x - x * across.w) / w, b = (across.y - y * across.w) / w, c = (down.x - x * down.w) / w, d = (down.y - y * down.w) / w
        guard [a, b, c, d].allSatisfy(\.isFinite), abs(a * d - b * c) > 1e-12 else { return nil }
        return Tangent(a: a, b: b, c: c, d: d, tx: x - a * Double(point.x) - c * Double(point.y), ty: y - b * Double(point.x) - d * Double(point.y))
    }
}
