import Foundation
import LoomCore

package final class VectorPrepared {
    let paths: [CGPath?]
    let clips: [(path: CGPath?, evenOdd: Bool)]
    let gradients: [CGGradient?]
    let layering: VectorLayerPolicy
    let bytes: Int

    init(_ c: VectorContent) {
        var bytes = 0
        paths = c.nodes.map { n in
            bytes += Int(n.verbCount) * 40
            return n.group ? nil : LoomVectorRender.path(c, n)
        }
        var layering = VectorLayerPolicy(c)
        clips = c.clips.map { clip in
            let shapes = c.clipNodes[Int(clip.start)..<Int(clip.end)]
            var union: CGPath?
            for n in shapes {
                var t = c.transform(n.transform)
                let path = LoomVectorRender.path(c, n).copy(using: &t)
                if shapes.count == 1 { return (path, n.evenOdd) }
                guard let path else { continue }
                if #available(macOS 13, *) {
                    let normal = path.normalized(using: n.evenOdd ? .evenOdd : .winding)
                    union = union?.union(normal) ?? normal
                } else {
                    let m = union?.mutableCopy() ?? CGMutablePath()
                    m.addPath(path)
                    union = m
                    layering.layerable = false
                }
            }
            return (union ?? CGMutablePath(), false)
        }
        self.gradients = c.gradients.map { LoomVectorRender.gradient($0.offsets, $0.colors) }
        self.layering = layering
        self.bytes = bytes
    }
}

extension LoomVectorRender {
    static func path(_ c: VectorContent, _ n: VectorNode) -> CGPath {
        let path = CGMutablePath()
        c.steps(n) { verb, points in
            func point(_ i: Int) -> CGPoint { CGPoint(x: points[i].x, y: points[i].y) }
            switch verb {
            case .move: path.move(to: point(0))
            case .line: path.addLine(to: point(0))
            case .quad: path.addQuadCurve(to: point(1), control: point(0))
            case .cubic: path.addCurve(to: point(2), control1: point(0), control2: point(1))
            case .close: path.closeSubpath()
            }
        }
        return path
    }

    static func gradient(_ offsets: [Float], _ colors: [UInt32]) -> CGGradient? {
        var comps: [CGFloat] = []
        comps.reserveCapacity(colors.count * 4)
        for c in colors {
            comps += [CGFloat(c >> 24) / 255, CGFloat((c >> 16) & 0xff) / 255, CGFloat((c >> 8) & 0xff) / 255, CGFloat(c & 0xff) / 255]
        }
        return CGGradient(colorSpace: srgb, colorComponents: comps, locations: offsets.map { CGFloat($0) }, count: colors.count)
    }

    static func render(_ v: LoomVector, _ p: VectorPrepared, width pw: Int, height ph: Int, size: CGSize, current: CGColor, tint: CGColor?) -> CGImage? {
        guard let bitmap = LoomBitmap(width: pw, height: ph, space: LoomRasterSpace.sRGB) else { return nil }
        let ctx = bitmap.context
        ctx.scaleBy(x: CGFloat(pw) / size.width, y: CGFloat(ph) / size.height)
        ctx.translateBy(x: 0, y: size.height)
        ctx.scaleBy(x: 1, y: -1)
        draw(v, p, in: ctx, rect: CGRect(origin: .zero, size: size), current: current, tint: tint)
        return bitmap.makeImage()
    }

    static func draw(_ v: LoomVector, _ p: VectorPrepared, in ctx: CGContext, rect: CGRect, current: CGColor, tint: CGColor?) {
        let c = v.content
        ctx.saveGState()
        ctx.clip(to: rect)
        if tint != nil { ctx.beginTransparencyLayer(auxiliaryInfo: nil) }
        ctx.saveGState()
        ctx.translateBy(x: rect.minX, y: rect.minY)
        ctx.concatenate(c.fit(rect.size))
        var drawer = Drawer(c: c, p: p, ctx: ctx, current: current)
        drawer.range(0, c.nodes.count)
        ctx.restoreGState()
        if let tint = tint {
            ctx.setBlendMode(.sourceIn)
            ctx.setFillColor(tint)
            ctx.fill(rect)
            ctx.endTransparencyLayer()
        }
        ctx.restoreGState()
    }

