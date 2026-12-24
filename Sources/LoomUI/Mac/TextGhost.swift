import Foundation
import LoomCore
import LoomCoreAnimationCA

public final class LoomTextGhost {
    let layer = SimpleLayer()
    private let ink: SimpleLayer?
    private let blur: NSObject?
    public private(set) var image: CGImage?

    public init(_ image: CGImage? = nil, frame: CGRect = .zero, scale: CGFloat = 0, tint: CGColor? = nil, blurs: Bool = false, name: String? = nil) {
        let place: (SimpleLayer, CGRect) -> Void = {
            $0.frame = $1
            if scale > 0 { $0.contentsScale = scale }
        }
        ink = tint.map { color in
            let ink = SimpleLayer(), mask = SimpleLayer()
            ink.backgroundColor = color
            [ink, mask].forEach { place($0, CGRect(origin: .zero, size: frame.size)) }
            mask.contents = image
            ink.mask = mask
            return ink
        }
        self.image = image
        blur = blurs ? LoomVariableBlur.filter("gaussianBlur") : nil
        place(layer, frame)
        layer.name = name
        layer.contents = image
        ink.map(layer.addSublayer)
        if let blur { layer.filters = [blur] }
    }

    deinit { layer.removeFromSuperlayer() }

    public var frame: CGRect { layer.frame }

    public var opacity: Double {
        get { Double(layer.opacity) }
        set { layer.opacity = Float(newValue) }
    }

    public var tintOpacity: Double {
        get { Double(ink?.opacity ?? 0) }
        set { ink?.opacity = Float(newValue) }
    }

    public var blurRadius: Double = 0 {
        didSet { if blur != nil { layer.setValue(blurRadius, forKeyPath: "filters.gaussianBlur.inputRadius") } }
    }

    public func attach(to host: LoomHost, below other: LoomTextGhost? = nil) {
        guard let parent = host.appKitView?.layer else { return }
        if let other, other.layer.superlayer === parent { parent.insertSublayer(layer, below: other.layer) } else { parent.addSublayer(layer) }
    }

    public func pose(y: Double, scale: Double) {
        layer.setAffineTransform(CGAffineTransform(a: CGFloat(scale), b: 0, c: 0, d: CGFloat(scale), tx: 0, ty: CGFloat(y)))
    }

    public func mark(_ image: CGImage) {
        layer.contentsGravity = .center
        layer.contents = image
        self.image = image
    }

    public func center(in rect: CGRect, atLeast size: CGSize? = nil) {
        let size = size.map { CGSize(width: max(rect.width, $0.width), height: max(rect.height, $0.height)) } ?? layer.bounds.size
        layer.frame = CGRect(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2, width: size.width, height: size.height)
    }

    public func motion(_ carrier: String, in host: LoomHost) -> LoomKeyframePlayer.Target {
        .play(carrier, on: layer, flippedParent: host.appKitView?.isFlipped ?? false)
    }
}

public extension LoomRaster {
    static func text(size: CGSize, scale: CGFloat, space: CGColorSpace? = nil, flipped: Bool = true, draw: () -> Void) -> CGImage? {
        image(in: CGRect(origin: .zero, size: size), scale: scale, flipped: flipped, space: space ?? LoomRasterSpace.device) { context in
            _ = LoomContextInk.drawing(in: context, flipped: flipped, draw)
        }
    }
}
