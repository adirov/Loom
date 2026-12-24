#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public final class LoomViewLayer: SimpleLayer {
    private unowned let view: LoomHostView

    fileprivate init(_ view: LoomHostView) {
        self.view = view
        super.init()
        view.pose = { [weak self] in
            guard let self, self.keyframes != nil || self.isConcealed || !self.placedTransform.isIdentity else { return nil }
            let own = self.frame, moved = self.transformedFrame(around: .zero), played = self.keyframes?.pose
            return (self.isConcealed ? 0 : played?.opacity, CGPoint(x: moved.midX - own.midX + (played?.offset.x ?? 0), y: moved.midY - own.midY + (played?.offset.y ?? 0)), CGSize(width: 1, height: 1))
        }
        view.windowChanged = { [weak self] in self?.syncHost() }
        syncHost()
    }

    private func syncHost() { hostView = view.window == nil ? nil : view }

    public override var opacity: Float { get { Float(view.alphaValue) } set { view.alphaValue = CGFloat(newValue) } }
    public override var masksToBounds: Bool { get { view.masksToBounds } set { view.masksToBounds = newValue } }
    public override var cornerRadius: CGFloat { get { view.cornerRadius } set { view.cornerRadius = newValue } }
    public override var isHidden: Bool { get { view.isHidden } set { view.isHidden = newValue } }
    public override var backgroundColor: LoomColor? { get { view.backgroundColor } set { view.backgroundColor = newValue ?? .clear } }
    public override var bounds: CGRect { get { view.bounds } set { view.setFrameSize(newValue.size) } }

    public override var position: CGPoint {
        get { CGPoint(x: view.frame.minX + anchorPoint.x * view.frame.width, y: view.frame.minY + anchorPoint.y * view.frame.height) }
        set { view.setFrameOrigin(CGPoint(x: newValue.x - anchorPoint.x * view.frame.width, y: newValue.y - anchorPoint.y * view.frame.height)) }
    }

    override var slid: CGPoint? { view.slid }
    override var faded: Double? { view.isFading ? view.shownOpacity : nil }

    public override func animateAlpha(from: CGFloat, to: CGFloat, duration: Double, timingFunction: LoomStageCurve = .easeOut, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        view.showFade(from: Double(from), to: Double(to), LoomAnimationTiming(kind: timingFunction.kind, duration: duration, delay: 0)) { [weak self] finished in
            if finished, !removeOnCompletion { self?.opacity = Float(to) }
            completion?(finished)
        }
    }

    public override func animatePosition(from: CGPoint, to: CGPoint, duration: Double, timingFunction: LoomStageCurve = .easeOut, completion: ((Bool) -> Void)? = nil) {
        view.slide(from: CGPoint(x: from.x - to.x, y: from.y - to.y), LoomAnimationTiming(kind: timingFunction.kind, duration: duration, delay: 0), completion: completion)
    }

    public override func removeAnimation(forKey key: String) {
        if key == "position" { view.stopSliding() } else if key == "opacity" { view.stopFading() }
    }

    override func redraw() { if view.window != nil { LoomHostMotion.requestFrame() } }
}

public extension LoomHostView {
    var layer: SimpleLayer? {
        if let hosted = (self as? LoomLayerView)?.hosted { return hosted }
        if let known = backing as? LoomViewLayer { return known }
        let layer = LoomViewLayer(self)
        backing = layer
        return layer
    }

    var paintedSubviews: [LoomHostView] { inPaintOrder(subviews) { ($0.backing as? LoomViewLayer)?.zPosition ?? 0 } }

    var paintedOverlays: [SimpleLayer] { (backing as? LoomViewLayer)?.paintedSublayers ?? [] }

    var isAnimatingKeyframes: Bool { (backing as? LoomViewLayer)?.keyframes != nil }
}
#endif
