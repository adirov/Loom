import Foundation
import LoomGeometry
import LoomCore
import LoomCoreAnimationCA
import QuartzCore

extension CALayer: LoomCaptureLayer {}

extension CARenderer: LoomCaptureRenderer {
    func commitCaptureTransaction() { LoomLayerTransaction.commit() }
    func flushCaptureTransaction() { LoomLayerTransaction.flush() }
    func beginCaptureFrame() { beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil) }
}

typealias LoomLayerCopyLimit = LoomCaptureLimit<CALayer>
typealias LoomLayerCopy = LoomCaptureTree<CALayer, LoomCapturedProperties>

extension LoomLayerCopy {
    static func filtersAlpha(_ layer: CALayer) -> Bool {
        LoomElementCapturePlan.filtersAlpha(layer) { ($0 as? LoomLayer)?.surface?.morphology != nil }
    }

    convenience init?(_ layer: CALayer, presentation: Bool, limit: LoomLayerCopyLimit? = nil, drawsMissingContents: Bool = true) {
        self.init(layer, limit: limit) { LoomCapturedProperties($0, presentation: presentation, drawsMissingContents: drawsMissingContents) }
    }

    func make() -> CALayer { make { $0.make() } }
}

struct LoomCapturedProperties {
    private let kind: LoomCaptureNodeKind
    private let snapshot: LoomCapturePropertySnapshot<Any>
    #if (DEBUG || LOOM_BENCH) && os(macOS)
    private var blend: Any?
    #endif

    init?(_ layer: CALayer, presentation: Bool, drawsMissingContents: Bool = true) {
        guard let classified = LoomCaptureNodePolicy.classify(
            isSkippedLayer: layer is CAReplicatorLayer || layer is CAEmitterLayer || layer is CAMetalLayer || layer is CATransformLayer,
            isShapeLayer: layer is CAShapeLayer,
            isGradientLayer: layer is CAGradientLayer
        ) else { return nil }
        let shown = presentation ? layer.presentation() ?? layer : layer
        let includeCornerCurve: Bool
        if #available(macOS 10.15, *) { includeCornerCurve = true } else { includeCornerCurve = false }
        kind = classified
        snapshot = LoomCapturePropertySnapshot(
            kind: classified,
            includeCornerCurve: includeCornerCurve,
            readValue: { shown.value(forKey: $0) },
            captureContents: {
                LoomCaptureNodePolicy.resolveContents(
                    shown.contents,
                    canReuse: {
                        let type = CFGetTypeID($0 as AnyObject)
                        return type == CGImage.typeID || type == IOSurfaceGetTypeID()
                    },
                    draw: { drawsMissingContents ? Self.drawn(layer) : nil },
                    fallback: {
                        #if (DEBUG || LOOM_BENCH) && os(macOS)
                        return (layer as? TextLayer)?.gpuiText?.picture
                        #else
                        return nil
                        #endif
                    }
                )
            },
            readFilters: { layer.filters },
            copyFilter: { ($0 as? NSObject)?.copy() }
        )
        #if (DEBUG || LOOM_BENCH) && os(macOS)
        if LoomHeadless.enabled { blend = layer.compositingFilter }
        #endif
    }

    private static func drawn(_ layer: CALayer) -> CGImage? {
        let canvas = LoomCaptureCanvas(covering: layer.bounds.size, scale: layer.contentsScale)
        guard LoomShaderTextureSpec.valid(canvas.width, canvas.height), let ctx = LoomShaderState.context(canvas.width, canvas.height) else { return nil }
        ctx.concatenate(canvas.transform(for: layer.bounds))
        layer.draw(in: ctx)
        return ctx.makeImage()
    }

