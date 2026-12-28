import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

extension LoomView {
    public func setPointerRoll(_ roll: Double, reference: String) {
        let driver = renderer.pointerTransforms ?? LoomPointerTransforms(view: self)
        renderer.pointerTransforms = driver
        driver.setRoll(roll, reference: reference)
    }

    public func pointerState(of id: String) -> LoomPointerState? {
        guard let layer = element(id: id)?.renderObject as? LoomLayer else { return nil }
        return renderer.pointerTransforms?.state(of: layer)
    }

    func pointerPosesChanged() {
        for (id, control) in natives where control.followsAncestorTransforms {
            guard let e = renderer.controls[id], e.kind == .media, control.view.superview === self else { continue }
            followAncestorTransforms(control, e)
        }
        callPointerObservers()
    }

    func ancestorTransform(of e: Element) -> LoomTransform3D {
        if e.kind == .media, let pose = rustPage?.mountedPose(e) { return pose }
        var total = LoomTransform3D.identity
        var x: Element? = e
        while let element = x {
            if let layer = element.renderObject as? LoomLayer {
                let own = LoomTransform3D(layer.transform)
                if !own.isIdentity { total = total.concatenating(own.anchored(at: layer.anchorPoint, in: unposedFrameInRoot(element))) }
            }
            x = element.parent
        }
        return total
    }

    func followAncestorTransforms(_ control: LoomNativeControl, _ e: Element) { applyNativePose(ancestorTransform(of: e), to: control) }

    func applyNativePose(_ pose: LoomTransform3D, to control: LoomNativeControl) {
        let view = control.view
        if view.layer == nil { view.wantsLayer = true }
        guard let layer = view.layer else { return }
        let transform = nativeLayerTransform(pose, for: control)
        guard LoomTransform3D(layer.transform) != transform else { return }
        LoomLayerTransaction.still { layer.transform = .init(transform) }
    }

    func nativeLayerTransform(_ total: LoomTransform3D, for control: LoomNativeControl) -> LoomTransform3D {
        let view = control.view
        guard !total.isIdentity, let layer = view.layer else { return .identity }
        let anchor = CGPoint(x: layer.anchorPoint.x, y: view.isFlipped ? layer.anchorPoint.y : 1 - layer.anchorPoint.y)
        return total.hostedViewPose(anchor: view.convert(LoomTransform3D.anchorPoint(anchor, in: view.bounds), to: self), isFlipped: isFlipped)
    }
}
