public enum MetalGlassGlowTables {
    public struct Shadow: Sendable {
        public let offset: Int
        public let side: Int
        public let left: Int
        public let top: Int
        public let baseSide: Double
    }

    public static let shadows: [Shadow] = [
        Shadow(offset: 0, side: 75, left: 21, top: 53, baseSide: 54),
        Shadow(offset: 5625, side: 60, left: 17, top: 42, baseSide: 42),
        Shadow(offset: 9225, side: 53, left: 15, top: 37, baseSide: 36),
        Shadow(offset: 12034, side: 49, left: 14, top: 34, baseSide: 66),
        Shadow(offset: 14435, side: 64, left: 18, top: 45, baseSide: 90),
        Shadow(offset: 18531, side: 57, left: 16, top: 40, baseSide: 160),
    ]
}
