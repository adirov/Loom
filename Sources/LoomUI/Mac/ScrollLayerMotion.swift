import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

extension LoomLayerScrolling {
    static let glideKey = LoomRowMotionRuntimePlan.glideKey
    static let glidePinKey = ScrollLayer.pinPrefix + ScrollLayer.residualPrefix + "glide.pin"
    static let trackingBlendKey = "loom.tracking.blend"
}

public struct LoomGlidePath {
    public let times: [CFTimeInterval]
    public let offsets: [CGFloat]
    public let content: CALayer
}

extension LoomRowPins {
    func transform(for element: Element) -> LoomPluginTransform? {
        guard let shift = shift(for: element) else { return nil }
        return LoomPluginLayerPose.scale(x: 1, y: 1, movedBy: CGPoint(x: 0, y: shift))
    }

    func hitTransform(for element: Element) -> LoomPluginTransform? { transform(for: element) }
}

struct LoomRowPinMotion {
    private let follower = LoomGlideFollower(key: "loom.rowPin.glide")

    func stopAll() { follower.stopAll() }

    private func flightPath(of scroll: Element) -> LoomGlidePath? {
        guard let layer = scroll.renderObject as? ScrollLayer, let flight = layer.activeNavigation else { return nil }
        return LoomRowMotion.verticalFlight(on: layer.content, key: flight.key) { from, begin, progress in
            let track = LoomScrollFlightTiming.pinTrack(from: from, begin: begin, end: flight.end, progress: progress)
            return LoomGlidePath(times: track.times, offsets: track.offsets, content: layer.content)
        }
    }

    func place(in view: LoomView, source: LoomView, scroll: Element, _ update: (CGFloat, LoomGlidePath?) -> Void) {
        let glide = source.glidePath(of: scroll) ?? flightPath(of: scroll)
        let scale = view.content.contentsScale
        LoomLayerTransaction.still { update(scale, glide) }
    }

    func apply(to element: Element, in view: LoomView, shift: CGFloat, hop: CGFloat?, key: @autoclosure () -> String, glide: LoomGlidePath?,
               frames: (LoomGlidePath) -> (times: [TimeInterval], values: [CGFloat])) {
        guard let own = element.renderObject as? CALayer ?? view.rustPage?.pinnedLayer(of: element) else { return }
        let track = glide.map(frames)
        for layer in [own] + view.hostedLayers(in: element) {
            if let hop {
                let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: hop), duration: LoomRowPinPlan.hopDuration, timing: LoomCurve.timingFunction(LoomView.scrollTiming))
                layer.add(animation, forKey: key())
            }
            if let glide, let track {
                follower.follow(layer, times: track.times, values: track.values, base: shift, content: glide.content)
            } else {
                follower.stop(layer)
            }
        }
    }
}

extension LoomView {
    func hostedLayers(in element: Element) -> [CALayer] {
        guard !natives.isEmpty else { return [] }
        return natives.compactMap { id, control in
            guard let owner = renderer.controls[id], owner === element || owner.isDescendant(of: element) else { return nil }
            return control.view.layer
        }
    }
}

extension LoomGlideFollower {
    @discardableResult
    public func follow(_ layer: CALayer, path: LoomGlidePath, origin: CGFloat = 0, kinks: [CGFloat], base: CGFloat, position: (CGFloat) -> CGFloat?) -> Outcome {
        let (times, values) = LoomGlideFollow.keyframes(times: path.times, offsets: path.offsets, origin: origin, kinks: kinks, base: base, position: position)
        return follow(layer, times: times, values: values, base: base, content: path.content)
    }
}

extension CALayer {
    var hasRowContent: Bool {
        guard !isHidden, opacity > 0 else { return false }
        guard self is FlatLayer, contents == nil, (backgroundColor?.alpha ?? 0) == 0 else { return true }
        return sublayers?.contains { $0.hasRowContent } == true
    }
}

extension LoomView {
    var screenRate: Int? { window?.screen?.loomMaximumFramesPerSecond }
    public var displayRate: Int? { screenRate }

    public func isGliding(_ e: Element) -> Bool { (e.renderObject as? ScrollLayer)?.content.animation(forKey: Self.glideAnimationKey) != nil }

    public func animatedScrollOffset(of e: Element) -> CGFloat? {
        guard let content = (e.renderObject as? ScrollLayer)?.content, content.animationKeys()?.isEmpty == false, let shown = content.presentation() else { return nil }
        return -shown.position.y
    }

    public func scrollContentLayers(of e: Element) -> [CALayer] {
        guard let s = e.renderObject as? ScrollLayer else { return [] }
        return [s.content] + (s.mirror.map { [$0] } ?? [])
    }
}

extension CAAnimation {
    static func fastFrames(screenRate: Int) -> LoomFrameRatePreference? {
        guard #available(macOS 12.0, *) else { return nil }
        return .fast(screenRate: Float(screenRate), lowPower: LoomFramePacing.lowPower)
    }

    func request(_ rate: LoomFrameRatePreference?) {
        if #available(macOS 12.0, *), let rate { preferredFrameRateRange = rate.range }
    }
}

