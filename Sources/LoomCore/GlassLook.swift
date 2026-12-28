import LoomGeometry

public struct MetalGlassLook: Equatable {
    public var dark = false
    public var clear = false
    public var keyWindow = true
    public var interacting = false
    public var tint: [Double]?
    public var radius: CGFloat = 16
    public var clip = false
    public var contentLensing = false
    public var outlineBlur: CGFloat?
    public var lensDepth: CGFloat?
    public var elevation: CGFloat?
    public var flatten: CGFloat?
    public var clarity: CGFloat?

    public init() {}

    public init(_ spec: LoomGlassSpecPolicy, keyWindow: Bool, interacting: Bool, tint: [Double]?) {
        (dark, clear, radius, clip, contentLensing) = (spec.dark, spec.clear, spec.radius, spec.clip, spec.contentLensing)
        (self.keyWindow, self.interacting, self.tint) = (keyWindow, interacting, tint)
        (outlineBlur, lensDepth) = (spec.outlineBlur, spec.lensDepth)
        flatten = spec.flatten
        elevation = spec.elevation
        clarity = spec.clarity
    }

    public static func shared(_ looks: [MetalGlassLook]) -> (look: MetalGlassLook, lit: [Int]?)? {
        guard var look = looks.first else { return nil }
        let lit = looks.indices.filter { looks[$0].interacting }
        look.interacting = !lit.isEmpty
        look.contentLensing = looks.contains(where: \.contentLensing)
        look.outlineBlur = looks.compactMap(\.outlineBlur).max()
        look.lensDepth = looks.compactMap(\.lensDepth).max()
        look.elevation = looks.compactMap(\.elevation).max()
        look.flatten = looks.compactMap(\.flatten).max()
        look.clarity = looks.compactMap(\.clarity).max()
        return (look, lit.isEmpty || lit.count == looks.count ? nil : lit)
    }

    public static func isGlass(_ backdrop: Value) -> Bool {
        guard case let .record(fields) = backdrop, fields["material"]?.text == "glass" else { return false }
        return fields["look"]?.text != "baked" && fields["forceBlur"]?.isTruthy != true
    }

    public static func isBaked(_ backdrop: Value) -> Bool {
        guard case let .record(fields) = backdrop, fields["material"]?.text == "glass" else { return false }
        return fields["look"]?.text == "baked"
    }

    public func recipe(smoothness: Double) -> MetalGlassRecipe {
        MetalGlassRecipe(dark: dark, style: clear ? .clear : .regular, keyWindow: keyWindow, interacting: interacting,
                         tint: tint.map { MetalGlassTintRule.tint(color: $0, dark: dark, clear: clear, keyWindow: keyWindow) }, smoothness: smoothness, elevation: elevation.map { Double($0) })
    }
}
