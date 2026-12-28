import CLoomHost
import Foundation
import LoomCore
import LoomGeometry

extension Affine {
    var isUniform: Bool { LoomVectorGeometry.uniformScale(a: a, b: b, c: c, d: d) != nil }

    fileprivate var linear: CGAffineTransform { CGAffineTransform(a: a, b: b, c: c, d: d, tx: 0, ty: 0) }
    fileprivate var matrix: LoomMatrix { LoomMatrix(a: Float(a), b: Float(b), c: Float(c), d: Float(d), tx: Float(tx), ty: Float(ty)) }
}

extension VectorContent {
    func needsPicture(at t: Affine, tinted: Bool, stroke: VectorStroke? = nil) -> Bool {
        needsPicture(0, nodes.count, at: t, tinted: tinted, stroke: stroke)
    }

    private func needsPicture(_ from: Int, _ to: Int, at t: Affine, tinted: Bool, stroke: VectorStroke?) -> Bool {
        var i = from
        while i < to {
            let n = nodes[i], index = i
            i = n.group ? Int(n.end) : i + 1
            if clipsAll(n) { continue }
            if n.effect >= 0 { return true }
            let at = affine(n.transform).then(t)
            if n.clip >= 0 {
                let clip = clips[Int(n.clip)]
                guard let placed = placedClip(clip, for: index, at: at), cutout(clip, placed.area, index, at: at, tinted: tinted) == nil else { continue }
                if !clipContains(placed.area, for: index, at: at) { return true }
            }
            if n.opacity < 1, overlaps(index, at: at, stroke: stroke) { return true }
            if n.group ? needsPicture(index + 1, i, at: at, tinted: tinted, stroke: stroke) : needsPicture(n, at: at, tinted: tinted) { return true }
        }
        return false
    }

    private func needsPicture(_ n: VectorNode, at t: Affine, tinted: Bool) -> Bool {
        if n.isStroked, !t.isUniform { return true }
        return [n.fill, n.isStroked ? n.stroke : .none].contains { paint in
            guard case let .gradient(index) = paint else { return false }
            let g = gradients[Int(index)]
            if tinted { return g.colors.contains { $0 & 0xff < 0xff } }
            if g.radial || g.spread != 0 { return true }
            guard let place = placement(g, on: n)?.then(t) else { return false }
            let dx = Double(g.coords[2] - g.coords[0]), dy = Double(g.coords[3] - g.coords[1])
            let along = (x: place.a * dx + place.c * dy, y: place.b * dx + place.d * dy)
            let across = (x: place.c * dx - place.a * dy, y: place.d * dx - place.b * dy)
            return abs(along.x * across.x + along.y * across.y) > 1e-4 * hypot(along.x, along.y) * hypot(across.x, across.y)
        }
    }

    private func overlaps(_ index: Int, at t: Affine, stroke: VectorStroke?) -> Bool {
        var areas = VectorPaintAreas()
        func visit(_ index: Int, _ t: Affine) -> Bool {
            let n = nodes[index]
            if n.group {
                var child = index + 1
                while child < Int(n.end) {
                    if visit(child, affine(nodes[child].transform).then(t)) { return true }
                    child = Int(nodes[child].end)
                }
                return false
            }
            guard !n.fill.isNone || n.isStroked else { return false }
            if !n.fill.isNone, n.isStroked { return true }
            let reach = strokeReach(n, at: t, stroke)
            let area = pathBounds(n, at: t).insetBy(dx: -reach, dy: -reach)
            return areas.intersectsPreviousOrAppend(area)
        }
        return visit(index, t)
    }

    private func strokeReach(_ n: VectorNode, at t: Affine, _ stroke: VectorStroke?) -> Double {
        guard n.isStroked else { return 0 }
        let join = stroke?.join(n) ?? UInt32(n.join)
        let width = stroke?.lineWidth.map { $0 * (stroke?.unit ?? 1) } ?? Double(n.strokeWidth) * t.magnitude
        return LoomVectorGeometry.strokeReach(width: width, miterLimit: Double(n.miter), mitered: join == 0)
    }