    struct Drawer {
        let c: VectorContent
        let p: VectorPrepared
        let ctx: CGContext
        let current: CGColor
        var effects = VectorEffectBudget()

        func clip(_ index: Int32, node: Int) {
            guard var m = c.clipTransform(index, of: node) else { ctx.clip(to: .zero); return }
            guard let path = p.clips[Int(index)].path?.copy(using: &m), !path.isEmpty else { ctx.clip(to: .zero); return }
            ctx.addPath(path)
            ctx.clip(using: p.clips[Int(index)].evenOdd ? .evenOdd : .winding)
        }

        mutating func range(_ from: Int, _ to: Int) {
            var i = from
            while i < to {
                let n = c.nodes[i]
                ctx.saveGState()
                ctx.concatenate(c.transform(n.transform))
                if n.clip >= 0 { clip(n.clip, node: i) }
                let painted = n.effect >= 0 && effect(c.effects[Int(n.effect)], opacity: n.opacity, i + 1, Int(n.end))
                if n.group && !painted {
                    if n.opacity < 1 { ctx.setAlpha(CGFloat(n.opacity)); ctx.beginTransparencyLayer(auxiliaryInfo: nil) }
                    range(i + 1, Int(n.end))
                    if n.opacity < 1 { ctx.endTransparencyLayer() }
                } else if !painted, let path = p.paths[i] { shape(n, path) }
                ctx.restoreGState()
                i = n.group || painted ? Int(n.end) : i + 1
            }
        }

        func painted(_ from: Int, _ to: Int, at place: CGAffineTransform) -> CGRect {
            var box = CGRect.null, i = from
            while i < to {
                let n = c.nodes[i], at = c.transform(n.transform).concatenating(place)
                var own = CGRect.null
                if n.group {
                    own = painted(i + 1, Int(n.end), at: at)
                    if n.effect >= 0, !own.isNull {
                        let reach = -CGFloat(c.effects[Int(n.effect)].reach(at: at))
                        own = own.insetBy(dx: reach, dy: reach)
                    }
                } else if let path = p.paths[i] {
                    let edge = n.stroke.isNone ? 0 : CGFloat(n.strokeWidth) / 2 * max(1.5, n.join == 0 ? CGFloat(n.miter) : 1)
                    own = path.boundingBoxOfPath.insetBy(dx: -edge, dy: -edge).applying(at)
                }
                box = box.union(own)
                i = n.group ? Int(n.end) : i + 1
            }
            return box
        }

        mutating func effect(_ effect: VectorEffect, opacity: Float, _ from: Int, _ to: Int) -> Bool {
            let place = ctx.userSpaceToDeviceSpaceTransform, reach = -CGFloat(effect.reach(at: place))
            let shown = ctx.boundingBoxOfClipPath.applying(place).insetBy(dx: reach, dy: reach)
            let content = painted(from, to, at: place).insetBy(dx: reach, dy: reach).intersection(shown)
            guard !content.isEmpty else { return true }
            let area = content.integral
            guard area.width > 0, area.height > 0, area.width <= 16_384, area.height <= 16_384 else { return false }
            let width = Int(area.width), height = Int(area.height)
            guard effects.spend(effect, width: width, height: height), let layer = LoomBitmap(width: width, height: height, space: LoomRasterSpace.sRGB) else { return false }
            layer.context.translateBy(x: -area.minX, y: -area.minY)
            layer.context.concatenate(place)
            var inner = Drawer(c: c, p: p, ctx: layer.context, current: current, effects: effects)
            inner.range(from, to)
            effects = inner.effects
            guard let plain = layer.makeImage(), let data = plain.dataProvider?.data as Data?, data.count >= plain.bytesPerRow * height else { return false }
            var bgra: [UInt8] = []
            bgra.reserveCapacity(width * height * 4)
            for row in 0..<height { bgra += data[(data.startIndex + row * plain.bytesPerRow)..<(data.startIndex + row * plain.bytesPerRow + width * 4)] }
            guard var pixels = VectorEffectPixels(bgra: bgra, width: width, height: height) else { return false }
            bgra = []
            pixels.apply(effect, at: CGAffineTransform(a: place.a, b: -place.b, c: place.c, d: -place.d, tx: 0, ty: 0))
            guard let provider = CGDataProvider(data: Data(pixels.bgra) as CFData),
                  let image = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB,
                                      bitmapInfo: CGBitmapInfo(rawValue: LoomBitmap.bgra), provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent) else { return false }
            ctx.saveGState()
            ctx.concatenate(place.inverted())
            ctx.setAlpha(CGFloat(opacity))
            ctx.interpolationQuality = .none
            ctx.draw(image, in: area)
            ctx.restoreGState()
            return true
        }

