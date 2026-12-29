import CLoomBridge
import Foundation
import LoomGeometry
import LoomCore

extension LoomLayerScrollMotion {
    var glideTime: TimeInterval {
        if let now = glide.now { return now() }
        let now = LoomHostClock.now
        guard let clock = view?.frameClock, clock.frameTarget > 0 else { return now }
        return LoomScrollGlideTimingPlan.advancedFrameTarget(target: clock.frameTarget, now: now, period: clock.framePeriod)
    }

    func reportGlidePath(of layer: ScrollLayer, _ e: Element) {
        guard layer.glideChanged == nil else { return }
        layer.glideChanged = { [weak view = view, weak e] in
            guard let view, let e else { return }
            view.onGlidePath?(e)
            if !view.rowPinFollowers.isEmpty { view.notePinnedRowsGlide() }
            view.plugin(LoomScrollPaths.self)?.follow()
        }
    }

    func blendPacedStep(_ e: Element, from before: CGFloat, by dy: CGFloat?) {
        guard let view, !view.rustScrollSurface, let clock = view.frameClock, let layer = e.renderObject as? ScrollLayer,
              LoomScrollGlideTimingPlan.shouldBlendPacedStep(
                glideOwned: glide.owned, rateDivisor: clock.rateDivisor, framePeriod: clock.framePeriod,
                hasGlideTrack: layer.glideTrack != nil, overscrollY: e.overscrollY) else { return }
        let moved = e.scrollOffset.y - before
        guard LoomScrollGlideTimingPlan.matchesPacedDelta(moved: moved, requested: dy) else { return }
        let now = LoomHostClock.now
        let target = LoomScrollGlideTimingPlan.advancedFrameTarget(target: clock.frameTarget, now: now, period: clock.framePeriod)
        reportGlidePath(of: layer, e)
        layer.blendTracking(by: moved, from: LoomScrollGlideTimingPlan.pacedBlendStart(target: target, framePeriod: clock.framePeriod, rateDivisor: clock.rateDivisor, now: now), duration: clock.framePeriod)
    }

    func glideFrames(at t: TimeInterval) -> LoomGlideFrames {
        if glide.now != nil { return LoomGlideFrames(phase: t, period: LoomGlidePlan.replayFramePeriod) }
        let rate = view?.screenRate ?? LoomView.mainScreenRate, period = loom_glide_period(Double(rate))
        guard let clock = view?.frameClock, clock.frameTarget > 0 else { return LoomGlideFrames(phase: t, period: period) }
        return LoomGlideFrames(phase: clock.frameTarget, period: period)
    }

    func tickGlide() -> Bool {
        guard glide.owned else { return false }
        view?.restSwiftScrolls()
        let deferred = view?.rustScrollSurface == true
        let layer = deferred && !glide.issued ? nil : glide.element?.renderObject as? ScrollLayer
        let status = loom_glide_attached(glide.element?.rendered == true, deferred, layer != nil, glide.issued, layer?.glideTrack != nil)
        guard let e = glide.element, status != 0 else {
            LoomGlideTrace.log("stop reason=element-gone")
            layer?.dropGlide(); finishGlideStream(); return false
        }
        let t = glideTime
        if status == 1 {
            if LoomGlideTrace.enabled, let view { LoomGlideTrace.log("stop reason=dropped-by-residual-freeze model=\(LoomGlideTrace.f(e.scrollOffset.y)) shown=\(LoomGlideTrace.f(view.glideShown(e).shown))") }
            finishGlideStream(); return false
        }
        let maxY = e.maxScrollOffset
        rebaseGlide(e, layer)
        if glide.releaseAfterImpact {
            stopGlide(touching: false, reason: "edge-moved-during-impact")
            return true
        }
        if let until = glide.projectedUntil, layer?.glideTrack != nil,
           LoomScrollGlideTimingPlan.shouldRefreshLookahead(now: t, projectionInterval: LoomLayerScrolling.projectionInterval, reachFraction: glide.reachFraction, projectedUntil: until) {
            (glide.issued, glide.reason) = (false, "lookahead")
        }
        if glide.reachFraction < 1, layer?.glideTrack != nil {
            glide.reachFraction = min(1, glide.reachFraction + LoomLayerScrolling.glideRampStep)
            (glide.issued, glide.reason) = (false, "ramp")
        }
        guard let plan = glide.plan, let tick = plan.tick(at: t, current: e.scrollPosition, limit: maxY, prepare: !glide.based) else {
            layer?.dropGlide(); finishGlideStream(); return false
        }
        lastInput = LoomHostClock.now
        if tick.done {
            glide.based = false
            LoomGlideTrace.log("finish rest=\(LoomGlideTrace.f(plan.rest)) model=\(LoomGlideTrace.f(e.scrollOffset.y))")
            layer?.dropGlide(); glide.issued = false
            _ = setGlideModel(e, tick)
            glide.lastModel = e.scrollPosition
            glide.plan = nil; finishGlideStream()
            return true
        }
        let y = CGFloat(tick.offset)
        if !deferred, let layer {
            if glide.based { layer.glideLead = y - glide.base }
            updateLookahead(layer, plan, at: t, model: y)
        }
        glide.settingModel = true
        let inner = setGlideModel(e, tick)
        glide.settingModel = false
        rebaseGlide(e, layer, by: inner)
        glide.lastModel = e.scrollPosition
        guard let current = glide.plan else { return true }
        if !deferred, let layer {
            if !glide.issued || layer.glideTrack == nil { issueGlide(current, on: e, layer, at: min(t, glide.now?() ?? LoomHostClock.now)) }
            layer.holdGlidePins(model: e.scrollOffset.y)
            layer.syncIndicatorGlide()
        }
        if LoomGlideTrace.enabled, let view, let layer {
            let o = view.glideShown(e), readAt = LoomHostClock.now
            let frameOffset = layer.glideTrack.map {
                $0.offset(at: layer.content.convertTime(t, from: nil)) + $0.position - layer.content.position.y
            } ?? o.model
            LoomGlideTrace.log("tick t=\(String(format: "%.4f", t - LoomTraceClock.origin)) readAt=\(String(format: "%.4f", readAt - LoomTraceClock.origin)) frameOffset=\(LoomGlideTrace.f(frameOffset)) model=\(LoomGlideTrace.f(o.model)) shown=\(LoomGlideTrace.f(o.shown)) track=\(LoomGlideTrace.f(o.track)) lead=\(LoomGlideTrace.f(o.lead)) v=\(LoomGlideTrace.f(current.speed(at: t))) end=\(LoomGlideTrace.f(current.rest)) reach=\(LoomGlideTrace.f(layer.glideReach)) content=\(LoomGlideTrace.f(e.contentSize.height)) \(view.glideRowStats(e, shown: frameOffset))")
        }
        return true
    }