    func make() -> CALayer {
        let layer: CALayer
        switch kind {
        case .plain: layer = LoomShaderSource()
        case .shape:
            let shape = LoomActionlessShape()
            shape.fillColor = nil
            layer = shape
        case .gradient: layer = LoomActionlessGradient()
        }
        snapshot.apply(writeValue: { layer.setValue($1, forKey: $0) }, writeContents: { layer.contents = $0 }, writeFilters: { layer.filters = $0 })
        #if (DEBUG || LOOM_BENCH) && os(macOS)
        if let blend { layer.compositingFilter = blend }
        #endif
        return layer
    }
}

enum LoomElementCapture {
    static func contains(_ layer: LoomHostLayer, in view: LoomView) -> Bool {
        guard let native = layer.appKitLayer else { return false }
        return native === view.contentLayer || native.isDescendant(of: view.contentLayer)
    }

    static func contentsScale(of layer: LoomHostLayer) -> CGFloat? { layer.appKitLayer?.contentsScale }

    struct BackingLayers {
        private let layers: [CALayer]
        private let pageCount: Int?
        var onPage: Bool { pageCount != nil }
        private let key = "loom.elementBacking." + UUID().uuidString

        init(_ parts: some Sequence<LoomHostLayer>, of element: Element, in view: LoomView, withHosted: Bool) {
            let page = view.captureLayers(of: element)
            pageCount = page?.count
            var layers = page ?? parts.compactMap { $0.appKitLayer }
            if withHosted, page != nil, let live = view.rustPage {
                layers += live.mediaLayers(in: element, outside: layers)
            } else if withHosted {
                let hosted = LoomRowMotion.nativeLayers(in: element, view: view, rowLayers: layers)
                layers.append(contentsOf: hosted)
                if element.kind == .media, let own = view.nativeView(for: element)?.layer, own.superlayer != nil,
                   !hosted.contains(where: { $0 === own }) { layers.append(own) }
            }
            self.layers = layers
        }

        func isAttached(_ element: Element, in view: LoomView) -> Bool {
            guard let count = pageCount, !layers.isEmpty, let root = view.layer, var current = view.captureLayers(of: element), current.count == count else { return false }
            if count < layers.count, let page = view.rustPage { current += page.mediaLayers(in: element, outside: current) }
            return layers.elementsEqual(current, by: ===) && current.allSatisfy { $0.isDescendant(of: root) }
        }

        func picture(_ element: Element, in view: LoomView, frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
            guard let root = view.layer, isAttached(element, in: view) else { return nil }
            return LoomLayerSnapshot.image(of: layers, in: frame, relativeTo: root, scale: scale)
        }

        func displayed(in frame: CGRect, view: LoomView) -> (frame: CGRect, image: LoomPixelImage)? {
            guard let window = view.window, let root = view.layer,
                  let reference = layers.first(where: { LoomLayerSnapshot.opacity(of: $0, relativeTo: root) > 0 }) else { return nil }
            let model = reference.convert(reference.bounds, to: root), shown = LoomLayerSnapshot.frame(of: reference, relativeTo: root)
            let area = LoomElementPicturePlan.displayedArea(frame, model: model, shown: shown, visible: view.bounds.intersection(view.visibleRect))
            return LoomLayerSnapshot.image(of: layers, in: area, relativeTo: root, scale: window.backingScaleFactor).map { (area, $0) }
        }

        func conceal(_ hidden: Bool, for seconds: TimeInterval?) {
            if hidden { LoomLayerConceal.hide(layers, key: key, safety: seconds) }
            else { LoomLayerConceal.show(layers, key: key) }
        }
    }

    static func picture(of layer: LoomHostLayer, in bounds: CGRect, scale: CGFloat) -> LoomPixelImage? {
        guard let own = layer.appKitLayer else { return nil }
        let flipped = own.contentsAreFlipped() || own.isGeometryFlipped || own.superlayer?.contentsAreFlipped() == true
        return LoomRaster.image(in: bounds, scale: scale, flipped: flipped) { own.render(in: $0) }
    }

