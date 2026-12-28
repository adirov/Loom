#if (DEBUG || LOOM_BENCH) && os(macOS)
import CLoomBridge
import LoomCore

private extension LoomPaintBounds {
    var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

final class GPUIGlyph {
    let resource = GPUIMirrorResources.makeHandle()
    let width: Int, height: Int, left: Int, top: Int
    let pixels: [UInt8]
    let colored: Bool, reusable: Bool
    fileprivate var countedBy: UInt64 = 0

    private init?(width wide: Int, height tall: Int, left: Int, top: Int, colorSpace: CGColorSpace?, step: Int = 4, reusable: Bool, draw: (CGContext) -> Void) {
        guard wide > 0, tall > 0, max(wide, tall) <= GPUIText.maximumMask,
              let context = CGContext(data: nil, width: wide, height: tall, bitsPerComponent: 8, bytesPerRow: wide * step,
                                    space: step == 1 ? CGColorSpaceCreateDeviceGray() : (colorSpace ?? LoomRasterSpace.sRGB), bitmapInfo: step == 1 ? CGImageAlphaInfo.alphaOnly.rawValue : LoomBitmap.bgra) else { return nil }
        draw(context)
        guard var image = context.makeImage() else { return nil }
        if let colorSpace, colorSpace != LoomRasterSpace.sRGB {
            guard let converted = convertedBitmap(image, to: LoomRasterSpace.sRGB)?.makeImage() else { return nil }
            image = converted
        }
        guard let drawn = image.dataProvider?.data as Data? else { return nil }
        var bytes = [UInt8](drawn)
        let crop = loom_text_mask(&bytes, bytes.count, wide, tall, step, colorSpace != nil)
        guard crop.bytes > 0 else { return nil }
        (width, height) = (crop.width, crop.height)
        (self.left, self.top) = (left + crop.left, top + crop.top)
        colored = colorSpace != nil
        self.reusable = reusable && width * height <= GPUIText.spareMask
        var pixels = Array(bytes.prefix(crop.bytes))
        while pixels.count % 4 != 0 { pixels.append(0) }
        self.pixels = pixels
    }

    convenience init?(_ glyph: CGGlyph, box: CGRect, font: GPUIRasterFont, scale: CGFloat, origin: CGPoint, ink: CGColor, smooth: Bool, colorSpace: CGColorSpace?) {
        guard !box.isEmpty, !box.isInfinite, max(box.width, box.height) * scale <= CGFloat(GPUIText.maximumGlyph) else { return nil }
        let across = InkPixelSpan(from: box.minX * scale + origin.x, to: box.maxX * scale + origin.x, pad: 3)
        let up = InkPixelSpan(from: box.minY * scale + origin.y, to: box.maxY * scale + origin.y, pad: 3)
        let left = across.start, bottom = up.start, wide = across.length, tall = up.length
        self.init(width: wide, height: tall, left: left, top: -tall - bottom, colorSpace: colorSpace, step: colorSpace != nil || smooth ? 4 : 1, reusable: true) { context in
            context.concatenate(CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: 0, ty: CGFloat(tall)))
            TextBox.configureGlyphDrawing(in: context, smooth: smooth)
            context.textPosition = CGPoint(x: (CGFloat(-left) + origin.x) / scale, y: (CGFloat(tall + bottom) - origin.y) / scale)
            context.setFillColor(ink)
            font.draw(glyph, in: context)
        }
    }