    private func issueGlide(_ plan: LoomGlidePlan, on e: Element, _ layer: ScrollLayer, at time: TimeInterval) {
        let horizon = time + LoomLayerScrolling.projectionInterval * glide.reachFraction
        glide.projectedUntil = glide.projectsLazyRows && plan.finish > horizon && abs(plan.offset(at: horizon) - plan.rest) > 0.5 ? horizon : nil
        let join = min(max(time, plan.anchorTime), glide.projectedUntil ?? plan.finish)
        let old = layer.glideTrack, start = old == nil ? time : max(time, join)
        let sampled = plan.samples(from: start, until: glide.projectedUntil)
        var times = sampled.times.map { layer.content.convertTime($0, from: nil) }, offsets = sampled.offsets
        if let old, start > time, let end = times.first {
            let begin = layer.content.convertTime(time, from: nil)
            let prefix = [begin] + old.times.filter { $0 > begin && $0 < end }
            times = prefix + times
            offsets = prefix.map { old.offset(at: $0) + old.position - layer.content.position.y } + offsets
        }
        (glide.base, glide.based) = (e.scrollOffset.y - layer.glideLead, true)
        layer.issueGlide(LoomGlideTrack(times: times, offsets: offsets, position: layer.content.position.y), screenRate: view?.screenRate ?? 60)
        if LoomGlideTrace.enabled, let view {
            LoomGlideTrace.log("issue reason=\(glide.reason) oldEnd=\(glide.issuedEnd.map { LoomGlideTrace.f($0) } ?? "-") newEnd=\(LoomGlideTrace.f(plan.rest)) shown=\(LoomGlideTrace.f(view.glideShown(e).shown)) model=\(LoomGlideTrace.f(e.scrollOffset.y)) position=\(LoomGlideTrace.f(layer.content.position.y)) samples=\(times.count) span=\(String(format: "%.3f", (times.last ?? 0) - (times.first ?? 0)))")
        }
        (glide.issued, glide.issuedEnd) = (true, plan.rest)
        glide.noteIssue()
    }

    var nextGlideStep: (glide: TimeInterval, reached: CGFloat)? {
        guard let plan = glide.plan else { return nil }
        let t = glideTime + LoomLayerScrolling.projectionInterval / 2, y = plan.offset(at: t)
        return (plan.anchorTime, y + lookahead(plan, at: t, model: y, fraction: 1))
    }

    private func lookahead(_ plan: LoomGlidePlan, at t: TimeInterval, model y: CGFloat, fraction: Double) -> CGFloat {
        let interval = LoomLayerScrolling.projectionInterval * fraction
        return LoomScrollGlideTimingPlan.lookaheadReach(
            travel: abs(plan.offset(at: t + interval) - y), speed: plan.speed(at: t), interval: interval,
            remainingDistance: abs(plan.rest - y), forward: plan.rest >= y)
    }

