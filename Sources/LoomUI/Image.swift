import Foundation
import LoomCore

public extension LoomImage {
    init(_ image: CGImage) { self.init(image, size: image.systemSize) }

    init?(vector: LoomVector, scaling: LoomVectorTable.Scaling = .vector, raster: LoomIconRaster = .shared) {
        guard let image = LoomIconImage.make(vector, scaling: scaling, raster: raster) else { return nil }
        self.init(image)
    }

    func precomposed(_ color: CGColor? = nil, flipVertical: Bool = false, flipHorizontal: Bool = false, scale: CGFloat = System.backingScale, zoom: CGFloat = 1) -> CGImage {
        nsImage.precomposed(color, flipVertical: flipVertical, flipHorizontal: flipHorizontal, scale: scale, zoom: zoom)
    }

    internal static func iconFactory() -> (LoomVector) -> LoomImage? {
        let raster = LoomIconRaster(byteLimit: 4 << 20, countLimit: 1024)
        return { LoomImage(vector: $0, raster: raster) }
    }
}

extension LoomCaptureMask {
    static func make(_ done: @escaping (LoomCaptureMask) -> Void) { make(deliver: LoomImagePipeline.onMain, done) }

    static func blocks(_ layer: CALayer) -> Bool { layer.mask is LoomCaptureMask || layer.mask is Placeholder }
    static func protect(_ layer: CALayer) {
        let placeholder = Placeholder()
        layer.mask = placeholder
        make { [weak layer, weak placeholder] mask in
            guard let layer, let placeholder, layer.mask === placeholder else { return }
            mask.frame = layer.bounds
            swap(&mask.mask, &placeholder.mask)
            layer.mask = mask
        }
    }
}

extension ImageLayer: LoomImageLoadDisplay {
    var displayLayer: CALayer { self }
    var displayedImage: CGImage? {
        get { contents as! CGImage? }
        set { removeAnimation(forKey: "contents"); applyLoaded(newValue, animated: false) }
    }
    var offeredImage: CGImage? {
        guard offersShown, let contents, CFGetTypeID(contents as AnyObject) == CGImage.typeID else { return nil }
        return (contents as! CGImage)
    }
    var loadRasterSpace: CGColorSpace? { rasterSpace }

    func setPreventsCapture(_ preventsCapture: Bool) {
        if preventsCapture { LoomCaptureMask.protect(self) } else { mask = nil }
    }

    func applyLoadedImage(_ image: CGImage?, animated: Bool) {
        let fades = image != nil && animated && contents != nil
        if !fades { removeAnimation(forKey: "contents") }
        applyLoaded(image, animated: fades)
    }
}

extension LoomImageLoad {
    static func makeDisplay() -> any LoomImageLoadDisplay {
        let layer = ImageLayer()
        layer.anchorPoint = .zero
        return layer
    }
}

public extension LoomImageOptions {
    func cornerPath(in rect: CGRect) -> CGPath { LoomCornerRadii(self).path(rect) }
}

public protocol LoomInlineMedia: LoomHostedContent {
    func setPlayable(_ playable: Bool)
}

extension LoomInlineMedia {
    var inlineLayer: CALayer? { layer }
    func enter(_ host: LoomHost?) { hosted(in: host?.appKitView) }
}

extension LoomCornerRadii {
    init(_ options: LoomImageOptions) {
        self.init()
        topLeading = options.topLeft
        topTrailing = options.topRight
        bottomLeading = options.bottomLeft
        bottomTrailing = options.bottomRight
    }
}
