import Foundation

extension LoomRasterSpace {
    public static let sRGB = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    public static var device: CGColorSpace { CGColorSpaceCreateDeviceRGB() }
    private static let lock = NSLock()
    private static var registry = LoomRasterSpaceRegistry<CGColorSpace>(defaultSpace: sRGB)

    static func canonical(_ space: CGColorSpace?) -> CGColorSpace {
        lock.lock()
        defer { lock.unlock() }
        return registry.canonical(space, isRGB: space?.model == .rgb)
    }

    public static func context(width: Int, height: Int, space: CGColorSpace = sRGB) -> CGContext? {
        guard space.model == .rgb else { return nil }
        return CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(width), space: space, bitmapInfo: LoomBitmap.bgra)
    }

    static func isChromatic(_ color: CGColor) -> Bool {
        LoomRasterSpacePlan.isChromaticComponents(color.converted(to: sRGB, intent: .defaultIntent, options: nil)?.components)
    }

    static func isChromatic(_ image: CGImage) -> Bool {
        let w = image.width, h = image.height
        guard LoomRasterSpacePlan.canSampleChromaticPixels(width: w, height: h),
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: LoomRasterSpacePlan.chromaticRowBytes(width: w), space: sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        guard let pixels = ctx.makeImage()?.dataProvider?.data else { return false }
        return isChromaticRGBA(Array(pixels as Data))
    }

    static func drawn(_ image: CGImage, space: CGColorSpace) -> CGImage {
        guard isChromatic(image), let bitmap = LoomBitmap(width: image.width, height: image.height, space: space, bitsPerComponent: 16, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue) else { return image }
        bitmap.context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return bitmap.makeImage() ?? image
    }

    static func isDeep(_ contents: Any?) -> Bool {
        guard let c = contents, CFGetTypeID(c as CFTypeRef) == CGImage.typeID else { return false }
        return LoomRasterSpacePlan.isDeepBitsPerComponent((c as! CGImage).bitsPerComponent)
    }
}