    static func picture(of parts: [(LoomHostLayer, CGRect)], in frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
        parts.isEmpty ? nil : LoomRaster.image(in: frame, scale: scale) { context in
            for (layer, child) in parts {
                context.saveGState()
                context.translateBy(x: child.minX - layer.bounds.minX, y: child.minY - layer.bounds.minY)
                layer.appKitLayer?.render(in: context)
                context.restoreGState()
            }
        }
    }

    static let idle = LoomCaptureRendererCache<CARenderer>.idle
    private static var cache = LoomCaptureRendererCache<CARenderer>()
    static var renderersMade: Int { cache.renderersMade }

    private static func renderer(_ texture: MTLTexture, device: MTLDevice, queue: MTLCommandQueue) -> CARenderer {
        guard #available(macOS 10.14, *) else { return CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: LoomRasterSpace.sRGB]) }
        return cache.acquire(
            device: ObjectIdentifier(device),
            reuse: { $0.setDestination(texture) },
            make: { CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: LoomRasterSpace.sRGB, kCARendererMetalCommandQueue: queue]) }
        )
    }

    static func releaseRenderer(on worker: DispatchQueue, after delay: Double = idle) {
        let request = cache.requestRelease()
        worker.asyncAfter(deadline: .now() + delay) { cache.release(request) }
    }

    static func clearedTexture(width: Int, height: Int, mipmapped: Bool, device: MTLDevice, queue: MTLCommandQueue) -> MTLTexture? {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: mipmapped)
        d.usage = [.shaderRead, .renderTarget]
        d.storageMode = .private
        guard let texture = device.makeTexture(descriptor: d), let clear = queue.makeCommandBuffer() else { return nil }
        let pass = MTLRenderPassDescriptor(clearing: texture)
        guard let encoder = clear.makeRenderCommandEncoder(descriptor: pass) else { return nil }
        encoder.endEncoding()
        clear.commit()
        return texture
    }

    static func texture(_ copy: LoomLayerCopy, width: Int, height: Int, scale: CGFloat, mipmapped: Bool, device: MTLDevice, queue: MTLCommandQueue) -> MTLTexture? {
        guard let texture = clearedTexture(width: width, height: height, mipmapped: mipmapped, device: device, queue: queue) else { return nil }
        let renderer = renderer(texture, device: device, queue: queue)
        LoomLayerTransaction.begin(animated: false)
        renderer.submitCapture(canvas(copy.make(), layout: LoomCaptureCanvas(width: width, height: height, scale: scale)), flushAfterDetach: true)
        if LoomElementCapturePlan.shouldGenerateMipmaps(mipmapped: mipmapped, mipmapLevelCount: texture.mipmapLevelCount) {
            guard let buffer = queue.makeCommandBuffer(), let blit = buffer.makeBlitCommandEncoder() else { return nil }
            blit.generateMipmaps(for: texture)
            blit.endEncoding()
            buffer.commit()
        }
        return texture
    }

    static func canvas(_ root: CALayer, layout: LoomCaptureCanvas, origin: CGPoint = .zero) -> CALayer {
        let canvas = LoomShaderSource()
        canvas.anchorPoint = .zero
        canvas.frame = layout.frame
        canvas.sublayerTransform = CATransform3DMakeAffineTransform(layout.transform)
        root.anchorPoint = .zero
        root.position = .zero
        root.transform = CATransform3DIdentity
        root.opacity = 1
        root.isHidden = false
        let holder = LoomShaderSource()
        holder.anchorPoint = .zero
        holder.frame = layout.holder
        holder.bounds.origin = origin
        holder.isGeometryFlipped = true
        holder.addSublayer(root)
        canvas.addSublayer(holder)
        return canvas
    }
}