extension ScrollLayer {
    var holdsRate: Bool { animation(forKey: LoomLayerScrollMotion.rateHoldKey) != nil }

    func holdRate(for span: TimeInterval, screenRate: Int) -> Bool {
        guard let rate = CAAnimation.fastFrames(screenRate: screenRate) else { return false }
        let a = LoomRowMotion.positionAnimation(from: .zero, to: .zero)
        a.isAdditive = true
        a.duration = span
        a.request(rate)
        add(a, forKey: LoomLayerScrollMotion.rateHoldKey)
        return true
    }

    func releaseRate() {
        if holdsRate { removeAnimation(forKey: LoomLayerScrollMotion.rateHoldKey) }
    }

    func installFlight(from displacement: CGFloat, at begin: TimeInterval, duration: Double, timing: LoomTiming?, screenRate: Int, bottom: Bool, target: CGFloat) {
        let a: CABasicAnimation
        if let timing {
            a = CABasicAnimation(keyPath: "position")
            a.timingFunction = LoomCurve.timingFunction(timing)
        } else {
            let params = LoomScrollFlightTiming.criticalSpring(duration: duration)
            let spring = CASpringAnimation("position", mass: params.mass, stiffness: params.stiffness, damping: params.damping, seconds: duration)
            spring.initialVelocity = params.initialVelocity
            a = spring
        }
        a.fromValue = NSValue(point: CGPoint(x: 0, y: displacement))
        a.toValue = NSValue(point: .zero)
        a.isAdditive = true
        a.beginTime = begin
        a.duration = duration
        a.request(CAAnimation.fastFrames(screenRate: screenRate))
        installNavigation(a, bottom: bottom, target: target)
    }

    func issueGlide(_ track: LoomGlideTrack, screenRate: Int) {
        guard let first = track.times.first, let keyframes = LoomScrollFlightTiming.glideKeyframes(track) else { return }
        let a = CAKeyframeAnimation("position", values: keyframes.offsets.map { NSValue(point: CGPoint(x: 0, y: $0)) }, times: keyframes.keyTimes.map { NSNumber(value: $0) }, seconds: keyframes.span, mode: .discrete)
        a.beginTime = first
        a.isAdditive = true
        a.fillMode = .both
        a.isRemovedOnCompletion = false
        a.request(CAAnimation.fastFrames(screenRate: screenRate))
        dropTrackingBlend()
        let key = LoomLayerScrolling.glideKey
        content.add(a, forKey: key)
        mirror?.add(a, forKey: key)
        if !counterKeys.contains(key) {
            if LoomScrollFlightTiming.shouldPruneCounterKeys(count: counterKeys.count) {
                counterKeys = counterKeys.filter { content.animation(forKey: $0) != nil }
            }
            counterKeys.insert(key)
        }
        glidePins = (content.sublayers ?? []).filter { $0.zPosition == 1 }
        for sub in glidePins { ScrollLayer.counter(a, key: key, on: sub) }
        if !glidePins.isEmpty { pinnedCounterLayers = true }
        glideTrack = track
        glideChanged?()
    }

    func holdGlidePins(model: CGFloat) {
        guard !glidePins.isEmpty else { return }
        let hold = -model - content.position.y
        let b = CABasicAnimation("position", from: NSValue(point: CGPoint(x: 0, y: hold)), to: NSValue(point: CGPoint(x: 0, y: hold)), seconds: LoomScrollFlightTiming.glidePinHoldDuration)
        b.beginTime = 0
        b.isAdditive = true
        b.fillMode = .both
        b.isRemovedOnCompletion = false
        pinnedCounterLayers = true
        for sub in glidePins where sub.superlayer === content && sub.zPosition == 1 { sub.add(b, forKey: LoomLayerScrolling.glidePinKey) }
    }

    func blendTracking(by moved: CGFloat, from begin: CFTimeInterval, duration: CFTimeInterval) {
        let start = content.convertTime(begin, from: nil)
        let from = LoomScrollFlightTiming.trackingBlendFrom(moved: moved, existing: trackingBlend, at: start)
        let a = CABasicAnimation("position", from: NSValue(point: CGPoint(x: 0, y: from)), to: NSValue(point: .zero), seconds: duration)
        a.isAdditive = true
        a.beginTime = start
        a.fillMode = .backwards
        let key = LoomLayerScrolling.trackingBlendKey
        content.add(a, forKey: key)
        mirror?.add(a, forKey: key)
        for sub in content.sublayers ?? [] where sub.zPosition == 1 {
            ScrollLayer.counter(a, key: key, on: sub)
            pinnedCounterLayers = true
        }
        if !horizontal, showsIndicator, indicator.opacity > 0, appliedContentSize.height > bounds.height + 1, let thumb = a.copy() as? CABasicAnimation {
            let end = appliedContentSize.height - bounds.height
            let travel = knobRect(offset: end, contentSize: appliedContentSize, rounded: false).minY - knobRect(offset: 0, contentSize: appliedContentSize, rounded: false).minY
            thumb.fromValue = NSValue(point: CGPoint(x: 0, y: -from * travel / end))
            indicator.add(thumb, forKey: key)
        }
        LoomGlideTrace.log("blend moved=\(LoomGlideTrace.f(moved)) from=\(LoomGlideTrace.f(from)) begin=\(String(format: "%.4f", start - LoomTraceClock.origin)) duration=\(String(format: "%.4f", duration)) now=\(String(format: "%.4f", LoomHostClock.now - LoomTraceClock.origin))")
        trackingBlend = LoomTrackingBlend(from: from, begin: start, duration: duration)
        glideChanged?()
    }

