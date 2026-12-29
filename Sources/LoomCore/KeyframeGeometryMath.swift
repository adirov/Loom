import CLoomBridge
import LoomCoreAnimation
import Foundation

private extension CGRect {
    var vectorRect: LoomVectorRect { LoomVectorRect(x: origin.x, y: origin.y, width: size.width, height: size.height) }
}

private extension CGPoint {
    var vectorPoint: LoomVectorPoint { LoomVectorPoint(x: x, y: y) }
}

package struct LoomPlanarMatrix: Equatable {
    package var m11, m12, m14, m21, m22, m24, m41, m42, m44: Double

    package init(m11: Double, m12: Double, m14: Double, m21: Double, m22: Double, m24: Double, m41: Double, m42: Double, m44: Double) {
        (self.m11, self.m12, self.m14, self.m21, self.m22, self.m24, self.m41, self.m42, self.m44) = (m11, m12, m14, m21, m22, m24, m41, m42, m44)
    }

    fileprivate var raw: LoomVectorPlanar {
        LoomVectorPlanar(m11: m11, m12: m12, m14: m14, m21: m21, m22: m22, m24: m24, m41: m41, m42: m42, m44: m44)
    }

    package static let identity = LoomPlanarMatrix(m11: 1, m12: 0, m14: 0, m21: 0, m22: 1, m24: 0, m41: 0, m42: 0, m44: 1)
}

public enum LoomKeyframeGeometryMath {
    package static let maxVertices = LoomKeyframeMaskPolicy.vertices

    package static func foldsOffset(_ k: LoomKeyframes, _ track: String) -> Bool {
        guard track == "x" || track == "y", let frames = k.lists["matrix"] else { return false }
        return k.values[track]?.count == frames.count
    }

    public static func maskRects(_ k: LoomKeyframes) -> [CGRect]? {
        guard let frames = k.lists["maskRect"], frames.count >= 2 else { return nil }
        return frames.map { frame in
            let n = (frame.asList ?? []).map { CGFloat($0.asDouble ?? 0) }
            guard n.count == 4 else { return .zero }
            return CGRect(x: n[0], y: n[1], width: n[2], height: n[3]).standardized
        }
    }

    package static func paddedVertices(_ points: [CGPoint], origin: CGPoint, limit: Int = maxVertices) -> [CGPoint] {
        guard limit > 0 else { return [] }
        let input = points.map(\.vectorPoint)
        var fallback = LoomVectorPoint(x: 0, y: 0)
        var output = [LoomVectorPoint](repeating: .init(), count: limit)
        let state = input.isEmpty
            ? loom_vector_pad_vertices(&fallback, 0, origin.vectorPoint, &output, limit)
            : loom_vector_pad_vertices(input, input.count, origin.vectorPoint, &output, limit)
        return state == LOOM_BRIDGE_DONE ? output.map { CGPoint(x: $0.x, y: $0.y) } : []
    }

    package static func polygon(_ rect: CGRect, bounds: CGRect, anchor a: CGPoint, matrix t: LoomPlanarMatrix) -> [CGPoint] {
        var output = [LoomVectorPoint](repeating: .init(), count: 19)
        let count = loom_vector_mask_polygon(rect.vectorRect, bounds.vectorRect, a.vectorPoint, t.raw, &output, output.count)
        return output.prefix(count).map { CGPoint(x: $0.x, y: $0.y) }
    }

    package static func forEachMaskFrame(_ rects: [CGRect], bounds: CGRect, anchor: CGPoint, matrices: [LoomPlanarMatrix], origin: CGPoint, _ body: ([CGPoint]) -> Void) {
        guard !rects.isEmpty, !matrices.isEmpty else { return }
        let rawRects = rects.map(\.vectorRect), rawMatrices = matrices.map(\.raw)
        var output = [LoomVectorPoint](repeating: .init(), count: rects.count * maxVertices)
        guard loom_vector_mask_frames(rawRects, rawRects.count, bounds.vectorRect, anchor.vectorPoint, rawMatrices, rawMatrices.count, origin.vectorPoint, &output, output.count) == LOOM_BRIDGE_DONE else { return }
        var ring = [CGPoint](repeating: .zero, count: maxVertices)
        for frame in 0..<rects.count {
            let base = frame * maxVertices
            for vertex in 0..<maxVertices { ring[vertex] = CGPoint(x: output[base + vertex].x, y: output[base + vertex].y) }
            body(ring)
        }
    }

    package static func conjugated(_ m: LoomPlanarMatrix, pivot: CGPoint, scaleX: CGFloat, scaleY: CGFloat) -> LoomPlanarMatrix {
        let sx = Double(scaleX == 0 ? 1 : scaleX)
        let sy = Double(scaleY == 0 ? 1 : scaleY)
        let px = Double(pivot.x)
        let py = Double(pivot.y)
        let s11 = m.m11
        let s12 = m.m12 * (sy / sx)
        let s14 = m.m14 / sx
        let s21 = m.m21 * (sx / sy)
        let s22 = m.m22
        let s24 = m.m24 / sy
        let s41 = m.m41 * sx
        let s42 = m.m42 * sy
        let s44 = m.m44
        let l41 = s41 - px * s11 - py * s21
        let l42 = s42 - px * s12 - py * s22
        let l44 = s44 - px * s14 - py * s24
        return LoomPlanarMatrix(
            m11: s11 + s14 * px,
            m12: s12 + s14 * py,
            m14: s14,
            m21: s21 + s24 * px,
            m22: s22 + s24 * py,
            m24: s24,
            m41: l41 + l44 * px,
            m42: l42 + l44 * py,
            m44: l44
        )
    }
}