public enum LoomLayerSnapshot {
    public static func image(of layer: CALayer, native: (scale: CGFloat, space: CGColorSpace)? = nil) -> CGImage? {
        let size = layer.bounds.size
        let scale = native?.scale ?? max(1, layer.contentsScale)
        guard let context = bitmap(size, scale: scale, nativeSpace: native?.space) else { return nil }
        if native != nil { layer.render(in: context); return context.makeImage() }
        if layer.isGeometryFlipped || layer.contentsAreFlipped() {
            context.translateBy(x: 0, y: size.height)
            context.scaleBy(x: 1, y: -1)
        }
        LoomLayerTransaction.still { draw(layer, in: context, scale: scale) }
        return context.makeImage()
    }

    public static func frame(of layer: CALayer, relativeTo root: CALayer) -> CGRect {
        if let displayed = layer.presentation(), let displayedRoot = root.presentation() {
            return displayed.convert(displayed.bounds, to: displayedRoot)
        }
        return layer.convert(layer.bounds, to: root)
    }

    public static func opacity(of layer: CALayer, relativeTo root: CALayer) -> CGFloat {
        var result: CGFloat = 1
        var ancestor: CALayer? = layer
        while let current = ancestor, current !== root {
            if current.isHidden { return 0 }
            result *= CGFloat(current.presentation()?.opacity ?? current.opacity)
            ancestor = current.superlayer
        }
        return result
    }

    public static func image(of layers: [CALayer], in rect: CGRect, relativeTo root: CALayer, scale: CGFloat) -> CGImage? {
        func composite(_ draw: (CGImage, CGRect, CGFloat) -> Void) -> Bool {
            var hasContent = false
            for layer in LoomLayerSnapshotPlan.orderedSiblings(layers, parent: \.superlayer, children: { $0.sublayers ?? [] }, depth: \.zPosition) {
                let frame = frame(of: layer, relativeTo: root), opacity = opacity(of: layer, relativeTo: root)
                guard opacity > 0, frame.intersects(rect), let image = image(of: layer) else { continue }
                draw(image, LoomLayerSnapshotPlan.drawRect(frame: frame, in: rect), opacity)
                hasContent = true
            }
            return hasContent
        }
        #if LOOM_NO_SWIFT_ENGINE
        guard rect.size.width >= 1, rect.size.height >= 1, let size = LoomRuntimeLimits.bitmap(width: rect.width, height: rect.height, scale: scale) else { return nil }
        var picture = LoomPictureDrawing(size: CGSize(width: size.width, height: size.height))
        picture.transform = CGAffineTransform(scaleX: scale, y: scale)
        guard composite({ picture.draw($0, in: $1, opacity: $2) }) else { return nil }
        var readable = true
        let pixels = LoomSoftwarePicture(picture) { image in
            guard let grid = LoomPixelGrid(image) else { readable = false; return nil }
            return grid
        }
        return readable ? pixels?.grid.image : nil
        #else
        guard let context = bitmap(rect.size, scale: scale) else { return nil }
        return composite { context.setAlpha($2); context.draw($0, in: $1) } ? context.makeImage() : nil
        #endif
    }

    public static func containsMask(_ layer: CALayer) -> Bool {
        layer.mask != nil || layer.sublayers?.contains(where: containsMask) == true
    }

    private static func bitmap(_ size: CGSize, scale: CGFloat, nativeSpace: CGColorSpace? = nil) -> CGContext? {
        guard let metrics = LoomLayerSnapshotPlan.pixelMetrics(size: size, scale: scale, usesNativeSpace: nativeSpace != nil) else { return nil }
        let bgra = CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue
        let context = CGContext(data: nil, width: metrics.width, height: metrics.height, bitsPerComponent: 8, bytesPerRow: metrics.bytesPerRow,
                                space: nativeSpace ?? CGColorSpaceCreateDeviceRGB(), bitmapInfo: nativeSpace == nil ? CGImageAlphaInfo.premultipliedLast.rawValue : bgra)
        context?.scaleBy(x: scale, y: scale)
        return context
    }

