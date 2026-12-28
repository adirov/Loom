import CLoomHost
import Foundation
import LoomCore

enum ElementMask {
    struct Stroke {
        let width: Double
        let cap: UInt32
        let join: UInt32
        let trim: StrokeTrim?
    }

    case shape(CGRect, radius: Double)
    case path(VectorContent, VectorNode, box: CGRect, strokes: [Stroke], evenOdd: Bool)
    case image(UInt32, CGSize, mode: String)
    case vectorImage(LoomVector)
    case content(Element)
    case outline([CGPoint])

    static func isPath(_ e: Element) -> Bool { e.style.mask.fields?["path"]?.asString != nil }
    static func isAbsent(_ e: Element) -> Bool { e.style.mask.isNull || e.style.mask.asString?.isEmpty == true }

    var isImage: Bool {
        if case .image = self { return true }
        return false
    }

    var isAnimated: Bool {
        if case let .image(id, _, _) = self { return loom_image_frame_count(id) > 1 }
        return false
    }

    func extent(_ bounds: CGRect, in t: Affine) -> Area {
        switch self {
        case let .shape(rect, _): return t.area(rect)
        case let .path(_, _, box, strokes, _):
            let area = t.area(box), reach = (strokes.map { $0.join == 0 ? 5 * $0.width : $0.width }.max() ?? 0) * t.magnitude
            return Area(left: area.left - reach, top: area.top - reach, right: area.right + reach, bottom: area.bottom + reach)
        case .image, .vectorImage: return t.area(bounds)
        case let .outline(points):
            guard let first = points.first else { return .nowhere }
            return t.area(points.reduce(CGRect(origin: first, size: .zero)) { $0.union(CGRect(origin: $1, size: .zero)) })
        case let .content(mask): return t.area(bounds.union(mask.frame))
        }
    }
}

enum GroupMix: UInt32 {
    case mask, over, erase, outside
}

extension Canvas {
    func grouped(_ area: Area, clears: Bool, _ body: () -> Bool) -> Bool {
        let whole = pixels(area).insetBy(dx: -1, dy: -1), side = scale
        guard loom_group_begin(Float(Double(whole.minX) / side), Float(Double(whole.minY) / side), Float(Double(whole.width) / side), Float(Double(whole.height) / side), clears) else { return false }
        return body()
    }

    func finish(_ mix: GroupMix, opacity: Double = 1) -> Bool { loom_group_end(mix.rawValue, Float(opacity)) }
}

extension Painter {
    func mask(_ e: Element, _ bounds: CGRect, _ frame: PathMaskFrame? = nil) -> ElementMask? {
        let value = e.style.mask
        guard value != .null, value.asString != "content" else {
            guard value != .null, let mask = e.children.first(where: { $0.style.maskContent }), !mask.style.hidden else { return nil }
            return .content(mask)
        }
        let fields = value.fields
        if case let .record(record) = value, let data = record["path"]?.asString {
            guard let content = frame?.path?.content ?? images.path(data)?.content, let node = content.nodes.first(where: { !$0.group && $0.verbCount > 0 }), let box = content.box(node) else {
                return .shape(CGRect(origin: bounds.origin, size: .zero), radius: 0)
            }
            return .path(content, node, box: box, strokes: Self.strokes(record, frame), evenOdd: record["fillRule"]?.asString == "evenOdd")
        }
        if fields?["image"]?.asString != nil {
            let image = imageMask(fields)
            if image?.isAnimated != false { spoil() }
            if let image { return image }
        }
        guard let shape = value.asString ?? fields?["value"]?.asString, shape == "circle" || shape == "capsule" else { return nil }
        let outline = LoomShapeMaskGeometry(circle: shape == "circle", bounds: bounds)
        return .shape(outline.frame, radius: Double(outline.radius))
    }

    func imageMask(_ fields: [String: Value]?) -> ElementMask? {
        guard let fields, let name = fields["image"]?.asString else { return nil }
        let art = images.picture(name).map { Images.Art.bitmap($0, scale: 1) } ?? images.themeArt(name)
        switch art {
        case let .bitmap(id, scale)?:
            let assetScale = fields["assetScale"]?.asPictureScale.map(Double.init) ?? scale
            let size = CGSize(width: Double(loom_image_width(id)) / assetScale, height: Double(loom_image_height(id)) / assetScale)
            return .image(id, size, mode: fields["slice"]?.asString ?? "")
        case let .vector(vector, icon)? where fields["slice"] == nil && icon.base == nil && icon.flip != true && icon.mirror != true && icon.tint == nil:
            return .vectorImage(vector)
        default:
            return nil
        }
    }

    private static func strokes(_ record: LoomRecord, _ frame: PathMaskFrame?) -> [ElementMask.Stroke] {
        if let outline = LoomPathOutlineSpec(record) {
            let cap = UInt32(outline.cap.rawValue), join = UInt32(outline.join.rawValue)
            return outline.widths.map { ElementMask.Stroke(width: Double($0), cap: cap, join: join, trim: nil) }
        }
        guard let width = record["stroke"]?.asDouble, width > 0 else { return [] }
        let cap = UInt32(LoomStrokeCap(named: record["cap"]?.asString ?? "").rawValue), join = UInt32(LoomStrokeJoin(named: record["join"]?.asString ?? "").rawValue)
        return [ElementMask.Stroke(width: frame?.width ?? width, cap: cap, join: join, trim: frame?.trim)]
    }

