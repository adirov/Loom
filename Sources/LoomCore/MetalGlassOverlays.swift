import Foundation

public extension MetalGlassForegroundPacker {
    static func pack(_ f: MetalGlassForeground, scale: Double, width: Int, height: Int, aspect: Double?) -> [Float] {
        values(f, scale: scale, width: width, height: height, aspect: aspect, content: nil)
    }

    static func pack(_ f: MetalGlassForeground, scale: Double, width: Int, height: Int, content rect: CGRect) -> [Float] {
        values(f, scale: scale, width: width, height: height, aspect: nil, content: rect)
    }
}

public extension MetalGlassScene {
    func rimValues(opacity: Double = 1) -> [Float]? {
        guard renderOptions.drawRim, var rim, rim.opacity > 0 else { return nil }
        rim.opacity *= opacity
        return MetalGlassRimPacker.pack(rim, gamma: renderOptions.targetGamma)
    }
}