    private static func draw(_ layer: CALayer, in context: CGContext, scale: CGFloat, documentOrigin: CGPoint? = nil) {
        let document = documentOrigin != nil
        guard document || containsMask(layer) else { return renderAlone(layer, in: context) }
        if let text = layer as? TextLayer, text.showingOneImage({ draw(text, in: context, scale: scale, documentOrigin: documentOrigin) }) { return }
        context.saveGState()
        if layer.masksToBounds {
            if layer.cornerRadius > 0 {
                context.addPath(CGPath(roundedRect: layer.bounds, cornerWidth: layer.cornerRadius, cornerHeight: layer.cornerRadius, transform: nil))
                context.clip()
            } else {
                context.clip(to: layer.bounds)
            }
        }
        if let mask = layer.mask, let image = maskImage(mask, owner: layer, scale: scale) { context.clip(to: layer.bounds, mask: image) }
        if let documentOrigin, let text = layer as? TextLayer, let box = text.box, let layout = text.snapshotParagraph {
            let origin = TextLayer.origin(box, bounds: text.bounds, inset: text.inset, align: text.align)
            context.translateBy(x: -documentOrigin.x, y: -documentOrigin.y)
            layout.draw(in: context, at: CGPoint(x: origin.x + documentOrigin.x, y: origin.y + documentOrigin.y))
            context.restoreGState()
            return
        }
        let shown = (layer.sublayers ?? []).filter { !$0.isHidden }
        shown.forEach { $0.isHidden = true }
        context.saveGState()
        if document && layer.contents != nil && !layer.contentsAreFlipped() {
            context.translateBy(x: 0, y: 2 * layer.bounds.midY)
            context.scaleBy(x: 1, y: -1)
        }
        renderAlone(layer, in: context)
        context.restoreGState()
        shown.forEach { $0.isHidden = false }
        flipSublayers(of: layer, in: context)
        for sublayer in LoomLayerSnapshotPlan.ordered(shown, depth: \.zPosition) {
            place(sublayer, in: context, scale: scale, documentOrigin: documentOrigin)
        }
        context.restoreGState()
    }

    private static func renderAlone(_ layer: CALayer, in context: CGContext) {
        let opacity = layer.opacity
        if opacity != 1 { layer.opacity = 1 }
        LoomView.renderLayerWithoutMask(layer, in: context)
        if opacity != 1 { layer.opacity = opacity }
    }

    private static func flipSublayers(of layer: CALayer, in context: CGContext) {
        guard layer.isGeometryFlipped else { return }
        context.translateBy(x: 0, y: layer.bounds.minY + layer.bounds.maxY)
        context.scaleBy(x: 1, y: -1)
    }

    private static func place(_ layer: CALayer, in context: CGContext, scale: CGFloat, documentOrigin: CGPoint? = nil) {
        let document = documentOrigin != nil
        guard !layer.isHidden, layer.opacity > 0 else { return }
        context.saveGState()
        context.translateBy(x: layer.position.x, y: layer.position.y)
        if CATransform3DIsAffine(layer.transform) { context.concatenate(CATransform3DGetAffineTransform(layer.transform)) }
        context.translateBy(x: -layer.bounds.width * layer.anchorPoint.x - layer.bounds.minX, y: -layer.bounds.height * layer.anchorPoint.y - layer.bounds.minY)
        let cutout = document && (layer as? LoomLayer)?.surface?.blend == "sourceOut"
        if cutout {
            context.clip(to: layer.bounds)
            context.setBlendMode(.sourceOut)
        }
        let shadow = document && layer.shadowPath == nil && layer.shadowOpacity > 0
        if shadow, let color = layer.shadowColor {
            let offset = CGSize(width: layer.shadowOffset.width * scale, height: -layer.shadowOffset.height * scale)
            context.setShadow(offset: offset, blur: 2 * layer.shadowRadius * scale, color: color.copy(alpha: color.alpha * CGFloat(layer.shadowOpacity)))
        }
        let grouped = layer.opacity < 1 || cutout || (shadow && (layer as? TextLayer)?.snapshotParagraph == nil)
        if grouped {
            context.setAlpha(CGFloat(layer.opacity))
            context.beginTransparencyLayer(auxiliaryInfo: nil)
        }
        draw(layer, in: context, scale: scale, documentOrigin: documentOrigin)
        if grouped { context.endTransparencyLayer() }
        context.restoreGState()
    }

