import AppKit
import LoomCore

private struct IconTintKey: Hashable {
    let source: ObjectIdentifier
    let color: CGColor
    let width: CGFloat
    let height: CGFloat
    let scale: CGFloat
    let flipX: Bool
    let flipY: Bool
}

private let iconTintsLock = NSLock()
private let iconTintsCache = LoomImageCache<IconTintKey>(byteLimit: 1024 * 1024, countLimit: 64)

public extension LoomImageTransform {
    static func undoOrientation(_ orientation: CGImagePropertyOrientation, of image: CGImage) -> CGImage? {
        undoOrientation(rawValue: orientation.rawValue, of: image)
    }
}

public extension NSImage {
    convenience init(cgImage: CGImage, scale: CGFloat, orientation: CGImagePropertyOrientation) {
        self.init(cgImage: cgImage, size: cgImage.systemSize)
    }
}

extension NSImage {
    func precomposed(_ color: CGColor? = nil, flipVertical: Bool = false, flipHorizontal: Bool = false, scale: CGFloat = System.backingScale, zoom: CGFloat = 1) -> CGImage {
        var rect = CGRect(x: 0, y: 0, width: size.width * zoom, height: size.height * zoom)
        let scale = scale.isZero ? System.backingScale : scale
        guard let image = cgImage(forProposedRect: &rect, context: nil, hints: nil) else {
            return CGContext.bitmap(size: rect.size, scale: scale, clear: true).makeImage()!
        }
        let key = color.flatMap { color -> IconTintKey? in
            guard zoom == 1, size.width <= 64, size.height <= 64 else { return nil }
            return IconTintKey(source: ObjectIdentifier(image), color: color, width: size.width, height: size.height, scale: scale, flipX: flipHorizontal, flipY: flipVertical)
        }
        if let key {
            iconTintsLock.lock()
            let cached = iconTintsCache.get(key, owner: image) ?? nil
            iconTintsLock.unlock()
            if let cached { return cached }
        }
        let result: CGImage
        if let color, !flipVertical, !flipHorizontal, zoom == 1, CGFloat(image.width) == size.width * scale, CGFloat(image.height) == size.height * scale {
            result = LoomImageTransform.tinted(image, color: color, space: deviceColorSpace)
        } else {
            let context = CGContext.bitmap(size: rect.size, scale: scale, clear: true)
            context.withFlippedContext(horizontal: flipHorizontal, vertical: flipVertical) { ctx in
                ctx.interpolationQuality = .high
                guard let color else { ctx.draw(image, in: rect); return }
                let mask = CGRect(origin: .zero, size: ctx.size)
                ctx.clip(to: mask, mask: image)
                ctx.setFillColor(color)
                ctx.fill(mask)
            }
            result = context.makeImage()!
        }
        if let key, result.bytesPerRow * result.height <= 64 * 1024 {
            iconTintsLock.lock()
            iconTintsCache.set(key, result, owner: image)
            iconTintsLock.unlock()
        }
        return result
    }
}

final class LoomIconImageRep: NSImageRep {
    public let drawing: LoomIconDrawing

    public init(_ drawing: LoomIconDrawing) {
        self.drawing = drawing
        super.init()
        size = drawing.vector.size
        hasAlpha = true
        isOpaque = false
        pixelsWide = NSImageRepMatchesDevice
        pixelsHigh = NSImageRepMatchesDevice
    }

    public required init?(coder: NSCoder) {
        return nil
    }

    public override func draw() -> Bool {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
        drawing.draw(in: ctx, rect: CGRect(origin: .zero, size: size), flipped: false)
        return true
    }

    public override func copy(with zone: NSZone? = nil) -> Any {
        let copy = LoomIconImageRep(drawing)
        copy.size = size
        return copy
    }
}

public final class LoomIconMaskRep: NSImageRep, LoomIconPixels {
    public let bitmap: LoomIconBitmap
    private let memo = LoomWeakMemo<CGImage>()

