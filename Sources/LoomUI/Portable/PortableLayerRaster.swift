#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomGeometry
import LoomNavigation

extension LoomPictureRect {
    init(_ rect: CGRect) {
        self.init(x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width), height: Double(rect.height))
    }
}

extension LoomPictureTransform {
    init(_ transform: LoomTransform) {
        self.init(a: Double(transform.a), b: Double(transform.b), c: Double(transform.c), d: Double(transform.d),
                  tx: Double(transform.tx), ty: Double(transform.ty))
    }
}

extension LoomPicturePixel {
    init(_ pixel: SIMD4<Float>) {
        self.init(blue: pixel.x, green: pixel.y, red: pixel.z, alpha: pixel.w)
    }
}

extension LoomShapePath {
    var layerElements: [Double] {
        var numbers: [Double] = []
        numbers.reserveCapacity(elements.count * 3)
        func point(_ p: CGPoint) {
            numbers.append(Double(p.x))
            numbers.append(Double(p.y))
        }
        for element in elements {
            switch element {
            case let .move(p): numbers.append(0); point(p)
            case let .line(p): numbers.append(1); point(p)
            case let .curve(a, b, c): numbers.append(2); point(a); point(b); point(c)
            case .close: numbers.append(3)
            }
        }
        return numbers
    }
}

struct LoomLayerCanvas {
    typealias Pixel = SIMD4<Float>

    let left: Int
    let top: Int
    let width: Int
    let height: Int
    private(set) var layer: LoomBridgeObject
    var isForCapture = false

    private static let largestSide: CGFloat = 8192
    private static let largestArea = 16 << 20
    private static let largestLayer: CGFloat = 65_536

    static func scale(_ scale: CGFloat, fitting size: CGSize) -> CGFloat? {
        let side = max(size.width, size.height), area = size.width * size.height
        guard scale > 0, side.isFinite, area.isFinite, side > 0, side <= largestLayer else { return nil }
        let bySide = (largestSide - 2) / side
        let byArea = area > 0 ? (CGFloat(largestArea) / area).squareRoot() * 0.99 : bySide
        return min(scale, bySide, byArea)
    }

    static func holds(_ device: CGRect) -> Bool {
        guard !device.isNull, device.minX.isFinite, device.minY.isFinite, device.maxX.isFinite, device.maxY.isFinite else { return false }
        let box = device.integral
        return box.width >= 1 && box.height >= 1 && box.width <= largestSide && box.height <= largestSide
            && abs(box.minX) < 1e9 && abs(box.minY) < 1e9 && Int(box.width) * Int(box.height) <= largestArea
    }

    init?(covering device: CGRect) {
        guard Self.holds(device) else { return nil }
        let box = device.integral
        (left, top, width, height) = (Int(box.minX), Int(box.minY), Int(box.width), Int(box.height))
        guard let opened = try? LoomBridgeObject(loom_picture_layer_open(LoomPictureRect(box))) else { return nil }
        layer = opened
    }

    var frame: CGRect { CGRect(x: left, y: top, width: width, height: height) }

    func empty() -> LoomLayerCanvas {
        var copy = LoomLayerCanvas(covering: frame)!
        copy.isForCapture = isForCapture
        return copy
    }

    func covered(_ device: CGRect) -> (columns: Range<Int>, rows: Range<Int>) {
        let shared = device.intersection(frame)
        guard !shared.isNull, shared.width > 0, shared.height > 0 else { return (0 ..< 0, 0 ..< 0) }
        let box = shared.integral
        return (Int(box.minX) ..< min(left + width, Int(box.maxX)), Int(box.minY) ..< min(top + height, Int(box.maxY)))
    }

    var isClear: Bool { layer.use(loom_picture_layer_clear) }

    mutating func edit(_ body: (UInt64) -> Bool) {
        if !isKnownUniquelyReferenced(&layer) {
            guard let copy = try? LoomBridgeObject(layer.use(loom_picture_layer_copy)) else { return }
            layer = copy
        }
        _ = layer.use(body)
    }

    var pixels: [SIMD4<UInt8>] {
        guard let bytes = bytes() else { return [] }
        return stride(from: 0, to: bytes.count, by: 4).map { bytes[pixel: $0] }
    }

