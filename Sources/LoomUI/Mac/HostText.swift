import AppKit
import LoomCore

public typealias LoomDrawingContext = CGContext

public final class LoomTextKitParagraph {
    private let storage: NSTextStorage
    private let manager = NSLayoutManager()
    public let container: NSTextContainer

    public init(_ label: LoomCoreTextBackend.Label, width: CGFloat, padding: CGFloat) {
        storage = NSTextStorage(attributedString: label.bridged)
        container = NSTextContainer(size: CGSize(width: width, height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = padding
        manager.backgroundLayoutEnabled = false
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
    }

    public var size: CGSize {
        manager.ensureLayout(for: container)
        return manager.usedRect(for: container).size
    }

    public func layout(size: CGSize) -> LoomHostTextLayout? {
        let breaker = LoomTypesetter.Breaker(CTTypesetterCreateWithAttributedString(storage), length: storage.length)
        var lines: [CTLine] = []
        var origins: [CGPoint] = []
        var height: CGFloat = 0
        manager.enumerateLineFragments(forGlyphRange: manager.glyphRange(for: container)) { [manager, container] _, used, _, glyphs, _ in
            let range = manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
            lines.append(breaker.line(at: range.location, count: range.length))
            origins.append(CGPoint(x: used.minX + container.lineFragmentPadding, y: used.minY + manager.location(forGlyphAt: glyphs.location).y))
            height = max(height, used.height)
        }
        var result = LoomHostTextLayout(lines: lines, origins: origins, size: size, lineHeight: height, string: storage, paletteIdentity: 0, supported: true)?.withFixedColors()
        result?.nativeParagraph = self
        return result
    }

    public var boundingRect: CGRect {
        manager.boundingRect(forGlyphRange: manager.glyphRange(for: container), in: container)
    }

    public func draw(in context: CGContext, at origin: CGPoint) {
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
        manager.drawGlyphs(forGlyphRange: manager.glyphRange(for: container), at: origin)
        NSGraphicsContext.restoreGraphicsState()
    }
}

extension LoomHostTextLayout {
    private static let fastSupportedTypes: Set<CFTypeID> = [CTFontGetTypeID(), CGColor.typeID, CFStringGetTypeID(), CFNumberGetTypeID(), CFBooleanGetTypeID(), CFURLGetTypeID()]

    static func supportsAttributes(of string: NSAttributedString, vouchedKeys: Set<String>) -> Bool {
        let length = string.length
        var location = 0
        while location < length {
            var range = CFRange(location: 0, length: 0)
            let attributes = CFAttributedStringGetAttributes(string, location, &range) as NSDictionary
            guard supportsAttributes(attributes, vouchedKeys: vouchedKeys) else { return false }
            location = max(location + 1, range.location + range.length)
        }
        return true
    }

    static func supportsAttributes(_ attributes: NSDictionary, vouchedKeys: Set<String>) -> Bool {
        var supported = true
        attributes.enumerateKeysAndObjects { key, value, stop in
            if !vouchedKeys.isEmpty, let name = key as? String, vouchedKeys.contains(name) { return }
            if !isSupportedAttributeObject(value as AnyObject) {
                supported = false
                stop.pointee = true
            }
        }
        return supported
    }

    private static func isSupportedAttributeObject(_ object: AnyObject) -> Bool {
        if fastSupportedTypes.contains(CFGetTypeID(object)) { return true }
        if object.isKind(of: NSColor.self) || object.isKind(of: NSParagraphStyle.self) { return true }
        return object.isKind(of: NSNumber.self)
    }

    static func supportsAttributes(of line: CTLine, vouchedKeys: Set<String>) -> Bool {
        (CTLineGetGlyphRuns(line) as! [CTRun]).allSatisfy { supportsAttributes(CTRunGetAttributes($0) as NSDictionary, vouchedKeys: vouchedKeys) }
    }
}

extension LoomHostTextContentFilter {
    public func draw(_ line: CTLine, in context: CGContext) {
        for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
            draw(run, in: context, range: CFRange(location: 0, length: CTRunGetGlyphCount(run)))
        }
    }

    public func draw(_ run: CTRun, in ctx: CGContext, range: CFRange) {
        if run.hasColorGlyphs, drawColorGlyphs(run, in: ctx, range: range) { return }
        CTRunDraw(run, ctx, range)
    }

    private func drawColorGlyphs(_ run: CTRun, in ctx: CGContext, range: CFRange) -> Bool {
        var placement = ctx.textMatrix
        placement.tx = ctx.textPosition.x
        placement.ty = ctx.textPosition.y
        let bounds = CTRunGetImageBounds(run, nil, range).applying(placement).insetBy(dx: -1, dy: -1).integral
        let ctm = ctx.ctm
        let scale = max(1, abs(ctm.a * ctm.d - ctm.b * ctm.c).squareRoot())
        let width = ceil(bounds.width * scale), height = ceil(bounds.height * scale)
        guard !bounds.isNull, width > 0, height > 0, width <= 4096, height <= 4096 else { return false }
        let space = ctx.colorSpace.flatMap { $0.model == .rgb ? $0 : nil } ?? LoomRasterSpace.sRGB
        guard let offscreen = CGContext(data: nil, width: Int(width), height: Int(height), bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: LoomBitmap.bgra) else { return false }
        offscreen.scaleBy(x: scale, y: scale)
        if ctm.d < 0 {
            offscreen.translateBy(x: 0, y: bounds.height)
            offscreen.scaleBy(x: 1, y: -1)
        }
        offscreen.translateBy(x: -bounds.minX, y: -bounds.minY)
        offscreen.textMatrix = ctx.textMatrix
        offscreen.textPosition = ctx.textPosition
        CTRunDraw(run, offscreen, range)
        guard let data = offscreen.makeImage()?.dataProvider?.data else { return false }
        let rowBytes = offscreen.bytesPerRow
        var pixels = Array(data as Data)
        guard pixels.count == rowBytes * Int(height) else { return false }
        applyBGRA(&pixels, Int(width), Int(height), rowBytes)
        guard let image = LoomBitmap.image(pixels, width: Int(width), height: Int(height), bytesPerRow: rowBytes, space: space) else { return false }
        ctx.saveGState()
        if ctm.d < 0 {
            ctx.translateBy(x: 0, y: bounds.minY + bounds.maxY)
            ctx.scaleBy(x: 1, y: -1)
        }
        ctx.draw(image, in: bounds)
        ctx.restoreGState()
        return true
    }
}

extension TextBox {
    func hasSameHostInk(as other: TextBox) -> Bool {
        guard key.host != nil, other.key.host != nil, key.smooth == other.key.smooth,
              paletteIdentity == other.paletteIdentity, hostContentFilter?.id == other.hostContentFilter?.id,
              hostDecoration == nil, other.hostDecoration == nil, quotes.isEmpty, other.quotes.isEmpty,
              spoilers.isEmpty, other.spoilers.isEmpty, piece == nil, other.piece == nil,
              size == other.size, origins == other.origins, string == other.string, hostGlyphInk == other.hostGlyphInk,
              backgroundFills.elementsEqual(other.backgroundFills, by: ==), fills.elementsEqual(other.fills, by: ==),
              hostLineFills.elementsEqual(other.hostLineFills, by: { $0.elementsEqual($1, by: ==) }) else { return false }
        return lines.elementsEqual(other.lines) { a, b in
            a === b || a.glyphRuns.elementsEqual(b.glyphRuns) { lhs, rhs in
                guard lhs.glyphCount == rhs.glyphCount, lhs.attributes == rhs.attributes,
                      CTRunGetTextMatrix(lhs) == CTRunGetTextMatrix(rhs), CTRunGetStatus(lhs) == CTRunGetStatus(rhs) else { return false }
                var glyphs = [CGGlyph](repeating: 0, count: lhs.glyphCount), positions = [CGPoint](repeating: .zero, count: lhs.glyphCount)
                var nextGlyphs = glyphs, nextPositions = positions
                lhs.read(&glyphs, &positions)
                rhs.read(&nextGlyphs, &nextPositions)
                return glyphs == nextGlyphs && positions == nextPositions
            }
        }
    }