        func shape(_ n: VectorNode, _ path: CGPath) {
            let layered = n.opacity < 1 && !n.fill.isNone && !n.stroke.isNone
            let alpha = layered ? 1 : CGFloat(n.opacity)
            if layered { ctx.setAlpha(CGFloat(n.opacity)); ctx.beginTransparencyLayer(auxiliaryInfo: nil) }
            let box = path.boundingBoxOfPath
            let rule: CGPathFillRule = n.evenOdd ? .evenOdd : .winding
            switch n.fill {
            case .none: break
            case let .color(col):
                ctx.addPath(path)
                ctx.setFillColor(LoomVectorRender.color(col, alpha: alpha * CGFloat(n.fillOpacity)))
                ctx.fillPath(using: rule)
            case .current:
                ctx.addPath(path)
                ctx.setFillColor(current.copy(alpha: current.alpha * alpha * CGFloat(n.fillOpacity)) ?? current)
                ctx.fillPath(using: rule)
            case let .gradient(g):
                ctx.saveGState()
                ctx.addPath(path)
                ctx.clip(using: rule)
                ctx.setAlpha(alpha * CGFloat(n.fillOpacity))
                gradient(Int(g), box: box)
                ctx.restoreGState()
            }
            if n.isStroked {
                ctx.setLineWidth(CGFloat(n.strokeWidth))
                ctx.setLineCap([CGLineCap.butt, .round, .square][Int(n.cap)])
                ctx.setLineJoin([CGLineJoin.miter, .round, .bevel][Int(n.join)])
                ctx.setMiterLimit(CGFloat(n.miter))
                if n.dashCount > 0 {
                    ctx.setLineDash(phase: CGFloat(n.dashOffset), lengths: c.dashes[Int(n.dashStart)..<Int(n.dashStart + n.dashCount)].map { CGFloat($0) })
                }
                switch n.stroke {
                case .none: break
                case let .color(col):
                    ctx.addPath(path)
                    ctx.setStrokeColor(LoomVectorRender.color(col, alpha: alpha * CGFloat(n.strokeOpacity)))
                    ctx.strokePath()
                case .current:
                    ctx.addPath(path)
                    ctx.setStrokeColor(current.copy(alpha: current.alpha * alpha * CGFloat(n.strokeOpacity)) ?? current)
                    ctx.strokePath()
                case let .gradient(g):
                    ctx.saveGState()
                    ctx.addPath(path)
                    ctx.replacePathWithStrokedPath()
                    ctx.clip()
                    ctx.setAlpha(alpha * CGFloat(n.strokeOpacity))
                    gradient(Int(g), box: box)
                    ctx.restoreGState()
                }
            }
            if layered { ctx.endTransparencyLayer() }
        }

        func gradient(_ index: Int, box: CGRect) {
            let g = c.gradients[index]
            guard let cg = p.gradients[index] else { return }
            ctx.saveGState()
            defer { ctx.restoreGState() }
            guard let placed = c.gradientTransform(g, box: { box }) else { return }
            ctx.concatenate(placed)
            let k = g.coords.map { CGFloat($0) }
            let extend: CGGradientDrawingOptions = [.drawsBeforeStartLocation, .drawsAfterEndLocation]
            if g.spread == 0 {
                if g.radial {
                    ctx.drawRadialGradient(cg, startCenter: CGPoint(x: k[3], y: k[4]), startRadius: k[5], endCenter: CGPoint(x: k[0], y: k[1]), endRadius: k[2], options: extend)
                } else {
                    ctx.drawLinearGradient(cg, start: CGPoint(x: k[0], y: k[1]), end: CGPoint(x: k[2], y: k[3]), options: extend)
                }
                return
            }
            guard let spread = VectorGradientSpread(g, covering: ctx.boundingBoxOfClipPath), let repeated = LoomVectorRender.gradient(spread.offsets, spread.colors) else { return }
            if g.radial {
                ctx.drawRadialGradient(repeated, startCenter: spread.start, startRadius: 0, endCenter: spread.end, endRadius: spread.radius, options: extend)
            } else {
                ctx.drawLinearGradient(repeated, start: spread.start, end: spread.end, options: extend)
            }
        }
    }
}

