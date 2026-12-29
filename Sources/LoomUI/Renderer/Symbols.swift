import CLoomHost
import Foundation
import LoomCore

struct SystemSymbol {
    struct Look: Hashable {
        let name: String
        let points: Double
        let weight: Double
        let scale: Double
        var fillsPixels = false
    }

    static let limit = 256
    let id: UInt32
    let size: CGSize

    init?(_ look: Look) {
        let made = loom_image_symbol(look.name, Float(look.points), Float(look.weight), Float(look.scale), look.fillsPixels)
        guard made.id != 0 else { return nil }
        (id, size) = (made.id, CGSize(width: Double(made.w), height: Double(made.h)))
    }
}

extension Images {
    func drawsSymbol(_ name: String) -> Bool { Self.isSymbol(name) && (holds(name) || systemSymbol(name, points: 16, weight: 400) != nil) }

    func systemSymbol(_ name: String, points: Double, weight: Double, scale: Double = 1, fillsPixels: Bool = false) -> SystemSymbol? {
        guard Self.isSymbol(name), name.utf8.count <= 128, !holds(name) else { return nil }
        return systemSymbol(SystemSymbol.Look(name: name, points: max(1, (points * 2).rounded() / 2), weight: weight, scale: scale, fillsPixels: fillsPixels))
    }

    func hasSystemSymbol(_ name: String) -> Bool {
        Self.isSymbol(name) && name.utf8.count <= 128 && systemSymbol(SystemSymbol.Look(name: name, points: 16, weight: 400, scale: 1)) != nil
    }

    private func systemSymbol(_ look: SystemSymbol.Look) -> SystemSymbol? {
        if let known = symbols[look] { return known }
        if symbols.count >= SystemSymbol.limit {
            symbols.values.forEach { if let symbol = $0 { loom_image_symbol_close(symbol.id) } }
            symbols.removeAll()
        }
        let made = SystemSymbol(look)
        symbols[look] = .some(made)
        return made
    }

    static func symbolWeight(_ e: Element) -> Double {
        Palette.weight(LoomSymbolStyle.style(from: e.style.symbol, isSymbol: true)?.weight ?? e.effectiveFont.weight ?? "regular")
    }

    func symbolSize(_ name: String, _ e: Element) -> CGSize? {
        guard let style = LoomSymbolStyle.style(from: e.style.symbol, isSymbol: Self.isSymbol(name)), style.size > 0 else { return nil }
        if let symbol = systemSymbol(name, points: Double(style.size), weight: Self.symbolWeight(e)) { return symbol.size }
        return size(name).flatMap(style.natural)
    }
}

extension Painter {
    func symbolPlace(_ e: Element, _ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii) -> (Canvas, CGRect, Radii) {
        guard let natural = images.symbolSize(name, e), rect.width > 0, rect.height > 0 else { return (c, rect, radii) }
        switch e.style.contentMode {
        case "":
            return (c, LoomSymbolStyle.drawRect(natural: natural, in: rect.size, shrinkOnly: true).offsetBy(dx: rect.minX, dy: rect.minY), radii)
        case "center":
            guard let art = images.size(name), let raster = LoomSymbolStyle.rasterSize(natural: natural, mode: e.style.contentMode, hasSliceOrNine: false, scale: CGFloat(GlassHost.scale)) else { return (c, rect, radii) }
            let k = Double(raster.width / art.width), x = Double(rect.midX), y = Double(rect.midY)
            var scaled = c
            scaled.t = Affine.translation(-x, -y).then(.scale(k, k)).then(.translation(x, y)).then(c.t)
            return (scaled, rect.insetBy(dx: (rect.width - rect.width / CGFloat(k)) / 2, dy: (rect.height - rect.height / CGFloat(k)) / 2), radii.map { $0 / k })
        default:
            return (c, rect, radii)
        }
    }

    func drawsSystemSymbol(_ e: Element, _ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, _ ink: Ink, blur: Double) -> Bool {
        let mode = e.style.contentMode, placement = LoomImagePlacement(mode) ?? .fit
        let set = Double(LoomSymbolStyle.style(from: e.style.symbol, isSymbol: Images.isSymbol(name))?.size ?? 0)
        let fillsPixels = set > 0 && !mode.isEmpty && placement.insets == nil
        guard let symbol = images.systemSymbol(name, points: set > 0 ? set : Double(min(rect.width, rect.height)) * 0.8, weight: Images.symbolWeight(e), scale: c.scale, fillsPixels: fillsPixels) else { return false }
        let scale = CGFloat(c.scale), pixels = CGSize(width: (symbol.size.width * scale).rounded(.up) / scale, height: (symbol.size.height * scale).rounded(.up) / scale)
        var target = rect, picture = rect
        if fillsPixels {
            picture = placement.rect(of: pixels, in: rect)
            if !placement.clips { target = picture }
        } else {
            let place = LoomSymbolStyle.drawRect(natural: symbol.size, in: rect.size, shrinkOnly: set > 0).offsetBy(dx: rect.minX, dy: rect.minY), k = place.width / symbol.size.width
            picture = CGRect(x: place.minX, y: place.maxY - pixels.height * k, width: pixels.width * k, height: pixels.height * k)
            target = picture
        }
        let corners = placement.clips && fillsPixels ? radii : Radii()
        return blur > 0 && c.blurred(symbol.id, target, picture: picture, radius: blur, time: 0, tint: ink) || c.image(symbol.id, target, picture: picture, corners, time: 0, tint: ink)
    }
}