    private func updateLookahead(_ layer: ScrollLayer, _ plan: LoomGlidePlan, at t: TimeInterval, model y: CGFloat) {
        if view?.rustPage?.isLive == true { layer.clearGlideReach(); return }
        let now = min(t, glide.now?() ?? LoomHostClock.now)
        layer.reachGlide(lookahead(plan, at: t, model: y, fraction: glide.reachFraction), behind: plan.offset(at: now) - y, from: y)
    }

    func rebaseGlide(_ e: Element, _ layer: ScrollLayer?, by delta: CGFloat? = nil) {
        let maxY = e.maxScrollOffset
        let step = loom_glide_drift(glide.owned, glide.element === e, glide.settingModel, glide.base, e.scrollPosition, glide.lastModel, delta ?? 0, delta != nil, maxY, glide.lastMaxY)
        guard step.translate else { return }
        let moved = CGFloat(step.moved)
        glide.base = step.base
        (glide.lastModel, glide.lastMaxY) = (e.scrollPosition, maxY)
        glide.noteShift(moved)
        guard let plan = glide.plan else { return }
        let shifted = plan.translated(by: moved, maxY: maxY)
        glide.plan = shifted
        if let layer, layer.glideTrack != nil {
            layer.glideTrack?.translation += moved; layer.glideTrack?.position -= moved
            let now = glide.now?() ?? LoomHostClock.now
            switch LoomScrollGlideTimingPlan.rebaseAction(
                oldBounceTime: plan.bounceTime, newBounceTime: shifted.bounceTime, oldRest: plan.rest,
                newRest: shifted.rest, moved: moved, isBouncing: plan.isBouncing(at: now),
                projectsLazyRows: glide.projectsLazyRows) {
            case .releaseAfterImpact: glide.releaseAfterImpact = true
            case .reissueAtEdge:
                glide.reason = "edge"; issueGlide(shifted, on: e, layer, at: now)
            case .invalidateEdge: (glide.reason, glide.issued) = ("edge", false)
            case .invalidateRebase: (glide.reason, glide.issued) = ("rebase", false)
            case .none: break
            }
        }
    }

    private func setGlideModel(_ e: Element, _ tick: LoomGlideTick) -> CGFloat {
        let y = CGFloat(tick.offset)
        var inner: CGFloat = 0
        if tick.elastic {
            place(e, y)
        } else if tick.position {
            e.scrollOffset.y = y
            place(e, y, force: true)
            inner = loom_glide_shift(e.scrollPosition, y)
        }
        movedUnderPointer = e
        view?.scrollBar(of: e)?.flashIndicator()
        return inner
    }

    func stopGlide(touching: Bool, at sampleTime: TimeInterval? = nil, reason: @autoclosure () -> String = "") {
        guard glide.owned else { return }
        if LoomGlideTrace.enabled, let e = glide.element, let view {
            let o = view.glideShown(e)
            LoomGlideTrace.log("stop reason=\(reason()) touching=\(touching) at=\(LoomGlideTrace.f(glide.plan?.offset(at: glideTime) ?? e.scrollOffset.y)) model=\(LoomGlideTrace.f(o.model)) shown=\(LoomGlideTrace.f(o.shown))")
        }
        let element = glide.element, previous = glide.lastModel, plan = glide.plan
        let layer = view?.rustScrollSurface == true && !glide.issued ? nil : element?.renderObject as? ScrollLayer
        glide.release()
        guard let e = element, e.rendered, layer != nil || view?.rustScrollSurface == true else { return }
        let s = state(e), now = sampleTime ?? glide.now?() ?? LoomHostClock.now
        let sample = layer.flatMap { layer in layer.glideTrack.map { $0.offset(at: layer.content.convertTime(now, from: nil)) } }
            ?? (layer == nil ? plan?.offset(at: now) : nil)
        let tick = loom_glide_caught(e.scrollPosition, previous, sample ?? 0, sample != nil, e.maxScrollOffset)
        LoomFrameCommit.frame(bracket: true) {
            layer?.dropGlide()
            _ = setGlideModel(e, tick)
        }
        latched = nil; endLive(s, e)
        let rebound = loom_glide_recover(e.scrollPosition, e.maxScrollOffset, touching)
        if rebound.isFinite, !startPhysicsGlide(e, velocity: 0) { place(e, rebound, force: true) }
    }

    private func finishGlideStream() {
        LoomGlideTrace.log("stream.end model=\(glide.element.map { LoomGlideTrace.f($0.scrollPosition) } ?? "-")")
        guard let e = glide.element else { glide.release(); return }
        let s = state(e); glide.release(); latched = nil; endLive(s, e)
        view?.renderer.updatePostponedImages()
    }