struct VectorLayerBuilder {
    let c: VectorContent
    let p: VectorPrepared
    let bounds: CGRect
    let current: CGColor
    let tint: CGColor?
    let lineCap: String
    let lineJoin: String
    let dash: Value
    var strokes: [VectorShapeLayer] = []
    var ink = VectorInk()
    var count = 0
    var failed = false

    func tinted(_ color: CGColor) -> CGColor {
        guard let tint = tint else { return color }
        return tint.copy(alpha: tint.alpha * color.alpha) ?? tint
    }

    func paintColor(_ paint: VectorPaint, alpha: CGFloat) -> CGColor? {
        switch paint {
        case .none, .gradient: return nil
        case let .color(c): return tinted(LoomVectorRender.color(c, alpha: alpha))
        case .current: return current.copy(alpha: current.alpha * alpha).map(tinted)
        }
    }

    func clipMask(_ index: Int32, _ t: CGAffineTransform) -> VectorShapeLayer? {
        var m = c.transform(c.clips[Int(index)].transform).concatenating(t)
        return LoomVectorLayerTools.makeShape(bounds: bounds, path: p.clips[Int(index)].path?.copy(using: &m), fillColor: LoomTheme.rgb(0), evenOdd: p.clips[Int(index)].evenOdd)
    }

    mutating func build(into root: LoomVectorLayer, fit: CGAffineTransform) -> Bool {
        walk(0, c.nodes.count, parent: root, m: fit)
        return !failed
    }

    mutating func walk(_ from: Int, _ to: Int, parent: LoomHostLayer, m: CGAffineTransform) {
        var i = from
        while i < to, !failed {
            let n = c.nodes[i]
            let t = c.transform(n.transform).concatenating(m)
            if n.group {
                let target = n.opacity < 1 || n.clip >= 0 ? group(n, t, in: parent) : parent
                walk(i + 1, Int(n.end), parent: target, m: t)
                i = Int(n.end)
                continue
            }
            if let path = p.paths[i] { shape(n, path, t, parent) }
            i += 1
        }
    }

    private mutating func group(_ n: VectorNode, _ t: CGAffineTransform, in parent: LoomHostLayer) -> LoomHostLayer {
        let g = LoomVectorLayerTools.makePlain(bounds: bounds)
        g.opacity = n.opacity
        if n.clip >= 0 {
            g.mask = clipMask(n.clip, t)
            count += 1
        }
        LoomVectorLayerTools.addSublayer(g, to: parent)
        count += 1
        return g
    }

