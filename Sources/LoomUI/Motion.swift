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

extension Renderer {
    func visualFrameInRoot(_ layer: CALayer) -> CGRect {
        guard let shown = layer.presentation() else {
            let frame = modelFrameInRoot(layer)
            return zoomGroup?.beforeMove(frame) ?? frame
        }
        let target: CALayer
        if let cached = cachedRootPresentation {
            target = cached
        } else {
            target = root.presentation() ?? root
            cachedRootPresentation = target
        }
        return shown.convert(shown.bounds, to: target)
    }

    func hostOriginInRoot(_ host: CALayer) -> CGPoint? {
        if host === root {
            return root.bounds.origin == .zero ? .zero : nil
        }
        if let cached = cachedHostInRoot, cached.host === host {
            return cached.origin
        }
        guard let origin = plainOrigin(of: host, in: root) else { return nil }
        cachedHostInRoot = (host, origin)
        return origin
    }

    func modelFrameInRoot(_ layer: CALayer) -> CGRect {
        if let loom = layer as? LoomMotionLayer, !loom.modelHasTransform, !loom.modelHasSublayerTransform,
           let host = layer.superlayer, let origin = hostOriginInRoot(host), layer.bounds.origin == .zero {
            let b = layer.bounds
            let pos = layer.position
            let a = loom.modelAnchorPoint
            return CGRect(x: origin.x + pos.x - b.width * a.x, y: origin.y + pos.y - b.height * a.y, width: b.width, height: b.height)
        }
        return layerRect(layer, in: root)
    }

    func layerRect(_ layer: CALayer, in ancestor: CALayer) -> CGRect {
        plainOrigin(of: layer, in: ancestor).map { CGRect(origin: $0, size: layer.bounds.size) } ?? layer.convert(layer.bounds, to: ancestor)
    }

    private func plainOrigin(of layer: CALayer, in ancestor: CALayer) -> CGPoint? {
        var x: CGFloat = 0
        var y: CGFloat = 0
        var current: CALayer? = layer
        while let node = current, node !== ancestor {
            let b = node.bounds
            guard b.origin == .zero else { return nil }
            if let loom = node as? LoomMotionLayer {
                guard !loom.modelHasTransform, !loom.modelHasSublayerTransform else { return nil }
                let pos = node.position
                x += pos.x - b.width * loom.modelAnchorPoint.x
                y += pos.y - b.height * loom.modelAnchorPoint.y
            } else {
                guard CATransform3DIsIdentity(node.transform), CATransform3DIsIdentity(node.sublayerTransform) else { return nil }
                let f = node.frame
                x += f.minX
                y += f.minY
            }
            current = node.superlayer
        }
        guard current === ancestor, ancestor.bounds.origin == .zero else { return nil }
        return CGPoint(x: x, y: y)
    }

    func rootRect(_ rect: CGRect, in host: CALayer) -> CGRect {
        if host === root { return rect }
        if let origin = hostOriginInRoot(host) {
            return CGRect(x: rect.minX - origin.x, y: rect.minY - origin.y, width: rect.width, height: rect.height)
        }
        return root.convert(rect, to: host)
    }

    func zoomPreEligible(_ e: Element, layer l: LoomLayer, animated: Bool, created: Bool) -> Bool {
        guard animated, !created, zoomGroup == nil, e.isLazyGridCell,
              !e.children.isEmpty || l.sublayers?.isEmpty == false, l.pressTransform == nil, l.keyframes == nil else { return false }
        let style = e.style
        guard case .null = style.rotation3D, case .null = style.transform else { return false }
        return style.rotation == 0 && style.scale == 1 && style.scaleX == 1 && style.scaleY == 1 && style.offsetX == 0 && style.offsetY == 0
    }

    func zoomEligible(_ layer: LoomLayer, oldVisual: CGRect, newSize: CGSize) -> Bool {
        let t = (layer.trackedAnimBits & LoomLayer.animBitTransform != 0 ? (layer.presentation() ?? layer) : layer).transform
        return LoomLayer.isAxisAligned(t) && t.m11 > 0 && t.m22 > 0 && LoomUniformScale.isUniform(from: LoomSize(oldVisual.size), to: LoomSize(newSize))
    }

