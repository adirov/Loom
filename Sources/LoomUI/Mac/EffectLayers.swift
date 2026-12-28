import Foundation
import LoomCore

final class LoomGradientLayer: LoomActionlessGradient {
    var applied: Value = .null
    var appliedTheme = -1
}

class LoomShapeLayer: LoomActionlessShape {
    final var animatesPath = false
}

final class LoomPathLayer: LoomShapeLayer {}

final class LoomSlicedImageMask: LoomActionlessCALayer {
    private(set) var previousOwnerFlip: Bool?

    func setOwnerFlip(_ enabled: Bool, on owner: LoomLayer) {
        if enabled {
            guard previousOwnerFlip == nil else { return }
            previousOwnerFlip = owner.isGeometryFlipped
            if !owner.isGeometryFlipped { owner.isGeometryFlipped = true }
            for key in owner.animationKeys() ?? [] {
                if let animation = owner.animation(forKey: key) { follow(animation, forKey: key) }
            }
        } else if let previousOwnerFlip {
            self.previousOwnerFlip = nil
            if owner.isGeometryFlipped != previousOwnerFlip { owner.isGeometryFlipped = previousOwnerFlip }
            removeAllAnimations()
        }
    }

    func follow(_ animation: CAAnimation, forKey key: String) {
        if let bounds = Self.boundsAnimation(animation) {
            add(bounds, forKey: key)
        } else if self.animation(forKey: key) != nil {
            removeAnimation(forKey: key)
        }
    }

    private static func boundsAnimation(_ animation: CAAnimation) -> CAAnimation? {
        if let group = animation as? CAAnimationGroup {
            let bounds = group.animations?.compactMap(boundsAnimation) ?? []
            guard !bounds.isEmpty else { return nil }
            let copy = group.copy() as! CAAnimationGroup
            copy.animations = bounds
            copy.delegate = nil
            return copy
        }
        guard LoomEffectGeometry.isBoundsKeyPath((animation as? CAPropertyAnimation)?.keyPath) else { return nil }
        let copy = animation.copy() as! CAAnimation
        copy.delegate = nil
        return copy
    }
}

final class LoomBoxFillLayer: LoomShapeLayer {}

final class LoomBorderLayer: LoomShapeLayer {}

struct LoomDrawnBox: Hashable {
    static let cache = LoomImageCache<LoomDrawnBox>(byteLimit: 2 << 20, countLimit: 256)

    var color: CGColor
    var radii: LoomCornerRadii
    var size: CGSize
    var scale: CGFloat
    var space: CGColorSpace

    var contentsRect: CGRect {
        LoomEffectGeometry.drawnBoxContentsRect(size: size, scale: scale)
    }
}

public enum LoomEffects {
    public static func shapeLayer(scale: CGFloat) -> CAShapeLayer {
        let layer = LoomPathLayer()
        layer.contentsScale = scale
        return layer
    }

    public static func gradientLayer(scale: CGFloat) -> CAGradientLayer {
        let layer = LoomGradientLayer()
        layer.contentsScale = scale
        return layer
    }

    public static func videoLayer() -> LoomVideoLayer {
        let layer = LoomVideoLayer()
        layer.delegate = LoomActionlessDelegate.shared
        return layer
    }

    public static func vectorPath(_ data: StaticString) -> CGPath? { LoomPathData.path(data.description) }

    public static func polygonPath(_ points: [CGPoint]) -> CGPath {
        let path = CGMutablePath()
        path.addLines(between: points)
        path.closeSubpath()
        return path
    }

    public static func ellipsesPath(_ rects: [CGRect]) -> CGPath {
        let path = CGMutablePath()
        for rect in rects { path.addEllipse(in: rect) }
        return path
    }

    static func field(_ v: Value, _ name: String) -> Value? { LoomSurfaceValues.field(v, name) }

    static func pathTransform(_ path: CGPath, in bounds: CGRect, style: ElementStyle) -> CGAffineTransform {
        LoomEffectGeometry.pathTransform(boundingBox: path.boundingBoxOfPath, in: bounds, contentMode: style.contentMode)
    }

    static func outline(_ spec: LoomPathOutlineSpec) -> LoomPathOutline {
        LoomPathOutline(
            widths: spec.widths,
            cap: spec.cap == .round ? .round : spec.cap == .square ? .square : .butt,
            join: spec.join == .round ? .round : spec.join == .bevel ? .bevel : .miter
        )
    }

    static func outline(_ r: LoomRecord) -> LoomPathOutline? { LoomPathOutlineSpec(r).map(outline) }
}

extension CAGradientLayer: LoomGradientSpaceLayer {
    func gradientExtent(in root: CALayer) -> (top: CGFloat, height: CGFloat)? {
        guard superlayer != nil else { return nil }
        return (convert(bounds, to: root).minY, bounds.height)
    }

    func showGradientColors(_ colors: [CGColor]?) {
        if colors != nil || self.colors != nil { self.colors = colors }
    }
}

extension LoomView {
    var gradientSpaceStore: LoomGradientSpaceStore { renderer.gradientSpaces }

    func gradientSpaceDidChange(_ name: String) {
        guard renderer.gradientSpaces.hasBindings else { return }
        LoomLayerTransaction.begin(animated: false)
        renderer.gradientSpaces.resample(in: renderer.root, only: name)
        LoomLayerTransaction.commit()
    }
}