    fileprivate func paintedArea(_ index: Int, at t: Affine, stroke: VectorStroke?) -> CGRect {
        let n = nodes[index]
        guard n.group else {
            let edge = strokeReach(n, at: t, stroke)
            return pathBounds(n, at: t).insetBy(dx: -edge, dy: -edge)
        }
        var area = CGRect.null, child = index + 1
        while child < Int(n.end) {
            area = area.union(paintedArea(child, at: affine(nodes[child].transform).then(t), stroke: stroke))
            child = Int(nodes[child].end)
        }
        guard n.effect >= 0, !area.isNull else { return area }
        let reach = -CGFloat(effects[Int(n.effect)].reach(at: t.linear))
        return area.insetBy(dx: reach, dy: reach)
    }

    private func effectReach(_ index: Int, at t: Affine) -> Double {
        let n = nodes[index]
        guard n.group else { return 0 }
        var inner = 0.0, child = index + 1
        while child < Int(n.end) {
            inner = max(inner, effectReach(child, at: affine(nodes[child].transform).then(t)))
            child = Int(nodes[child].end)
        }
        return inner + (n.effect >= 0 ? Double(effects[Int(n.effect)].reach(at: t.linear)) : 0)
    }

    fileprivate func effectMargin(around frame: CGRect, at t: Affine) -> Int {
        var margin = 0.0, child = 0
        func visit(_ index: Int, _ at: Affine) {
            let n = nodes[index]
            guard n.group else { return }
            guard n.effect < 0 else {
                let area = paintedArea(index, at: at, stroke: nil)
                guard !area.isNull else { return }
                let across = max(frame.minX - area.minX, area.maxX - frame.maxX), down = max(frame.minY - area.minY, area.maxY - frame.maxY)
                margin = max(margin, min(effectReach(index, at: at), Double(max(across, down))))
                return
            }
            var child = index + 1
            while child < Int(n.end) {
                visit(child, affine(nodes[child].transform).then(at))
                child = Int(nodes[child].end)
            }
        }
        while child < nodes.count {
            visit(child, affine(nodes[child].transform).then(t))
            child = Int(nodes[child].end)
        }
        return PictureFrame.margin(margin, around: frame.size)
    }

    func placement(_ g: VectorGradient, on n: VectorNode) -> Affine? {
        gradientTransform(g) { box(n) }.map { Affine($0) }
    }
}

struct PictureFrame {
    static let side = 4096.0, pixels = Double(1 << 23), steps = 4.0

    static func margin(_ wanted: Double, around size: CGSize) -> Int {
        let width = Double(size.width), height = Double(size.height), longer = max(width, height)
        let half = (width + height) / 2, room = Double(VectorEffectBudget.largestGroup) - width * height
        guard wanted > 0, room > 0 else { return 0 }
        let fitting = ((half * half + room).squareRoot() - half) / 2
        return Int(min(wanted.rounded(.up), max(64, longer), fitting, (side - longer) / 2))
    }

    let width, height: Int
    let rect: CGRect
    let place: Affine

    init?(_ area: Area, scale: Double) {
        guard area.width > 0, area.height > 0, area.width.isFinite, area.height.isFinite else { return nil }
        let k = min(scale, (Self.side - 1) / max(area.width, area.height), (Self.pixels / (area.width * area.height)).squareRoot())
        let x = (area.left * k * Self.steps).rounded() / Self.steps, y = (area.top * k * Self.steps).rounded() / Self.steps
        let left = x.rounded(.down), top = y.rounded(.down)
        width = max(1, Int((x + area.width * k - left - 0.01).rounded(.up)))
        height = max(1, Int((y + area.height * k - top - 0.01).rounded(.up)))
        rect = CGRect(x: left / k, y: top / k, width: Double(width) / k, height: Double(height) / k)
        place = Affine.scale(k, k).then(.translation(x - area.left * k - left, y - area.top * k - top))
    }
}

