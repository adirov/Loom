public struct LoomScreenCost: Sendable, Equatable, Decodable {
    public struct Contributor: Sendable, Equatable, Decodable {
        public let file: String
        public let line: Int
        public let column: Int
        public let kind: String
        public let metric: String
        public let value: Int
        public let rowMultiplier: Int
        public let frameMultiplier: Int
        public let reason: String
    }

    public let views: Int
    public let layers: Int
    public let blurs: Int
    public let workPerRow: Int
    public let workPerFrame: Int
    public let top: [Contributor]
}
