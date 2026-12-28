import Foundation

public struct LoomGlassSpecPolicy: Equatable {
    public let dark: Bool
    public let appearance: String?
    public let radius: CGFloat
    public let explicitRadius: CGFloat?
    public let tint: Value?
    public let tintAlpha: CGFloat
    public let colorAlpha: CGFloat?
    public let customTint: Bool
    public let shadow: Bool
    public let border: Bool
    public let forceBlur: Bool
    public let clear: Bool
    public let clip: Bool
    public let contentLensing: Bool
    public let outlineBlur: CGFloat?
    public let lensDepth: CGFloat?
    public let elevation: CGFloat?
    public let flatten: CGFloat?
    public let clarity: CGFloat?

    public init(_ value: Value, cornerRadius: CGFloat, darkTheme: Bool, backgroundLightness: @autoclosure () -> CGFloat) {
        let fields: LoomRecord?
        if case let .record(r) = value { fields = r } else { fields = nil }
        func number(_ key: String) -> CGFloat? {
            fields?[key]?.asDouble.flatMap { $0.isNaN ? nil : CGFloat($0) }
        }
        func flag(_ key: String, default missing: Bool = false) -> Bool {
            guard let field = fields?[key], field != .null else { return missing }
            return field.isTruthy
        }
        switch fields?["appearance"]?.text {
        case "dark": appearance = "dark"
        case "light": appearance = "light"
        case "chrome": appearance = backgroundLightness() < 0.5 ? "dark" : "light"
        default: appearance = nil
        }
        dark = appearance.map { $0 == "dark" } ?? darkTheme
        explicitRadius = number("radius") ?? number("cornerRadius")
        radius = explicitRadius ?? (cornerRadius > 0 ? cornerRadius : 16)
        let strength = number("tintAlpha").map { max(0, min(1, $0)) }
        tint = fields?["tint"].flatMap { $0 == .null ? nil : $0 }
        customTint = tint != nil && flag("customTint")
        colorAlpha = tint != nil && !customTint ? strength : nil
        tintAlpha = colorAlpha == nil ? strength ?? 0.3 : 0.3
        shadow = flag("shadow", default: true)
        border = flag("border", default: true)
        forceBlur = flag("forceBlur")
        clear = fields?["style"]?.text == "clear"
        clip = flag("clip")
        contentLensing = flag("contentLensing")
        outlineBlur = number("outlineBlur").map { max(0, min(64, $0)) }
        lensDepth = number("lensDepth").map { max(0, min(256, $0)) }
        elevation = number("elevation").map { max(0, min(1, $0)) }
        flatten = number("flatten").map { max(0, min(1, $0)) }
        clarity = number("clarity").map { max(0, min(1, $0)) }
    }

    public func tint(_ own: [Double]?, base: (_ appearance: String?) -> [Double]?) -> [Double]? {
        guard own == nil, !clear, var shared = base(appearance), shared.count == 4 else { return own }
        shared[3] = Double(tintAlpha)
        return shared
    }

    public enum Tint: Equatable {
        case srgb(CGFloat, CGFloat, CGFloat, CGFloat)
        case themed(ColorRef?, defaultToken: String)
    }

    public static func glassTint(_ value: Value) -> Tint {
        if let list = value.asList, list.count == 3 || list.count == 4 {
            let c = list.map { CGFloat(max(0, min(1, $0.asDouble.flatMap { $0.isNaN ? nil : $0 } ?? 0))) }
            return .srgb(c[0], c[1], c[2], c.count == 4 ? c[3] : 1)
        }
        return .themed(ColorRef(value), defaultToken: "card")
    }

    public static func lightness(_ rgb: [CGFloat]) -> CGFloat {
        let weights = MetalGlassTintRule.lumaWeights
        return CGFloat(weights[0]) * rgb[0] + CGFloat(weights[1]) * rgb[1] + CGFloat(weights[2]) * rgb[2]
    }
}
