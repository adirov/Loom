import CLoomBridge
import Foundation

public struct LoomScrollNavigationPlan: Equatable, Sendable {
    public static let settle: Double = 9.23, settleTolerance: CGFloat = 0.5, trailPadding: Double = 0.05

    public let origin: CGFloat, far: Bool, settleMayNear: Bool, resetsResiduals: Bool
    public let farFrom: CGFloat, nearFromPosition: CGFloat, trailFrom: CGFloat, trailUntil: Double, isBottomTarget: Bool

    public static func spring(duration: Double, settle: Double = LoomScrollNavigationPlan.settle) -> LoomCurve {
        if loomRustControls {
            let spring = loom_scroll_spring(duration, settle)
            return LoomCurve(kind: .spring(mass: 1, stiffness: spring.x, damping: spring.y), duration: duration, delay: 0)
        }
        let w = settle / max(0.05, duration)
        return LoomCurve(kind: .spring(mass: 1, stiffness: w * w, damping: 2 * w), duration: duration, delay: 0)
    }

    public static func maxOffset(contentHeight: CGFloat, viewportHeight: CGFloat) -> CGFloat {
        loomRustControls ? loom_scroll_max(contentHeight, viewportHeight) : max(0, contentHeight - viewportHeight)
    }

    public static func clampedTarget(_ y: CGFloat, maxOffset: CGFloat) -> CGFloat {
        loomRustControls ? loom_scroll_clamped(y, maxOffset) : min(max(0, y), maxOffset)
    }

    public static func shouldIgnoreUnanimatedOverscroll(animated: Bool, overscrollY: CGFloat, currentOffset: CGFloat, target: CGFloat, maxOffset: CGFloat) -> Bool {
        if loomRustControls { return loom_scroll_ignore(animated, overscrollY, currentOffset, target, maxOffset) }
        return !animated && overscrollY != 0 && abs(target - min(max(0, currentOffset), maxOffset)) <= settleTolerance
    }

    public static func shouldIgnoreUnanimatedOverscroll(for scroll: Element, animated: Bool, target: CGFloat) -> Bool {
        shouldIgnoreUnanimatedOverscroll(animated: animated, overscrollY: scroll.overscrollY, currentOffset: scroll.scrollOffset.y, target: target, maxOffset: scroll.maxScrollOffset)
    }

    public static func plan(for scroll: Element, from oldOffset: CGFloat, presented: CGFloat, to target: CGFloat,
                            replacing: Bool = false, contentPositionY: CGFloat? = nil, duration: Double = LoomRevealMotion.duration, now: Double) -> LoomScrollNavigationPlan {
        plan(oldOffset: oldOffset, presentedOffset: presented, target: target, viewportHeight: scroll.frame.height, maxOffset: scroll.maxScrollOffset,
             replacing: replacing, contentPositionY: contentPositionY ?? -presented, duration: duration, now: now)
    }

    public static func isSettled(_ currentOffset: CGFloat, target: CGFloat) -> Bool {
        loomRustControls ? loom_scroll_settled(currentOffset, target) : abs(currentOffset - target) <= settleTolerance
    }

    public static func plan(oldOffset: CGFloat, presentedOffset: CGFloat, target: CGFloat, viewportHeight: CGFloat, maxOffset: CGFloat,
                            replacing: Bool, contentPositionY: CGFloat, duration: Double, now: Double) -> LoomScrollNavigationPlan {
        if loomRustControls {
            let p = loom_scroll_jump(oldOffset, presentedOffset, target, viewportHeight, maxOffset, replacing, contentPositionY, duration, now)
            return .init(origin: p.origin, far: p.far, settleMayNear: p.mayNear, resetsResiduals: p.reset, farFrom: p.farFrom,
                         nearFromPosition: p.nearFrom, trailFrom: p.trailFrom, trailUntil: p.trailUntil, isBottomTarget: p.bottom)
        }
        let distance = abs(presentedOffset - target)
        let origin = replacing ? presentedOffset : oldOffset
        let far = distance > viewportHeight
        let isBottomTarget = target >= maxOffset - settleTolerance
        let settleMayNear = far && isBottomTarget && distance <= 2 * viewportHeight
        let resetsResiduals = replacing || (far && !settleMayNear)
        let farFrom = min(max(0, presentedOffset < target ? target - viewportHeight : target + viewportHeight), maxOffset)
        let trailFrom = far && !settleMayNear ? farFrom : origin
        let nearFromPosition = replacing ? -presentedOffset : contentPositionY
        return .init(origin: origin, far: far, settleMayNear: settleMayNear, resetsResiduals: resetsResiduals, farFrom: farFrom,
                     nearFromPosition: nearFromPosition, trailFrom: trailFrom, trailUntil: now + duration + trailPadding, isBottomTarget: isBottomTarget)
    }

    private var jump: LoomJumpPlan {
        .init(origin: origin, farFrom: farFrom, nearFrom: nearFromPosition, trailFrom: trailFrom, trailUntil: trailUntil,
              far: far, mayNear: settleMayNear, reset: resetsResiduals, bottom: isBottomTarget)
    }

    public func resolvedAfterSettle(presentedOffset: CGFloat, settledOffset: CGFloat, viewportHeight: CGFloat) -> Bool {
        if loomRustControls { return loom_scroll_far(jump, presentedOffset, settledOffset, viewportHeight) }
        guard settleMayNear else { return far }
        return abs(presentedOffset - settledOffset) > viewportHeight
    }

    public func startPosition(far resolvedFar: Bool) -> CGFloat {
        loomRustControls ? loom_scroll_start(jump, resolvedFar) : resolvedFar ? -farFrom : nearFromPosition
    }

    public static func displacement(from: CGFloat, to: CGFloat, contentsScale: CGFloat) -> CGFloat {
        if loomRustControls { return loom_scroll_displacement(from, to, contentsScale) }
        let scale = max(1, contentsScale)
        return ((from * scale).rounded() - (to * scale).rounded()) / scale
    }

    public static func remainingDuration(deadline: Double?, now: Double, fallbackDuration: Double) -> Double {
        loomRustControls ? loom_scroll_remaining(deadline ?? 0, now, fallbackDuration, deadline != nil) : deadline.map { $0 - now } ?? fallbackDuration
    }

    public static func flightRemaining(end: Double, now: Double) -> Double {
        loomRustControls ? loom_scroll_left(end, now) : max(0, end - now)
    }
}
