import CLoomBridge
import Foundation

public struct RadialProgressSegment {
    public var from: LoomPoint
    public var to: LoomPoint

    @inlinable public init(from: LoomPoint, to: LoomPoint) {
        self.from = from
        self.to = to
    }

    @inlinable public var length: CGFloat {
        return hypot(self.to.x - self.from.x, self.to.y - self.from.y)
    }
}

public struct RadialProgressGlyphGeometry {
    public let stem: RadialProgressSegment
    public let first: RadialProgressSegment
    public let second: RadialProgressSegment
    public let lineWidth: CGFloat

    @inlinable public init(stem: RadialProgressSegment, first: RadialProgressSegment, second: RadialProgressSegment, lineWidth: CGFloat) {
        self.stem = stem
        self.first = first
        self.second = second
        self.lineWidth = lineWidth
    }

    public static func arrow(diameter: CGFloat) -> RadialProgressGlyphGeometry { made(0, diameter) }

    public static func cross(diameter: CGFloat, ringInnerRadius: CGFloat) -> RadialProgressGlyphGeometry { made(1, diameter, ringInnerRadius) }

    public static func morph(diameter: CGFloat, ringInnerRadius: CGFloat, value: CGFloat) -> RadialProgressGlyphGeometry { made(2, diameter, ringInnerRadius, value) }

    private static func made(_ kind: UInt32, _ diameter: CGFloat, _ inner: CGFloat = 0, _ value: CGFloat = 0) -> RadialProgressGlyphGeometry {
        let n = loom_radial_glyph(kind, Double(diameter), Double(inner), Double(value))
        func segment(_ s: LoomRadialSegment) -> RadialProgressSegment { RadialProgressSegment(from: LoomPoint(x: s.from_x, y: s.from_y), to: LoomPoint(x: s.to_x, y: s.to_y)) }
        return RadialProgressGlyphGeometry(stem: segment(n.stem), first: segment(n.first), second: segment(n.second), lineWidth: n.line_width)
    }

    @inlinable public static func ringPathDiameter(diameter: CGFloat, lineWidth: CGFloat, twist: Bool) -> CGFloat {
        return twist ? diameter - lineWidth - lineWidth * lineWidth : diameter - lineWidth
    }

    @inlinable public static func ringInnerRadius(diameter: CGFloat, lineWidth: CGFloat, twist: Bool) -> CGFloat {
        return ringPathDiameter(diameter: diameter, lineWidth: lineWidth, twist: twist) / 2.0 - lineWidth / 2.0
    }

    @inlinable public static func ringCenter(diameter: CGFloat, scale: CGFloat) -> LoomPoint {
        return LoomPoint(x: diameter / 2.0, y: (diameter / 2.0 * scale).rounded(.down) / scale)
    }
}

public struct RadialProgressFlowPath {
    public let points: [LoomPoint]
    public let distances: [CGFloat]
    public let stemLength: CGFloat
    public let entryDistance: CGFloat
    public let entryAngle: CGFloat
    public let radius: CGFloat
    public let arrowLineWidth: CGFloat
    public let diameter: CGFloat

    @inlinable public var total: CGFloat { distances[distances.count - 1] }

    public static func make(diameter: CGFloat, ringCenter: LoomPoint, ringRadius: CGFloat) -> RadialProgressFlowPath {
        let count = 279
        var n = [Double](repeating: 0, count: 4 + 3 * count)
        _ = loom_radial_flow_path(Double(diameter), Double(ringCenter.x), Double(ringCenter.y), Double(ringRadius), &n, n.count)
        let points = (0 ..< count).map { LoomPoint(x: n[4 + 2 * $0], y: n[5 + 2 * $0]) }
        return RadialProgressFlowPath(points: points, distances: n[(4 + 2 * count)...].map { CGFloat($0) }, stemLength: n[0], entryDistance: n[1], entryAngle: n[2], radius: ringRadius, arrowLineWidth: n[3], diameter: diameter)
    }

    @inlinable public func point(at distance: CGFloat) -> LoomPoint {
        let distance = min(max(0, distance), self.distances[self.distances.count - 1])
        var low = 0
        var high = self.distances.count - 1
        while high - low > 1 {
            let middle = (low + high) / 2
            if self.distances[middle] <= distance {
                low = middle
            } else {
                high = middle
            }
        }
        let span = self.distances[high] - self.distances[low]
        let t = span > 0 ? (distance - self.distances[low]) / span : 0
        let a = self.points[low], b = self.points[high]
        return LoomPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t)
    }

    @inlinable public func segment(from start: CGFloat, to end: CGFloat) -> [LoomPoint] {
        var result: [LoomPoint] = [self.point(at: start)]
        for index in self.distances.indices where self.distances[index] > start && self.distances[index] < end {
            result.append(self.points[index])
        }
        result.append(self.point(at: end))
        return result
    }

    @inlinable public func travel(_ value: CGFloat) -> CGFloat {
        return value * self.entryDistance
    }
}