    private static func maskImage(_ mask: CALayer, owner: CALayer, scale: CGFloat) -> CGImage? {
        let bounds = owner.bounds
        guard let context = bitmap(bounds.size, scale: scale) else { return nil }
        context.translateBy(x: -bounds.minX, y: -bounds.minY)
        flipSublayers(of: owner, in: context)
        place(mask, in: context, scale: scale)
        return alphaImage(context)
    }

    private static func alphaImage(_ context: CGContext) -> CGImage? {
        let width = context.width, height = context.height, stride = context.bytesPerRow
        guard height > 0, let data = context.makeImage()?.dataProvider?.data as Data?,
              let alpha = LoomLayerSnapshotPlan.extractAlphaChannel(from: [UInt8](data), width: width, height: height, bytesPerRow: stride),
              let provider = CGDataProvider(data: Data(alpha) as CFData) else { return nil }
        return CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.none.rawValue), provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }
}

public extension LoomLayerSnapshot {
    static func image(of host: LoomLayerHost, space: CGColorSpace = CGColorSpaceCreateDeviceRGB()) -> CGImage? {
        if host.hasPendingUpdate { host.updateNow() }
        let size = host.size, scale = host.scale
        guard size.width * scale <= 8192, size.height * scale <= 8192,
              let context = bitmap(size, scale: scale, nativeSpace: space) else { return nil }
        context.translateBy(x: 0, y: size.height)
        context.scaleBy(x: 1, y: -1)
        render(host, in: context)
        return context.makeImage()
    }

    static func render(_ host: LoomLayerHost, in context: CGContext, at origin: CGPoint = .zero) {
        if host.hasPendingUpdate { host.updateNow() }
        LoomLayerTransaction.begin(animated: false)
        context.saveGState()
        context.translateBy(x: origin.x, y: origin.y)
        draw(host.layer, in: context, scale: host.scale, documentOrigin: origin)
        context.restoreGState()
        LoomLayerTransaction.commit()
    }
}

private extension TextLayer {
    var snapshotParagraph: LoomTextKitParagraph? {
        guard let box, let paragraph = box.nativeParagraph, box.hostContentFilter == nil, box.hostDecoration == nil,
              box.spoilers.isEmpty, box.emojis.isEmpty, selection == nil else { return nil }
        return paragraph
    }
}

