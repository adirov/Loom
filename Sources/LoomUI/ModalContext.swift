import Foundation
import LoomCore
import LoomNavigation

extension LoomModalMorph {
    public static var roundedCornerRadius: ((LoomHost) -> CGFloat?)?

    static func systemReducesMotion() -> Bool { LoomMotionPreferences.reduceMotion }
    static func systemScreenHeight() -> CGFloat? { LoomScreens.frames.first?.height }

    static let settings = LoomModalTransition.Settings(
        reduceMotion: { LoomModalMorph.reduceMotion() },
        durationScale: { LoomModalMorph.durationScale() },
        snapshot: snapshotImage,
        configureMask: { $0.actions = ["position": NSNull(), "bounds": NSNull(), "path": NSNull()] },
        prepareViews: { LoomModalView.prepare($0.compactMap(\.appKitView), attach: $1) },
        makeDelegate: LoomAnimationCompletion.init
    )

    static func displayedBounds(_ host: LoomHost) -> CGRect {
        host.appKitView.map(LoomModalTransition.displayedBounds) ?? host.bounds
    }

    public static func controlImage(_ host: LoomHost) -> CGImage? {
        ModalMorphCapture.controlImage(isAttached: host.attachedBounds != nil, size: host.bounds.size, hasChildren: !host.childHosts.isEmpty, contents: {
            picture(host.hostLayer?.contents)
        }, capture: { controlImage(host, rect: displayedBounds(host)) })
    }

    public static func controlImage(_ host: LoomHost, rect: CGRect) -> CGImage? {
        guard let view = host.appKitView else { return nil }
        return ModalMorphCapture.request(rect: rect, windowNumber: view.window?.windowNumber) { rect in
            view.window?.convertToScreen(view.convert(rect, to: nil)) ?? rect
        }.flatMap(image)
    }

    static func picture(_ contents: Any?) -> CGImage? {
        guard let contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID else { return nil }
        return (contents as! CGImage)
    }

    public static func snapshotImage(_ host: LoomHost) -> CGImage? {
        ModalMorphCapture.snapshot(size: host.bounds.size, cached: {
            host.appKitView?.layoutSubtreeIfNeeded()
            return host.displayedImage()
        }, isBlank: isMostlyBlank, rendered: { renderToImage(host) })
    }

    private static func renderToImage(_ host: LoomHost) -> CGImage? {
        guard let layer = host.hostLayer else { return nil }
        let scale = host.hostScale ?? 2
        guard let (width, height) = LoomModalMorphGeometry.snapshotPixelSize(boundsSize: host.bounds.size, scale: scale),
              let ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
            return nil
        }
        forceLayerDisplay(host)
        ctx.translateBy(x: 0, y: CGFloat(height))
        ctx.scaleBy(x: scale, y: -scale)
        layer.render(in: ctx)
        return ctx.makeImage()
    }

    private static func forceLayerDisplay(_ host: LoomHost) {
        host.hostLayer?.setNeedsDisplay()
        host.hostLayer?.displayIfNeeded()
        for child in host.childHosts { forceLayerDisplay(child) }
    }

    public static func controlShape(_ host: LoomHost, coverageRatio: CGFloat = 0.7) -> (radius: CGFloat, corners: CACornerMask) {
        LoomModalMorphGeometry.controlShape(
            root: host,
            allCorners: allCorners,
            coverageRatio: coverageRatio,
            boundsSize: { $0.bounds.size },
            overrideRadius: { roundedCornerRadius?($0) },
            providedShape: { ($0 as? LoomMorphCornerProviding).map { ($0.morphCornerRadius, $0.morphCorners) } },
            layerCornerRadius: { $0.hostLayer?.cornerRadius ?? 0 },
            children: { $0.childHosts }
        )
    }
}
