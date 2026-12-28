import CLoomHost
import Foundation
import LoomCore

public enum GlassBackend: String {
    case gpui, flat
}

public enum GlassSetting {
    public static var requested: GlassBackend?
    static var environment = ProcessInfo.processInfo.environment["LOOM_GLASS"].flatMap(GlassBackend.init)
    static var renderer = ProcessInfo.processInfo.environment["GPUI_RENDERER"]
    static var supported: () -> Bool = { loom_glass_supported() }
    static var isSoftware: () -> Bool = { loom_renderer_is_software() }

    static var systemReducesTransparency = false
    static var reducesTransparency: Bool { systemReducesTransparency || isSoftware() && !choosesGlass }

    private static var choosesGlass: Bool { (requested ?? environment).map { $0 == .gpui } ?? (renderer == "wgpu") }

    static var wanted: GlassBackend { requested ?? environment ?? .gpui }
    static var active: GlassBackend { blurs && supported() ? .gpui : .flat }

    static var blurs: Bool { wanted == .gpui && !reducesTransparency }
    static var frosts: Bool { blurs && !supported() }

    static var summary: String {
        guard wanted != active else { return "glass: \(active.rawValue)" }
        let reason = systemReducesTransparency ? "the system reduces transparency"
            : reducesTransparency ? "the processor draws the window" : "this renderer has no effects for \(wanted.rawValue)"
        return "glass: \(active.rawValue), \(reason)"
    }

    private static var reported: String?

    static func report() {
        guard Log.verbose, summary != reported else { return }
        reported = summary
        Log.warn(summary)
    }
}

public enum GlassHost {
    static var size = CGSize.zero
    public static var scale = 2.0
    public static var capturing = false

    static func canvas(at zoom: Double) -> CGSize { CGSize(width: size.width / zoom, height: size.height / zoom) }
}

typealias GlassLook = MetalGlassLook

extension MetalGlassLook {
    static func appearance(_ value: Value, _ palette: Palette) -> Bool { LoomGlassSpecPolicy(value, palette).dark }

    static func of(_ e: Element, _ palette: Palette, keyWindow: Bool, pressed: Bool) -> GlassLook? {
        let value = e.glassBackdrop
        guard isGlass(value) else { return nil }
        let spec = LoomGlassSpecPolicy(value, palette, corner: Double(e.style.cornerRadius))
        let tint = spec.tint(spec.tint(in: palette)?.channels) { palette.baseGlassTint($0)?.channels }
        return GlassLook(spec, keyWindow: keyWindow, interacting: pressed && LoomGlassTouchPlan.isInteractive(e), tint: tint)
    }

    var numbers: [Double] {
        [dark, clear, keyWindow, interacting, clip, contentLensing].map { $0 ? 1 : 0 } + [radius, outlineBlur, lensDepth, elevation, flatten, clarity].map { Double($0 ?? -1) } + (tint ?? [-1])
    }
}

extension LoomGlassSpecPolicy {
    init(_ value: Value, _ palette: Palette, corner: Double = 0) {
        self.init(value, cornerRadius: CGFloat(corner), darkTheme: palette.isDark,
                  backgroundLightness: Self.lightness(palette.ink(.token("background"), "background").channels.map { CGFloat($0) }))
    }

    func tint(in palette: Palette) -> Ink? {
        guard let tint else { return nil }
        let ink: Ink
        switch Self.glassTint(tint) {
        case let .srgb(r, g, b, a): ink = Ink(Double(r), Double(g), Double(b), Double(a))
        case let .themed(ref, token): ink = palette.ink(ref, token)
        }
        return colorAlpha.map { ink.opaque(Double($0)) } ?? ink
    }
}
