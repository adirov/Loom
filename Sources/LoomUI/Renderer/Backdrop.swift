import CLoomHost
import Foundation
import LoomCore
import LoomGeometry

struct Backdrop {
    static let levels: [Float] = LoomMaterialRule.variableBlurLevels(stops: LoomVariableBlurMask.gradientStops.map { ($0.location, $0.alpha) })

    let blur: Double
    let saturation: Double
    let brightness: Double
    let edge: Double?
    let fadesUp: Bool
    let tone: Ink
    let darken: Ink
    let tint: Ink
    let plate: Ink?

    var isBlurred: Bool { !GlassSetting.reducesTransparency }

    init(glass isDark: Bool, tint: Ink) {
        (blur, saturation, brightness) = isDark ? (5.5, 1.12, 0) : (5.5, 1.19, 0.055)
        (tone, darken, self.tint) = (isDark ? Ink(rgb: 0x606060, 0.4) : Ink(1, 1, 1, 0.365), .clear, tint)
        (edge, fadesUp, plate) = (nil, false, nil)
    }

    init(blur isDark: Bool, tint: Ink) {
        (blur, saturation, brightness) = (30, isDark ? 0.87 : 0.19, 0)
        (tone, darken, self.tint) = (isDark ? Ink(0.23, 0.23, 0.23, 0.46) : Ink(0.98, 0.98, 0.98, 0.795), .clear, tint)
        (edge, fadesUp, plate) = (nil, false, nil)
    }

    init?(_ value: Value, _ palette: Palette, blurLimit: CGFloat = LoomTrust.app.blurLimit) {
        guard value != .null, value.asString != "glass" else { return nil }
        if let plan = LoomBackdropPlan(value, limit: blurLimit) {
            (blur, saturation, brightness) = (Double(plan.blur), Double(plan.saturation), Double(plan.brightness))
            (edge, fadesUp, tone, darken, tint, plate) = (nil, false, .clear, .clear, .clear, nil)
            return
        }
        let fields = value.fields ?? [:]
        func number(_ name: String) -> Double? { fields[name]?.asFiniteDouble }
        guard let material = fields["material"]?.text, !material.isEmpty else { return nil }
        if material == "variableBlur" {
            blur = LoomMaterialRule.clampedBlur(number("blur") ?? number("radius"), fallback: 1, limit: Double(blurLimit))
            edge = number("edgeSize") ?? .infinity
            fadesUp = fields["fade"]?.text == "top"
            (saturation, brightness, tone, darken, tint, plate) = (1, 0, .clear, .clear, .clear, nil)
            return
        }
        let dark = LoomMaterialRule.isDark(fields["appearance"]?.text, themeDark: palette.isDark)
        guard let kind = LoomMaterialKind(rawValue: material) else { return nil }
        let spec = LoomMaterialRule.backdrop(for: kind, isDark: dark)
        let plain = spec.plainAlpha > 0 ? Ink(0, 0, 0, spec.plainAlpha) : .clear
        let solid = spec.solidRGB.map { Ink(rgb: $0) } ?? (dark == palette.isDark ? palette.ink(.token("elevatedBackground"), "card") : dark ? Ink(0.17, 0.17, 0.18) : Ink(1, 1, 1))
        tone = spec.toneRGB.map { Ink(rgb: $0, spec.toneAlpha) } ?? .clear
        darken = spec.darkenRGB.map { Ink(rgb: $0) } ?? .clear
        (blur, saturation, brightness, edge, fadesUp) = (spec.blur, spec.saturation, 0, nil, false)
        tint = fields["tint"].flatMap { $0 == .null ? nil : palette.ink(ColorRef($0), "clear") } ?? plain
        plate = solid.mixed(tint.opaque(1), tint.a).opaque(1)
    }
}

extension Canvas {
    func backdrop(_ look: Backdrop, _ rect: CGRect, _ radii: Radii) -> Bool {
        guard t.isStraight, !isFlat, look.isBlurred else { return false }
        let (r, c) = shaped(rect, radii), size = Double(rect.height)
        guard r.width > 0, r.height > 0, alpha > 0 else { return true }
        let edge = look.edge.map { min(size, max(1, $0)) * t.magnitude * (look.fadesUp ? -1 : 1) } ?? 0
        let shape = LoomBackdrop(blur: Float(look.blur * t.magnitude), saturation: Float(look.saturation), brightness: Float(look.brightness), edge: Float(edge),
                                 opacity: Float(alpha), tone: look.tone.packed, darken: look.darken.packed, tint: look.tint.packed)
        return loom_backdrop_paint(Float(r.left), Float(r.top), Float(r.width), Float(r.height), Float(c.tl), Float(c.tr), Float(c.br), Float(c.bl),
                                   shape, Backdrop.levels, Backdrop.levels.count)
    }
}