private final class VectorEffectMargin {
    let place: Affine
    let width, height, margin: Int

    init(_ content: VectorContent, width: Int, height: Int, at place: Affine) {
        (self.place, self.width, self.height) = (place, width, height)
        margin = content.effectMargin(around: CGRect(x: 0, y: 0, width: width, height: height), at: place)
    }
}

extension LoomVector {
    fileprivate func effectMargin(width: Int, height: Int, at place: Affine) -> Int {
        guard !content.effects.isEmpty else { return 0 }
        if let last = renderCache as? VectorEffectMargin, last.width == width, last.height == height, last.place == place { return last.margin }
        let next = VectorEffectMargin(content, width: width, height: height, at: place)
        renderCache = next
        return next.margin
    }
}

private struct VectorPicture {
    let c: VectorContent
    let current: Ink
    let stroke: VectorStroke?
    let unit: Double
    let size: (width: Int, height: Int)
    var effects = VectorEffectBudget()

    mutating func nodes(_ from: Int, _ to: Int, at t: Affine) {
        var i = from
        while i < to {
            let n = c.nodes[i], index = i
            i = n.group ? Int(n.end) : i + 1
            let at = c.affine(n.transform).then(t), clipped = n.clip >= 0
            if clipped {
                let clip = c.clips[Int(n.clip)]
                guard let (area, placement) = c.placedClip(clip, for: index, at: at) else { continue }
                if let cutout = c.cutout(clip, area, index, at: at, tinted: false) {
                    shape(cutout.shape, at: c.affine(cutout.shape.transform).then(placement),
                          opacity: Double(n.opacity) * cutout.opacity)
                    continue
                }
                traceClip(clip, at: placement)
            }
            let fades = n.opacity < 1 && (n.group || (!n.fill.isNone && n.isStroked))
            if fades || clipped { loom_drawing_open_group(fades ? n.opacity : 1, clipped) }
            if n.effect >= 0 {
                painted(index, at: at)
            } else if n.group { nodes(index + 1, i, at: at) } else { shape(n, at: at, opacity: fades ? 1 : Double(n.opacity)) }
            if fades || clipped { loom_drawing_close_group() }
        }
    }

    private mutating func painted(_ index: Int, at t: Affine) {
        let n = c.nodes[index], effect = c.effects[Int(n.effect)]
        let whole = CGRect(x: 0, y: 0, width: size.width, height: size.height)
        let shown = c.paintedArea(index, at: t, stroke: stroke).insetBy(dx: -1, dy: -1).integral.intersection(whole)
        guard shown.width > 0, shown.height > 0, shown.minX >= 0, shown.minY >= 0, shown.maxX <= whole.maxX, shown.maxY <= whole.maxY else { return }
        let width = Int(shown.width), height = Int(shown.height)
        guard effects.spend(effect, width: width, height: height, picture: size.width * size.height) else {
            nodes(index + 1, Int(n.end), at: t)
            return
        }
        loom_drawing_open_group(1, false)
        defer { loom_drawing_close_group() }
        nodes(index + 1, Int(n.end), at: t)
        let area = LoomDrawingArea(x: UInt32(shown.minX), y: UInt32(shown.minY), width: UInt32(width), height: UInt32(height))
        var bgra = [UInt8](repeating: 0, count: width * height * 4)
        guard loom_drawing_group_copy(area, &bgra, bgra.count), var pixels = VectorEffectPixels(bgra: bgra, width: width, height: height) else { return }
        bgra = []
        pixels.apply(effect, at: t.linear)
        _ = loom_drawing_group_put(area, &pixels.bgra, pixels.bgra.count)
    }

    private func traceClip(_ clip: VectorClip, at placement: Affine) {
        for outline in c.clipNodes[Int(clip.start)..<Int(clip.end)] {
            trace(outline, at: c.affine(outline.transform).then(placement))
            loom_drawing_clip(outline.evenOdd)
        }
    }

