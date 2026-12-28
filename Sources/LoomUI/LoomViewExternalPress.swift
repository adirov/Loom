import LoomCore
import LoomGeometry

extension LoomGlassPressMotion {
    var spring: LoomSpring? {
        switch self {
        case .immediate: return nil
        case .liftOn: return .liftOn
        case .liftOff: return .liftOff
        }
    }
}

final class LoomHostedSubviewPress {
    static let animationKey = "loom.hostedSubviewPress"

    private var model = LoomHostedSubviewPressModel()

    var isTracking: Bool { model.isTracking }

    func begin(at point: CGPoint, in view: LoomView) {
        for change in model.begin(at: point, in: view.hostedSubviewPressRegions) { change.animate(in: view, key: Self.animationKey) }
    }

    func move(to point: CGPoint, in view: LoomView) {
        if let change = model.move(to: point) { change.animate(in: view, key: Self.animationKey) }
    }

    func end(in view: LoomView) {
        if let change = model.end() { change.animate(in: view, key: Self.animationKey) }
    }
}

extension LoomView {
    func glassElement(id: String) -> Element? {
        LoomExternalGlassPress.element(id: id, in: runtime.root) {
            ($0.renderObject as? LoomLayer)?.surface?.hostedGlass != nil
        }
    }

    @discardableResult
    public func pressScale(_ e: Element, on: Bool) -> Bool {
        let scaling = LoomPressFeedback.scaling(of: e, pressed: on, allowed: Self.allowsPressScaling)
        let scale = on ? e.style.pressScale : 1
        let scaled = scaling == .animated && pressRustLayers(of: e, CATransform3DMakeScale(scale, scale, 1), by: LoomView.pressSpring(keyPath: "transform", on: on), forKey: LoomView.pressScaleKey)
        guard scaling != .none, let l = e.appKitLayer else { return scaled }
        if scaling == .animated, LoomView.pressScale(l, e.style.pressScale, on) { followPress(of: e, layer: l) }
        return true
    }

    func glassLayer(id: String) -> LoomLayer? {
        if let page = rustPage, page.isLive { return page.layers(id: id).lazy.compactMap(\.rustGlassLayer).first { $0.surface?.hostedGlass != nil } }
        return pageElement(id: id)?.renderObject as? LoomLayer
    }

    public func hostedGlassFrame(id: String) -> CGRect? {
        guard let root = layer, let l = glassLayer(id: id) else { return nil }
        let slot = l.surface?.hostedGlass
        let target = LoomExternalGlassPress.target(grouped: slot?.group != nil, placed: slot?.placedLayers.first, own: l)
        guard let parent = target.superlayer else { return nil }
        let frame = LoomExternalGlassPress.frame(animated: target.animationKeys()?.isEmpty == false,
                                                 presentation: target.presentation()?.frame, model: target.frame)
        return parent.convert(frame, to: root)
    }

    public func isGlassGrouped(id: String) -> Bool { glassLayer(id: id)?.surface?.hostedGlass?.group != nil }
    public func hostedGlassGroup(id: String) -> LoomHostedGlassGroup? { glassLayer(id: id)?.surface?.hostedGlass?.group?.group }
    public func removeLayerAnimations(id: String) { attachmentLayer(id: id)?.removeAllAnimations() }
}
