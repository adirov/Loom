public enum LoomTerrainLimits {
    public static func cells(_ trust: LoomTrust) -> Int { 128 << Int(trust.rawValue) }
    public static let spacing = 0.01...100.0
    public static let elevation = -1024.0...1024.0
    public static let amplitude = 0.0...1024.0
    public static let wavelength = 0.01...65536.0
    public static let stops = 16
}
