import CLoomBridge
import Foundation
import LoomCore

extension LoomView {
    public func scroll(_ e: Element, toOffset y: CGFloat, position: LoomScrollPosition? = nil, animated: Bool, duration: Double = 0.35, timing explicitTiming: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        let isEnd = y > 0 && y == e.maxScrollOffset
        restSwiftScrolls()
        let old = e.scrollPosition, offset = LoomScrollNavigationPlan.clampedTarget(isEnd ? e.maxScrollOffset : y, maxOffset: e.maxScrollOffset)
        if position == nil, LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(for: e, animated: animated, target: offset) { completion?(true); return }
        releaseHeldPositionForNavigation(e); layerScroll?.reset(e)
        let target = position.map { land($0, in: e) } ?? offset
        func finish(after interval: Double) {
            guard let completion else { return }
            scheduleScrollCompletion(interval) { [weak self, weak e] in
                guard let self, let e else { return completion(false) }
                let place = self.rustScrollSurface ? nil : position?.row.place(in: e, of: self.runtime)
                completion(LoomScrollNavigationPlan.isSettled(e.scrollPosition, target: place.map { $0.target ?? e.scrollPosition } ?? target))
            }
        }
        let decision = loomRustControls ? loom_scroll_decision(target, old, animated, duration) : nil
        let by = decision.map { CGFloat($0.moveBy) } ?? (target - old), fly = decision?.fly ?? (animated && duration > 0 && target != old)
        if decision?.wait ?? (animated && duration > 0 && target == old), let flight = scrollFlight(of: e) { return finish(after: flight.remaining) }
        if let page = rustPage, page.isLive {
            let flight = page.jump(e, stop: true), height = e.frame.height, limit = e.maxScrollOffset
            guard fly else { if position == nil { moveScroll(e, by: by) }; completion?(true); return }
            if position == nil { navigateScroll(e, by: by) }
            let shift = loom_scroll_jump_displacement(old, flight?.value ?? old, target, height, limit, flight != nil, e.scrollPosition, renderer.scale)
            if loom_scroll_install(shift, duration) { page.installJump(e, shift, duration, explicitTiming) }
            return finish(after: duration)
        }
        guard fly, let layer = e.renderObject as? ScrollLayer else {
            if let layer = e.renderObject as? ScrollLayer, LoomScrollMotionPlan.shouldCancelActiveNavigation(animated: animated, duration: duration, hasActiveNavigation: layer.activeNavigation != nil) {
                layer.cancelReveal(); layer.dropResiduals()
            }
            if position == nil { moveScroll(e, by: by) }; completion?(true); return
        }
        let viewport = e.frame.height, presented = old + layer.residualOffsetY()
        let plan = LoomScrollNavigationPlan.plan(for: e, from: old, presented: presented, to: target, replacing: layer.activeNavigation != nil,
                                                 contentPositionY: position == nil ? layer.content.position.y : -old, duration: duration, now: layer.localTime)
        if plan.resetsResiduals { layer.cancelReveal(); layer.dropResiduals() }
        layer.extendTrail(plan.trailFrom, target, until: plan.trailUntil)
        if position == nil { navigateScroll(e, by: by) }
        let far = plan.resolvedAfterSettle(presentedOffset: presented, settledOffset: e.scrollPosition, viewportHeight: viewport)
        if plan.settleMayNear && far {
            layer.cancelReveal(); layer.dropResiduals()
            layer.extendTrail(plan.farFrom, target, until: layer.localTime + duration + LoomScrollNavigationPlan.trailPadding)
        }
        installScrollFlight(layer, bottom: plan.isBottomTarget, from: plan.startPosition(far: far), to: -target, duration: duration, timing: explicitTiming)
        finish(after: duration)
    }
    func installScrollFlight(_ layer: ScrollLayer, bottom: Bool, from: CGFloat, to: CGFloat, duration: Double, timing: LoomTiming?, deadline: TimeInterval? = nil) {
        let displacement = LoomScrollNavigationPlan.displacement(from: from, to: to, contentsScale: layer.contentsScale)
        let now = layer.localTime, remaining = LoomScrollNavigationPlan.remainingDuration(deadline: deadline, now: now, fallbackDuration: duration)
        guard LoomScrollMotionPlan.shouldInstallFlight(displacement: displacement, remaining: remaining) else { return }
        layer.installNavigation(ScrollLayer.flight(displacement, now, remaining, timing, LoomScrollMotionPlan.resolvedScreenRate(screenRate)), bottom: bottom)
        if !rowPinFollowers.isEmpty { notePinnedRowsGlide() }
    }
    public func scrollFlight(of e: Element) -> (from: CGFloat, remaining: Double)? {
        if rustScrollSurface { return rustPage?.jump(e).map { (CGFloat($0.value), $0.remaining) } }
        guard let layer = e.renderObject as? ScrollLayer, let flight = layer.activeNavigation else { return nil }
        return (LoomScrollMotionPlan.resolvedVisibleOffsetY(scrollOffsetY: e.scrollPosition, hasActiveNavigation: true, residualOffsetY: layer.residualOffsetY()), LoomScrollNavigationPlan.flightRemaining(end: flight.end, now: layer.localTime))
    }
    public func restingScrollOffset(of e: Element) -> CGFloat { e.scrollPosition - (rustPage?.scrollShift(e) ?? 0) }
    func catchNavigation(_ e: Element) {
        if rustScrollSurface {
            if let flight = rustPage?.jump(e, stop: true) { moveScroll(e, by: CGFloat(flight.value) - e.scrollPosition) }
            return
        }
        guard (e.renderObject as? ScrollLayer)?.activeNavigation != nil else { return }
        scrollByUser(e, by: 0)
    }
    func visibleOffsetY(_ e: Element) -> CGFloat {
        if e.kind == .hscroll { return 0 }
        if rustScrollSurface { return rustPage?.jump(e).map { CGFloat($0.value) } ?? restingScrollOffset(of: e) }
        guard let layer = e.renderObject as? ScrollLayer else { return e.scrollPosition }
        return LoomScrollMotionPlan.resolvedVisibleOffsetY(scrollOffsetY: e.scrollPosition, hasActiveNavigation: layer.activeNavigation != nil, residualOffsetY: layer.residualOffsetY())
    }
    public func visualScrollOffset(of e: Element) -> CGPoint {
        if rustScrollSurface { return e.kind == .hscroll ? CGPoint(x: e.scrollPosition, y: 0) : CGPoint(x: 0, y: visibleOffsetY(e)) }
        guard let layer = e.renderObject as? ScrollLayer else { return e.scrollOffset }
        if layer.activeNavigation != nil { return CGPoint(x: e.scrollOffset.x, y: visibleOffsetY(e)) }
        let position = layer.content.presentation()?.position ?? layer.content.position
        return CGPoint(x: -position.x, y: -position.y)
    }
}
