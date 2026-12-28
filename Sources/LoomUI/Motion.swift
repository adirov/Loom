import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA
import LoomGeometry

final class LoomRevealMask: LoomActionlessShape {
    static func discrete(_ a: CAAnimation) -> CAAnimation {
        if let k = a as? CAKeyframeAnimation {
            k.calculationMode = .discrete
            k.timingFunctions = nil
            k.keyTimes = nil
        } else if let group = a as? CAAnimationGroup {
            group.animations?.forEach { _ = discrete($0) }
        }
        return a
    }
}

extension LoomCurve {
    static let standard = LoomCurve.spring(response: 0.5, bounce: 0)
}

enum LoomSharedMove {
    static var position = LoomMoveTemplate(
        "position", make: LoomCellAnimations.move, reuse: LoomCellAnimations.reuse)
    static var bounds = LoomMoveTemplate(
        "bounds", make: LoomCellAnimations.move, reuse: LoomCellAnimations.reuse)
    static var additivePosition = LoomMoveTemplate(
        "position", make: LoomCellAnimations.additiveMove, reuse: LoomCellAnimations.reuse)
    static var transform = LoomMoveTemplate(
        "transform", make: LoomCellAnimations.moveTo, reuse: LoomCellAnimations.reuseTo)
    static var cornerRadius = LoomMoveTemplate(
        "cornerRadius", make: LoomCellAnimations.moveTo, reuse: LoomCellAnimations.reuseTo)
}

extension LoomPaintedCell {
    init(_ layer: LoomLayer) {
        let shown = layer.displayed
        self.init(position: shown.position, bounds: shown.bounds)
    }

    func place(_ layer: LoomLayer, radius: CGFloat) {
        LoomLayerTransaction.still {
            layer.bounds = bounds
            layer.position = position
            layer.cornerRadius = cornerRadius(radius)
        }
    }
}

extension LoomLayer {
    static let animatableKeys: Set<String> = ["position", "bounds", "opacity", "transform", "backgroundColor", "cornerRadius", "borderWidth", "borderColor", "shadowOpacity", "shadowRadius", "shadowOffset"]

    static let colorKeys: Set<String> = ["backgroundColor", "borderColor", "shadowOpacity"]

    static var actionShift: CGFloat = 0

    var tintCurve: LoomCurve? { animating && shader == nil ? colorCurve ?? (geometryOnly ? nil : curve) : nil }

    var displayed: CALayer {
        guard !animatesFromModel, let shown = presentation(), shown.minificationFilterBias == minificationFilterBias else { return self }
        return shown
    }

    func curvedAction(forKey event: String, curve: LoomCurve) -> CAAction? {
        guard LoomLayer.animatableKeys.contains(event) else { return NSNull() }
        var from = displayed.value(forKey: event)
        if event == "position", LoomLayer.actionShift != 0, let p = (from as? NSValue)?.pointValue {
            from = NSValue(point: CGPoint(x: p.x, y: p.y + LoomLayer.actionShift))
        }
        if event == "transform", let a = (from as? NSValue)?.caTransform3DValue {
            return LoomTransformAction(curve: curve, from: a)
        }
        if LoomMotionLayer.glassMotionRecording == nil, animatedImageMask == nil {
            if event == "position" { return LoomSharedMove.position.animation(from: from, curve: curve) }
            if event == "bounds" { return LoomSharedMove.bounds.animation(from: from, curve: curve) }
        }
        let animation = curve.animation(keyPath: event, from: from)
        if event == "position" || event == "bounds",
           let recording = LoomMotionLayer.glassMotionRecording, recording.layer == ObjectIdentifier(self) {
            LoomGlassPlacementMotion.recordInstallation(of: animation, at: recording.clock())
        }
        if event == "bounds", animatedImageMask != nil { return LoomBoundsAction(animation) }
        return animation
    }

    static func isAxisAligned(_ t: CATransform3D) -> Bool {
        t.m12 == 0 && t.m13 == 0 && t.m14 == 0 && t.m21 == 0 && t.m23 == 0 && t.m24 == 0
            && t.m31 == 0 && t.m32 == 0 && t.m33 == 1 && t.m34 == 0 && t.m44 == 1
    }

    static func scaleAxis(_ a: CATransform3D, _ b: CATransform3D) -> (path: String, from: CGFloat)? {
        guard isAxisAligned(a), isAxisAligned(b), a.m41 == b.m41, a.m42 == b.m42, a.m43 == b.m43 else { return nil }
        if a.m22 == b.m22, a.m11 != b.m11 { return ("transform.scale.x", a.m11) }
        if a.m11 == b.m11, a.m22 != b.m22 { return ("transform.scale.y", a.m22) }
        return nil
    }
}

private final class LoomBoundsAction: NSObject, CAAction {
    let animation: CAAnimation

    init(_ animation: CAAnimation) { self.animation = animation }

    func run(forKey event: String, object: Any, arguments: [AnyHashable: Any]?) {
        (object as? LoomLayer)?.add(animation, forKey: event)
    }
}

final class LoomTransformAction: NSObject, CAAction {
    let curve: LoomCurve
    let from: CATransform3D

    init(curve: LoomCurve, from: CATransform3D) {
        self.curve = curve
        self.from = from
    }