    func withoutLayerActions(_ body: () -> Void) {
        LoomLayerTransaction.begin(animated: false)
        body()
        LoomLayerTransaction.commit()
    }

    @inline(__always)
    func withoutLoomActions(_ layer: LoomLayer, _ body: () -> Void) {
        let was = layer.animating
        layer.animating = false
        body()
        layer.animating = was
    }

    private func clearGeometryAnimations(_ layer: LoomLayer) {
        let bits = layer.trackedAnimBits & LoomLayer.animBitGeometryMask
        guard bits != 0 else { return }
        if bits & LoomLayer.animBitPosition != 0 { layer.removeAnimation(forKey: "position") }
        if bits & LoomLayer.animBitBounds != 0 { layer.removeAnimation(forKey: "bounds") }
        if bits & LoomLayer.animBitBoundsSize != 0 { layer.removeAnimation(forKey: "bounds.size") }
        if bits & LoomLayer.animBitBoundsOrigin != 0 { layer.removeAnimation(forKey: "bounds.origin") }
    }

    func applyZoomFlip(_ layer: LoomLayer, from oldVisual: CGRect, to newFrame: CGRect, curve: LoomCurve, anchor: CGPoint, compensateRadius: Bool) {
        let hasAnimatedState = layer.hasKeyframes || (layer.trackedAnimBits & (LoomLayer.animBitTransform | LoomLayer.animBitCornerRadius)) != 0
        let shown: CALayer = hasAnimatedState ? (layer.presentation() ?? layer) : layer
        let axis = CGPoint(x: shown.transform.m11, y: shown.transform.m12)
        guard let motion = LoomZoomMotion(from: oldVisual, to: newFrame, anchor: anchor, presentedAxis: axis,
                                          presentedRadius: shown.cornerRadius, targetRadius: compensateRadius ? layer.modelCornerRadius : nil) else { return }
        let start = CATransform3DMakeAffineTransform(motion.transform.cgAffineTransform)
        let end = layer.transform
        let hadTransform = layer.trackedAnimBits & LoomLayer.animBitTransform != 0
        clearGeometryAnimations(layer)
        if hadTransform {
            withoutLoomActions(layer) {
                layer.removeAnimation(forKey: "transform")
                layer.transform = end
            }
        }
        if !CATransform3DEqualToTransform(start, end) {
            let anim = curve.delay == 0
                ? LoomSharedMove.transform.animation(from: (NSValue(caTransform3D: start), NSValue(caTransform3D: end)), curve: curve)
                : curve.animation(keyPath: "transform", from: NSValue(caTransform3D: start), to: NSValue(caTransform3D: end))
            layer.add(anim, forKey: "transform")
            layer.mayMove = true
        }
        guard let radius = motion.radius else { return }
        let hadRadius = layer.trackedAnimBits & LoomLayer.animBitCornerRadius != 0
        if hadRadius || layer.modelCornerRadius != radius.to {
            withoutLoomActions(layer) {
                if hadRadius { layer.removeAnimation(forKey: "cornerRadius") }
                layer.cornerRadius = radius.to
            }
        }
        if radius.animated {
            let anim = curve.delay == 0
                ? LoomSharedMove.cornerRadius.animation(from: (NSNumber(value: Double(radius.from)), NSNumber(value: Double(radius.to))), curve: curve)
                : curve.animation(keyPath: "cornerRadius", from: NSNumber(value: Double(radius.from)), to: NSNumber(value: Double(radius.to)))
            layer.add(anim, forKey: "cornerRadius")
        }
    }

