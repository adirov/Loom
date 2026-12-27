import Foundation
import LoomCore
import LoomSIMD

struct SceneCamera3D: Equatable {
    var kind = "perspective", fov: Float = 50, size: Float = 10
    var position = F3(0, 6, 10), target = F3(0, 0, 0)
    var follow = "", offset = F3(0, 7, 7), smoothing: Float = 0.15
    var ortho = false, shift = SIMD2<Float>(0, 0)

    init(_ value: Value? = nil) {
        if case let .record(fields)? = value {
            kind = fields["case"]?.asString ?? "perspective"
            switch kind {
            case "ortho":
                ortho = true
                size = max(0.01, Scene3DModel.float(fields["size"] ?? fields["_0"], 10))
                position = Scene3DModel.vec(fields["position"], F3(10, 10, 10))
            case "follow":
                follow = fields["_0"]?.asString ?? fields["id"]?.asString ?? ""
                offset = Scene3DModel.vec(fields["offset"], F3(0, 7, 7))
                smoothing = max(0, min(5, Scene3DModel.float(fields["smoothing"], 0.15)))
                if let visible = fields["size"] {
                    ortho = true
                    size = max(0.01, Scene3DModel.float(visible, 10))
                }
                fov = Scene3DModel.float(fields["fov"], 45)
            default:
                fov = Scene3DModel.float(fields["fov"] ?? fields["_0"], 50)
                position = Scene3DModel.vec(fields["position"], F3(0, 6, 10))
            }
            target = Scene3DModel.vec(fields["target"], F3(0, 0, 0))
            if case let .list(parts)? = fields["shift"], parts.count == 2 {
                shift = SIMD2(Scene3DModel.float(parts[0], 0), Scene3DModel.float(parts[1], 0)).clamped(lowerBound: SIMD2(repeating: -4), upperBound: SIMD2(repeating: 4))
            }
        } else if value?.asString == "ortho" {
            kind = "ortho"
            ortho = true
            position = F3(10, 10, 10)
        }
        fov = max(1, min(170, fov))
    }

    func projection(distance: Float, aspect: Float, fov: Float) -> M4 {
        let lens = ortho ? M3D.ortho(halfWidth: size / 2 * aspect, halfHeight: size / 2, near: 0.1, far: distance * 4 + 100)
            : M3D.perspective(fovY: fov * .pi / 180, aspect: aspect, near: max(0.05, distance * 0.02), far: distance * 6 + 120)
        guard shift != .zero else { return lens }
        var shifted = lens
        shifted.columns.0 = Self.shifted(lens.columns.0, shift)
        shifted.columns.1 = Self.shifted(lens.columns.1, shift)
        shifted.columns.2 = Self.shifted(lens.columns.2, shift)
        shifted.columns.3 = Self.shifted(lens.columns.3, shift)
        return shifted
    }

    private static func shifted(_ column: F4, _ shift: SIMD2<Float>) -> F4 {
        F4(column.x + shift.x * column.w, column.y + shift.y * column.w, column.z, column.w)
    }

    static func ray(through point: CGPoint, in size: CGSize, viewProj: M4) -> (origin: F3, direction: F3)? {
        guard size.width > 0, size.height > 0 else { return nil }
        let x = Float(point.x / size.width) * 2 - 1, y = 1 - Float(point.y / size.height) * 2
        let inverse = viewProj.inverse
        let a = inverse * F4(x, y, 0, 1), b = inverse * F4(x, y, 1, 1)
        guard a.w != 0, b.w != 0 else { return nil }
        let near = F3(a.x, a.y, a.z) / a.w, far = F3(b.x, b.y, b.z) / b.w
        let span = far - near
        let length = simd_length(span)
        guard length > 0, length.isFinite else { return nil }
        return (near, span / length)
    }
}