    func run(forKey event: String, object anObject: Any, arguments dict: [AnyHashable: Any]?) {
        guard let layer = anObject as? CALayer else { return }
        if let axis = LoomLayer.scaleAxis(from, layer.transform) {
            layer.add(curve.animation(keyPath: axis.path, from: NSNumber(value: Double(axis.from))), forKey: event)
        } else {
            layer.add(curve.animation(keyPath: event, from: NSValue(caTransform3D: from)), forKey: event)
        }
    }
}

extension CALayer {
    func loomFrame(in ancestor: CALayer) -> CGRect {
        loomPlainOrigin(in: ancestor).map { CGRect(origin: $0, size: bounds.size) } ?? convert(bounds, to: ancestor)
    }

    fileprivate func loomPlainOrigin(in ancestor: CALayer) -> CGPoint? {
        var origin = CGPoint.zero
        var current: CALayer? = self
        while let node = current, node !== ancestor {
            let b = node.bounds
            guard b.origin == .zero else { return nil }
            if let loom = node as? LoomMotionLayer {
                guard !loom.modelHasTransform, !loom.modelHasSublayerTransform else { return nil }
                let pos = node.position
                origin.x += pos.x - b.width * loom.modelAnchorPoint.x
                origin.y += pos.y - b.height * loom.modelAnchorPoint.y
            } else {
                guard CATransform3DIsIdentity(node.transform), CATransform3DIsIdentity(node.sublayerTransform) else { return nil }
                let f = node.frame
                origin.x += f.minX
                origin.y += f.minY
            }
            current = node.superlayer
        }
        guard current === ancestor, ancestor.bounds.origin == .zero else { return nil }
        return origin
    }
}

extension LoomLayer {
    func pixelStepAction(forKey event: String, curve: LoomCurve) -> CAAction? {
        if case .spring = curve.kind { return nil }
        return LoomPixelStepAction(curve: curve, from: (presentation() ?? self).value(forKey: event))
    }
}

final class LoomPixelStepAction: NSObject, CAAction {
    let curve: LoomCurve
    let from: Any?

    init(curve: LoomCurve, from: Any?) {
        self.curve = curve
        self.from = from
    }

    static func controlPoints(_ curve: LoomCurve) -> (Double, Double, Double, Double) {
        let f: CAMediaTimingFunction
        switch curve.kind {
        case let .timing(name): f = LoomCurve.standard.timingFunction(name)
        case let .bezier(a, b, c, d): return (a, b, c, d)
        case .spring: f = CAMediaTimingFunction(name: .linear)
        }
        var p1: [Float] = [0, 0], p2: [Float] = [0, 0]
        f.getControlPoint(at: 1, values: &p1)
        f.getControlPoint(at: 2, values: &p2)
        return (Double(p1[0]), Double(p1[1]), Double(p2[0]), Double(p2[1]))
    }

    struct TrackKey: Hashable {
        let keyPath: String
        let from: Double
        let to: Double
        let scale: CGFloat
        let curve: LoomCurve
    }

    static var tracks: [TrackKey: CAAnimation] = [:]

    static func track(keyPath: String, from: Double, to: Double, scale: CGFloat, curve: LoomCurve) -> CAAnimation? {
        let key = TrackKey(keyPath: keyPath, from: from, to: to, scale: scale, curve: curve)
        if let cached = tracks[key] { return cached }
        let made = makeTrack(keyPath: keyPath, from: from, to: to, scale: scale, curve: curve)
        if let made = made {
            if tracks.count >= 64 { tracks.removeAll(keepingCapacity: true) }
            tracks[key] = made
        }
        return made
    }

    static func makeTrack(keyPath: String, from: Double, to: Double, scale: CGFloat, curve: LoomCurve) -> CAAnimation? {
        guard let steps = LoomPixelStepTrack(from: from, to: to, scale: Double(scale), controls: controlPoints(curve)) else { return nil }
        let k = CAKeyframeAnimation(keyPath, values: steps.values.map { NSNumber(value: $0) }, times: steps.times.map { NSNumber(value: $0) }, seconds: curve.duration, mode: .discrete)
        return curve.delay > 0 ? LoomCurve.afterCommit(k, delay: curve.delay) : k
    }

    func run(forKey event: String, object anObject: Any, arguments dict: [AnyHashable: Any]?) {
        guard let layer = anObject as? CALayer else { return }
        let scale = layer.contentsScale
        if event == "transform", let a = (from as? NSValue)?.caTransform3DValue {
            let b = layer.transform
            var t = a
            t.m41 = b.m41
            t.m42 = b.m42
            guard CATransform3DEqualToTransform(t, b) else {
                layer.add(curve.animation(keyPath: event, from: NSValue(caTransform3D: a)), forKey: event)
                return
            }
            if let x = LoomPixelStepAction.track(keyPath: "transform.translation.x", from: Double(a.m41), to: Double(b.m41), scale: scale, curve: curve) { layer.add(x, forKey: "transform.x") }
            if let y = LoomPixelStepAction.track(keyPath: "transform.translation.y", from: Double(a.m42), to: Double(b.m42), scale: scale, curve: curve) { layer.add(y, forKey: "transform.y") }
        } else if event == "position", let a = (from as? NSValue)?.pointValue {
            let b = layer.position
            if let x = LoomPixelStepAction.track(keyPath: "position.x", from: Double(a.x), to: Double(b.x), scale: scale, curve: curve) { layer.add(x, forKey: "position.x") }
            if let y = LoomPixelStepAction.track(keyPath: "position.y", from: Double(a.y), to: Double(b.y), scale: scale, curve: curve) { layer.add(y, forKey: "position.y") }
        }
    }
}