    func settleZoomDescendant(_ layer: LoomLayer, oldVisual: CGRect?, host: CALayer, curve: LoomCurve?, created: Bool) -> LoomZoomGroup? {
        clearGeometryAnimations(layer)
        guard let group = zoomGroup, let oldVisual, !created, let curve else {
            if layer.trackedAnimBits & LoomLayer.animBitTransform != 0 { layer.removeAnimation(forKey: "transform") }
            return nil
        }
        let newRoot = modelFrameInRoot(layer)
        guard let start = group.descendantStart(from: oldVisual, to: newRoot) else {
            if layer.trackedAnimBits & LoomLayer.animBitTransform != 0 { layer.removeAnimation(forKey: "transform") }
            return nil
        }
        let local = rootRect(start, in: layer.superlayer ?? host)
        applyZoomFlip(layer, from: local, to: layer.frame, curve: curve, anchor: layer.anchorPoint, compensateRadius: layer.modelCornerRadius > 0)
        return LoomZoomGroup(oldFrame: oldVisual, newFrame: newRoot)
    }
}

extension Renderer {
    var structuralCurve: LoomCurve { flushCurve ?? LoomCurve(kind: .timing("easeOut"), duration: animation, delay: 0) }

    static let keyframePaths: [String: String] = ["opacity": "opacity", "scale": "transform.scale", "rotation": "transform.rotation.z", "x": "transform.translation.x", "y": "transform.translation.y", "width": "bounds.size.width", "height": "bounds.size.height", "scaleX": "transform.scale.x", "scaleY": "transform.scale.y", "shadowOpacity": "shadowOpacity", "blur": LoomBlur.keyPath, "cornerRadius": "cornerRadius"]
    static let keyframeKeys: [String] = LoomKeyframes.tracks.map { "loom.kf." + $0 } + LoomKeyframes.colorTracks.map { "loom.kf." + $0 } + ["loom.kf.width.edge", "loom.kf.height.edge", "loom.kf.shadowPath", "loom.kf.cornerRadius", LoomKeyframeGeometry.matrixKey]
    static let keyframeKeySet = Set(keyframeKeys)
    static let keyframeMaskName = LoomKeyframeMaskPlan.name

    static func mirrorSign(_ track: String, _ s: ElementStyle, on l: CALayer) -> Double {
        let side: CGFloat
        switch track {
        case "scale", "rotation": side = 1
        case "scaleX": side = s.scale * s.scaleX
        case "scaleY": side = s.scale * s.scaleY
        default: return 1
        }
        return (scale(of: l) < 0) == (side < 0) ? 1 : -1
    }

