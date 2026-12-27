public let p2MaxPolygonVertices = 8

public enum P2Geometry: Equatable {
    case circle(center: V2, radius: Float)
    case capsule(V2, V2, radius: Float)
    case box(halfWidth: Float, halfHeight: Float, center: V2, angle: Float, radius: Float)
    case polygon([V2], radius: Float)
    case segment(V2, V2)

    public static func box(_ w: Float, _ h: Float) -> P2Geometry { .box(halfWidth: w / 2, halfHeight: h / 2, center: .zero, angle: 0, radius: 0) }
    public static func circle(_ r: Float) -> P2Geometry { .circle(center: .zero, radius: r) }
}