    private func isBare(_ e: Element, _ look: Look, _ c: Canvas, _ radii: Radii) -> Bool {
        let s = e.style
        return e.children.isEmpty && !look.draws && !look.hasParticleOverlay && look.blend == nil && (radii.isZero || e.kind == .circle) && s.shadow <= 0 && s.shadowStyle == .null && s.pathData.isEmpty
            && s.backdrop == .null && s.shader == .null && s.borderWidth <= 0 && s.borderSides == .null && c.clips.isEmpty
    }

    func fills(_ mask: ElementMask, _ e: Element, _ look: Look, _ c: Canvas, _ bounds: CGRect, _ radii: Radii) -> Bool {
        guard isBare(e, look, c, radii), e.style.gradient == .null else { return false }
        guard let ink = ink(e) else { return true }
        switch mask {
        case .image: return e.kind != .circle
        case .content, .vectorImage, .outline: return false
        case let .shape(rect, radius):
            guard e.kind != .circle || radius == radii.tl else { return false }
            c.fill(rect, Radii(radius), ink)
        case let .path(_, _, box, strokes, _):
            guard radii.isZero, strokes.isEmpty, bounds.insetBy(dx: -0.01, dy: -0.01).contains(box) else { return false }
            draw(mask, bounds, ink, c)
        }
        return true
    }

    func strokes(_ mask: ElementMask, _ e: Element, _ look: Look, _ shown: Moving?, _ c: Canvas, _ bounds: CGRect, _ radii: Radii) -> Bool {
        guard case let .path(vector, node, box, strokes, _) = mask, strokes.count == 1, c.t.isEven, c.alpha == 1, radii.isZero, e.style.ripple == nil, isBare(e, look, c, radii),
              shown.map({ $0.border <= 0 && $0.shadow == nil }) ?? true else { return false }
        let stroke = strokes[0], paint = e.style.gradient
        var gradient: Gradient?
        if paint != .null {
            guard paint.fields?["type"].map({ $0.asString == "linear" }) ?? true, let whole = Self.gradient(paint, bounds, palette, shown: shown), whole.stops.count == 2, stroke.trim == nil,
                  vector.spreadsEvenly(node, stroke) else { return false }
            gradient = whole.moved(from: bounds, to: box.insetBy(dx: -stroke.width / 2, dy: -stroke.width / 2))
        }
        let inks = gradient?.stops.map(\.ink) ?? [(shown == nil ? ink(e) : shown?.fill.ink) ?? .clear]
        guard inks.allSatisfy({ $0.a == 1 }) else { return false }
        let edges = c.edges(c.t.area(bounds)), side = c.scale
        c.clipped(to: Area(left: edges.left / side, top: edges.top / side, right: edges.right / side, bottom: edges.bottom / side)) { draw(mask, bounds, inks[0], $0, gradient) }
        return true
    }

    func masked(_ e: Element, _ mask: ElementMask, _ c: Canvas, _ bounds: CGRect, _ visible: Area, _ body: () -> Void) -> Bool {
        let area = mask.extent(bounds, in: c.t)
        guard !area.isEmpty, area.touches(visible) else {
            cull()
            return true
        }
        return c.grouped(area, clears: false) {
            body()
            loom_group_next()
            var stencil = c
            (stencil.alpha, stencil.clips, stencil.blend) = (1, [], nil)
            if case let .content(element) = mask {
                draw(element, look(element), stencil, visible)
            } else {
                draw(mask, bounds, Ink(0, 0, 0), stencil)
            }
            return c.finish(.mask)
        }
    }

    private func draw(_ mask: ElementMask, _ bounds: CGRect, _ ink: Ink, _ c: Canvas, _ gradient: Gradient? = nil) {
        switch mask {
        case .content: break
        case let .outline(points): c.fill(points, ink)
        case let .shape(rect, radius): c.fill(rect, Radii(radius), ink)
        case let .image(id, size, mode): stencil(id, size, mode, c, bounds, ink)
        case let .vectorImage(vector):
            let frame = LoomImagePlacement.fit.rect(of: vector.size, in: bounds)
            c.vector(vector, frame, current: ink, tint: nil, clipToFrame: true)
        case let .path(vector, node, _, strokes, evenOdd):
            guard !strokes.isEmpty else {
                loom_path_begin()
                c.trace(vector, node)
                return loom_path_fill(ink.faded(c.alpha).packed, evenOdd)
            }
            func paint(_ stroke: ElementMask.Stroke) {
                loom_path_begin()
                c.trace(vector, node, stroke: stroke.trim)
                if let gradient { c.gradient(gradient) }
                loom_path_stroke(ink.faded(c.alpha).packed, Float(stroke.width * c.t.magnitude), stroke.cap, stroke.join)
            }
            guard evenOdd else { return strokes.forEach(paint) }
            let rings = strokes.sorted { $0.width > $1.width }.reduce(into: [ElementMask.Stroke]()) { rings, stroke in
                if rings.last?.width == stroke.width { rings.removeLast() } else { rings.append(stroke) }
            }
            for (index, stroke) in rings.enumerated() {
                let erases = index % 2 == 1
                if erases { loom_group_next() }
                paint(stroke)
                if erases { _ = c.finish(.erase) }
            }
        }
    }

    func cut(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area) {
        var solid = canvas
        solid.alpha = 1
        let name = e.style.blend, area = layer(e).then(canvas.t).area(CGRect(origin: .zero, size: e.layerFrame.size))
        let grouped = canvas.grouped(area, clears: true) {
            draw(e, look, name == "destinationOut" ? canvas : solid, visible)
            return canvas.finish(name == "sourceOut" ? .outside : .erase)
        }
        if grouped, name == "copy" { draw(e, look, canvas, visible) }
    }
}