    func applyKeyframes(_ e: Element, _ l: LoomLayer) {
        let frames = e.style.keyframes
        let skipEntrance = (rescaling || LoomView.isReplacingAppearance) && frames?.repeatCount.isFinite == true && frames?.since == nil && e.style.scrub == nil
        guard l.keyframes != frames || skipEntrance else {
            if l.sampledTrack != nil { sampled.reapply(l) }
            return
        }
        if l.sampledTrack != nil { sampled.cancel(l) }
        if let old = l.keyframes {
            let settle = suppressesLayoutAnimations ? nil : LoomKeyframeSettle(leaving: old, maximumDuration: limits.duration)
            let shown = settle.map { Renderer.shownValues(l, of: $0.tracks) } ?? []
            for key in l.animationKeys() ?? [] where Renderer.keyframeKeySet.contains(key) { l.removeAnimation(forKey: key) }
            if old.values["width"] != nil || old.values["height"] != nil, let mask = l.slicedImageMask {
                mask.removeAnimation(forKey: "loom.kf.width.mask")
                mask.removeAnimation(forKey: "loom.kf.height.mask")
            }
            if let settle { Renderer.settle(l, from: shown, duration: settle.duration) }
            for sub in l.sublayers ?? [] where sub is LoomPathLayer { sub.removeAnimation(forKey: "loom.kf.foreground") }
            if l.keyframes?.values["reveal"] != nil, l.mask is LoomRevealMask { l.mask = nil }
            if let old = l.keyframes, old.values.keys.contains(where: LoomKeyframes.shapeTracks.contains) {
                for shape in Renderer.strokeShapes(l) {
                    for track in LoomKeyframes.shapeTracks { shape.removeAnimation(forKey: "loom.kf." + track) }
                }
            }
            if let old = l.keyframes, old.lists["text"] != nil { (l as? TextLayer)?.endTextTrack() }
            if let old = l.keyframes, !old.lists.isEmpty || old.values["startAngle"] != nil {
                for target in Renderer.listTargets(l) {
                    for key in Renderer.listKeys { target.removeAnimation(forKey: key) }
                }
            }
            if l.hasFilters, e.style.blur == 0, l.animation(forKey: LoomBlur.animationKey) == nil { LoomBlur.remove(l) }
            if l.mask?.name == Renderer.keyframeMaskName { l.mask = nil }
            if old.lists["maskRect"] != nil { LoomKeyframeGeometry.detachMask(from: l) }
        }
        let retimes = frames?.timeline != l.keyframes?.timeline && sampled.count > 0
        l.keyframes = frames
        if retimes { sampled.retime(e) }
        guard var k = frames, !skipEntrance else { return }
        if k.sampled, let rest = sampleKeyframes(e, l, k) { k = rest }
        let limits = self.limits
        let scrubbed = e.style.scrub != nil
        let playback = LoomKeyframePlayback(k, maximumDuration: limits.duration, maximumRepeats: limits.repeats, scrubbed: scrubbed, now: CACurrentMediaTime())
        let timing = LoomKeyframeTiming(k)
        let keyTimes = k.times?.map { NSNumber(value: $0) }
        func make(_ path: String, _ values: [Any], additive: Bool = false, track: String? = nil, sampled: [Double]? = nil) -> CAAnimation {
            let a = CAKeyframeAnimation(keyPath: path)
            a.values = values
            if let keyTimes, keyTimes.count == values.count { a.keyTimes = keyTimes }
            let n = max(1, values.count - 1)
            if let sampled, sampled.count == values.count {
                a.keyTimes = sampled.map { NSNumber(value: $0) }
                a.timingFunctions = Array(repeating: CAMediaTimingFunction(name: .linear), count: n)
            } else {
                a.timingFunctions = timing.functions(for: track, values: values.count)
            }
            a.isAdditive = additive
            a.duration = playback.duration
            a.repeatCount = playback.repeatCount
            a.autoreverses = playback.autoreverses
            a.timeOffset = playback.timeOffset
            if playback.staysInstalled { a.isRemovedOnCompletion = false }
            switch playback.begin {
            case .atOnce: break
            case let .held(time):
                a.fillMode = .both
                a.beginTime = time
            case let .hostTime(time, delay, fillsBefore):
                a.beginTime = l.convertTime(time, from: nil) + delay
                if fillsBefore { a.fillMode = .backwards }
            case let .afterCommit(delay): return LoomCurve.afterCommit(a, delay: delay, layer: l)
            }
            return a
        }
        let anchored = e.style.anchor != .null
        var shapes: [CAShapeLayer]?
        for track in k.values.keys {
            guard let values = k.played(track, maximumBlur: Double(limits.blur)) else { continue }
            if track == "reveal" {
                if let text = l as? TextLayer, let box = text.box, l.mask == nil || l.mask is LoomRevealMask {
                    let counts = LoomRevealSteps.counts(from: values.first, to: values.last, total: box.string.length)
                    let origin = TextLayer.origin(box, bounds: l.bounds, inset: text.inset, align: text.align)
                    let paths = box.revealPaths(counts, origin: origin, bounds: l.bounds)
                    let mask = (l.mask as? LoomRevealMask) ?? LoomRevealMask()
                    mask.frame = l.bounds
                    mask.fillColor = LoomTheme.rgb(0)
                    mask.path = paths.last
                    if l.mask !== mask { l.mask = mask }
                    if paths.count > 1 { mask.add(LoomRevealMask.discrete(make("path", paths, track: track)), forKey: "loom.kf.reveal") }
                }
                continue
            }
            if LoomKeyframes.shapeTracks.contains(track) {
                if shapes == nil { shapes = Renderer.strokeShapes(l) }
                let numbers = values.map { NSNumber(value: $0) }
                for shape in shapes ?? [] { shape.add(make(track, numbers, track: track), forKey: "loom.kf." + track) }
                continue
            }
            if track == "startAngle" {
                for gradient in Renderer.gradientLayers(l) where Renderer.isConic(gradient) {
                    let curves = timing.functions(for: track, values: values.count)
                    let (points, times) = Renderer.conicSamples(values, times: k.times, center: gradient.startPoint) { curves[$0] }
                    gradient.add(make("endPoint", points, track: track, sampled: times), forKey: "loom.kf.startAngle")
                }
                continue
            }
            if LoomKeyframes.maskTracks.contains(track) { continue }
            guard let path = Renderer.keyframePaths[track] else { continue }
            if track == "blur" {
                if !l.hasFilters { LoomBlur.install(l, radius: 0) }
                LoomBlur.animate(l, make(path, values.map { NSNumber(value: $0) }, track: track), key: LoomBlur.keyframeKey)
                continue
            }
            let sign = track == "x" && e.mirroredInParent ? -1 : Renderer.mirrorSign(track, e.style, on: l)
            l.add(make(path, values.map { NSNumber(value: (track == "rotation" ? $0 * .pi / 180 : $0) * sign) }, track: track), forKey: "loom.kf." + track)
            if !anchored, track == "width" || track == "height" {
                let horizontal = track == "width"
                let size = horizontal ? l.bounds.width : l.bounds.height
                let anchor = horizontal ? l.anchorPoint.x : l.anchorPoint.y
                l.add(make(horizontal ? "position.x" : "position.y", values.map { NSNumber(value: LoomKeyframeSizes.edgeOffset($0, of: Double(size), anchor: Double(anchor))) }, additive: true, track: track), forKey: "loom.kf.\(track).edge")
                if let mask = l.slicedImageMask {
                    mask.add(make(path, values.map { NSNumber(value: max(0, $0)) }, track: track), forKey: "loom.kf.\(track).mask")
                }
            }
        }
        if e.kind == .circle, k.values["cornerRadius"] == nil, let radii = LoomKeyframeSizes.circleRadii(k.values["width"], k.values["height"], size: l.bounds.size) {
            l.add(make("cornerRadius", radii.map { NSNumber(value: $0) }, track: k.values["width"] != nil ? "width" : "height"), forKey: "loom.kf.cornerRadius")
        }
        if l.shadowPath != nil, let paths = Renderer.roundedRectFrames(k.values["width"], k.values["height"], k.values["cornerRadius"], bounds: l.bounds, radius: l.cornerRadius) {
            l.add(make("shadowPath", paths, track: k.values["width"] != nil ? "width" : (k.values["height"] != nil ? "height" : "cornerRadius")), forKey: "loom.kf.shadowPath")
        }
        LoomKeyframeMaskPlan(k, bounds: l.bounds)?.apply(to: l, make: { make($0, $1, additive: $2, track: $3) })
        for (track, values) in k.colors {
            let colors = values.map { ColorRef($0).map { theme.color($0, default: "text") } ?? CGColor.clear }
            if track == "foreground", let shape = l.sublayers?.first(where: { $0 is LoomPathLayer }) {
                shape.add(make("fillColor", colors, track: track), forKey: "loom.kf.foreground")
            } else if track == "background" || e.kind == .rect || e.kind == .circle || e.kind == .divider {
                l.add(make("backgroundColor", colors, track: track), forKey: "loom.kf." + track)
            }
        }
        for (track, values) in k.lists {
            switch track {
            case "gradientColors":
                let frames = values.compactMap { $0.asList }.map { list -> [CGColor] in
                    let c = list.map { theme.color(ColorRef($0), default: "clear") }
                    return c.count == 1 ? [c[0], c[0]] : c
                }
                guard let first = frames.first, frames.allSatisfy({ $0.count == first.count }) else { continue }
                for gradient in Renderer.gradientLayers(l) where gradient.colors?.count == first.count {
                    gradient.add(make("colors", frames, track: track), forKey: "loom.kf.gradientColors")
                }
            case "gradientStops":
                let frames = values.compactMap { $0.asList }.map { $0.map { NSNumber(value: $0.asDouble ?? 0) } }
                guard let first = frames.first, frames.allSatisfy({ $0.count == first.count }) else { continue }
                for gradient in Renderer.gradientLayers(l) where gradient.colors?.count == first.count {
                    gradient.add(make("locations", frames, track: track), forKey: "loom.kf.gradientStops")
                }
            case "text":
                guard let text = l as? TextLayer, !TextLayer.reducesMotion() else { continue }
                guard let images = textFrames(e, text, values) else { continue }
                let steps = Renderer.discreteSteps(make("contents", images, track: track), count: images.count, times: k.times)
                text.startTextTrack(steps, hide: make("opacity", [NSNumber(value: 0), NSNumber(value: 0)], track: track))
            case "matrix":
                guard let matrices = LoomKeyframeGeometry.matrices(k, model: l.transform) else { continue }
                let a = make("transform", matrices.map { NSValue(caTransform3D: $0) }, track: track)
                a.setValue(true, forKey: LoomKeyframeGeometry.marker)
                l.add(a, forKey: LoomKeyframeGeometry.matrixKey)
            case "maskRect":
                guard let paths = LoomKeyframeGeometry.maskPaths(k, layer: l) else { continue }
                LoomKeyframeGeometry.install(paths, on: l, animation: make("path", paths, track: track))
            case "path":
                var paths = values.compactMap { $0.asString.flatMap(LoomPathData.path) }
                guard paths.count == values.count else { continue }
                let target: CAShapeLayer
                if let mask = Renderer.pathMask(l) {
                    target = mask
                } else if let shape = Renderer.pathLayers(l).first, let own = LoomPathData.path(e.style.pathData) {
                    var t = LoomEffects.pathTransform(own, in: l.bounds, style: e.style)
                    paths = paths.compactMap { $0.copy(using: &t) }
                    target = shape
                } else {
                    continue
                }
                let count = LoomSurfaceValues.elementCount(paths[0])
                let a = make("path", paths, track: track)
                target.add(paths.allSatisfy({ LoomSurfaceValues.elementCount($0) == count }) ? a : LoomRevealMask.discrete(a), forKey: "loom.kf.path")
            default:
                continue
            }
        }
    }