    convenience init?(run glyphs: [CGGlyph], positions: [CGPoint], font: GPUIRasterFont, at origin: CGPoint, covering spots: ArraySlice<GPUIText.Spot>, scale: CGFloat, ink: CGColor, smooth: Bool) {
        let left = spots.map(\.x).min() ?? 0, top = spots.map(\.y).min() ?? 0
        let right = spots.map { $0.x + $0.glyph.width }.max() ?? 0, bottom = spots.map { $0.y + $0.glyph.height }.max() ?? 0
        guard let first = spots.first else { return nil }
        self.init(width: right - left, height: bottom - top, left: left - first.x, top: top - first.y, colorSpace: nil, step: smooth ? 4 : 1, reusable: true) { context in
            context.concatenate(CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: CGFloat(-left), ty: CGFloat(bottom)))
            TextBox.configureGlyphDrawing(in: context, smooth: smooth)
            context.textPosition = origin
            context.setFillColor(ink)
            font.draw(glyphs, positions: positions, in: context)
        }
    }

    func touches(_ other: GPUIGlyph, dx: Int, dy: Int) -> Bool {
        loom_text_masks_touch(pixels, pixels.count, width, height, other.pixels, other.pixels.count, other.width, other.height, dx, dy)
    }

    convenience init?(marking rect: CGRect, at offset: CGPoint, in canvas: CGSize, scale: CGFloat, space: CGColorSpace, draw: (CGContext) -> Void) {
        let area = rect.offsetBy(dx: offset.x, dy: offset.y).applying(CGAffineTransform(scaleX: scale, y: scale)).integral.insetBy(dx: -1, dy: -1)
            .intersection(CGRect(origin: .zero, size: canvas))
        guard !area.isEmpty else { return nil }
        self.init(width: Int(area.width), height: Int(area.height), left: Int(area.minX), top: Int(area.minY), colorSpace: space, reusable: false) { context in
            context.concatenate(CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: offset.x * scale - area.minX, ty: area.maxY - offset.y * scale))
            draw(context)
        }
    }

    convenience init?(_ figure: GPUIFigureKey) {
        var area = figure.rects.reduce(CGRect.null) { $0.union($1) }.applying(CGAffineTransform(scaleX: figure.scale, y: figure.scale))
        if let visible = figure.visible { area = area.intersection(visible) }
        guard !area.isNull, !area.isEmpty, !area.isInfinite else { return nil }
        let across = InkPixelSpan(from: area.minX, to: area.maxX, pad: 1), down = InkPixelSpan(from: area.minY, to: area.maxY, pad: 1)
        let left = across.start, top = down.start, wide = across.length, tall = down.length
        self.init(width: wide, height: tall, left: left, top: top, colorSpace: nil, reusable: true) { context in
            context.translateBy(x: CGFloat(-left), y: CGFloat(tall + top))
            if let visible = figure.visible { context.clip(to: CGRect(x: visible.minX, y: -visible.maxY, width: visible.width, height: visible.height)) }
            context.scaleBy(x: figure.scale, y: -figure.scale)
            let shape: LoomBackgroundFigure = figure.radius.map { .rounded(figure.rects[0], radius: $0) } ?? .block(figure.rects)
            shape.fill(CGColor.loomSRGB(red: 1, green: 1, blue: 1, alpha: 1), fills: LoomTextFills(onEmptyCanvas: true), in: context)
        }
    }
}

struct GPUIFigureKey: Hashable {
    let rects: [CGRect], radius: CGFloat?
    let scale: CGFloat, visible: CGRect?
    private static var masks: [GPUIFigureKey: GPUIGlyph?] = [:]
    private(set) static var bytes = 0
    static let limit = 2 << 20

    static func purge() { (masks, bytes) = ([:], 0) }

    static func spot(_ figure: LoomBackgroundFigure, at offset: CGPoint, in canvas: CGRect, scale: CGFloat, color: UInt32) -> GPUIText.Spot? {
        let rects = figure.rects
        var radius: CGFloat?
        if case let .rounded(_, corner) = figure { radius = corner }
        guard let first = rects.first, first.minX.isFinite, first.minY.isFinite else { return nil }
        func whole(_ value: CGFloat) -> CGFloat { (value * scale).rounded(.down) / scale }
        let x = whole(first.minX + offset.x), y = whole(first.minY + offset.y)
        guard abs(x) < 1e6, abs(y) < 1e6 else { return nil }
        func snapped(_ value: CGFloat) -> CGFloat { (value * 4096).rounded() / 4096 }
        let placed = rects.map { CGRect(x: snapped($0.minX + offset.x - x), y: snapped($0.minY + offset.y - y), width: snapped($0.width), height: snapped($0.height)) }
        let column = (x * scale).rounded(), row = (y * scale).rounded()
        let area = placed.reduce(CGRect.null) { $0.union($1) }.applying(CGAffineTransform(scaleX: scale, y: scale)).integral
        let window = canvas.offsetBy(dx: -column, dy: -row)
        let key = GPUIFigureKey(rects: placed, radius: radius, scale: scale, visible: window.contains(area) ? nil : area.intersection(window))
        let known = masks[key], made = known ?? GPUIGlyph(key), size = 512 + (made?.pixels.count ?? 0)
        if known == nil, size <= limit / 4 {
            if bytes + size > limit { purge() }
            bytes += size
            masks[key] = .some(made)
        }
        guard let mask = made else { return nil }
        return GPUIText.Spot(glyph: mask, x: Int(column) + mask.left, y: Int(row) + mask.top, color: color)
    }
}

final class GPUIGlyphFace {
    struct Key: Hashable {
        let font: GPUIRasterFont.Identity, scale: CGFloat
        let ink: UInt32, colorSpace: CGColorSpace?
    }

