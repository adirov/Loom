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
    public let times: [CFTimeInterval], offsets: [CGFloat], content: CALayer
}

extension LoomRowPins {
    func transform(for element: Element) -> LoomPluginTransform? {
        shift(for: element).map { LoomPluginLayerPose.scale(x: 1, y: 1, movedBy: CGPoint(x: 0, y: $0)) }
    }

    func hitTransform(for element: Element) -> LoomPluginTransform? { transform(for: element) }

    static func flightPath(of scroll: Element, page: LoomRustPage? = nil) -> LoomGlidePath? {
        let layer = page == nil ? scroll.renderObject as? ScrollLayer : nil, key = layer?.activeNavigation?.key ?? "loom.scroll.jump"
        guard let content = page?.jumpLayer(scroll) ?? layer?.content, let animation = content.animation(forKey: key) else { return nil }
        let end = layer?.activeNavigation?.end ?? animation.beginTime + animation.duration
        return LoomRowMotion.verticalFlight(on: content, key: key) { from, begin, progress in
            let track = LoomScrollFlightTiming.pinTrack(from: from, begin: begin, end: end, progress: progress)
            return LoomGlidePath(times: track.times, offsets: track.offsets, content: content)
        }
    }

    func apply(_ step: LoomRowPinState.Step, in view: LoomView, direct: Bool, glide: LoomGlidePath?,
               frames: (LoomGlidePath) -> (times: [TimeInterval], values: [CGFloat])) {
        let pin = view.rustPage?.pinnedLayer(of: step.element)
        if step.moved { pin?.transform = CATransform3DMakeTranslation(0, step.shift, 0) }
        if direct, follower.isEmpty, let row = step.element.parent, view.renderer.restingRows.rests(row), pin?.animationKeys() == nil { return }
        let track = glide.map(frames)
        for layer in view.rowPinLayers(step.element) {
            if direct {
                for key in layer.animationKeys() ?? [] where key.hasPrefix("loom.rowPin.") || key == "position" || key == "position.y" { layer.removeAnimation(forKey: key) }
            }
            if let hop = step.hop {
                let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: hop), duration: LoomRowPinPlan.hopDuration, timing: LoomCurve.timingFunction(LoomView.scrollTiming))
                layer.add(animation, forKey: nextMotionKey())
            }
            if let glide, let track { follower.follow(layer, times: track.times, values: track.values, base: step.shift, content: glide.content) }
            else { follower.stop(layer) }
        }
    }
}

extension LoomView {
    func rowPinLayers(_ element: Element) -> [CALayer] {
        [rustScrollSurface ? nil : element.renderObject as? CALayer, rustPage?.pinnedLayer(of: element)].compactMap { $0 } + hostedLayers(in: element)
    }