    static func roundedRectFrames(_ widths: [Double]?, _ heights: [Double]?, _ radii: [Double]?, bounds: CGRect, radius: CGFloat) -> [CGPath]? {
        LoomKeyframeSamples.roundedRects(widths, heights, radii, bounds: bounds, radius: radius)?.map {
            CGPath(roundedRect: $0.rect, cornerWidth: $0.radius, cornerHeight: $0.radius, transform: nil)
        }
    }

    func textFrames(_ e: Element, _ text: TextLayer, _ values: [Value], color: CGColor? = nil) -> [Any]? {
        guard let system = textSystem else { return nil }
        guard text.box != nil, text.bounds.width > 0, text.bounds.height > 0 else {
            text.textTrackPending = true
            return nil
        }
        let signature = TextLayer.TrackFrames.Signature(style: TextSystem.key(text: "", like: e), color: text.color, size: text.bounds.size, scale: text.contentsScale,
                                                         inset: text.inset, align: text.align, space: text.rasterSpace)
        if color == nil, let kept = text.trackFrames, kept.texts == values, kept.signature == signature { return kept.images }
        let ink = color ?? text.color
        let images = LoomKeyframes.pictures(of: values) { string in
            system.box(for: TextSystem.key(text: string, like: e), width: text.bounds.width).flatMap { box in
                TextRasterizer.shared.frame(box, color: ink, size: text.bounds.size, scale: text.contentsScale, inset: text.inset, align: text.align, space: text.rasterSpace)
            }
        }
        if color != nil { return images }
        text.trackFrames = TextLayer.TrackFrames(texts: values, signature: signature, images: images)
        return images
    }