    let steps: CGFloat
    private let font: GPUIRasterFont
    private let scale: CGFloat
    let ink: CGColor
    let smooth: Bool
    private let colorSpace: CGColorSpace?
    var colored: Bool { colorSpace != nil }
    private var glyphs: [UInt32: GPUIGlyph?] = [:]
    private static var faces: [Key: GPUIGlyphFace] = [:]
    private static var drawn = 0
    static let limit = 8192

    static func purge() { (faces, drawn) = ([:], 0) }

    private init(_ font: GPUIRasterFont, scale: CGFloat, ink: CGColor?, colorSpace: CGColorSpace?) {
        (self.font, self.scale, self.colorSpace) = (font, scale, colorSpace)
        self.ink = ink ?? CGColor.loomSRGB(red: 1, green: 1, blue: 1, alpha: 1)
        smooth = ink != nil
        steps = min(5, (100 / 3 / max(1, font.size * scale)).rounded(.down) + 1)
    }

    static func face(_ font: GPUIRasterFont, scale: CGFloat, color: UInt32, smooth: Bool, space: CGColorSpace) -> GPUIGlyphFace {
        let key = Key(font: font.identity, scale: scale, ink: smooth ? color | 0xFF : 0, colorSpace: font.hasColorGlyphs ? space : nil)
        if let face = faces[key] { return face }
        let face = GPUIGlyphFace(font, scale: scale, ink: smooth ? GPUIColor.unpacked(key.ink) : nil, colorSpace: key.colorSpace)
        if drawn > limit { purge() }
        faces[key] = face
        return face
    }

    func spot(_ glyph: CGGlyph, x: CGFloat, y: CGFloat, height: Int, color: UInt32) -> GPUIText.Spot? {
        let p = loom_text_position(glyph, x, y, CGFloat(height), UInt32(steps), colored ? font.bounds(of: glyph).minX * scale : .nan)
        guard let known = glyphs[p.key] ?? make(glyph, key: p.key, fraction: p.fraction, rise: p.rise) else { return nil }
        return GPUIText.Spot(glyph: known, x: p.x + known.left, y: p.y + known.top, color: color)
    }

    private static let bias: CGFloat = 1 / 1024
    private static let rows: CGFloat = 64
    private static let baselineStep = (GPUIText.coordinateLimit + CGFloat(LoomRuntimeLimits.bitmapSide) + bias).ulp

    func canShiftCanvasHeight(at y: CGFloat) -> Bool {
        let units = colored ? y * Self.rows : y / Self.baselineStep
        return units == units.rounded()
    }

    private func make(_ glyph: CGGlyph, key: UInt32, fraction: CGFloat = 0, rise: CGFloat = 0) -> GPUIGlyph? {
        let box = font.bounds(of: glyph)
        let origin = CGPoint(x: colored ? -box.minX * scale : fraction, y: rise)
        let made = GPUIGlyph(glyph, box: box, font: font, scale: scale, origin: origin, ink: ink, smooth: smooth, colorSpace: colorSpace)
        glyphs[key] = .some(made)
        Self.drawn += 1
        return made
    }
}

protocol GPUIDrawing: AnyObject {
    var picture: CGImage? { get }
    func natural(contentsScale: CGFloat) -> CGSize
}

struct GPUITextNote {
    let key: TextRasterizer.Key
    weak var text: GPUIText?
    let refused: Bool
}

final class GPUIText: GPUIDrawing {
    enum Refusal: String, CaseIterable {
        case piece, spoiler, picture, quote, background, strike, underline, decoration, attribute, matrix, size
    }

    struct Spot {
        let glyph: GPUIGlyph, left: Int32, top: Int32, color: UInt32
        var x: Int { Int(left) }
        var y: Int { Int(top) }
        var ink: CGRect { CGRect(x: x, y: y, width: glyph.width, height: glyph.height).insetBy(dx: 1, dy: 1) }

        func covers(_ rect: CGRect, of color: UInt32?) -> Bool {
            (glyph.colored || color.map { $0 >> 8 != self.color >> 8 } ?? true) && ink.intersects(rect)
        }

        init(glyph: GPUIGlyph, x: Int, y: Int, color: UInt32) {
            (self.glyph, self.color) = (glyph, color)
            (left, top) = (Int32(clamping: x), Int32(clamping: y))
        }
    }

    struct Figures {
        var quads: [GPUIQuad] = []
        var layers: [GPUIText] = []
    }

