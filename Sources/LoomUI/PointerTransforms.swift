import Foundation
import LoomCore
import LoomGeometry

typealias LoomPointerBinding = LoomPointerTransformBinding<LoomLayer>
typealias LoomPointerTransforms = LoomPointerTransformDriver<LoomViewPointerHost>

final class LoomViewPointerHost: LoomPointerTransformHost {
    private weak var view: LoomView?
    private weak var layerHost: LoomPointerLayerHost?

    init(view: LoomView) { self.view = view; layerHost = view.renderer }

    var isAttached: Bool { view != nil }
    var reducesMotion: Bool { LoomView.input.reducesMotion }
    var framePeriod: Double { view?.frameClock?.framePeriod ?? 0 }

    func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor? {
        LoomView.input.onAccessibilityChange(action)
    }

    func startFrames(_ tick: @escaping (Double) -> Void) -> () -> Void {
        guard let view else { return {} }
        return view.trust == .untrusted ? view.loomFrames(maxFps: LoomPointerHostPlan.untrustedMaxFPS, tick) : view.loomScrollFrames(tick)
    }

    func commit(disablingActions: Bool, _ changes: () -> Void) {
        LoomFrameCommit.frame(bracket: true) {
            if disablingActions { LoomLayerTransaction.disableActions() }
            changes()
        }
    }

    func contentPoint(_ point: CGPoint, in element: Element) -> CGPoint? { view?.drawnContentPoint(point, in: element) }

    func metrics(of layer: LoomLayer) -> (size: CGSize, scale: CGFloat) {
        (size: layer.bounds.size, scale: layer.contentsScale)
    }

    func posesChanged() { view?.pointerPosesChanged() }

    func apply(_ binding: LoomPointerBinding, throttled: Bool) {
        guard let layer = binding.layer, let element = layer.owner else { return }
        layerHost?.applyTransform(element, layer, element.style)
        if let opacity = LoomPointerTransformsPlan.targetOpacity(hidesWithoutShift: binding.spec.hidesWithoutShift, shiftVisible: binding.shiftVisible,
                                                                  styleOpacity: Float(element.style.opacity), currentOpacity: layer.opacity) { layer.opacity = opacity }
        if let shader = layer.shader, let written = binding.writeShader(throttled: throttled) { shader.setPointerArgument(written.index, written.value) }
        if let color = binding.color, LoomPointerTransformsPlan.shouldReplaceBackgroundColor(hasColor: true, hasShader: layer.shader != nil, colorsEqual: layer.backgroundColor == color) {
            layer.backgroundColor = color
            binding.lastAppliedBackgroundColor = color
        }
    }
}

extension LoomPointerTransformDriver where Host == LoomViewPointerHost {
    convenience init(view: LoomView) {
        self.init(host: LoomViewPointerHost(view: view), frozen: view.freezesPointerTransforms, suspended: view.suspendsPointerTransforms)
    }

    func state(of layer: LoomLayer) -> LoomPointerState? { binding(of: layer).map { LoomPointerState($0.state, spec: $0.spec) } }
}

protocol LoomPointerLayerHost: LoomEffectHost {
    var pointerTransforms: LoomPointerTransforms? { get set }
    func applyTransform(_ element: Element, _ layer: LoomLayer, _ style: ElementStyle)
}

extension LoomPointerLayerHost {
    func bindPointer(_ layer: LoomLayer, _ element: Element) {
        guard let view = hostView as? LoomView else { return }
        let previous = layer.surface?.pointer
        let plan = LoomPointerBindingPlan.make(for: element, layer: layer, previous: previous, paletteGeneration: themeGeneration) { theme.colorOrNil($0) }
        switch plan {
        case let .remove(restoreBackground):
            unbindPointer(layer)
            if restoreBackground { restorePointerBackground(layer, element, binding: previous) }
            applyTransform(element, layer, element.style)
        case let .update(binding, controls, restoreBackground):
            if restoreBackground { restorePointerBackground(layer, element, binding: binding) }
            pointerTransforms?.update(binding, controls)
        case let .replace(binding, controls, restoreBackground):
            let driver = pointerTransforms ?? LoomPointerTransforms(view: view)
            pointerTransforms = driver
            if restoreBackground { restorePointerBackground(layer, element, binding: previous) }
            layer.surfaceIfNeeded().pointer = binding
            driver.bind(binding, controls, to: layer)
        }
    }

    private func restorePointerBackground(_ layer: LoomLayer, _ element: Element, binding: LoomPointerBinding?) {
        guard let restore = LoomPointerBindingPlan<LoomLayer>.backgroundRestore(for: element, hasShader: layer.shader != nil,
                                                                                shaderBackground: layer.shader?.background, binding: binding) else { return }
        layer.backgroundColor = restore.defaultToken.map { theme.color(restore.reference, default: $0) } ?? theme.colorOrNil(restore.reference)
    }

    func unbindPointer(_ layer: LoomLayer) {
        guard let driver = pointerTransforms else { return }
        driver.remove(layer)
        layer.surface?.pointer = nil
        if driver.isEmpty { pointerTransforms = nil }
    }
}

extension LoomPageLayers: LoomPointerLayerHost {
    func applyTransform(_ e: Element, _ l: LoomLayer, _ s: ElementStyle) {
        if let c = composer, let composed = c.transform(e, s, curve: s.animation > 0 ? l.curve : nil) {
            let t = CATransform3D(composed)
            LoomView.notePose(e, !CATransform3DIsIdentity(t))
            if !CATransform3DEqualToTransform(l.transform, t) {
                let animating = l.animating
                l.animating = false
                l.transform = t
                l.animating = animating
                noteHostGeometry(e, l, fresh: false)
            }
            return
        }
        let local = LoomPluginLayerPose.local(e, s, pose: true)
        LoomView.notePose(e, local != nil)
        if local == nil && l.pressTransform == nil {
            if l.modelHasTransform {
                l.transform = CATransform3DIdentity
                noteHostGeometry(e, l, fresh: false)
            }
            return
        }
        var t = local ?? CATransform3DIdentity
        if let press = l.pressTransform { t = CATransform3DConcat(t, press) }
        guard !CATransform3DEqualToTransform(l.transform, t) else { return }
        l.transform = t
        noteHostGeometry(e, l, fresh: false)
    }
}