    mutating func keep(_ coverage: LoomLayerCoverage) {
        var runs: [Double] = []
        for row in coverage.rows.clamped(to: top ..< top + height) {
            for index in coverage.runs(in: row) {
                let run = coverage.runs[index]
                runs += [Double(row), Double(run.columns.lowerBound), Double(run.columns.upperBound), Double(run.value)]
            }
        }
        edit { loom_picture_layer_mask($0, runs, runs.count) }
    }

    private mutating func combine(_ other: LoomLayerCanvas, _ operation: Int, _ opacity: Float, _ rect: CGRect = .zero) {
        edit { id in other.layer.use { loom_picture_layer_combine(id, $0, UInt32(operation), opacity, LoomPictureRect(rect)) } }
    }

    mutating func replace(_ device: CGRect, with other: LoomLayerCanvas) {
        combine(other, LOOM_PICTURE_REPLACE, 1, device.integral)
    }

    mutating func composite(_ other: LoomLayerCanvas, opacity: Float) {
        combine(other, LOOM_PICTURE_OVER, opacity)
    }

    mutating func keep(alphaOf stencil: LoomLayerCanvas) {
        combine(stencil, LOOM_PICTURE_KEEP_ALPHA, 1)
    }

    mutating func cross(from old: LoomLayerCanvas, part: Float) {
        combine(old, LOOM_PICTURE_CROSS, part)
    }

    mutating func keep(_ round: LoomLayerRaster.Round) {
        edit { loom_picture_layer_keep_round($0, LoomPictureTransform(round.transform.inverted()), Double(LoomLayerRaster.pixelsPerUnit(round.transform)), round.clip) }
    }

    mutating func fill(_ color: Pixel, _ outer: LoomLayerRaster.Round, hole: LoomLayerRaster.Round? = nil) {
        edit { loom_picture_layer_fill($0, LoomPictureTransform(outer.transform), outer.clip, hole.map { $0.clip.frame.width > 0 && $0.clip.frame.height > 0 } ?? false, hole?.clip ?? .init(), LoomPicturePixel(color)) }
    }

    mutating func draw(_ picture: LoomPixelImage, _ body: (UInt64, LoomPictureRows, [UInt8]) -> Bool) {
        guard let grid = LoomPixelGrid(picture) else { return }
        let rows = LoomPictureRows(width: grid.width, height: grid.height, stride: grid.bytesPerRow)
        edit { body($0, rows, grid.pixels) }
    }

    private func bytes() -> [UInt8]? {
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        guard layer.use({ loom_picture_layer_read($0, &bytes, bytes.count) }) == LOOM_BRIDGE_DONE else { return nil }
        return bytes
    }

    func image() -> LoomPixelImage? {
        guard let bytes = bytes() else { return nil }
        return LoomBitmap.image(bytes, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }
}

enum LoomLayerRaster {
    typealias Pixel = LoomLayerCanvas.Pixel

    private static let deepest = 32

    static func channels(_ color: LoomColor) -> (red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat) {
        let parts = color.components ?? []
        if parts.count >= 4 { return (parts[0], parts[1], parts[2], parts[3]) }
        if parts.count == 2 { return (parts[0], parts[0], parts[0], parts[1]) }
        return (0, 0, 0, 0)
    }

    static func premultiplied(_ color: LoomColor?) -> Pixel {
        guard let color else { return .zero }
        let parts = channels(color), alpha = Float(parts.alpha)
        return Pixel(Float(parts.blue) * alpha, Float(parts.green) * alpha, Float(parts.red) * alpha, alpha)
    }

    static func apply(_ transform: LoomTransform, _ point: CGPoint) -> CGPoint {
        CGPoint(x: transform.a * point.x + transform.c * point.y + transform.tx, y: transform.b * point.x + transform.d * point.y + transform.ty)
    }

    static func box(_ rect: CGRect, _ transform: LoomTransform) -> CGRect {
        rect.isNull ? .null : LoomRect(rect).applying(transform).cgRect
    }

    static func pixelsPerUnit(_ transform: LoomTransform) -> CGFloat {
        abs(transform.a * transform.d - transform.b * transform.c).squareRoot()
    }