    func resetGlide(_ e: Element) {
        guard glide.element === e else { return }
        stopGlide(touching: true, reason: "programmatic-scroll")
    }
}

extension LoomView {
    @_spi(LoomBench) public func setGlideReplayClock(_ clock: (() -> TimeInterval)?) { layerScrollMotion.glide.now = clock }
    @_spi(LoomBench) public func stepGlideReplay(_ interval: TimeInterval) { layerScrollMotion.tick(interval) }

    public static var glideAnimationKey: String { LoomLayerScrolling.glideKey }

    public func glidePath(of e: Element) -> LoomGlidePath? {
        if let page = rustPage, page.isLive { return LoomRowPins.flightPath(of: e, page: page) }
        guard let layer = e.renderObject as? ScrollLayer else { return nil }
        if let track = layer.glideTrack, !track.times.isEmpty {
            let base = track.position - layer.glideLead
            return LoomGlidePath(times: track.times, offsets: track.times.map { track.offset(at: $0) + base }, content: layer.content)
        }
        guard let blend = layer.trackingBlend, layer.content.convertTime(LoomHostClock.now, from: nil) < blend.end else { return nil }
        return LoomGlidePath(times: [blend.begin, blend.end], offsets: [-layer.glideLead - blend.from, -layer.glideLead], content: layer.content)
    }
}

extension LoomView {
    func glideShown(_ e: Element) -> (model: CGFloat, shown: CGFloat, track: CGFloat, lead: CGFloat) {
        guard let layer = e.renderObject as? ScrollLayer else { return (e.scrollOffset.y, e.scrollOffset.y, e.scrollOffset.y, 0) }
        let shown = -(layer.content.presentation()?.position.y ?? layer.content.position.y)
        return (e.scrollOffset.y, shown, e.scrollOffset.y + layer.residualOffsetY(), layer.glideLead)
    }

    func glideRowStats(_ scroll: Element, shown: CGFloat) -> String {
        var rows = 0, unrealized = 0, noLayer = 0, unpaintedFlatRows = 0
        for fe in runtime.lazyForEaches {
            guard let (s, top) = fe.verticalListPlace, s === scroll, fe.rowOffsets.count == fe.rowCount, fe.rowHeightList.count == fe.rowCount else { continue }
            let lo = shown - top, hi = lo + scroll.frame.height
            let offsets = fe.rowOffsets, heights = fe.rowHeightList
            let a = (0..<offsets.count).prefixEnd { offsets[$0] + heights[$0] <= lo }
            var i = a
            while i < offsets.count, offsets[i] < hi {
                rows += 1
                if let slots = fe.lazyRows, i < slots.count, let row = slots[i] {
                    let layers = LoomLayerOrder.topLayers(row).filter { $0.superlayer != nil && !$0.isHidden }
                    if layers.isEmpty { noLayer += 1 } else if !layers.contains(where: { $0.hasRowContent }) { unpaintedFlatRows += 1 }
                } else {
                    unrealized += 1
                }
                i += 1
            }
        }
        return "rows=\(rows) unrealized=\(unrealized) nolayer=\(noLayer) unpainted=\(unpaintedFlatRows) empty=\(rows == unrealized + noLayer + unpaintedFlatRows ? 1 : 0)"
    }

    func traceGlideShift(_ s: Element, _ d: CGFloat, source: @autoclosure () -> String) {
        guard LoomGlideTrace.enabled, d != 0, let l = s.renderObject as? ScrollLayer, l.glideTrack != nil else { return }
        let o = glideShown(s)
        LoomGlideTrace.log("shift source=\(source()) d=\(LoomGlideTrace.f(d)) model=\(LoomGlideTrace.f(o.model)) shown=\(LoomGlideTrace.f(o.shown)) lead=\(LoomGlideTrace.f(o.lead)) content=\(LoomGlideTrace.f(s.contentSize.height))")
    }

    func traceGlideUpdate(_ phase: @autoclosure () -> String) {
        guard LoomGlideTrace.enabled, let m = layerScroll, m.glide.owned, let e = m.glide.element, let layer = e.renderObject as? ScrollLayer else { return }
        let o = glideShown(e)
        LoomGlideTrace.log("update.\(phase()) model=\(LoomGlideTrace.f(o.model)) shown=\(LoomGlideTrace.f(o.shown)) track=\(LoomGlideTrace.f(o.track)) lead=\(LoomGlideTrace.f(o.lead)) position=\(LoomGlideTrace.f(layer.content.position.y)) content=\(LoomGlideTrace.f(e.contentSize.height)) maxY=\(LoomGlideTrace.f(e.maxScrollOffset)) residuals=\(layer.hasResiduals) navigation=\(layer.activeNavigation != nil)")
    }
}
