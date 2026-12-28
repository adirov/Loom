#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

public struct LoomInkScene {
    public let document: Document
    public let root: Element
    public let frame: CGRect
    public let theme: LoomTheme
    public let labels: [String: LoomCoreTextBackend.Label]
}

public protocol LoomInkBackend: LoomPictureBackend {
    func image(of scene: LoomInkScene, width: Int, height: Int, space: LoomColorSpace?, over previous: LoomPixelImage?) -> LoomPixelImage?
    func draw(_ scene: LoomInkScene, in context: LoomDrawingContext, dirtyRect: CGRect) -> Bool
}

public final class LoomContextInk {
    private let document: Document
    let runtime: LoomRuntime
    private let measurer = LoomLabelMeasurer()
    private lazy var layout = LoomHostLayout(measurer: measurer)
    private var labels: [String: LoomCoreTextBackend.Label] = [:]

    public init(document: Document, trust: LoomTrust) {
        self.document = document
        runtime = LoomRuntime(document: document, libraries: .standard, trust: trust)
        layout.fractionalFrames = true
    }

    public func prepare(state: [String: Value], size: CGSize, theme: LoomTheme, fonts: [String: LoomFont], labels: [String: LoomCoreTextBackend.Label] = [:]) {
        let resolved = resolve(state: state, theme: theme, fonts: fonts)
        measurer.theme = resolved
        self.labels = labels
        runtime.invalidateAllLayout()
        _ = layout.placePage(runtime, in: size)
    }

    private var inkBackend: LoomInkBackend? { LoomPictureBackends.current as? LoomInkBackend }

    var scene: LoomInkScene {
        LoomInkScene(document: document, root: runtime.root, frame: CGRect(origin: .zero, size: size), theme: measurer.theme, labels: labels)
    }

    public func attachmentImage() -> LoomImage? { renderedImage(scale: 2).map { LoomImage($0, size: size) } }

    public func renderedImage(scale: CGFloat, colorSpace: LoomColorSpace? = nil, over previous: LoomPixelImage? = nil) -> LoomPixelImage? {
        guard let pixels = Self.renderPixels(in: CGRect(origin: .zero, size: size), scale: scale, over: previous) else { return nil }
        return image(width: pixels.width, height: pixels.height, space: colorSpace, over: previous)
    }

    public func renderedImage(pixelWidth: Int, pixelHeight: Int, space: LoomColorSpace, quality: LoomPictureDrawing.Quality = .automatic, isOpaque: Bool = false) -> LoomPixelImage? {
        guard size.width > 0, size.height > 0, pixelWidth > 0, pixelHeight > 0 else { return nil }
        return image(width: pixelWidth, height: pixelHeight, space: space, over: nil)
    }

    private func image(width: Int, height: Int, space: LoomColorSpace?, over previous: LoomPixelImage?) -> LoomPixelImage? {
        inkBackend?.image(of: scene, width: width, height: height, space: space, over: previous)
    }

    @discardableResult
    public func draw(in context: LoomDrawingContext, dirtyRect: CGRect, flipped: Bool = true) -> Bool {
        inkBackend?.draw(scene, in: context, dirtyRect: dirtyRect) == true || (context as? LoomBitmapContext)?.draw(self, dirtyRect: dirtyRect) == true
    }

    func picture(in visible: CGRect, scale: CGFloat) -> (image: LoomPixelImage, frame: CGRect)? {
        let whole = CGRect(origin: .zero, size: size), shared = whole.intersection(visible)
        guard scale > 0, !shared.isNull, !shared.isEmpty else { return nil }
        guard let backend = LoomPictureBackends.current as? LoomContextPictureBackend else { return renderedImage(scale: scale).map { ($0, whole) } }
        let left = (shared.minX * scale).rounded(.down), top = (shared.minY * scale).rounded(.down)
        let right = (shared.maxX * scale).rounded(.up), bottom = (shared.maxY * scale).rounded(.up)
        let region = CGRect(x: left / scale, y: top / scale, width: (right - left) / scale, height: (bottom - top) / scale)
        return backend.image(of: scene, region: region, scale: scale).map { ($0, region) }
    }
}
#endif