    static func placement(_ layer: SimpleLayer) -> LoomTransform {
        let frame = layer.runFrame
        let anchor = CGPoint(x: frame.width * layer.anchorPoint.x, y: frame.height * layer.anchorPoint.y)
        var result = LoomTransform(translationX: -anchor.x, y: -anchor.y).concatenating(layer.placedTransform)
            .concatenating(LoomTransform(translationX: frame.minX + anchor.x, y: frame.minY + anchor.y))
        let resting = layer.transformedFrame(around: layer.anchorPoint), shown = layer.shownFrame
        if resting != shown, resting.width > 0, resting.height > 0 {
            result = result.concatenating(LoomTransform(translationX: -resting.midX, y: -resting.midY))
                .concatenating(LoomTransform(scaleX: shown.width / resting.width, y: shown.height / resting.height))
                .concatenating(LoomTransform(translationX: shown.midX, y: shown.midY))
        }
        return result
    }

    private static func ownBounds(_ layer: SimpleLayer) -> CGRect { CGRect(origin: .zero, size: layer.runFrame.size) }

    static func extent(_ layer: SimpleLayer, depth: Int = 0) -> CGRect {
        guard depth < deepest, !layer.isHidden else { return .null }
        let bounds = ownBounds(layer)
        var result = CGRect.null
        if layer.shownBackground != nil || layer.shownBorderWidth > 0 || layer is LoomGradientLayer { result = bounds }
        if let look = (layer as? LoomShapeLayer)?.look {
            let grown = reach(width: look.stroke == nil ? 0 : look.lineWidth, join: look.join, miterLimit: look.miterLimit)
            let scrolled = layer.playedScroll ?? .zero
            result = result.union(look.path.boundingBoxOfPath.insetBy(dx: -grown, dy: -grown).offsetBy(dx: scrolled.x, dy: scrolled.y))
        }
        if let frame = layer.pictureFrame { result = result.union(frame) }
        if let host = (layer as? LoomLayerHostRootLayer)?.host { result = result.union(CGRect(origin: layer.playedScroll ?? .zero, size: host.view.frame.size)) }
        for child in layer.sublayers ?? [] { result = result.union(box(extent(child, depth: depth + 1), placement(child))) }
        if layer.masksToBounds { result = result.intersection(bounds) }
        if let fade = layer.runs?.pose.transition { result = result.union(fade.frame) }
        if let mask = layer.mask { result = result.intersection(box(extent(mask, depth: depth + 1), placement(mask))) }
        return result
    }

    private static func reach(width: CGFloat, join: LoomStrokeJoin, miterLimit: CGFloat) -> CGFloat {
        let widest = join == .miter ? miterLimit : 1.5
        return width / 2 * max(1, widest)
    }

    static func area(_ layer: SimpleLayer, scale: CGFloat, visible: CGRect) -> CGRect {
        let whole = box(extent(layer), placement(layer))
        guard !whole.isNull, whole.intersects(visible) else { return .null }
        let near = whole.width <= visible.width * 2 && whole.height <= visible.height * 2
        let fits = LoomLayerCanvas.scale(scale, fitting: whole.size) == scale
        return near && fits ? whole : whole.intersection(visible)
    }

    static func flattened(_ layer: SimpleLayer, area: CGRect, scale: CGFloat, forCapture: Bool = false) -> (image: LoomPixelImage, frame: CGRect)? {
        guard !area.isNull, let used = LoomLayerCanvas.scale(scale, fitting: area.size) else { return nil }
        let device = LoomTransform(scaleX: used, y: used)
        guard var canvas = LoomLayerCanvas(covering: box(area, device)) else { return nil }
        canvas.isForCapture = forCapture
        render(layer, into: &canvas, placement(layer).concatenating(device), opacity: 1, depth: 0)
        if forCapture, canvas.isClear { return nil }
        return picture(canvas, scale: used)
    }

    private static func picture(_ canvas: LoomLayerCanvas, scale: CGFloat) -> (image: LoomPixelImage, frame: CGRect)? {
        let frame = canvas.frame
        return canvas.image().map { ($0, CGRect(x: frame.minX / scale, y: frame.minY / scale, width: frame.width / scale, height: frame.height / scale)) }
    }