    fileprivate static let coordinateLimit: CGFloat = 1e6
    static let maximumGlyph = 480, maximumMask = 2048, spareMask = 4096
    static var enabled = LoomGPUIHost.enabled && ProcessInfo.processInfo.environment["LOOM_GPUI_TEXT"] != "0"
    private(set) static var made = 0
    #if DEBUG
    private(set) static var reusedLines = 0, copiedSpots = 0
    #endif
    private static var serial: UInt64 = 0
    private(set) static var refused: [Refusal: Int] = [:]

    let width, height: Int
    let spots: [Spot]
    let hasQuotes: Bool
    let glyphs: [GPUIGlyph]
    let layered: Bool
    private let linePlacement: LinePlacement?
    private let figures: ((Bool) -> Figures?)?
    private let draw: () -> CGImage?
    private(set) lazy var flat = figures?(false)
    private(set) lazy var whole = figures?(true)
    private weak var drawn: CGImage?

    private init(width: Int, height: Int, spots: [Spot], layered: Bool, hasQuotes: Bool = false, linePlacement: LinePlacement? = nil, figures: ((Bool) -> Figures?)? = nil, draw: @escaping () -> CGImage?) {
        (self.width, self.height, self.spots) = (width, height, spots)
        (self.layered, self.hasQuotes, self.linePlacement) = (layered, hasQuotes, linePlacement)
        (self.figures, self.draw) = (figures, draw)
        Self.serial += 1
        glyphs = spots.compactMap { spot in
            guard spot.glyph.countedBy != Self.serial else { return nil }
            spot.glyph.countedBy = Self.serial
            return spot.glyph
        }
    }

    var hasFigures: Bool { figures != nil }

    var picture: CGImage? {
        let picture = drawn ?? draw()
        drawn = picture
        return picture
    }

    func natural(contentsScale: CGFloat) -> CGSize {
        let density = max(0.01, contentsScale)
        return CGSize(width: CGFloat(width) / density, height: CGFloat(height) / density)
    }

