import CLoomBridge
import Foundation
import LoomCore

extension LoomView {
    public func scroll(_ e: Element, toOffset y: CGFloat, animated: Bool, duration: Double = 0.35, timing explicitTiming: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        let target = LoomScrollNavigationPlan.clampedTarget(y, maxOffset: e.maxScrollOffset)
        if LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(for: e, animated: animated, target: target) {
            completion?(true)
            return
        }
        releaseHeldPositionForNavigation(e)
        layerScroll?.reset(e)
        let old = e.scrollOffset.y
        func finish(after interval: Double) {
            guard let completion else { return }
            scheduleScrollCompletion(interval) { [weak e] in
                completion(e.map { LoomScrollNavigationPlan.isSettled($0.scrollOffset.y, target: target) } ?? false)
            }
        }
        let decision = loomRustControls ? loom_scroll_decision(target, old, animated, duration) : nil
        let by = decision.map { CGFloat($0.moveBy) } ?? (target - old)
        if decision?.wait ?? (animated && duration > 0 && target == old), let flight = scrollFlight(of: e) {
            finish(after: flight.remaining)
            return
        }
        guard decision?.fly ?? (animated && duration > 0 && target != old), let layer = e.renderObject as? ScrollLayer else {
            if let layer = e.renderObject as? ScrollLayer,
               LoomScrollMotionPlan.shouldCancelActiveNavigation(animated: animated, duration: duration, hasActiveNavigation: layer.activeNavigation != nil) {
                layer.cancelReveal()
                layer.dropResiduals()
            }
            moveScroll(e, by: by)
            completion?(true)
            return
        }
        let viewport = e.frame.height, presented = old + layer.residualOffsetY()
        let plan = LoomScrollNavigationPlan.plan(for: e, from: old, presented: presented, to: target, replacing: layer.activeNavigation != nil,
                                                 contentPositionY: layer.content.position.y, duration: duration, now: layer.localTime)
        if plan.resetsResiduals {
            layer.cancelReveal()
            layer.dropResiduals()
        }
        layer.extendTrail(plan.trailFrom, target, until: plan.trailUntil)
        navigateScroll(e, by: by)
        let far = plan.resolvedAfterSettle(presentedOffset: presented, settledOffset: e.scrollOffset.y, viewportHeight: viewport)
        if plan.settleMayNear && far {
            layer.cancelReveal()
            layer.dropResiduals()
            layer.extendTrail(plan.farFrom, target, until: layer.localTime + duration + LoomScrollNavigationPlan.trailPadding)
        }
        installScrollFlight(layer, bottom: plan.isBottomTarget, target: e.scrollOffset.y, from: plan.startPosition(far: far),
                            to: -target, duration: duration, timing: explicitTiming)
        finish(after: duration)
    }

    func installScrollFlight(_ layer: ScrollLayer, bottom: Bool, target: CGFloat, from: CGFloat, to: CGFloat,
                             duration: Double, timing: LoomTiming?, deadline: TimeInterval? = nil) {
        let displacement = LoomScrollNavigationPlan.displacement(from: from, to: to, contentsScale: layer.contentsScale)
        let now = layer.localTime
        let remaining = LoomScrollNavigationPlan.remainingDuration(deadline: deadline, now: now, fallbackDuration: duration)
        guard LoomScrollMotionPlan.shouldInstallFlight(displacement: displacement, remaining: remaining) else { return }
        layer.installFlight(from: displacement, at: now, duration: remaining, timing: timing, screenRate: LoomScrollMotionPlan.resolvedScreenRate(screenRate), bottom: bottom, target: target)
        if !rowPinFollowers.isEmpty { notePinnedRowsGlide() }
    }

    public func scrollFlight(of e: Element) -> (from: CGFloat, remaining: Double)? {
        guard let layer = e.renderObject as? ScrollLayer, let flight = layer.activeNavigation else { return nil }
        return (LoomScrollMotionPlan.resolvedVisibleOffsetY(scrollOffsetY: e.scrollOffset.y, hasActiveNavigation: true, residualOffsetY: layer.residualOffsetY()), LoomScrollNavigationPlan.flightRemaining(end: flight.end, now: layer.localTime))
    }

    public func restingScrollOffset(of e: Element) -> CGFloat { e.scrollOffset.y }

    func catchNavigation(_ e: Element) {
        guard (e.renderObject as? ScrollLayer)?.activeNavigation != nil else { return }
        scrollByUser(e, by: 0)
    }

    func visibleOffsetY(_ e: Element) -> CGFloat {
        guard let layer = e.renderObject as? ScrollLayer else { return e.scrollOffset.y }
        return LoomScrollMotionPlan.resolvedVisibleOffsetY(scrollOffsetY: e.scrollOffset.y, hasActiveNavigation: layer.activeNavigation != nil, residualOffsetY: layer.residualOffsetY())
    }

    public func visualScrollOffset(of e: Element) -> CGPoint {
        guard let layer = e.renderObject as? ScrollLayer else { return e.scrollOffset }
        if layer.activeNavigation != nil {
            return CGPoint(x: e.scrollOffset.x, y: visibleOffsetY(e))
        }
        let position = layer.content.presentation()?.position ?? layer.content.position
        return CGPoint(x: -position.x, y: -position.y)
    }
}