    static func composed(_ hosted: [(layer: SimpleLayer, frame: CGRect, scale: CGSize, opacity: Float)], over document: LoomPixelImage, scale: CGFloat, origin: CGPoint) -> LoomPixelImage? {
        let bounds = CGRect(origin: origin, size: document.pixelSize)
        guard var canvas = LoomLayerCanvas(covering: bounds) else { return nil }
        draw(document, in: bounds, into: &canvas, .identity, nearest: true, tint: nil, clip: nil)
        let device = LoomTransform(scaleX: scale, y: scale)
        for item in hosted {
            let shift = LoomTransform(scaleX: item.scale.width, y: item.scale.height).concatenating(LoomTransform(translationX: item.frame.minX, y: item.frame.minY))
            let place = placement(item.layer).concatenating(shift).concatenating(device)
            render(item.layer, into: &canvas, place, opacity: item.opacity, depth: 0)
        }
        return canvas.image()
    }

    static func snapshot(_ layer: SimpleLayer) -> LoomLayerStill? {
        let area = extent(layer)
        guard !area.isNull, let scale = LoomLayerCanvas.scale(max(1, SimpleLayer.screenScale), fitting: area.size) else { return nil }
        let device = LoomTransform(scaleX: scale, y: scale)
        guard var canvas = LoomLayerCanvas(covering: box(area, device)) else { return nil }
        content(layer, into: &canvas, device, depth: 0)
        return picture(canvas, scale: scale).map { LoomLayerStill(image: $0.image, frame: $0.frame) }
    }

    private static func render(_ layer: SimpleLayer, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform, opacity: Float, depth: Int) {
        let alpha = opacity * Float(max(0, min(1, layer.shownOpacity)))
        guard depth < deepest, !layer.isHidden, alpha > 0, !canvas.isForCapture || !layer.isHeldFromCapture else { return }
        let fade = canvas.isForCapture ? nil : layer.runs?.pose.transition
        let fadesAsOne = alpha < 1 && layer.sublayers?.isEmpty == false
        guard layer.mask != nil || fade != nil || fadesAsOne else {
            if alpha == 1 { return content(layer, into: &canvas, transform, depth: depth) }
            var group = canvas.empty()
            content(layer, into: &group, transform, depth: depth)
            return canvas.composite(group, opacity: alpha)
        }
        var group = canvas.empty()
        content(layer, into: &group, transform, depth: depth)
        if let fade {
            var old = canvas.empty()
            if let image = fade.image { draw(image, in: fade.frame, into: &old, transform, nearest: false, tint: nil, clip: nil) }
            group.cross(from: old, part: Float(max(0, min(1, fade.part))))
        }
        if let mask = layer.mask {
            var stencil = canvas.empty()
            render(mask, into: &stencil, placement(mask).concatenating(transform), opacity: 1, depth: depth + 1)
            group.keep(alphaOf: stencil)
        }
        canvas.composite(group, opacity: alpha)
    }

    private static func content(_ layer: SimpleLayer, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform, depth: Int) {
        let isHard = layer.edgeAntialiasingMask.isEmpty && !(layer is LoomGradientLayer) && transform.b == 0 && transform.c == 0 && min(transform.a, transform.d) > 0
        let own = isHard ? .identity : transform, unit = isHard ? pixelsPerUnit(transform) : 1
        func place(_ rect: CGRect) -> CGRect { isHard ? SimpleLayer.wholePixels(box(rect, transform), 1) : rect }
        let bounds = place(ownBounds(layer)), radius = layer.shownCornerRadius * unit
        let round = Round(bounds, radius: radius, corners: layer.maskedCorners, own)
        if let fill = layer.shownBackground {
            canvas.fill(premultiplied(fill), round)
        }
        if let gradient = layer as? LoomGradientLayer {
            draw(gradient.look, round: round, into: &canvas, transform)
        } else if let shape = layer as? LoomShapeLayer {
            if let look = shape.look { draw(look, into: &canvas, layer.playedScroll.map { LoomTransform(translationX: $0.x, y: $0.y).concatenating(transform) } ?? transform) }
        } else if let host = (layer as? LoomLayerHostRootLayer)?.host {
            let scale = max(1, pixelsPerUnit(transform))
            if let image = canvas.isForCapture ? host.view.capture(scale: scale) : host.view.nextPicture(scale: scale) {
                draw(image, in: CGRect(origin: layer.playedScroll ?? .zero, size: host.view.frame.size), into: &canvas, transform, nearest: false, tint: nil, clip: nil)
            }
        } else if let picture = layer.picture, let frame = layer.pictureFrame {
            let filter = layer.filter(for: picture, across: frame.width * hypot(transform.a, transform.b))
            draw(picture, in: place(frame), into: &canvas, own, nearest: filter == .nearest, tint: layer.contentsTint, clip: layer.masksToBounds || radius > 0 ? round : nil)
        }
        if let children = layer.sublayers, !children.isEmpty {
            if layer.masksToBounds {
                var group = canvas.empty()
                for child in layer.paintedSublayers { render(child, into: &group, placement(child).concatenating(transform), opacity: 1, depth: depth + 1) }
                group.keep(round)
                canvas.composite(group, opacity: 1)
            } else {
                for child in layer.paintedSublayers { render(child, into: &canvas, placement(child).concatenating(transform), opacity: 1, depth: depth + 1) }
            }
        }
        let width = layer.shownBorderWidth * unit
        if width > 0, let color = layer.shownBorderColor {
            let ink = premultiplied(color)
            let inner = Round(bounds.insetBy(dx: width, dy: width), radius: max(0, radius - width), corners: layer.maskedCorners, own)
            canvas.fill(ink, round, hole: inner)
        }
    }