    static func discreteSteps(_ a: CAAnimation, count: Int, times: [Double]?) -> CAAnimation {
        if let group = a as? CAAnimationGroup {
            group.animations?.forEach { _ = discreteSteps($0, count: count, times: times) }
        } else if let k = a as? CAKeyframeAnimation, let values = k.values {
            let steps = LoomKeyframeSteps(count: min(count, values.count), times: times) { (values[$0] as AnyObject) === (values[$0 - 1] as AnyObject) }
            k.calculationMode = .discrete
            k.timingFunctions = nil
            k.values = steps.kept.map { values[$0] }
            k.keyTimes = steps.times.map { NSNumber(value: $0) }
        }
        return a
    }

    static func shownValues(_ l: CALayer, of tracks: [String]) -> [(String, Any)] {
        guard let shown = l.presentation() else { return [] }
        return tracks.compactMap { track in
            guard let path = keyframePaths[track], let value = shown.value(forKeyPath: path) else { return nil }
            return (path, value)
        }
    }

    static func settle(_ l: CALayer, from shown: [(String, Any)], duration: Double) {
        for (path, value) in shown {
            let a = CABasicAnimation(path, from: value, seconds: duration)
            l.add(a, forKey: "loom.kf.settle." + path)
        }
    }

    static func isConic(_ g: CAGradientLayer) -> Bool {
        if #available(macOS 10.14, *) { return g.type == .conic }
        return false
    }

