#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomOverlayLayer: SimpleLayer {}

public extension LoomNativeContentProvider {
    var layer: SimpleLayer { nativeContent as? SimpleLayer ?? SimpleLayer() }
}

public extension LoomLayerProvider {
    var layer: SimpleLayer { nativeContent as? SimpleLayer ?? SimpleLayer() }
}

public enum LoomLayerConceal {
    public static func hide(_ layers: [SimpleLayer], key: String, safety: TimeInterval? = nil) {
        for layer in layers {
            layer.concealed[key] = safety.map { LoomHostMotion.now() + $0 } ?? .infinity
            guard let safety else { continue }
            DispatchQueue.main.asyncAfter(deadline: .now() + safety) { [weak layer] in layer?.setNeedsDisplay() }
        }
    }

    public static func show(_ layers: [SimpleLayer], key: String) {
        for layer in layers { layer.concealed[key] = nil }
    }
}

extension LoomView {
    var isRightToLeftLayout: Bool { userInterfaceLayoutDirection == .rightToLeft }

    var effectsHost: SimpleLayer? {
        let host = LoomPresentationHost(frame: bounds)
        host.masksToBounds = false
        host.autoresizingMask = [.width, .height]
        host.layer?.zPosition = 10_000
        addSubview(host)
        return host.layer
    }

    func finishOverlay(after duration: Double, _ work: @escaping () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: work)
    }

}

public extension LoomView {
    @discardableResult
    func releaseNative(id: String) -> LoomPlatformView? { element(id: id).flatMap(releaseNative) }

    @discardableResult
    func releaseNativeControl(id: String) -> LoomNativeControl? { element(id: id).flatMap(releaseNativeControl) }

    @discardableResult
    func releaseNativeControl(for element: Element) -> LoomNativeControl? {
        let control = slots?.control(of: element)
        return releaseNative(for: element) == nil ? nil : control
    }

    @discardableResult
    func adoptNative(_ control: LoomNativeControl, forElementId id: String) -> Bool {
        guard let slots else { return false }
        let element = element(id: id)
        slots.adopt(control, forElementId: id, element)
        guard let element else { return false }
        regain(element)
        guard committed else { return false }
        updateNow()
        return slots.host(of: element) === control.mountHost
    }
}

extension LoomParabola {
    static func hold(_ layer: SimpleLayer, on flight: OverlayEffectPlan.Flight, for duration: Double, in container: SimpleLayer) {
        animate(layer, from: flight.from, to: flight.to, duration: duration, elevation: flight.elevation, peak: flight.scale, removeOnCompletion: false)
    }

    public static func animate(_ flying: SimpleLayer, from: CGPoint, to: CGPoint, duration: Double, elevation: CGFloat = 50,
                               peak: Double = 2, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        let flight = OverlayEffectPlan.Flight(from: from, to: to, elevation: elevation, scale: peak), rest = flying.position
        flying.play(for: duration, holds: !removeOnCompletion, { elapsed in
            let (center, scale) = flight.pose(at: duration > 0 ? elapsed / duration : 1)
            return LoomLayerKeyframes.Pose(offset: CGPoint(x: center.x - rest.x, y: center.y - rest.y), scale: CGSize(width: scale, height: scale))
        }, completion: completion)
    }
}
#endif
