import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

public enum LoomImageTransform {
    public static func slice(_ mode: String) -> NSEdgeInsets? {
        guard case let .slice(insets) = LoomImagePlacement(mode) else { return nil }
        return NSEdgeInsets(top: insets.top, left: insets.leading, bottom: insets.bottom, right: insets.trailing)
    }

    public static func nine(_ mode: String) -> NSEdgeInsets? {
        guard case let .nine(insets) = LoomImagePlacement(mode) else { return nil }
        return NSEdgeInsets(top: insets.top, left: insets.leading, bottom: insets.bottom, right: insets.trailing)
    }

    public static func contentsCenter(_ insets: NSEdgeInsets, imageSize: CGSize) -> CGRect {
        guard imageSize.width > 0, imageSize.height > 0 else { return CGRect(x: 0, y: 0, width: 1, height: 1) }
        var r = CGRect(x: 0, y: 0, width: 1, height: 1)
        if insets.left > 0 || insets.right > 0 {
            r.origin.x = (insets.left + 0.49) / imageSize.width
            r.size.width = (imageSize.width - (insets.left + insets.right + 1) + 0.02) / imageSize.width
        }
        if insets.top > 0 || insets.bottom > 0 {
            r.origin.y = (insets.top + 0.49) / imageSize.height
            r.size.height = (imageSize.height - (insets.top + insets.bottom + 1) + 0.02) / imageSize.height
        }
        return r
    }

    static func forEachSlice(_ imageSize: CGSize, in bounds: CGRect, insets: NSEdgeInsets, _ draw: (CGRect, CGRect) -> Void) {
        func flipped(_ rect: CGRect) -> CGRect { CGRect(x: rect.minX, y: bounds.minY + bounds.maxY - rect.maxY, width: rect.width, height: rect.height) }
        let insets = Insets(top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right)
        for (target, picture) in LoomImagePlacement.nine(insets).parts(of: imageSize, in: bounds) { draw(flipped(target), flipped(picture)) }
    }

    public static func drawRect(_ imageSize: CGSize, in bounds: CGRect, mode: String) -> CGRect {
        (LoomImagePlacement(mode) ?? .fill).rect(of: imageSize, in: bounds)
    }

    static func clips(_ mode: String) -> Bool { LoomImagePlacement(mode)?.clips == true }

    static func placement(_ natural: CGSize, in rect: CGRect, mode: String, radius: CGFloat) -> (target: CGRect, source: CGRect)? {
        guard slice(mode) == nil, nine(mode) == nil else { return nil }
        let bounds = CGRect(origin: .zero, size: rect.size)
        let full = drawRect(natural, in: bounds, mode: mode.isEmpty ? "fit" : mode)
        let shown = radius > 0 || clips(mode) ? full.intersection(bounds) : full
        guard full.width > 0, full.height > 0, !shown.isNull, radius == 0 || shown == bounds else { return nil }
        let source = CGRect(x: (shown.minX - full.minX) / full.width, y: (full.maxY - shown.maxY) / full.height, width: shown.width / full.width, height: shown.height / full.height)
        let target = CGRect(x: rect.minX + shown.minX, y: rect.minY + bounds.maxY - shown.maxY, width: shown.width, height: shown.height)
        return (target, source)
    }

    public static func inverseOrientationTransform(rawValue: UInt32, width: Double, height: Double) -> (a: Double, b: Double, c: Double, d: Double, tx: Double, ty: Double) {
        switch rawValue {
        case 2: return (-1, 0, 0, 1, width, 0)
        case 3: return (-1, 0, 0, -1, width, height)
        case 4: return (1, 0, 0, -1, 0, height)
        case 5: return (0, -1, -1, 0, width, height)
        case 6: return (0, 1, -1, 0, width, 0)
        case 7: return (0, 1, 1, 0, 0, 0)
        case 8: return (0, -1, 1, 0, 0, height)
        default: return (1, 0, 0, 1, 0, 0)
        }
    }

    public static func undoOrientation(rawValue: UInt32, of image: LoomPixelImage) -> LoomPixelImage? {
        let t = inverseOrientationTransform(rawValue: rawValue, width: Double(image.width), height: Double(image.height))
        let transform = CGAffineTransform(a: CGFloat(t.a), b: CGFloat(t.b), c: CGFloat(t.c), d: CGFloat(t.d), tx: CGFloat(t.tx), ty: CGFloat(t.ty))
        let bounds = CGRect(origin: .zero, size: image.pixelSize).applying(transform)
        return redrawn(image, width: Int(bounds.width), height: Int(bounds.height), transform: transform.concatenating(CGAffineTransform(translationX: -bounds.minX, y: -bounds.minY)))
    }

    static func applyEffects(_ pixels: inout [UInt8], width: Int, height: Int, rowBytes: Int, scale: CGFloat, options: LoomImageOptions) {
        if options.blur > 0, let kernel = LoomImageBlur.kernelSize(radius: Double(options.blur * scale)) {
            LoomImageBlur.boxBlurARGB8888(&pixels, width: width, height: height, bytesPerRow: rowBytes, kernel: kernel, passes: 3)
        }
        if options.hasCorners {
            LoomPixelEffect.corners.draw(&pixels, width: width, height: height, rowBytes: rowBytes,
                                         [scale, options.topLeft, options.topRight, options.bottomLeft, options.bottomRight])
        }
    }

    public static func apply(_ image: LoomPixelImage, size: CGSize, scale: CGFloat, options: LoomImageOptions) -> LoomPixelImage? {
        guard scale > 0, let (width, height) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale, rounding: .toNearestOrAwayFromZero) else { return nil }
        let natural = CGSize(width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale)
        var drawing = LoomPictureDrawing(size: CGSize(width: CGFloat(width), height: CGFloat(height)), space: LoomRasterSpace.sRGB)
        drawing.transform = CGAffineTransform(scaleX: scale, y: scale)
        drawing.draw(image, in: drawRect(natural, in: CGRect(origin: .zero, size: size), mode: options.contentMode), quality: .medium, blend: .copy)
        guard options.blur > 0 || options.hasCorners else { return drawing.image() }
        return drawing.image { pixels, width, height, rowBytes in
            applyEffects(&pixels, width: width, height: height, rowBytes: rowBytes, scale: scale, options: options)
        }
    }

    static func copiedRows(from data: Data, bytesPerRow: Int, height: Int, flippingRows: Bool) -> Data? {
        guard LoomImageTransformOptionsPlan.hasValidPixelBuffer(bytesPerRow: bytesPerRow, dataCount: data.count, height: height) else { return nil }
        var bytes = Data(capacity: bytesPerRow * height)
        for y in 0 ..< height {
            let start = data.startIndex + LoomImageTransformOptionsPlan.copiedRowIndex(y: y, height: height, flippingRows: flippingRows) * bytesPerRow
            bytes.append(data[start ..< start + bytesPerRow])
        }
        return bytes
    }
}

enum LoomPixelEffect: Double {
    case corners = 2
    case shadow = 3

    func draw(_ pixels: inout [UInt8], width: Int, height: Int, rowBytes: Int, _ parameters: [CGFloat]) {
        let w = Double(width), h = Double(height)
        let program = [w, h, Double(rowBytes), 0, 0, w, 0, h, 0, 0, rawValue] + parameters.map { Double($0) }
        LoomSoftwarePasses.report(loom_pixels_draw(program, program.count, [], 0, [], 0, &pixels, pixels.count))
    }
}