#if (DEBUG || LOOM_BENCH) && os(macOS)
  @objc private protocol EmitterBehaviorKind {
    @objc(type) var emitterBehaviorType: String { get }
  }

  extension GPUIParticleCurve {
    fileprivate static func all(of emitting: NSObject) -> [GPUIParticleCurve] {
      let behaviors = emitting.value(forKey: LoomParticleColors.behaviorsKey) as? [NSObject] ?? []
      return behaviors.compactMap { behavior in
        guard (behavior as AnyObject).emitterBehaviorType == "valueOverLife",
          let keyPath = behavior.value(forKey: "keyPath") as? String,
          let values = behavior.value(forKey: "values") as? [NSNumber]
        else { return nil }
        let locations = behavior.value(forKey: "locations") as? [NSNumber] ?? []
        return GPUIParticleCurve(
          keyPath: keyPath, values: values.map { CGFloat($0.doubleValue) },
          locations: locations.map { CGFloat($0.doubleValue) },
          additive: behavior.value(forKey: "additive") as? Bool ?? false)
      }
    }
  }

  extension CGImage: GPUIParticleTexture {}

  extension GPUIParticleSample where Image == CGImage {
    fileprivate init(_ emitter: CAEmitterLayer) {
      let rects = emitter.value(forKey: "emitterRects") as? [NSValue] ?? []
      self.init(
        position: emitter.emitterPosition, size: emitter.emitterSize,
        shape: emitter.emitterShape.rawValue,
        outline: emitter.emitterMode == .outline, rects: rects.map(\.rectValue),
        seed: UInt64(emitter.seed))
      let shared = GPUIParticleCurve.all(of: emitter)
      for cell in emitter.emitterCells ?? [] where cell.isEnabled {
        var input = GPUIParticleCell(
          birthRate: cell.birthRate, lifetime: cell.lifetime, lifetimeRange: cell.lifetimeRange,
          emitterBirthRate: emitter.birthRate, emitterLifetime: emitter.lifetime)
        input.velocity = cell.velocity
        input.velocityRange = cell.velocityRange
        input.longitude = cell.emissionLongitude
        input.range = cell.emissionRange
        input.acceleration = CGPoint(x: cell.xAcceleration, y: cell.yAcceleration)
        input.scale = cell.scale
        input.scaleRange = cell.scaleRange
        input.scaleSpeed = cell.scaleSpeed
        if let parts = cell.color?.converted(
          to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components,
          parts.count >= 4
        {
          input.color = SIMD4(
            Double(parts[0]), Double(parts[1]), Double(parts[2]), Double(parts[3]))
        }
        input.colorRange = SIMD4(
          Double(cell.redRange), Double(cell.greenRange), Double(cell.blueRange),
          Double(cell.alphaRange))
        input.colorSpeed = SIMD4(
          Double(cell.redSpeed), Double(cell.greenSpeed), Double(cell.blueSpeed),
          Double(cell.alphaSpeed))
        input.curves = GPUIParticleCurve.all(of: cell)
        let image = cell.contents.flatMap {
          CFGetTypeID($0 as AnyObject) == CGImage.typeID ? ($0 as! CGImage) : nil
        }
        append(
          input, image: image, contentsScale: cell.contentsScale,
          velocity: CGFloat(emitter.velocity),
          scale: CGFloat(emitter.scale), curves: shared)
      }
    }
  }

  extension GPUIParticleSource {
    init(_ emitter: CAEmitterLayer) {
      self = GPUIParticleSample(emitter).source
    }
  }

  final class GPUIParticleEmitters {
    private let runs = GPUIParticleRuns<CAEmitterLayer, CGImage>()
    private var tints = GPUIParticleTintCache<CGImage>()

    func beginFrame() { runs.beginFrame() }

    func restarted() -> [ObjectIdentifier] {
      runs.restarted { emitter in
        let shown = emitter.presentation() ?? emitter
        return shown.emitterCells?.contains {
          $0.isEnabled && $0.birthRate * shown.birthRate > 0 && $0.lifetime * shown.lifetime > 0
        } ?? false
      }
    }

    func particles(of emitter: CAEmitterLayer, at time: Double) -> (
      images: [CGImage?], particles: [GPUIParticle], isLive: Bool
    ) {
      let now = CGFloat(emitter.convertTime(time, from: nil))
      return runs.particles(
        of: emitter, at: now, sample: GPUIParticleSample(emitter.presentation() ?? emitter))
    }

    func image(_ image: CGImage, tinted tint: UInt32) -> CGImage? {
      tints.image(image, tinted: tint) { masked in
        let channels = GPUIColor.channels(masked)
        guard
          let color = CGColor(
            colorSpace: LoomRasterSpace.sRGB, components: [channels.r, channels.g, channels.b, 1]),
          let context = CGContext(
            data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
            bytesPerRow: 0, space: LoomRasterSpace.sRGB, bitmapInfo: LoomBitmap.bgra)
        else { return nil }
        let rect = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        context.draw(image, in: rect)
        context.setBlendMode(.sourceIn)
        context.setFillColor(color)
        context.fill(rect)
        return context.makeImage()
      }
    }
  }
#endif
