import LoomCore

typealias LoomBakedGlassFillKey = LoomBakedFillKey<CGColor>

enum LoomBakedGlass {
    static let pad = LoomBakedGlassKey.pad
    static let fillLimit = LoomBakedGlassKey.fillLimit
    static var cache: [LoomBakedGlassKey: CGImage] = [:]
    static var fills: [LoomBakedGlassFillKey: [CGFloat]] = [:]
    static var mixedFills = 0

    static func fill(_ spec: LoomGlassSpecPolicy, tint: CGColor?, card: CGColor) -> [CGFloat] {
        let key = LoomBakedGlassFillKey(tint: tint, tintAlpha: spec.tintAlpha, dark: spec.dark, card: card)
        if let known = fills[key] { return known }
        let mixed = LoomBakedGlassKey.fill(spec, tint: tint.flatMap(LoomTheme.srgbComponents), card: LoomTheme.srgbComponents(card))
        if fills.count >= fillLimit { fills.removeAll(keepingCapacity: true) }
        fills[key] = mixed
        mixedFills += 1
        return mixed
    }

    static func image(_ key: LoomBakedGlassKey) -> CGImage? {
        if let image = cache[key] { return image }
        let px = key.pixelSize
        guard px > 0,
              let ctx = CGContext(data: nil, width: px, height: px, bitsPerComponent: 8, bytesPerRow: 0, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.scaleBy(x: key.scale, y: key.scale)
        let rect = key.rect
        let path = CGPath(roundedRect: rect, cornerWidth: key.radius, cornerHeight: key.radius, transform: nil)
        let fill = CGColor.loomSRGB(red: key.fill[0], green: key.fill[1], blue: key.fill[2], alpha: key.fill[3])
        if key.shadow {
            ctx.saveGState()
            ctx.setShadow(offset: CGSize(width: 0, height: -LoomBakedGlassKey.shadowDrop), blur: LoomBakedGlassKey.shadowBlur, color: CGColor.loomSRGB(red: 0, green: 0, blue: 0, alpha: key.shadowAlpha))
            ctx.addPath(path)
            ctx.setFillColor(fill)
            ctx.fillPath()
            ctx.restoreGState()
        }
        ctx.addPath(path)
        ctx.setFillColor(fill)
        ctx.fillPath()
        if key.border {
            ctx.saveGState()
            ctx.addPath(path)
            ctx.clip()
            let inner = CGPath(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), cornerWidth: max(0, key.radius - 0.5), cornerHeight: max(0, key.radius - 0.5), transform: nil)
            ctx.addPath(inner)
            ctx.setLineWidth(1)
            ctx.replacePathWithStrokedPath()
            ctx.clip()
            let top = CGColor.loomSRGB(red: 1, green: 1, blue: 1, alpha: key.rimAlphas.top)
            let bottom = CGColor.loomSRGB(red: 1, green: 1, blue: 1, alpha: key.rimAlphas.bottom)
            if let g = CGGradient(colorsSpace: LoomRasterSpace.sRGB, colors: [top, bottom] as CFArray, locations: [0, 1]) {
                ctx.drawLinearGradient(g, start: CGPoint(x: 0, y: rect.maxY), end: CGPoint(x: 0, y: rect.minY), options: [])
            }
            ctx.restoreGState()
            ctx.addPath(CGPath(roundedRect: rect.insetBy(dx: -0.25, dy: -0.25), cornerWidth: key.radius + 0.25, cornerHeight: key.radius + 0.25, transform: nil))
            ctx.setLineWidth(0.5)
            let line = key.hairline
            ctx.setStrokeColor(CGColor.loomSRGB(red: line.white, green: line.white, blue: line.white, alpha: line.alpha))
            ctx.strokePath()
        }
        guard let image = ctx.makeImage() else { return nil }
        if cache.count >= fillLimit { cache.removeAll() }
        cache[key] = image
        return image
    }
}

extension LoomPageLayers {
    func applyBakedGlass(_ l: LoomLayer, _ s: LoomBackdropStyle, _ v: Value) {
        let spec = LoomGlassSpecPolicy(v, radius: s.cornerRadius, theme: theme), size = l.bounds.size
        let fill = LoomBakedGlass.fill(spec, tint: Self.glassTint(spec, theme: theme), card: theme.color(ColorRef(.string("card")), default: "card"))
        let key = LoomBakedGlassKey(spec, fill: fill, size: size, scale: scale)
        let surface = l.surfaceIfNeeded()
        let b = surface.baked ?? {
            let created = LoomBakedGlassLayer()
            created.anchorPoint = .zero
            surface.baked = created
            return created
        }()
        if b.superlayer !== l || l.sublayers?.first !== b { l.insertSublayer(b, at: 0) }
        let frame = CGRect(origin: .zero, size: size).insetBy(dx: -LoomBakedGlass.pad, dy: -LoomBakedGlass.pad)
        if b.frame != frame { b.frame = frame }
        shapeGlass(b, l, s.pathData, offset: LoomBakedGlass.pad)
        guard let image = LoomBakedGlass.image(key) else { return }
        if b.contents as CFTypeRef? !== image as CFTypeRef? {
            b.contents = image
            b.contentsScale = scale
            b.contentsCenter = key.contentsCenter
        }
    }

    func dropBakedGlass(_ l: LoomLayer) {
        guard let b = l.surface?.baked else { return }
        b.removeFromSuperlayer()
        l.surface?.baked = nil
    }
}