    func drawHostRun(_ run: CTRun, at origin: CGPoint, range: CFRange? = nil, in ctx: CGContext) {
        let range = range ?? CFRange(location: 0, length: CTRunGetGlyphCount(run))
        ctx.textPosition = origin
        if let filter = hostContentFilter {
            filter.draw(run, in: ctx, range: range)
        } else {
            CTRunDraw(run, ctx, range)
        }
    }
}

struct LoomInkTextLine {
    let line: CTLine
    let origin: CGPoint

    init?(label: LoomCoreTextBackend.Label, frame: CGRect, flush: CGFloat) {
        guard let layout = label.singleLine(maxWidth: frame.width), let line = layout.lines.first else { return nil }
        let x = CGFloat(CTLineGetPenOffsetForFlush(line, flush, Double(frame.width)))
        self.line = line
        origin = CGPoint(x: frame.minX + x, y: frame.minY + layout.origins[0].y)
    }

    func draw(in context: CGContext) {
        CTLineDraw(line, context)
    }
}

enum LoomHostInk {
    static var defaultFlatness: CGFloat { NSBezierPath.defaultFlatness }

    struct BezierShape {
        private let path: NSBezierPath

        static func oval(in frame: CGRect) -> BezierShape {
            BezierShape(path: NSBezierPath(ovalIn: frame))
        }