    static let listKeys = ["loom.kf.path", "loom.kf.gradientColors", "loom.kf.gradientStops", "loom.kf.startAngle"]

    static func pathMask(_ l: CALayer) -> LoomPathMask? {
        (l.mask as? LoomPathMask) ?? (l.mask?.mask as? LoomPathMask)
    }

    static func gradientLayers(_ l: LoomLayer) -> [LoomGradientLayer] {
        let hosts: [CALayer] = l.paintHost !== l ? [l, l.paintHost] : [l]
        return hosts.flatMap { ($0.sublayers ?? []).compactMap { $0 as? LoomGradientLayer } }
    }

    static func listTargets(_ l: LoomLayer) -> [CALayer] {
        var out: [CALayer] = gradientLayers(l) as [CALayer]
        if let mask = pathMask(l) { out.append(mask) }
        out += pathLayers(l) as [CALayer]
        return out
    }

    static func pathLayers(_ l: LoomLayer) -> [LoomPathLayer] {
        let hosts: [CALayer] = l.paintHost !== l ? [l, l.paintHost] : [l]
        return hosts.flatMap { ($0.sublayers ?? []).compactMap { $0 as? LoomPathLayer } }
    }

    static func conicSamples(_ angles: [Double], times: [Double]?, center: CGPoint, curve: (Int) -> CAMediaTimingFunction) -> ([NSValue], [Double]) {
        let samples = LoomKeyframeSamples.sweep(angles, times: times) { index in
            let function = curve(index)
            var first: [Float] = [0, 0], second: [Float] = [0, 0]
            function.getControlPoint(at: 1, values: &first)
            function.getControlPoint(at: 2, values: &second)
            return (Double(first[0]), Double(first[1]), Double(second[0]), Double(second[1]))
        }
        return (samples.map { NSValue(point: LoomGradientPlan.conicEnd(center, angle: CGFloat($0.angle))) }, samples.map(\.time))
    }

    static func strokeShapes(_ l: LoomLayer) -> [CAShapeLayer] {
        var out: [CAShapeLayer] = []
        var hosts: [CALayer] = [l]
        if l.paintHost !== l { hosts.append(l.paintHost) }
        for host in hosts {
            for sub in host.sublayers ?? [] {
                if let shape = sub as? LoomPathLayer, !out.contains(where: { $0 === shape }) {
                    out.append(shape)
                } else if let border = sub as? LoomBorderLayer, border.strokeColor != nil {
                    out.append(border)
                } else if let vector = sub as? LoomVectorLayer {
                    out.append(contentsOf: vector.strokeLayers)
                }
            }
        }
        if let mask = pathMask(l), mask.strokeColor != nil { out.append(mask) }
        return out
    }

    func collectMatched(_ removed: [Element], retiring: Bool, exitsRetire: Bool = false) {
        matched.clear()
        func visit(_ e: Element, _ retiring: Bool) {
            if !e.style.matchedGeometry.isEmpty, let l = e.renderObject as? LoomLayer, l.superlayer != nil {
                let p = l.presentation() ?? l
                let frame = (p.superlayer ?? l.superlayer!).convert(p.frame, to: root)
                matched.addLeft(e, (frame: frame, corner: l.shapedCorners ? e.style.cornerRadius : p.cornerRadius, old: retiring ? l : nil))
            }
            for child in e.children { visit(child, retiring) }
        }
        for root in removed {
            visit(root, retiring || exitsRetire && (Renderer.hasExit(root) || root.style.ownFade != nil))
        }
    }

