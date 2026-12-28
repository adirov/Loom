import Foundation
import LoomCore
import LoomCoreAnimationCA

extension CALayer: AutomationSnapshotLayer {}

extension LoomView {
    @_spi(LoomTools) public func snapshotImage(scale: CGFloat, drawsNativeControls: Bool = false, space: CGColorSpace = LoomRasterSpace.sRGB) -> CGImage? {
        let size = bounds.size
        guard let (w, h, scale) = AutomationSnapshotPlan.viewPixels(size: size, scale: scale) else { return nil }
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.setFillColor(theme.color(nil, default: "background"))
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.scaleBy(x: scale, y: scale)
        let flippedSpace = !content.isGeometryFlipped && isFlipped
        if flippedSpace {
            ctx.translateBy(x: 0, y: size.height)
            ctx.scaleBy(x: 1, y: -1)
        }
        rustPage?.flushPendingSync()
        LoomLayerTransaction.flush()
        let planes = rustPage?.snapshotPlanes, main = planes?.main ?? content, lower = planes?.lower ?? belowView?.content
        var roots: [CALayer] = [main, lower, planes?.upper ?? raisedView?.content].compactMap { $0 }
        roots += scrollRaisedViews.values.map(\.content)
        roots += mediaContainers.values.compactMap { $0.document.raised?.content }
        let shaderFrames = LoomShaders.snapshotFrames(under: roots)
        defer { LoomLayerTransaction.still { shaderFrames.forEach { $0.removeFromSuperlayer() } } }
        if !renderer.metalGlass.isEmpty {
            renderer.drawMetalGlass(still: true)
            LoomLayerTransaction.flush()
        }
        if LoomMetalGlass.enabled {
            LoomMetalLens.drawAll()
            LoomLayerTransaction.flush()
        }
        lower?.render(in: ctx)
        AutomationSnapshotPlan.withOrderedLayers(main, withoutActions: LoomLayerTransaction.still) { main.render(in: ctx) }
        var composition = LoomSnapshotComposition(raised: raisedView)
        for container in mediaContainers.values where container.superview === self {
            guard let raised = container.document.raised, raised.superview === container.document else { continue }
            composition.addMedia(raised, container: container.frame, document: container.document.frame)
        }
        for view in scrollRaisedViews.values {
            guard let container = view.superview?.superview, container.superview === self else { continue }
            composition.addScroll(view, origin: view.convert(CGPoint.zero, to: self), clip: container.frame)
        }
        let controls = drawsNativeControls ? snapshotControls : []
        composition.render(controls: controls, belongsTo: { $0.isDescendant(of: $1) }, drawLayer: { view, origin, clip in
            ctx.saveGState()
            if let clip { ctx.clip(to: clip) }
            ctx.translateBy(x: origin.x, y: origin.y)
            (view === raisedView ? planes?.upper ?? view.content : view.content).render(in: ctx)
            ctx.restoreGState()
        }, drawControl: { view in
            if let (capture, image) = snapshotControl(view, scale: scale, flippedSpace: flippedSpace) {
                ctx.draw(image, capture: capture)
            }
        })
        if raisedView == nil { planes?.upper.render(in: ctx) }
        return ctx.makeImage()
    }
}

private extension CGContext {
    func draw(_ image: CGImage, capture: LoomSnapshotCapture) {
        saveGState()
        clip(to: capture.clip)
        setAlpha(capture.alpha)
        if capture.flipped {
            translateBy(x: capture.frame.minX, y: capture.frame.maxY)
            scaleBy(x: 1, y: -1)
            draw(image, in: CGRect(origin: .zero, size: capture.frame.size))
        } else {
            draw(image, in: capture.frame)
        }
        restoreGState()
    }
}