        static func roundedRect(_ frame: CGRect, radius: CGFloat) -> BezierShape {
            BezierShape(path: NSBezierPath(roundedRect: frame, xRadius: radius, yRadius: radius))
        }

        func fill() { path.fill() }
        func addClip() { path.addClip() }
    }

    static func drawing(in context: CGContext, flipped: Bool?, _ body: () -> Void) -> Bool {
        if NSGraphicsContext.current?.cgContext === context {
            body()
            return true
        }
        guard let flipped else { return false }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: flipped)
        body()
        return true
    }

    static func flippedImage(size: CGSize, _ draw: @escaping (CGContext, CGRect) -> Bool) -> LoomImage {
        LoomImage(NSImage(size: size, flipped: true) { rect in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            return draw(context, rect)
        })
    }
}

extension CGContext {
    var smoothsFontsAtItsScale: Bool {
        let device = userSpaceToDeviceSpaceTransform
        return LoomContextTextPlan.shouldSmoothFonts(ctmA: device.a, ctmB: device.b)
    }
}

enum LoomContextTextSource {
    case layout(AnyObject, CGPoint)
    case glyphs(NSLayoutManager, NSTextContainer, CGPoint)
}

extension LoomContextText {
    @available(macOS 12, *)
    public init(_ manager: NSTextLayoutManager, at point: CGPoint) {
        self.init(.layout(manager, point))
    }

    public init(_ layoutManager: NSLayoutManager, container: NSTextContainer, at point: CGPoint) {
        self.init(.glyphs(layoutManager, container, point))
    }

    func draw(in context: CGContext, dirtyRect: CGRect) {
        guard calibrated else { return drawText(in: context, dirtyRect: dirtyRect) }
        let smooths = context.smoothsFontsAtItsScale
        context.saveGState()
        context.configureGlyphs(smooth: smooths)
        drawText(in: context, dirtyRect: dirtyRect)
        context.restoreGState()
    }

    private func drawText(in context: CGContext, dirtyRect: CGRect) {
        switch storage {
        case let .point(text, point):
            text.draw(at: point)
        case let .rect(text, rect):
            text.draw(in: rect)
        case let .native(.layout(storage, origin)):
            guard #available(macOS 12, *), let manager = storage as? NSTextLayoutManager else { return }
            context.saveGState()
            context.translateBy(x: origin.x, y: origin.y)
            manager.enumerateTextLayoutFragments(from: nil, options: [.ensuresLayout]) { fragment in
                fragment.draw(at: fragment.layoutFragmentFrame.origin, in: context)
                return true
            }
            context.restoreGState()
        case let .native(.glyphs(manager, container, origin)):
            let visible = LoomContextTextPlan.visibleGlyphRect(dirtyRect: dirtyRect, origin: origin)
            let glyphs = manager.glyphRange(forBoundingRect: visible, in: container)
            guard LoomContextTextPlan.shouldDrawGlyphs(length: glyphs.length) else { return }
            manager.drawBackground(forGlyphRange: glyphs, at: origin)
            manager.drawGlyphs(forGlyphRange: glyphs, at: origin)
        }
    }
}