    struct Round {
        let clip: LoomPictureCorners
        let transform: LoomTransform

        init(_ rect: CGRect, radius: CGFloat, corners: CACornerMask = .all, _ transform: LoomTransform) {
            clip = LoomPictureCorners(frame: LoomPictureRect(rect), radius: Double(radius), bits: UInt32(corners.rawValue & 15))
            self.transform = transform
        }
    }

    static func draw(_ picture: LoomPixelImage, in frame: CGRect, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform, nearest: Bool, tint: LoomColor?, clip: Round?) {
        guard frame.width > 0, frame.height > 0 else { return }
        var flags: UInt32 = nearest ? UInt32(LOOM_PICTURE_NEAREST) : 0
        if tint != nil { flags |= UInt32(LOOM_PICTURE_TINT) }
        if clip != nil { flags |= UInt32(LOOM_PICTURE_CLIP) }
        canvas.draw(picture) { id, rows, pixels in
            loom_picture_layer_pixels(id, rows, pixels, pixels.count, LoomPictureRect(frame), LoomPictureTransform(transform), flags,
                                           LoomPicturePixel(premultiplied(tint)), clip?.clip ?? .init())
        }
    }

    private static func draw(_ look: LoomGradientLayer.Look, round: Round, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform) {
        guard look.size.width > 0, look.size.height > 0, !look.colors.isEmpty else { return }
        let line = LoomPictureGradient(kind: look.type == .axial ? 0 : look.type == .radial ? 1 : 2,
                                       start_x: Double(look.start.x), start_y: Double(look.start.y), end_x: Double(look.end.x), end_y: Double(look.end.y))
        let colors = look.colors.flatMap { color -> [Float] in
            let parts = channels(color)
            return [Float(parts.blue), Float(parts.green), Float(parts.red), Float(parts.alpha)]
        }
        let places = look.locations ?? []
        canvas.edit { loom_picture_layer_gradient($0, LoomPictureTransform(round.transform), round.clip, line, colors, colors.count, places, places.count) }
    }

    static func gradient(_ look: LoomGradientLayer.Look) -> LoomPixelImage? {
        guard let scale = LoomLayerCanvas.scale(look.scale, fitting: look.size) else { return nil }
        let device = LoomTransform(scaleX: scale, y: scale), bounds = CGRect(origin: .zero, size: look.size)
        guard var canvas = LoomLayerCanvas(covering: box(bounds, device)) else { return nil }
        draw(look, round: Round(bounds, radius: look.radius, corners: look.corners, device), into: &canvas, device)
        return canvas.image()
    }

    static func shape(_ look: LoomShapeLayer.Look) -> (image: LoomPixelImage, frame: CGRect)? {
        let width = look.stroke == nil ? 0 : look.lineWidth
        let grown = reach(width: width, join: look.join, miterLimit: look.miterLimit)
        let area = look.path.boundingBoxOfPath.insetBy(dx: -grown, dy: -grown)
        guard !area.isNull, let scale = LoomLayerCanvas.scale(look.scale, fitting: area.size) else { return nil }
        let device = LoomTransform(scaleX: scale, y: scale)
        guard var canvas = LoomLayerCanvas(covering: box(area, device)) else { return nil }
        draw(look, into: &canvas, device)
        return picture(canvas, scale: scale)
    }

