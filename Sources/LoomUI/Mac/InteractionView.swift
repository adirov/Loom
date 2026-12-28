import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class LoomInteractionLayer: CALayer {
    var onOpacity: (() -> Void)?

    override var opacity: Float { didSet { if opacity != oldValue { onOpacity?() } } }
}

private extension CALayer {
    var interactionContents: CGImage? {
        guard let contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID else { return nil }
        return (contents as! CGImage)
    }
}

extension LoomView: LoomInteractionHost {
    var interactionScale: CGFloat { window?.loomRasterScale ?? 2 }
    func interactionFrame(_ element: Element) -> CGRect { rect(of: element) }
    func interactionDidChange() { invalidateRenderedText() }

    func concealElement(_ element: Element, _ hidden: Bool) {
        let layers = showsRustRows ? attachmentLayers(id: element.style.id) : [element.renderObject as? CALayer].compactMap { $0 }
        LoomLayerTransaction.still { for layer in layers where layer.isHidden != hidden { layer.isHidden = hidden } }
    }

    func interactionPicture(of element: Element) -> LoomInteractionPicture<LoomPixelImage> {
        let own = element.renderObject as? CALayer, source = (own as? LoomLayer)?.hosted as? LoomInteractionSnapshotSource
        return LoomInteractionPicture(supplied: source.map(\.interactionSnapshot), hasChildren: own?.sublayers?.isEmpty == false, contents: own?.interactionContents)
    }

    func drawnPicture(of element: Element, on canvas: LoomInteractionCanvas) -> LoomPixelImage? {
        let own = element.renderObject as? CALayer
        guard let root = layer, let context = CGContext(data: nil, width: canvas.width, height: canvas.height, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(canvas.width),
                                                        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: LoomBitmap.bgra) else { return nil }
        context.concatenate(canvas.transform)
        LoomInteractionRules.whileShown(own?.isHidden == true, { own?.isHidden = $0 }) { root.render(in: context) }
        return context.makeImage()
    }
}

extension CALayer {
    var rustGlassLayer: LoomLayer? { sublayers?.first as? LoomLayer }
}

extension LoomView {
    private static let still: CABasicAnimation = {
        let a = CABasicAnimation(keyPath: "transform")
        a.duration = 0.001
        return a
    }()

    @discardableResult
    func pressRustGlass(_ layers: [CALayer], target: Value?, frame: CGRect, press: CATransform3D?, spring: LoomSpring?) -> Bool {
        if let pane = layers.lazy.compactMap(\.rustGlassLayer).first { followMedia(in: target, on: pane, press: press, spring: spring) }
        let rest = CATransform3DIdentity
        return pressRustLayers(layers, frame: frame, press ?? rest, by: spring?.press(from: rest, to: rest), forKey: LoomGlassTouch.key, spring: spring)
    }

    func dimRustLayers(of e: Element, _ on: Bool) {
        for layer in rustPage?.layers(of: [e])[ObjectIdentifier(e)] ?? [] {
            let a = CABasicAnimation(keyPath: "opacity")
            a.duration = LoomPressFeedback.fadeDuration(pressed: on)
            a.fromValue = layer.presentation()?.opacity ?? layer.opacity
            a.toValue = on ? layer.opacity * Float(e.style.pressOpacity) : layer.opacity
            (a.fillMode, a.isRemovedOnCompletion) = (.both, !on)
            layer.add(a, forKey: "loom.pressDim")
        }
    }

    @discardableResult
    func pressRustLayers(of e: Element, _ press: CATransform3D, by motion: CAAnimation?, forKey key: String, spring: LoomSpring? = .pressScale) -> Bool {
        guard let shown = rustPage?.layers(of: [e])[ObjectIdentifier(e)] else { return false }
        return pressRustLayers(shown, frame: rect(of: e), press, by: motion, forKey: key, spring: spring)
    }

    private func pressRustLayers(_ shown: [CALayer], frame: CGRect, _ press: CATransform3D, by motion: CAAnimation?, forKey key: String, spring: LoomSpring?) -> Bool {
        for layer in shown {
            guard let space = layer.superlayer, let a = (motion ?? Self.still).copy() as? CABasicAnimation else { continue }
            let glass = layer.rustGlassLayer
            let position = glass?.surface?.hostedGlass?.group == nil ? layer.position : CGPoint(x: layer.frame.midX, y: layer.frame.midY)
            let shift = LoomGlassPressGeometry.translation(position: position, center: space.convert(CGPoint(x: frame.midX, y: frame.midY), from: content), offset: CGPoint(x: press.m41, y: press.m42), scaleX: press.m11, scaleY: press.m22)
            var target = CATransform3DMakeScale(press.m11, press.m22, 1)
            (target.m41, target.m42) = (shift.x, shift.y)
            if let glass, let tier = glass.surface?.hostedGlass?.group {
                glass.pressTransform = CATransform3DIsIdentity(press) ? nil : press
                LoomGlassMemberPress.apply(to: glass, in: tier, transform: target, spring: spring)
                continue
            }
            if let glass, glass.surface?.hostedGlass != nil, key == LoomGlassTouch.key {
                LoomGlassTouch.apply(glass, CATransform3DIsIdentity(press) ? nil : press, spring: spring)
                continue
            }
            a.fromValue = NSValue(caTransform3D: CATransform3DConcat(layer.presentation()?.transform ?? layer.transform, CATransform3DInvert(layer.transform)))
            a.toValue = NSValue(caTransform3D: target)
            (a.isAdditive, a.fillMode, a.isRemovedOnCompletion) = (true, .both, CATransform3DIsIdentity(press))
            layer.add(a, forKey: key)
        }
        return !shown.isEmpty
    }

    func followGlassPress(_ glass: Element, press: CATransform3D?, spring: LoomSpring?) {
        guard let page = rustPage, let shown = page.layers(of: [glass])[ObjectIdentifier(glass)] else { return }
        pressRustGlass(shown, target: page.mediaTarget(glass), frame: rect(of: glass), press: press, spring: spring)
    }

    func followMedia(in target: Value?, on pane: CALayer, press: CATransform3D?, spring: LoomSpring?) {
        let held = press.flatMap { CATransform3DIsIdentity($0) ? nil : $0 }
        rustPage?.visitMedia(in: target) { slot in
            guard let native = nativeView(for: slot), let layer = native.layer, !layer.isDescendant(of: pane) else { return }
            guard let change = LoomPressedGlass.update(&pressedGlass, element: slot, layer: pane, press: held, collect: { $0.views.insert(native) }) else { return }
            followPress(layer, fallback: native.superview?.layer, change.entry, spring: spring)
        }
    }

    func dropReleasedGlass() {
        for (key, entry) in pressedGlass where entry.released {
            pressedGlass[key] = nil
            for view in entry.views.live { followPress(view.layer, fallback: nil, nil, spring: nil) }
        }
    }
}

extension LoomHostedSubviewPressModel.Change {
    func animate(in view: LoomView, key: String) {
        let center = view.convertToLayer(CGPoint(x: region.rect.midX, y: region.rect.midY))
        for subview in view.subviews where region.rect.contains(subview.frame) {
            guard let layer = subview.layer else { continue }
            let target = CATransform3D(region.transform(center: center, anchor: layer.position))
            let spring = LoomView.pressSpring(keyPath: "transform", on: pressed)
            let values = GlassPressDispatchPolicy.endpoints(pressed: pressed, identity: CATransform3DIdentity, target: target)
            spring.fromValue = NSValue(caTransform3D: values.from)
            spring.toValue = NSValue(caTransform3D: values.to)
            layer.add(spring, forKey: key)
        }
    }
}