public struct LoomContextCanvas: LoomPaintCanvas {
    public typealias Shape = LoomContextShape
    public typealias Color = LoomContextColor

    let context: CGContext

    public func save() { context.saveGState() }
    public func restore() { context.restoreGState() }
    public func translate(x: CGFloat, y: CGFloat) { context.translateBy(x: x, y: y) }
    public func scale(x: CGFloat, y: CGFloat) { context.scaleBy(x: x, y: y) }
    public func concatenate(_ transform: CGAffineTransform) { context.concatenate(transform) }
    public func clip(to shape: Shape) { shape.addClip(in: context) }
    public func clip(to rect: CGRect, mask: CGImage) { context.clip(to: rect, mask: mask) }
    public func setFill(_ color: Color) { color.setFill(in: context) }
    public func setStroke(_ color: Color) { color.setStroke(in: context) }
    public func setLine(width: CGFloat) { context.setLineWidth(width) }
    public func setLine(cap: CGLineCap) { context.setLineCap(cap) }
    public func setLine(join: CGLineJoin) { context.setLineJoin(join) }
    public func setLine(dash: [CGFloat]) { context.setLineDash(phase: 0, lengths: dash) }
    public func fill(_ shape: Shape) { shape.fill(in: context) }
    public func fill(rect: CGRect) { context.fill(rect) }
    public func stroke(_ shape: Shape, width: CGFloat) { shape.stroke(in: context, width: width) }
    public func draw(text: LoomContextText, dirtyRect: CGRect) { text.draw(in: context, dirtyRect: dirtyRect) }
    public func draw(ink: LoomContextInk, dirtyRect: CGRect) { ink.draw(in: context, dirtyRect: dirtyRect) }
}

public typealias LoomContextNativeShape = NSBezierPath
public typealias LoomContextNativeColor = NSColor

public extension LoomContextShape {
    static func bezier(_ path: NSBezierPath) -> Self { .native(path) }
}

public extension LoomContextColor {
    static func appKit(_ color: NSColor) -> Self { .native(color) }
}

private extension LoomContextShape {
    func addClip(in context: CGContext) {
        switch self {
        case let .rect(rect): context.clip(to: rect)
        case let .ellipse(rect):
            context.addEllipse(in: rect)
            context.clip()
        case let .path(path):
            context.addPath(path)
            context.clip()
        case let .native(path): path.addClip()
        }
    }

    func fill(in context: CGContext) {
        switch self {
        case let .rect(rect): context.fill(rect)
        case let .ellipse(rect): context.fillEllipse(in: rect)
        case let .path(path):
            context.addPath(path)
            context.fillPath()
        case let .native(path): path.fill()
        }
    }

    func stroke(in context: CGContext, width: CGFloat) {
        switch self {
        case let .rect(rect): context.stroke(rect)
        case let .ellipse(rect): context.strokeEllipse(in: rect)
        case let .path(path):
            context.addPath(path)
            context.strokePath()
        case let .native(path):
            path.lineWidth = width
            path.stroke()
        }
    }
}

private extension LoomContextColor {
    func setFill(in context: CGContext) {
        switch self {
        case let .native(color): color.setFill()
        case let .coreGraphics(color): context.setFillColor(color)
        }
    }

    func setStroke(in context: CGContext) {
        switch self {
        case let .native(color): color.setStroke()
        case let .coreGraphics(color): context.setStrokeColor(color)
        }
    }
}

extension LoomPaintPlan where Canvas == LoomContextCanvas {
    @discardableResult
    public func draw(in context: CGContext, dirtyRect: CGRect, flipped: Bool? = nil) -> Bool {
        LoomHostInk.drawing(in: context, flipped: flipped) { replay(on: LoomContextCanvas(context: context), dirtyRect: dirtyRect) }
    }
}