    static func make(_ box: TextBox, color: CGColor, plan: TextRasterizer.Plan, scale: CGFloat, reusing previous: GPUIText? = nil) -> GPUIText? {
        if let known = box.gpuiText, known.key == plan.key, known.refused || known.text != nil { return known.text }
        var spots: [Spot] = []
        let text: GPUIText?
        if let pixels = pixels(plan, scale: scale, outset: box.outset) {
            let at = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: plan.size), inset: plan.inset, align: plan.align)
            let left = at.x + (plan.mode == 0 ? box.outset.width : 0), top = at.y + box.outset.height
            let placement = box.canReuseWrappedLines && box.lines.count <= 512 && box.lines.count == box.origins.count
                ? LinePlacement(box, context: LineContext(origin: CGPoint(x: left, y: top), scale: scale, smooth: box.smoothFonts(at: scale), color: color,
                                                         space: plan.key.space, palette: box.paletteIdentity, inks: box.inkColors)) : nil
            let backgrounds = box.backgrounds.isEmpty ? [] : box.backgroundFigures()
            if let refusal = refusal(box) ?? refusal(box, backgrounds, left: left, top: top, width: pixels.width, height: pixels.height, scale: scale)
                ?? place(box, color: color, left: left, top: top, height: pixels.height, scale: scale, space: plan.key.space, into: &spots, placement: placement, reusing: previous) {
                refused[refusal, default: 0] += 1
                text = nil
            } else {
                made += 1
                let figures: ((Bool) -> Figures?)? = box.quotes.isEmpty && backgrounds.isEmpty ? nil : { whole in
                    whole && !box.quotes.isEmpty ? nil : Self.figures(box, backgrounds, whole: whole, color: color, left: left, top: top, width: pixels.width, height: pixels.height, scale: scale, space: plan.key.space)
                }
                text = GPUIText(width: pixels.width, height: pixels.height, spots: spots, layered: false, hasQuotes: !box.quotes.isEmpty, linePlacement: placement, figures: figures) {
                    TextRasterizer.raster(plan, box: box, color: color, scale: scale)
                }
            }
        } else {
            refused[.size, default: 0] += 1
            text = nil
        }
        box.gpuiText = GPUITextNote(key: plan.key, text: text, refused: text == nil)
        return text
    }

    static func make(_ box: TextBox, color: CGColor, in rect: CGRect, inset: Insets, align: Align, scale: CGFloat, space: CGColorSpace) -> (text: GPUIText, rect: CGRect)? {
        let at = TextLayer.origin(box, bounds: rect, inset: inset, align: align)
        let x = (rect.minX + at.x) * scale, y = (rect.minY + at.y) * scale
        guard x.isFinite, y.isFinite, abs(x) < 1e6, abs(y) < 1e6 else { return nil }
        let left = x.rounded(.down), top = y.rounded(.down)
        let key = PlacedKey(color: GPUIColor.packed(color), x: x - left, y: y - top, scale: scale, space: space)
        func translated(_ area: CGRect) -> CGRect { area.offsetBy(dx: left / scale, dy: top / scale) }
        if let known = box.gpuiPlaced, known.key == key, let text = known.text { return (text, translated(known.area)) }
        guard let made = place(box, color: color, key: key) else { return nil }
        box.gpuiPlaced = Placed(key: key, text: made.text, area: made.area)
        return (made.text, translated(made.area))
    }

    struct PlacedKey: Equatable {
        var color: UInt32
        var x, y, scale: CGFloat
        var space: CGColorSpace
    }

    struct Placed {
        let key: PlacedKey
        weak var text: GPUIText?
        let area: CGRect
    }

    private static func place(_ box: TextBox, color: CGColor, key: PlacedKey) -> (text: GPUIText, area: CGRect)? {
        var spots: [Spot] = []
        let refusal = !box.backgrounds.isEmpty ? .background : box.quotes.isEmpty ? refusal(box) : .quote
        if let refusal = refusal ?? place(box, color: color, left: key.x / key.scale, top: key.y / key.scale, height: 0, scale: key.scale, space: key.space, into: &spots) {
            refused[refusal, default: 0] += 1
            return nil
        }
        made += 1
        guard !spots.isEmpty else { return (GPUIText(width: 0, height: 0, spots: [], layered: false) { nil }, .zero) }
        let left = spots.reduce(Int.max) { min($0, $1.x) }, top = spots.reduce(Int.max) { min($0, $1.y) }
        let right = spots.reduce(Int.min) { max($0, $1.x + $1.glyph.width) }, bottom = spots.reduce(Int.min) { max($0, $1.y + $1.glyph.height) }
        let text = GPUIText(width: right - left, height: bottom - top, spots: spots.map { Spot(glyph: $0.glyph, x: $0.x - left, y: $0.y - top, color: $0.color) }, layered: false) { nil }
        return (text, CGRect(x: CGFloat(left) / key.scale, y: CGFloat(top) / key.scale, width: CGFloat(right - left) / key.scale, height: CGFloat(bottom - top) / key.scale))
    }

    private static func pixels(_ plan: TextRasterizer.Plan, scale: CGFloat, outset: CGSize) -> (width: Int, height: Int)? {
        if plan.mode == 0 { return TextRasterizer.bitmapSize(plan.size, scale: scale, outset: outset).map { (width: $0.0, height: $0.1) } }
        guard plan.size.width > 0, plan.size.height > 0, let size = LoomRuntimeLimits.bitmap(width: plan.size.width, height: plan.size.height, scale: scale) else { return nil }
        let height = size.height + Int(outset.height * 2 * scale)
        return size.width <= LoomRuntimeLimits.bitmapSide && height <= LoomRuntimeLimits.bitmapSide ? (size.width, height) : nil
    }

    private static func refusal(_ box: TextBox) -> Refusal? {
        if box.piece != nil { return .piece }
        if !box.spoilers.isEmpty { return .spoiler }
        if !box.images.isEmpty { return .picture }
        if box.key.host != nil, !box.quotes.isEmpty { return .quote }
        if !box.backgroundFills.isEmpty { return .background }
        if !box.legacyStrikes.isEmpty || !box.fills.isEmpty || box.hostLineFills.contains(where: { !$0.isEmpty }) { return .strike }
        if box.key.host == nil, box.underlined { return .underline }
        return box.hostDecoration != nil || box.hostContentFilter != nil ? .decoration : nil
    }

    private struct Cluster: Hashable {
        struct Part: Hashable { let glyph: UInt64, x: Int, y: Int }
        let parts: [Part]
    }

    private struct LineContext: Equatable {
        let origin: CGPoint, scale: CGFloat, smooth: Bool
        let color: CGColor, space: CGColorSpace
        let palette: Int, inks: [CGColor]?
    }

    private final class LinePlacement {
        let context: LineContext
        let box: TextBox
        var ends: [Int] = []
        var needsSameHeight = false

        init(_ box: TextBox, context: LineContext) {
            (self.context, self.box) = (context, box)
            ends.reserveCapacity(box.lines.count + 1)
        }

        func reuse(_ previous: GPUIText?, height: Int, into spots: inout [Spot]) -> Int {
            let start = spots.count
            ends.append(start)
            guard let previous, let prior = previous.linePlacement, prior.context == context,
                  !prior.needsSameHeight || previous.height == height else { return 0 }
            var count = 0
            let limit = min(box.lines.count, prior.box.lines.count)
            while count < limit, box.lines[count] === prior.box.lines[count], box.origins[count] == prior.box.origins[count] {
                count += 1
                ends.append(start + prior.ends[count] - prior.ends[0])
            }
            guard count > 0 else { return 0 }
            needsSameHeight = prior.needsSameHeight
            spots.reserveCapacity(max(spots.count, previous.spots.count))
            spots.append(contentsOf: previous.spots[prior.ends[0]..<prior.ends[count]])
            #if DEBUG
            GPUIText.reusedLines += count
            #endif
            return count
        }
    }

    struct PlainSpots {
        let origin: CGPoint, height: Int, scale: CGFloat, space: CGColorSpace
        let spots: [Spot], covered: [Range<Int>]

        func part(_ glyphs: Range<Int>, from next: inout Int) -> ArraySlice<Spot>? {
            while next < spots.count, covered[next].lowerBound < glyphs.lowerBound { next += 1 }
            let first = next
            while next < spots.count, covered[next].lowerBound < glyphs.upperBound { next += 1 }
            let cutsStart = first > 0 && covered[first - 1].upperBound > glyphs.lowerBound
            return cutsStart || first < next && covered[next - 1].upperBound > glyphs.upperBound ? nil : spots[first ..< next]
        }
    }

    private static func plainSpots(of box: TextBox, left: CGFloat, top: CGFloat, height: Int, scale: CGFloat, space: CGColorSpace) -> PlainSpots? {
        let origin = CGPoint(x: left, y: top)
        if let known = box.gpuiPlainSpots, known.origin == origin, known.height == height, known.scale == scale, known.space == space { return known }
        guard !box.smoothFonts(at: scale) else { return nil }
        var spots: [Spot] = [], covered: [Range<Int>] = []
        let refusal = place(box, color: CGColor.loomSRGB(red: 1, green: 1, blue: 1, alpha: 1), left: left, top: top, height: height, scale: scale, space: space, into: &spots) { covered += $0 }
        guard refusal == nil, spots.count == covered.count else { return nil }
        let placed = PlainSpots(origin: origin, height: height, scale: scale, space: space, spots: spots, covered: covered)
        box.gpuiPlainSpots = placed
        return placed
    }

    private static let reach = 4
    private static var clusters: [Cluster: GPUIGlyph] = [:]

    static func purge() {
        clusters.removeAll()
        GPUIFigureKey.purge()
        GPUIGlyphFace.purge()
    }

    private static func overlap(_ a: Spot, _ b: Spot) -> Bool { a.glyph.touches(b.glyph, dx: b.x - a.x, dy: b.y - a.y) }

    private static func join(_ spots: inout [Spot], from first: Int, covered: inout [Range<Int>], draw: (ArraySlice<Range<Int>>, ArraySlice<Spot>) -> GPUIGlyph?) -> Bool {
        var start = first, write = first
        while start < spots.count {
            var end = start + 1, current = start
            while current < end {
                let limit = min(current + reach + 1, spots.count)
                if let next = (end ..< limit).last(where: { overlap(spots[current], spots[$0]) }) { end = next + 1 }
                current += 1
            }
            if end == start + 1 {
                if write != start { spots[write] = spots[start] }
            } else {
                let anchor = spots[start]
                let cluster = Cluster(parts: spots[start ..< end].map { .init(glyph: $0.glyph.resource.handle, x: $0.x - anchor.x, y: $0.y - anchor.y) })
                let known = clusters[cluster]
                guard let mask = known ?? draw(covered[(start - first) ..< (end - first)], spots[start ..< end]) else { return false }
                if known == nil {
                    if clusters.count >= 2048 { clusters.removeAll() }
                    clusters[cluster] = mask
                }
                spots[write] = Spot(glyph: mask, x: anchor.x + mask.left, y: anchor.y + mask.top, color: anchor.color)
            }
            covered[write - first] = covered[start - first].lowerBound ..< covered[end - first - 1].upperBound
            start = end
            write += 1
        }
        if write < spots.count {
            spots.removeSubrange(write...)
            covered.removeSubrange((write - first)...)
        }
        return true
    }

    private struct Placer {
        let box: TextBox, base: UInt32
        let left: CGFloat, top: CGFloat, height: Int
        let scale: CGFloat, space: CGColorSpace
        var plain: PlainSpots?
        var note: (([Range<Int>]) -> Void)?
        var glyphs: [CGGlyph] = []
        var positions: [CGPoint] = []
        var covered: [Range<Int>] = []
        var passed = 0
        var next = 0

        mutating func place(_ line: LoomShapedLine, at origin: CGPoint, painted colors: [(range: NSRange, color: CGColor)] = [], smooth: Bool,
                            placement: LinePlacement? = nil, into spots: inout [Spot]) -> Refusal? {
            for run in GPUIGlyphRun.runs(in: line, painted: colors) {
                let count = run.count, before = passed
                passed += count
                if run.hasDelegate { continue }
                let known = plain?.part(before ..< passed, from: &next)
                if known == nil, run.hasUnsupportedAttributes { return .attribute }
                let ink = box.inkColors == nil && run.usesContextColor ? base
                    : (run.paint ?? box.runInk(run.attributes)).map(GPUIColor.packed) ?? (box.inkColors == nil ? 0xFF : base)
                if let known {
                    if ink & 0xFF > 0 { spots.append(contentsOf: known.lazy.map { Spot(glyph: $0.glyph, x: $0.x, y: $0.y, color: ink) }) }
                    #if DEBUG
                    copiedSpots += known.count
                    #endif
                    continue
                }
                guard let font = run.font else { return .attribute }
                guard run.hasIdentityMatrix else { return .matrix }
                if ink & 0xFF == 0, note == nil { continue }
                if glyphs.count < count {
                    glyphs = [CGGlyph](repeating: 0, count: count)
                    positions = [CGPoint](repeating: .zero, count: count)
                }
                run.copy(glyphs: &glyphs, positions: &positions)
                let face = GPUIGlyphFace.face(font, scale: scale, color: ink, smooth: smooth, space: space)
                if font.size * scale > CGFloat(maximumGlyph) / 2 { return .size }
                let first = spots.count
                covered.removeAll(keepingCapacity: true)
                if spots.isEmpty { spots.reserveCapacity(count) }
                covered.reserveCapacity(count)
                for index in 0 ..< count {
                    let x = (left + origin.x + positions[index].x) * scale, y = (top + origin.y - positions[index].y) * scale
                    guard x.isFinite, y.isFinite, abs(x) < coordinateLimit, abs(y) < coordinateLimit else { return .size }
                    if let placement, !face.canShiftCanvasHeight(at: y) { placement.needsSameHeight = true }
                    if let spot = face.spot(glyphs[index], x: x, y: y, height: height, color: ink) {
                        spots.append(spot)
                        covered.append(index ..< index + 1)
                    }
                }
                let joined = face.colored || covered.count < 2 || join(&spots, from: first, covered: &covered) { [glyphs, positions, left, top, scale] part, covered in
                    GPUIGlyph(run: part.map { glyphs[$0.lowerBound] }, positions: part.map { positions[$0.lowerBound] }, font: font, at: CGPoint(x: left + origin.x, y: top + origin.y),
                              covering: covered, scale: scale, ink: face.ink, smooth: smooth)
                }
                if !joined { return .size }
                note?(covered.map { before + $0.lowerBound ..< before + $0.upperBound })
            }
            return nil
        }
    }

    private static func place(_ box: TextBox, color: CGColor, left: CGFloat, top: CGFloat, height: Int, scale: CGFloat, space: CGColorSpace,
                              into spots: inout [Spot], placement: LinePlacement? = nil, reusing previous: GPUIText? = nil, note: (([Range<Int>]) -> Void)? = nil) -> Refusal? {
        let colors = box.colorRanges, smooth = box.smoothFonts(at: scale)
        let plain = smooth || placement != nil ? nil : box.highlightBase.flatMap { plainSpots(of: $0, left: left, top: top, height: height, scale: scale, space: space) }
        var placer = Placer(box: box, base: GPUIColor.packed(color), left: left, top: top, height: height, scale: scale, space: space, plain: plain, note: note)
        for index in (placement?.reuse(previous, height: height, into: &spots) ?? 0) ..< min(box.lines.count, box.origins.count) {
            if let refusal = placer.place(box.lines[index], at: box.origins[index], painted: colors, smooth: smooth, placement: placement, into: &spots) { return refusal }
            placement?.ends.append(spots.count)
        }
        return nil
    }

    private static func refusal(_ box: TextBox, _ backgrounds: [(figure: LoomBackgroundFigure, color: CGColor)], left: CGFloat, top: CGFloat, width: Int, height: Int, scale: CGFloat) -> Refusal? {
        let tallest = CGFloat(maximumMask) / scale - 2
        if !box.quotes.isEmpty {
            let area = CGRect(x: left, y: top, width: box.size.width, height: box.size.height).applying(CGAffineTransform(scaleX: scale, y: scale))
            if !CGRect(x: 0, y: 0, width: width, height: height).contains(area) || box.quotes.contains(where: { $0.frame.height > tallest }) { return .quote }
        }
        return backgrounds.contains { $0.figure.rects.reduce(CGRect.null) { $0.union($1) }.height > tallest } ? .background : nil
    }

    private static func figures(_ box: TextBox, _ backgrounds: [(figure: LoomBackgroundFigure, color: CGColor)], whole: Bool, color: CGColor, left: CGFloat, top: CGFloat, width: Int, height: Int, scale: CGFloat, space: CGColorSpace) -> Figures? {
        let offset = CGPoint(x: left, y: top), canvas = CGSize(width: width, height: height)
        var placer = Placer(box: box, base: GPUIColor.packed(color), left: left, top: top, height: height, scale: scale, space: space)
        var layers: [[Spot]] = [[]], quads: [GPUIQuad] = []
        func add(_ spots: [Spot]) {
            let isCovered = spots.contains { spot in layers[layers.count - 1].contains { $0.covers(spot.ink, of: spot.glyph.colored ? nil : spot.color) } }
            if isCovered { layers.append(spots) } else { layers[layers.count - 1] += spots }
        }
        func fill(_ rect: CGRect, radius: CGFloat, columns: CGFloat? = nil, squaresBottom: Bool = false, color: CGColor) -> Bool {
            let color = GPUIColor.packed(color)
            let frame = LoomPaintBounds(x: rect.minX + offset.x, y: rect.minY + offset.y, width: rect.width, height: rect.height)
            let shape = loom_text_figure(frame, canvas.width, canvas.height, scale, radius, Double(columns ?? .infinity), squaresBottom, color)
            func mask(_ side: LoomPaintMask) -> Bool {
                guard !side.clip.rect.isEmpty else { return true }
                guard let spot = GPUIFigureKey.spot(.rounded(side.shape.rect, radius: radius), at: .zero, in: side.clip.rect, scale: scale, color: color) else { return false }
                add([spot])
                return true
            }
            guard !whole, shape.split, !layers.contains(where: { $0.contains { $0.covers(shape.middle.rect, of: color) } }) else { return mask(shape.full) }
            for row in [shape.head, shape.body, shape.tail] where row.color != 0 { quads.append(GPUIQuad(rect: row.frame.rect, fill: row.color)) }
            return mask(shape.left) && mask(shape.right)
        }
        func mark(_ rect: CGRect, _ draw: (CGContext) -> Void) -> Bool {
            guard let mark = GPUIGlyph(marking: rect, at: offset, in: canvas, scale: scale, space: space, draw: draw) else { return false }
            add([Spot(glyph: mark, x: mark.left, y: mark.top, color: 0xFF)])
            return true
        }
        for quote in box.quotes {
            let frame = quote.frame, radius = TextQuoteMetrics.radius
            guard fill(frame, radius: radius, color: quote.fill) else { return nil }
            if let line = quote.header, let bar = quote.headerFrame {
                guard fill(bar, radius: radius, squaresBottom: true, color: quote.headerFill) else { return nil }
                var title: [Spot] = []
                guard placer.place(line, at: quote.headerOrigin, smooth: true, into: &title) == nil else { return nil }
                add(title)
            }
            if let icon = quote.icon {
                let rect = box.iconFrame(icon, of: quote)
                guard mark(rect, { quote.drawIcon(icon, at: rect, in: $0) }) else { return nil }
            }
            let isPlain = quote.secondary == nil && LoomGPUIFlatScenePlan.isWhole(minX: left + frame.minX, minY: top + frame.minY, width: frame.width, height: frame.height, scale: scale)
            guard isPlain ? fill(frame, radius: radius, columns: TextQuoteMetrics.bar, color: quote.color) : mark(quote.bar, quote.drawBar) else { return nil }
        }
        for (figure, tint) in backgrounds {
            if case let .rounded(rect, radius) = figure {
                guard fill(rect, radius: radius, color: tint) else { return nil }
            } else {
                guard let spot = GPUIFigureKey.spot(figure, at: offset, in: CGRect(origin: .zero, size: canvas), scale: scale, color: GPUIColor.packed(tint)) else { return nil }
                add([spot])
            }
        }
        return Figures(quads: quads, layers: layers.filter { !$0.isEmpty }.map { GPUIText(width: width, height: height, spots: $0, layered: true) { nil } })
    }
}
#endif