    public init(_ bitmap: LoomIconBitmap, size: NSSize) {
        self.bitmap = bitmap
        super.init()
        self.size = size
        hasAlpha = true
        isOpaque = false
        pixelsWide = bitmap.image.width
        pixelsHigh = bitmap.image.height
    }

    public required init?(coder: NSCoder) {
        return nil
    }

    public var colored: CGImage? { memo.value { bitmap.colored() } }

    public var holdsColored: Bool { memo.isHeld }

    func bitmapRep() -> NSImageRep {
        guard let image = colored else { return self }
        let rep = NSBitmapImageRep(cgImage: image)
        rep.size = size
        return rep
    }

    public override func draw() -> Bool {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
        bitmap.draw(in: ctx, rect: CGRect(origin: .zero, size: size))
        return true
    }

    public override func copy(with zone: NSZone? = nil) -> Any {
        LoomIconMaskRep(bitmap, size: size)
    }
}

final class LoomIconImage: NSImage, @unchecked Sendable {
    private let model = LoomIconImageModel<LoomIconMaskRep, LoomIconRaster>()

    public var vector: LoomVector? { model.source?.vector }
    public var scaling: LoomVectorTable.Scaling { model.source?.scaling ?? .vector }

    public static func make(_ vector: LoomVector, scaling: LoomVectorTable.Scaling, raster: LoomIconRaster = .shared) -> LoomIconImage? {
        guard LoomIconImagePlan.acceptsVectorSize(vector.size) else { return nil }
        let image = LoomIconImage(size: vector.size)
        image.model.start(.init(vector: vector, scaling: scaling, raster: raster))
        if scaling == .vector { image.addRepresentation(LoomIconImageRep(LoomIconDrawing(vector))) }
        return image
    }

    public var rasteredScales: [Int] { model.scales }

    public func prepare(scale: Int) {
        model.prepare(scale: scale) { source in
            guard let bitmap = source.raster.bitmap(source.vector, size: source.vector.size, scale: CGFloat(scale)) else { return nil }
            if bitmap.isMask {
                let rep = LoomIconMaskRep(bitmap, size: source.vector.size)
                addRepresentation(rep)
                return .mask(rep)
            }
            let rep = NSBitmapImageRep(cgImage: bitmap.image)
            rep.size = source.vector.size
            addRepresentation(rep)
            return .colored
        }
    }

    public override func bestRepresentation(for rect: NSRect, context: NSGraphicsContext?, hints: [NSImageRep.HintKey: Any]?) -> NSImageRep? {
        model.exclusively {
            for scale in LoomIconRasterPolicy.scales(density: LoomIconImage.density(rect: rect, size: size, context: context, hints: hints)) { prepare(scale: scale) }
            guard let best = super.bestRepresentation(for: rect, context: context, hints: hints) else { return nil }
            let mask = best as? LoomIconMaskRep ?? model.mask(width: best.pixelsWide, height: best.pixelsHigh)
            return mask?.bitmapRep() ?? best
        }
    }

    public override func copy(with zone: NSZone? = nil) -> Any {
        guard let source = model.source, let copy = LoomIconImage.make(source.vector, scaling: source.scaling, raster: source.raster) else { return super.copy(with: zone) }
        copy.size = size
        for scale in rasteredScales { copy.prepare(scale: scale) }
        return copy
    }

    static func density(rect: NSRect, size: NSSize, context: NSGraphicsContext?, hints: [NSImageRep.HintKey: Any]?) -> CGFloat? {
        let device: CGAffineTransform
        if let ctm = hints?[.ctm] as? AffineTransform {
            device = CGAffineTransform(a: ctm.m11, b: ctm.m12, c: ctm.m21, d: ctm.m22, tx: 0, ty: 0)
        } else if let ctm = hints?[.ctm] as? NSAffineTransform {
            let t = ctm.transformStruct
            device = CGAffineTransform(a: t.m11, b: t.m12, c: t.m21, d: t.m22, tx: 0, ty: 0)
        } else if let cg = context?.cgContext {
            device = cg.userSpaceToDeviceSpaceTransform
        } else {
            return nil
        }
        return LoomIconRasterPolicy.density(device, drawing: size, in: rect)
    }
}
