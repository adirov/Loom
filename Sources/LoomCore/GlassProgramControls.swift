import CLoomBridge
import Foundation

public struct MetalGlassVibrant {
    public var matrix: [Double]
    public var clamp: Double = 1
    public var opacity: Double = 1
    public var shape: (CGRect, Double)?
    public var mask: CGRect?
    public var clip: (CGRect, Double)?
    public var knock: (CGRect, Double)?
    public var boxShadow: (CGPoint, Double)?
    public var shadowBaseSide: Double?
    public var offscreen8 = false
    public var glow = false
    public var direct = false
    public var floors = false
    public var stretch: CGSize?

    public static let glowShadowExtent = 1.8972
    public static let glowShadowExtentBias = 0.635
    public static let glowDitherScale = 2.0 / 255
    public static let cloneClipInset = (1 - 0.5.squareRoot()) * 1.52866

    public init(matrix: [Double], clamp: Double = 1, opacity: Double = 1, shape: (CGRect, Double)? = nil, mask: CGRect? = nil,
                clip: (CGRect, Double)? = nil, knock: (CGRect, Double)? = nil, boxShadow: (CGPoint, Double)? = nil,
                shadowBaseSide: Double? = nil, offscreen8: Bool = false, glow: Bool = false, direct: Bool = false, floors: Bool = false) {
        self.matrix = matrix
        self.clamp = clamp
        self.opacity = opacity
        self.shape = shape
        self.mask = mask
        self.clip = clip
        self.knock = knock
        self.boxShadow = boxShadow
        self.shadowBaseSide = shadowBaseSide
        self.offscreen8 = offscreen8
        self.glow = glow
        self.direct = direct
        self.floors = floors
    }

    public static func cloneNeedsOffscreen(_ box: CGRect, lens: CGRect, radius: Double) -> Bool {
        guard box.intersects(lens) else { return false }
        let inset = CGFloat(cloneClipInset * radius)
        let inner = lens.insetBy(dx: inset, dy: inset)
        return box.minX < inner.minX || box.minY < inner.minY || box.maxX > inner.maxX || box.maxY > inner.maxY
    }

    public static func offset(_ o: Double) -> [Double] { [1, 0, 0, 0, o, 0, 1, 0, 0, o, 0, 0, 1, 0, o, 0, 0, 0, 1, 0] }

    public static func layerOpacity(_ o: Double) -> Double {
        let value = Double(Float((o * 255).rounded() / 255))
        guard value.isFinite, value != 0 else { return value }
        let step = Double(sign: .plus, exponent: value.exponent - 10, significand: 1)
        return (value / step).rounded(.toNearestOrEven) * step
    }

    public var shadowTable: Int? {
        guard boxShadow != nil, let base = shadowBaseSide, base > 0 else { return nil }
        return MetalGlassGlowTables.shadows.firstIndex(where: { abs($0.baseSide - base) < 1e-6 })
    }

    public func parameters(canvas: CGSize, scale: Double, gamma: Double) -> [Float] {
        var w = GlassProgramWords(uniformCapacity: 64)
        w.vibrant(self)
        w.canvas(canvas, scale: scale, gamma: gamma)
        return w.uniforms(LOOM_GLASS_VIBRANT, count: 76)
    }

    public static let visibleGlow = 1e-4

    public static func glows(_ g: MetalGlassPress.State, shape pr: CGRect, map: (CGPoint) -> CGPoint, scale fs: Double, radius: Double? = nil,
                             dark: Bool = false) -> [MetalGlassVibrant] {
        let r = radius ?? Double(pr.height) / 2
        let platter = radius == nil
        var out: [MetalGlassVibrant] = []
        if g.bigGlowOpacity > visibleGlow {
            out.append(MetalGlassVibrant(matrix: MetalGlassPress.bigGlowMatrix, clamp: g.glowLimit, opacity: g.bigGlowOpacity,
                                         shape: platter ? nil : (pr, r), clip: platter ? (pr, r) : nil, glow: true))
        }
        if g.glowOpacity > visibleGlow {
            let gc = map(g.glowCenter)
            let side = g.glowSize * fs
            out.append(MetalGlassVibrant(matrix: g.glowIsWhite ? MetalGlassPress.whiteGlowMatrix : MetalGlassPress.littleGlowMatrix(dark: dark), clamp: g.glowLimit, opacity: g.glowOpacity,
                                         clip: (pr, r), boxShadow: (gc, side), shadowBaseSide: g.glowBaseSize, glow: true, direct: fs == 1))
        }
        return out
    }
}
