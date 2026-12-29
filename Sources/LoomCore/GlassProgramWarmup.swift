public enum GlassProgramWarmup {
    public static let side = 64

    public static func encoded() -> [UInt8]? {
        GlassProgramDrawing.encode(frame: .window([side, side])) { builder in
            builder.warmUp()
            return true
        }
    }
}