    mutating func shape(_ n: VectorNode, _ userPath: CGPath, _ t: CGAffineTransform, _ parent: LoomHostLayer) {
        var tt = t
        guard let path = userPath.copy(using: &tt) else { return }
        var target = parent
        var alpha = CGFloat(n.opacity)
        if n.clip >= 0 || (n.opacity < 1 && !n.fill.isNone && !n.stroke.isNone) {
            target = group(n, t, in: parent)
            alpha = 1
        }
        let box = userPath.boundingBoxOfPath
        let outline = path.boundingBoxOfPath
        if !n.fill.isNone {
            ink.add(fill: outline)
            let a = alpha * CGFloat(n.fillOpacity)
            if let col = paintColor(n.fill, alpha: a) {
                let l = LoomVectorLayerTools.makeShape(bounds: bounds, path: path, fillColor: col, evenOdd: n.evenOdd)
                LoomVectorLayerTools.addSublayer(l, to: target)
                count += 1
            } else if case let .gradient(g) = n.fill {
                let mask = LoomVectorLayerTools.makeShape(bounds: bounds, path: path, fillColor: LoomTheme.rgb(0), evenOdd: n.evenOdd)
                gradient(Int(g), user: box, t: t, extent: outline, mask: mask, alpha: a, into: target)
            }
        }
        if n.isStroked {
            guard let style = VectorStrokeStyle(n, in: c, transform: t, dash: LoomSurfaceValues.dashPattern(dash), dashPhase: LoomSurfaceValues.number(dash, "phase", default: 0)) else { failed = true; return }
            let a = alpha * CGFloat(n.strokeOpacity)
            let made = LoomVectorLayerTools.makeStroke(
                bounds: bounds,
                path: path,
                width: style.width,
                cap: Int(n.cap),
                join: Int(n.join),
                overrideCap: lineCap,
                overrideJoin: lineJoin,
                miterLimit: style.miterLimit,
                dash: style.dash,
                dashPhase: style.dashPhase
            )
            let l = made.layer
            strokes.append(l)
            ink.add(stroke: outline, reach: style.reach(mitered: made.isMiterJoin))
            if let col = paintColor(n.stroke, alpha: a) {
                l.strokeColor = col
                LoomVectorLayerTools.addSublayer(l, to: target)
                count += 1
            } else if case let .gradient(g) = n.stroke {
                l.strokeColor = LoomTheme.rgb(0)
                let extent = LoomVectorLayerTools.strokeExtent(path: path, layer: l)
                gradient(Int(g), user: box, t: t, extent: extent, mask: l, alpha: a, into: target)
            }
        }
    }

    mutating func gradient(_ index: Int, user box: CGRect, t: CGAffineTransform, extent: CGRect, mask: VectorShapeLayer, alpha: CGFloat, into target: LoomHostLayer) {
        let g = c.gradients[index]
        guard let place = VectorGradientPlacement(g, in: c, box: box, extent: extent, transform: t) else { return }
        let layer = LoomVectorLayerTools.makeGradient(
            bounds: place.bounds,
            transform: place.transform,
            colors: g.colors.map { tinted(LoomVectorRender.color($0)) },
            offsets: g.offsets,
            radial: g.radial,
            start: place.start,
            end: place.end
        )
        let holder = LoomVectorLayerTools.makePlain(bounds: bounds)
        holder.opacity = Float(alpha)
        holder.mask = mask
        LoomVectorLayerTools.addSublayer(layer, to: holder)
        LoomVectorLayerTools.addSublayer(holder, to: target)
        count += 3
    }
}

extension Renderer {
    func vectorLayers(_ host: LoomVectorLayer, on l: LoomLayer, vector v: LoomVector, style s: ElementStyle, resized: Bool, key: VectorRasterKey, current: CGColor, tint: CGColor?) -> Bool {
        let prepared = LoomVectorRender.prepared(v)
        guard prepared.layering.usesLayers(s) else { return false }
        let style = VectorLayerPolicy.strokeStyle(s)
        if host.drawn.rebuildsLayers(for: key, strokeStyle: style, shown: host.builtLayers, resized: resized) {
            host.clear()
            host.contents = nil
            var b = VectorLayerBuilder(c: v.content, p: prepared, bounds: host.bounds, current: current, tint: tint, lineCap: s.lineCap, lineJoin: s.lineJoin, dash: s.dash)
            guard b.build(into: host, fit: v.content.fit(host.bounds.size)) else { host.clear(); return false }
            host.builtLayers = true
            host.masksToBounds = b.ink.overflows(host.bounds)
            host.strokeLayers = b.strokes
            host.layerCount = b.count
            host.drawn.showLayers(for: key, strokeStyle: style)
        }
        applyVectorStroke(host, s, l)
        return true
    }

    private func applyVectorStroke(_ host: LoomVectorLayer, _ s: ElementStyle, _ l: LoomLayer) {
        guard s.stroke != .null || LoomVectorLayerTools.hasTrimmedStroke(host) else { return }
        let trim = StrokeTrim(s.stroke), start = CGFloat(trim.start), end = CGFloat(trim.end)
        let curve = l.animating && l.curve != nil && !l.geometryOnly ? l.curve : nil
        LoomVectorLayerTools.applyStrokeTrim(on: host.strokeLayers, start: start, end: end, curve: curve)
    }
}