    func moveMatched(_ e: Element, _ l: LoomLayer, host: CALayer) -> Bool {
        let id = e.style.matchedGeometry
        guard !id.isEmpty, !matched.isEmpty, let taken = matched.take(id) else { return false }
        let (from, corner, old) = taken
        if let old = old {
            LoomLayerTransaction.begin(animated: false)
            old.removeAllAnimations()
            old.isHidden = true
            LoomLayerTransaction.commit()
        }
        let start = host.convert(from, from: root)
        let curve = LoomCurve.matched(styleCurve: e.style.animationCurve, styleDuration: e.style.animation, limit: limits.duration, updateCurve: flushCurve, updateDuration: animation)
        let position = curve.animation(keyPath: "position", from: NSValue(point: CGPoint(x: start.minX + start.width * l.anchorPoint.x, y: start.minY + start.height * l.anchorPoint.y)))
        let size = curve.animation(keyPath: "bounds.size", from: NSValue(size: start.size))
        if blendingGlassGroupCount > 0 {
            let now = glassPlacementClock()
            LoomGlassPlacementMotion.recordInstallation(of: position, at: now)
            LoomGlassPlacementMotion.recordInstallation(of: size, at: now)
        }
        l.add(position, forKey: LoomNativeFollow.matchedPositionKey)
        l.add(size, forKey: LoomNativeFollow.matchedSizeKey)
        for gradient in Renderer.gradientLayers(l) {
            gradient.frame = CGRect(origin: .zero, size: start.size)
            LoomWallpaperFrame.set(gradient, l.bounds, curve: curve)
        }
        if corner != l.cornerRadius {
            for layer in [l] + Renderer.gradientLayers(l) { layer.add(curve.animation(keyPath: "cornerRadius", from: corner), forKey: "loom.matched.cornerRadius") }
        }
        if l.castsShadow, let path = l.shadowPath {
            let radius = min(corner, start.width / 2, start.height / 2)
            shapeCurve = curve
            setShadowPath(l, path, from: CGPath(roundedRect: CGRect(origin: .zero, size: start.size), cornerWidth: radius, cornerHeight: radius, transform: nil))
            shapeCurve = nil
        }
        l.noteMatchedMove()
        if !revealShifts.isEmpty { followReveal(e, l) }
        return true
    }

    func springReveal(_ s: ScrollLayer, from: CGFloat, to: CGFloat, pager: Element? = nil, shift: CGFloat = 0) {
        let scale = max(1, s.contentsScale)
        var start = (-from * scale).rounded() / scale
        if s.content.animation(forKey: LoomRevealMotion.key) != nil, let p = s.content.presentation() { start = p.position.x - shift }
        let from = -start
        s.cancelReveal()
        let a = CASpringAnimation.slide("position.x", from: start, to: s.content.position.x, playedIn: LoomSlideMotion.duration(ofPages: pager != nil))
        a.delegate = LoomAnimationCompletion { [weak s, weak pager, weak self] finished in
            guard let s, s.revealFrom != nil, s.content.animation(forKey: LoomRevealMotion.key) == nil else { return }
            s.revealFrom = nil
            if finished, let pager { self?.onPagerSettled?(pager) }
        }
        s.content.add(a, forKey: LoomRevealMotion.key)
        s.noteContentMotion()
        s.revealFrom = CGPoint(x: from, y: 0)
        s.revealTarget = to
        revealShifts[ObjectIdentifier(s)] = from - to
    }

    private func followReveal(_ e: Element, _ l: LoomLayer) {
        var p = e.parent
        while let x = p {
            if x.kind == .hscroll, let s = x.renderObject as? ScrollLayer, let shift = revealShifts[ObjectIdentifier(s)] {
                let a = CASpringAnimation.slide("position.x", from: shift, to: 0, playedIn: LoomRevealMotion.duration)
                a.isAdditive = true
                l.add(a, forKey: "loom.matched.reveal")
                return
            }
            p = x.parent
        }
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