    func hostedLayers(in element: Element) -> [CALayer] {
        guard !natives.isEmpty else { return [] }
        return natives.compactMap { id, control in
            guard let owner = renderer.controls[id], owner === element || owner.isDescendant(of: element) || rustPage?.isPinned(id, by: element) == true else { return nil }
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
    static let listMoveEntrance = "loom.listMove.enter"

    func fadeInListMove(curve: LoomCurve) {
        if (animation(forKey: "appear") as? CABasicAnimation)?.keyPath == "opacity" {
            removeAnimation(forKey: "appear")
        }
        let fade = curve.animation(keyPath: "opacity", from: 0, to: opacity)
        fade.beginTime = convertTime(CACurrentMediaTime(), from: nil)
        add(fade, forKey: CALayer.listMoveEntrance)
    }

    var hasRowContent: Bool {
        guard !isHidden, opacity > 0 else { return false }
        guard self is FlatLayer, contents == nil, (backgroundColor?.alpha ?? 0) == 0 else { return true }
        return sublayers?.contains { $0.hasRowContent } == true
    }
}

extension LoomView {
    var screenRate: Int? { window?.screen?.loomMaximumFramesPerSecond }
    public var displayRate: Int? { screenRate }

    public func isGliding(_ e: Element) -> Bool { rustScrollSurface ? layerScroll?.glide.element === e && layerScroll?.glide.owned == true : (e.renderObject as? ScrollLayer)?.content.animation(forKey: Self.glideAnimationKey) != nil }

    public func animatedScrollOffset(of e: Element) -> CGFloat? {
        if loomRustControls, rustScrollSurface { return rustPage?.jump(e).map { CGFloat($0.value) } }
        guard let content = (e.renderObject as? ScrollLayer)?.content, content.animationKeys()?.isEmpty == false, let shown = content.presentation() else { return nil }
        return -shown.position.y
    }

    public func scrollContentLayers(of e: Element) -> [CALayer] {
        if loomRustControls, rustScrollSurface { return rustPage?.jumpLayers(e) ?? [] }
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
        (a.isAdditive, a.duration) = (true, span)
        a.request(rate)
        add(a, forKey: LoomLayerScrollMotion.rateHoldKey)
        return true
    }

    func releaseRate() { if holdsRate { removeAnimation(forKey: LoomLayerScrollMotion.rateHoldKey) } }

    func installFlight(from displacement: CGFloat, at begin: TimeInterval, duration: Double, timing: LoomTiming?, screenRate: Int, bottom: Bool, target: CGFloat) {
        installNavigation(Self.flight(displacement, begin, duration, timing, screenRate), bottom: bottom, target: target)
    }
    static func flight(_ displacement: CGFloat, _ begin: Double, _ duration: Double, _ timing: LoomTiming?, _ screenRate: Int) -> CABasicAnimation {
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
        (a.fromValue, a.toValue) = (NSValue(point: CGPoint(x: 0, y: displacement)), NSValue(point: .zero))
        (a.isAdditive, a.beginTime, a.duration) = (true, begin, duration)
        a.request(CAAnimation.fastFrames(screenRate: screenRate))
        return a
    }

    func issueGlide(_ track: LoomGlideTrack, screenRate: Int) {
        guard let first = track.times.first, let keyframes = LoomScrollFlightTiming.glideKeyframes(track) else { return }
        let a = CAKeyframeAnimation("position", values: keyframes.offsets.map { NSValue(point: CGPoint(x: 0, y: $0)) }, times: keyframes.keyTimes.map { NSNumber(value: $0) }, seconds: keyframes.span, mode: .discrete)
        (a.beginTime, a.isAdditive, a.fillMode, a.isRemovedOnCompletion) = (first, true, .both, false)
        a.request(CAAnimation.fastFrames(screenRate: screenRate))
        dropTrackingBlend()
        let key = LoomLayerScrolling.glideKey
        content.add(a, forKey: key); mirror?.add(a, forKey: key)
        if !counterKeys.contains(key) {
            if LoomScrollFlightTiming.shouldPruneCounterKeys(count: counterKeys.count) { counterKeys = counterKeys.filter { content.animation(forKey: $0) != nil } }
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
        (b.beginTime, b.isAdditive, b.fillMode, b.isRemovedOnCompletion) = (0, true, .both, false)
        pinnedCounterLayers = true
        for sub in glidePins where sub.superlayer === content && sub.zPosition == 1 { sub.add(b, forKey: LoomLayerScrolling.glidePinKey) }
    }

    func blendTracking(by moved: CGFloat, from begin: CFTimeInterval, duration: CFTimeInterval) {
        let start = content.convertTime(begin, from: nil)
        let from = LoomScrollFlightTiming.trackingBlendFrom(moved: moved, existing: trackingBlend, at: start)
        let a = CABasicAnimation("position", from: NSValue(point: CGPoint(x: 0, y: from)), to: NSValue(point: .zero), seconds: duration)
        (a.isAdditive, a.beginTime, a.fillMode) = (true, start, .backwards)
        let key = LoomLayerScrolling.trackingBlendKey
        content.add(a, forKey: key); mirror?.add(a, forKey: key)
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
            return dropIndicatorGlide()
        }
        let insets = trackInsets, key = [first, keyframes.span, track.offsets.last ?? 0, track.translation, appliedContentSize.height, bounds.height, insets.top, insets.bottom].map { CGFloat($0) }
        guard indicatorGlide != key else { return }
        indicatorGlide = key
        let knobs = track.offsets.map { knobRect(offset: $0 + track.translation, contentSize: appliedContentSize, rounded: false) }
        for (path, values) in [("position.y", knobs.map(\.midY)), ("bounds.size.height", knobs.map(\.height))] {
            let a = CAKeyframeAnimation(path, values: values, times: keyframes.keyTimes.map { NSNumber(value: $0) }, seconds: keyframes.span, mode: .discrete)
            (a.beginTime, a.fillMode, a.isRemovedOnCompletion) = (first, .both, false)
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
        (glideTrack, glidePins) = (nil, [])
        clearGlideReach()
        let key = LoomLayerScrolling.glideKey
        content.removeAnimation(forKey: key); mirror?.removeAnimation(forKey: key)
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

final class LoomRustScrollBars {
    private struct Bar {
        weak var element: Element?
        let layer = ScrollLayer(), holder = CALayer()
        var last: ObjectIdentifier?, place = CGPoint.zero

        init(_ element: Element) {
            self.element = element
            holder.anchorPoint = .zero
            holder.masksToBounds = true
            holder.actions = ["position": NSNull(), "bounds": NSNull()]
            holder.addSublayer(layer.indicator)
        }

        var isShown: Bool { layer.indicator.opacity > 0 || layer.indicatorExpanded || layer.indicator.animation(forKey: "flash") != nil }
    }

    private unowned let page: LoomRustPage, view: LoomView
    private let root: CALayer
    private var bars: [Bar] = []

    init(_ page: LoomRustPage, in view: LoomView, over root: CALayer) { (self.page, self.view, self.root) = (page, view, root) }

    func bar(of element: Element) -> ScrollLayer? {
        if let known = bars.first(where: { $0.element === element }) { return known.layer }
        guard element.kind == .scroll, element.style.scrollIndicators, page.isScrolling(element) else { return nil }
        bars.append(Bar(element))
        update(bars.count - 1, element)
        attach(bars.count - 1, element)
        return bars.last?.layer
    }

    func show(afterStep: Bool) {
        for index in bars.indices.reversed() {
            guard bars[index].isShown, let element = bars[index].element, page.isScrolling(element) else {
                bars.remove(at: index).holder.removeFromSuperlayer()
                continue
            }
            update(index, element)
            if afterStep || bars[index].holder.superlayer == nil { attach(index, element) } else { move(index) }
        }
    }

    func leave() {
        for bar in bars {
            bar.holder.removeFromSuperlayer()
            if bar.layer.indicator.opacity > 0 { (bar.element?.renderObject as? ScrollLayer)?.flashIndicator() }
        }
        bars = []
    }

    private func update(_ index: Int, _ element: Element) {
        let layer = bars[index].layer, insets = element.styleScrollerInsets ?? (view.scrollerInsets.top, view.scrollerInsets.bottom)
        layer.contentsScale = view.renderer.scale
        layer.scrollerInsets = NSEdgeInsets(top: insets.top, left: 0, bottom: insets.bottom, right: 0)
        layer.chromeInsets = NSEdgeInsets(top: element.contentInsetTop, left: 0, bottom: element.contentInsetBottom, right: 0)
        layer.showsIndicator = element.style.scrollIndicators
        layer.configure(element, theme: view.theme)
        layer.placeIndicator(offset: element.scrollOffset, contentSize: element.contentSize, viewport: element.frame.size)
    }

    private func attach(_ index: Int, _ element: Element) {
        let holder = bars[index].holder
        var frame = CGRect.zero
        guard let last = page.lastLayer(of: element, frame: &frame), let parent = last.superlayer else { return holder.removeFromSuperlayer() }
        if holder.superlayer !== parent || bars[index].last != ObjectIdentifier(last) {
            LoomLayerTransaction.begin(animated: false)
            parent.insertSublayer(holder, above: last)
            LoomLayerTransaction.commit()
            bars[index].last = ObjectIdentifier(last)
        }
        if holder.bounds.size != frame.size { holder.bounds.size = frame.size }
        let place = parent.convert(frame.origin, from: root), origin = parent.bounds.origin
        bars[index].place = CGPoint(x: place.x - origin.x, y: place.y - origin.y)
        move(index)
    }

    private func move(_ index: Int) {
        let holder = bars[index].holder, place = bars[index].place
        guard let origin = holder.superlayer?.bounds.origin else { return }
        let position = CGPoint(x: origin.x + place.x, y: origin.y + place.y)
        if holder.position != position { holder.position = position }
    }
}
