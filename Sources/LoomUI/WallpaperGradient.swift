import LoomCore

extension LoomWallpaperLayer {
    func sourcePattern(_ name: String, source: LoomImageSource, size: CGSize, scale: CGFloat) -> CGImage? {
        pattern.load(name, from: source, size: size, scale: scale) { [weak self] in self?.redrawPattern() }
    }

    private func redrawPattern() {
        guard let args = pattern.args else { return }
        LoomLayerTransaction.still {
            LoomWallpaperBackground.applyPattern(self, image: pattern.image, size: args.size ?? LoomWallpaperBackground.pointSize(pattern.image, scale: contentsScale), tiled: args.tiled, blend: args.blend, opacity: args.opacity, fromBottom: args.fromBottom)
        }
    }
}

extension LoomWallpaperGradient {
    static func apply(_ layer: LoomWallpaperLayer, rgb: [[Float]], phase: Int, duration: Double) {
        let size: CGSize
        switch LoomWallpaperGradientPlan.update(bounds: layer.bounds.size, rgb: rgb, phase: phase, duration: duration,
                                                currentColors: layer.colors, currentSize: layer.pixelSize, currentPhase: layer.phase,
                                                reducesMotion: LoomStandardLibrary.reduceMotion) {
        case .ignore:
            return
        case let .animate(animatedSize, previous, next, duration):
            let images = morph(size: animatedSize, colors: rgb, from: previous, to: next, duration: duration)
            if !images.isEmpty {
                layer.phase = next
                layer.animateContents(images, duration: duration)
                return
            }
            size = animatedSize
        case let .still(stillSize, _):
            size = stillSize
        }
        layer.colors = rgb
        layer.pixelSize = size
        layer.phase = phase
        layer.contents = still(size: size, colors: rgb, phase: phase)
    }
}

extension LoomWallpaperBackground {
    static let device = CGColorSpaceCreateDeviceRGB()

    static func linearColors(top: CGColor, bottom: CGColor) -> ([CGColor], [NSNumber]?) {
        guard let from = bottom.converted(to: device, intent: .defaultIntent, options: nil)?.components, from.count == 4,
              let to = top.converted(to: device, intent: .defaultIntent, options: nil)?.components, to.count == 4 else {
            return ([bottom, top], nil)
        }
        let steps = ramp(from: from, to: to)
        let colors = steps.compactMap { CGColor(colorSpace: device, components: $0.components) }
        guard colors.count == steps.count else { return ([bottom, top], nil) }
        return (colors, steps.map { NSNumber(value: $0.location) })
    }

    static func applyLinear(_ layer: LoomWallpaperLayer, top: CGColor, bottom: CGColor, rotation: CGFloat, curve: LoomCurve? = nil) {
        let g: LoomWallpaperLinear
        if let existing = layer.linear {
            g = existing
        } else {
            g = LoomWallpaperLinear()
            layer.insertSublayer(g, at: 0)
        }
        LoomWallpaperFrame.set(g, layer.bounds, curve: curve)
        let key = LoomWallpaperBackground.linearKey(top: top.components ?? [], bottom: bottom.components ?? [], rotation: rotation, bounds: layer.bounds.size)
        guard key != g.key, layer.bounds.width > 0, layer.bounds.height > 0 else { return }
        g.key = key
        let (colors, locations) = linearColors(top: top, bottom: bottom)
        g.colors = colors
        g.locations = locations
        let (a, b) = LoomWallpaperLayout.points(size: layer.bounds.size, rotation: rotation)
        g.startPoint = a
        g.endPoint = b
    }

    static func applyPattern(_ layer: LoomWallpaperLayer, image: CGImage?, size: CGSize, tiled: Bool, blend: Bool, opacity: Float, fromBottom: Bool, curve: LoomCurve? = nil) {
        var parts = layer.tiles
        guard let image = image else {
            parts.forEach { $0.removeFromSuperlayer() }
            return
        }
        let rects = LoomWallpaperBackground.tileFrames(bounds: layer.bounds.size, image: size, tiled: tiled, fromBottom: fromBottom)
        while parts.count > rects.count { parts.removeLast().removeFromSuperlayer() }
        while parts.count < rects.count {
            let p = LoomWallpaperPart()
            p.contentsGravity = .resize
            layer.addSublayer(p)
            parts.append(p)
        }
        let filter: Any? = blend ? "softLightBlendMode" : nil
        for (p, r) in zip(parts, rects) {
            LoomWallpaperFrame.set(p, r, curve: curve)
            if (p.contents as AnyObject?) !== image { p.contents = image }
            if (p.compositingFilter as? String) != (filter as? String) { p.compositingFilter = filter }
            if p.opacity != opacity { p.opacity = opacity }
        }
    }
}

public func drawBg(_ backgroundMode: TableBackgroundMode, isDark: Bool, bubbled: Bool, rect: NSRect, in ctx: CGContext) {
    var drawing = LoomPictureDrawing(size: rect.size)
    drawing.drawBackground(backgroundMode, isDark: isDark, bubbled: bubbled)
    ctx.saveGState()
    drawing.draw(in: ctx)
    ctx.restoreGState()
}