    private static func draw(_ look: LoomShapeLayer.Look, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform) {
        let style = LoomPicturePathStyle(fill: LoomPicturePixel(premultiplied(look.fill)), stroke: LoomPicturePixel(premultiplied(look.stroke)),
                                         width: Double(look.lineWidth), miter: Double(look.miterLimit), start: Double(look.strokeStart), end: Double(look.strokeEnd),
                                         cap: UInt32(look.cap.rawValue), join: UInt32(look.join.rawValue), even_odd: look.rule == .evenOdd)
        let path = look.path.layerElements
        canvas.edit { loom_picture_layer_path($0, LoomPictureTransform(transform), style, path, path.count) }
    }

    static func border(_ look: LoomBorderLook) -> LoomPixelImage? {
        guard let scale = LoomLayerCanvas.scale(look.scale, fitting: look.size) else { return nil }
        let device = LoomTransform(scaleX: scale, y: scale), bounds = CGRect(origin: .zero, size: look.size)
        guard var canvas = LoomLayerCanvas(covering: box(bounds, device)) else { return nil }
        let ink = premultiplied(look.color), outer = Round(bounds, radius: look.radius, corners: look.corners, device)
        let inner = Round(bounds.insetBy(dx: look.width, dy: look.width), radius: max(0, look.radius - look.width), corners: look.corners, device)
        canvas.fill(ink, outer, hole: inner)
        return canvas.image()
    }

    static func holdsDocument(_ layer: SimpleLayer, depth: Int = 0) -> Bool {
        guard depth < deepest else { return false }
        if (layer as? LoomLayerHostRootLayer)?.host != nil { return true }
        if let mask = layer.mask, holdsDocument(mask, depth: depth + 1) { return true }
        return layer.sublayers?.contains { holdsDocument($0, depth: depth + 1) } == true
    }

    static func magnified(_ picture: LoomPixelImage, size: CGSize, scale: CGFloat) -> LoomPixelImage? {
        guard size.width * scale != CGFloat(picture.width), let used = LoomLayerCanvas.scale(scale, fitting: size) else { return nil }
        let device = LoomTransform(scaleX: used, y: used), bounds = CGRect(origin: .zero, size: size)
        guard var canvas = LoomLayerCanvas(covering: box(bounds, device)) else { return nil }
        draw(picture, in: bounds, into: &canvas, device, nearest: true, tint: nil, clip: nil)
        return canvas.image()
    }
}

public extension SimpleLayer {
    var needsFlattening: Bool { runs?.pose.transition != nil || (mask != nil && stencil == nil && maskCorners == nil && !isOpenSlot) }
    private var isOpenSlot: Bool { slotFade.map { $0.shownFade == nil } == true }

    var paintedBorder: (image: LoomPixelImage, frame: CGRect)? {
        let width = shownBorderWidth
        guard width > 0, let color = shownBorderColor else {
            ring = nil
            return nil
        }
        let look = LoomBorderLook(size: runFrame.size, width: width, radius: shownCornerRadius, corners: maskedCorners, color: color, scale: Self.screenScale)
        if ring?.look != look { ring = LoomLayerRaster.border(look).map { (look, $0) } }
        return ring.map { ($0.image, CGRect(origin: .zero, size: look.size)) }
    }

    func flattened(scale: CGFloat, visible: CGRect) -> (image: LoomPixelImage, frame: CGRect)? {
        let area = LoomLayerRaster.area(self, scale: scale, visible: visible)
        guard !area.isNull else { return nil }
        let place = runFrame
        if let flat, flat.scale == scale, flat.area == area, flat.place == place { return flat.content }
        let content = LoomLayerRaster.flattened(self, area: area, scale: scale)
        flat = LoomLayerRaster.holdsDocument(self) ? nil : LoomFlatLayer(scale: scale, area: area, place: place, content: content)
        return content
    }
}

struct LoomBorderLook: Equatable {
    let size: CGSize
    let width: CGFloat
    let radius: CGFloat
    let corners: CACornerMask
    let color: LoomColor
    let scale: CGFloat
}

struct LoomFlatLayer {
    let scale: CGFloat
    let area: CGRect
    let place: CGRect
    let content: (image: LoomPixelImage, frame: CGRect)?
}
#endif