    func syncIndicatorGlide() {
        guard let track = glideTrack, let first = track.times.first, let keyframes = LoomScrollFlightTiming.glideKeyframes(track),
              !horizontal, showsIndicator, indicator.opacity > 0, appliedContentSize.height > bounds.height + 1 else {
            dropIndicatorGlide()
            return
        }
        let insets = trackInsets
        let key = [first, keyframes.span, track.offsets.last ?? 0, track.translation, appliedContentSize.height, bounds.height, insets.top, insets.bottom].map { CGFloat($0) }
        guard indicatorGlide != key else { return }
        indicatorGlide = key
        let knobs = track.offsets.map { knobRect(offset: $0 + track.translation, contentSize: appliedContentSize, rounded: false) }
        for (path, values) in [("position.y", knobs.map(\.midY)), ("bounds.size.height", knobs.map(\.height))] {
            let a = CAKeyframeAnimation(path, values: values, times: keyframes.keyTimes.map { NSNumber(value: $0) }, seconds: keyframes.span, mode: .discrete)
            a.beginTime = first
            a.fillMode = .both
            a.isRemovedOnCompletion = false
            indicator.add(a, forKey: ScrollLayer.indicatorGlidePrefix + path)
        }
    }

    func dropIndicatorGlide() {
        guard indicatorGlide != nil else { return }
        indicatorGlide = nil
        for path in ["position.y", "bounds.size.height"] { indicator.removeAnimation(forKey: ScrollLayer.indicatorGlidePrefix + path) }
    }

    static let indicatorGlidePrefix = "loom.indicator.glide."

    func dropTrackingBlend() {
        guard trackingBlend != nil else { return }
        trackingBlend = nil
        let key = LoomLayerScrolling.trackingBlendKey
        content.removeAnimation(forKey: key)
        indicator.removeAnimation(forKey: key)
        mirror?.removeAnimation(forKey: key)
        for sub in content.sublayers ?? [] where sub.zPosition == 1 { sub.removeAnimation(forKey: ScrollLayer.pinPrefix + key) }
    }

    func dropGlide() {
        guard glideTrack != nil else { return }
        glideTrack = nil
        glidePins = []
        clearGlideReach()
        let key = LoomLayerScrolling.glideKey
        content.removeAnimation(forKey: key)
        mirror?.removeAnimation(forKey: key)
        counterKeys.remove(key)
        for sub in content.sublayers ?? [] where sub.zPosition == 1 {
            sub.removeAnimation(forKey: ScrollLayer.pinPrefix + key)
            sub.removeAnimation(forKey: LoomLayerScrolling.glidePinKey)
        }
        clearGlideLead()
        dropIndicatorGlide()
        glideChanged?()
    }
}

extension ScrollLayer {
    func cancelReveal(keepMotion: Bool = false) {
        guard revealFrom != nil else { return }
        revealFrom = nil
        minimalRevealActive = false
        pendingRevealFlash?.removeFromSuperlayer()
        pendingRevealFlash = nil
        if !keepMotion {
            for key in content.animationKeys() ?? [] where key.hasPrefix(LoomRevealMotion.key) {
                content.removeAnimation(forKey: key)
                mirror?.removeAnimation(forKey: key)
                followHub?.note(self)
            }
            for sub in content.sublayers ?? [] where sub.zPosition == 1 {
                for key in sub.animationKeys() ?? [] where key.hasPrefix(ScrollLayer.pinPrefix + LoomRevealMotion.key) { sub.removeAnimation(forKey: key) }
            }
        }
        lastOffset = CGPoint(x: -1, y: -1)
    }

    func installReveal(from p0: CGFloat, to target: CGFloat, near: Bool, offset: CGFloat, serial: Int, completion: @escaping () -> Void) {
        let a = LoomRevealMotion.position(near: near)
        let displacement = LoomScrollFlightTiming.revealDisplacement(from: p0, target: target, scale: contentsScale)
        a.fromValue = NSValue(point: CGPoint(x: 0, y: displacement))
        a.toValue = NSValue(point: .zero)
        a.isAdditive = true
        a.isRemovedOnCompletion = true
        a.delegate = LoomAnimationCompletion { [weak self] _ in
            guard let self, revealFrom != nil, !(content.animationKeys() ?? []).contains(where: { $0.hasPrefix(LoomRevealMotion.key) }) else { return }
            pendingRevealFlash = nil
            cancelReveal()
            completion()
        }
        installNavigation(a, bottom: false, target: offset, key: LoomRevealMotion.key + String(serial))
    }
}
