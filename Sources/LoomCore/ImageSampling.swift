public enum LoomImageSampling: String {
    case nearest
    case linear
    case trilinear

    public init(_ name: String) { self = Self(rawValue: name) ?? .linear }
}