    private func trace(_ n: VectorNode, at t: Affine) {
        loom_drawing_place(t.matrix)
        loom_path_begin()
        Canvas().trace(c, n)
    }

    private func shape(_ n: VectorNode, at t: Affine, opacity: Double) {
        if let ink = paint(n.fill, on: n, opacity: opacity * Double(n.fillOpacity)) {
            trace(n, at: t)
            loom_drawing_fill(ink.packed, n.evenOdd)
        }
        if n.isStroked, stroke?.lineWidth != 0, let ink = paint(n.stroke, on: n, opacity: opacity * Double(n.strokeOpacity)) {
            loom_drawing_place(t.matrix)
            loom_path_begin()
            Canvas().traceStroke(c, n, stroke, unit: unit / t.magnitude)
            let width = stroke?.lineWidth.map { Float($0 * unit / t.magnitude) } ?? n.strokeWidth
            let offset = stroke?.dash == nil && stroke?.dashPhase == nil ? n.dashOffset : 0
            loom_drawing_stroke(ink.packed, LoomStroke(width: width, miter: n.miter, offset: offset,
                                                       cap: stroke?.cap(n) ?? UInt32(n.cap), join: stroke?.join(n) ?? UInt32(n.join)))
        }
    }

    private func paint(_ paint: VectorPaint, on n: VectorNode, opacity: Double) -> Ink? {
        switch paint {
        case .none: return nil
        case let .color(v): return Ink(rgba: v).faded(opacity)
        case .current: return current.faded(opacity)
        case let .gradient(index):
            let g = c.gradients[Int(index)], k = g.coords
            guard let place = c.placement(g, on: n) else { return nil }
            loom_gradient(0)
            for (at, color) in zip(g.offsets, g.colors) { loom_gradient_stop(at, color) }
            loom_drawing_shade(g.radial
                ? LoomShade(matrix: place.matrix, from_x: k[3], from_y: k[4], from_radius: k[5], to_x: k[0], to_y: k[1], to_radius: k[2], spread: UInt32(g.spread), radial: true)
                : LoomShade(matrix: place.matrix, from_x: k[0], from_y: k[1], from_radius: 0, to_x: k[2], to_y: k[3], to_radius: 0, spread: UInt32(g.spread), radial: false))
            return Ink(0, 0, 0, opacity)
        }
    }
}

extension Canvas {
    func picture(_ v: LoomVector, _ rect: CGRect, at place: Affine, current: Ink, tint: Ink?, stroke: VectorStroke?) -> Bool {
        guard let frame = PictureFrame(t.area(rect), scale: scale) else { return true }
        let inside = place.then(frame.place)
        let margin = v.effectMargin(width: frame.width, height: frame.height, at: inside)
        let shift = Affine.translation(Double(margin), Double(margin)), at = inside.then(shift)
        let width = frame.width + 2 * margin, height = frame.height + 2 * margin
        var key = Hasher()
        key.combine(v.digest)
        key.combine([at.a, at.b, at.c, at.d, at.tx, at.ty].map(Float.init))
        key.combine([UInt32(width), UInt32(height), current.packed, tint?.packed ?? 0])
        key.combine(stroke?.trim.start)
        key.combine(stroke?.trim.end)
        key.combine(stroke?.capOverride)
        key.combine(stroke?.joinOverride)
        key.combine(stroke?.dash)
        key.combine(stroke?.dashPhase)
        key.combine(stroke?.lineWidth)
        key.combine(stroke?.unit)
        let id = UInt64(bitPattern: Int64(key.finalize()))
        var flat = self
        flat.t = Affine()
        let edge = CGFloat(margin) * frame.rect.width / CGFloat(frame.width)
        let whole = Area(frame.rect.insetBy(dx: -edge, dy: -edge)), (area, radii) = flat.shaped(frame.rect, Radii())
        func paint() -> Bool {
            loom_drawing_paint(id, Float(area.left), Float(area.top), Float(area.width), Float(area.height),
                               Float(whole.left), Float(whole.top), Float(whole.width), Float(whole.height),
                               Float(radii.tl), Float(radii.tr), Float(radii.br), Float(radii.bl), Float(alpha))
        }
        if paint() { return true }
        guard loom_drawing_begin(UInt32(width), UInt32(height)) else { return false }
        if !t.isStraight {
            loom_drawing_place(t.then(frame.place).then(shift).matrix)
            Canvas().outline(rect, Radii())
            loom_drawing_clip(false)
            loom_drawing_open_group(1, true)
        }
        var picture = VectorPicture(c: v.content, current: current, stroke: stroke, unit: (stroke?.unit ?? 1) * frame.place.magnitude, size: (width, height))
        picture.nodes(0, v.content.nodes.count, at: at)
        return loom_drawing_end(id, tint?.packed ?? 0) && paint()
    }
}

