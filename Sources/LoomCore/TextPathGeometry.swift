import Foundation
import LoomGeometry

public struct LoomTextPathSpec: Equatable {
    public var rect: CGRect?
    public var radius: CGFloat
    public var offset: CGFloat
    public var speed: CGFloat
    public var inset: CGFloat
    public var centered: Bool
    public var copies: Int
    public var tracking: CGFloat

    public init?(_ value: Value) {
        guard case let .record(r) = value else { return nil }
        if case let .list(l)? = r["rect"], l.count == 4, let x = l[0].asDouble, let y = l[1].asDouble, let w = l[2].asDouble, let h = l[3].asDouble,
           [x, y, w, h].allSatisfy({ abs($0) <= 1_000_000 }), w > 0, h > 0 {
            rect = CGRect(x: x, y: y, width: w, height: h)
        } else {
            rect = nil
        }
        func number(_ key: String) -> CGFloat {
            guard let v = r[key]?.asDouble, v.isFinite else { return 0 }
            return CGFloat(v)
        }
        radius = max(0, number("radius"))
        offset = number("offset")
        speed = max(0, min(10_000, number("speed")))
        inset = number("inset")
        centered = r["anchor"]?.asString == "center"
        copies = max(1, min(8, r["repeat"]?.asInt ?? 1))
        tracking = max(-1000, min(1000, number("tracking")))
    }

    public func sameLayout(as other: LoomTextPathSpec) -> Bool {
        centered == other.centered && copies == other.copies && tracking == other.tracking
    }
}

public struct LoomRoundedRectPath {
    public let rect: CGRect
    public let radius: CGFloat
    private let segments: [CGFloat]
    public let length: CGFloat

    public init(rect: CGRect, radius: CGFloat) {
        let r = max(0, min(radius, rect.width / 2, rect.height / 2))
        self.rect = rect
        self.radius = r
        let w = rect.width - 2 * r, h = rect.height - 2 * r, arc = CGFloat.pi * r / 2
        segments = [w, arc, h, arc, w, arc, h, arc]
        length = segments.reduce(0, +)
    }

    public func point(at distance: CGFloat) -> (point: CGPoint, angle: CGFloat) {
        guard length > 0 else { return (CGPoint(x: rect.midX, y: rect.midY), 0) }
        var d = distance.truncatingRemainder(dividingBy: length)
        if d < 0 { d += length }
        let r = radius
        let corners = [CGPoint(x: rect.maxX - r, y: rect.minY + r), CGPoint(x: rect.maxX - r, y: rect.maxY - r), CGPoint(x: rect.minX + r, y: rect.maxY - r), CGPoint(x: rect.minX + r, y: rect.minY + r)]
        let starts = [CGPoint(x: rect.minX + r, y: rect.minY), CGPoint(x: rect.maxX, y: rect.minY + r), CGPoint(x: rect.maxX - r, y: rect.maxY), CGPoint(x: rect.minX, y: rect.maxY - r)]
        let directions: [CGFloat] = [0, .pi / 2, .pi, .pi * 3 / 2]
        for side in 0..<4 {
            let straight = segments[side * 2]
            if d <= straight {
                let a = directions[side]
                return (CGPoint(x: starts[side].x + cos(a) * d, y: starts[side].y + sin(a) * d), a)
            }
            d -= straight
            let arc = segments[side * 2 + 1]
            if d <= arc || side == 3 {
                let swept = r > 0 ? min(d, arc) / r : 0
                let a = directions[side] + swept
                let c = corners[side]
                return (CGPoint(x: c.x + r * sin(a), y: c.y - r * cos(a)), a)
            }
            d -= arc
        }
        return (starts[0], 0)
    }
    public func point(at distance: CGFloat, inset: CGFloat) -> (point: CGPoint, angle: CGFloat) {
        let at = point(at: distance)
        guard inset != 0 else { return at }
        return (CGPoint(x: at.point.x - sin(at.angle) * inset, y: at.point.y + cos(at.angle) * inset), at.angle)
    }
}