extension LoomVector {
    func pixels(width: Int, height: Int, current: Ink, icon: Images.Icon? = nil, plate: Ink? = nil, tint: UInt32? = nil) -> [UInt8]? {
        let sides = 1...Int(PictureFrame.side)
        guard sides ~= width, sides ~= height, size.width > 0, size.height > 0 else { return nil }
        let whole = CGRect(x: 0, y: 0, width: width, height: height), parts = icon?.parts(size, in: whole), rect = parts?.picture ?? whole
        let inside = Affine(content.fit(size)).then(.scale(Double(rect.width / size.width), Double(rect.height / size.height)))
            .then(.translation(Double(rect.minX), Double(rect.minY))).then(parts?.turn ?? Affine())
        let margin = effectMargin(width: width, height: height, at: inside)
        let place = inside.then(.translation(Double(margin), Double(margin)))
        let columns = width + 2 * margin, rows = height + 2 * margin
        guard loom_drawing_begin(UInt32(columns), UInt32(rows)) else { return nil }
        var picture = VectorPicture(c: content, current: current, stroke: nil, unit: place.magnitude, size: (columns, rows))
        var bgra = [UInt8](repeating: 0, count: columns * rows * 4)
        if let (area, radii, _) = parts?.plate {
            let edges = [area.minX, area.minY, area.maxX, area.maxY].map { ($0 - 0.5).rounded(.up) }
            loom_drawing_place(Affine.translation(Double(margin), Double(margin)).matrix)
            Canvas().outline(CGRect(x: edges[0], y: edges[1], width: edges[2] - edges[0], height: edges[3] - edges[1]), radii)
            if let plate { loom_drawing_fill(plate.packed, false) }
            loom_drawing_open_group(1, false)
        }
        picture.nodes(0, content.nodes.count, at: place)
        if parts?.plate != nil, let tint, tint & 0xff > 0 {
            let area = LoomDrawingArea(x: 0, y: 0, width: UInt32(columns), height: UInt32(rows)), ink = [tint >> 8, tint >> 16, tint >> 24, 255].map { $0 & 0xff }
            guard loom_drawing_group_copy(area, &bgra, bgra.count) else { return nil }
            for at in stride(from: 0, to: bgra.count, by: 4) {
                let alpha = (tint & 0xff) * UInt32(bgra[at + 3])
                for i in 0..<4 { bgra[at + i] = UInt8((ink[i] * alpha + 32512) / 65025) }
            }
            guard loom_drawing_group_put(area, &bgra, bgra.count) else { return nil }
        }
        guard loom_drawing_copy(&bgra, bgra.count) else { return nil }
        guard margin > 0 else { return bgra }
        var out: [UInt8] = []
        out.reserveCapacity(width * height * 4)
        for row in margin..<margin + height {
            let start = (row * columns + margin) * 4
            out += bgra[start..<start + width * 4]
        }
        return out
    }
}
