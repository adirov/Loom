import CLoomBridge
import Foundation

public struct LoomScrollNavigationPlan: Equatable, Sendable {
    public static let settle: Double = 9.23, settleTolerance: CGFloat = 0.5, trailPadding: Double = 0.05
    public let origin: CGFloat, far: Bool, settleMayNear: Bool, resetsResiduals: Bool
    public let farFrom: CGFloat, nearFromPosition: CGFloat, trailFrom: CGFloat, trailUntil: Double, isBottomTarget: Bool
    public static func spring(duration: Double, settle: Double = LoomScrollNavigationPlan.settle) -> LoomCurve {
        let s = loom_scroll_spring(duration, settle)
        return LoomCurve(kind: .spring(mass: 1, stiffness: s.x, damping: s.y), duration: duration, delay: 0)
    }
    public static func maxOffset(contentHeight: CGFloat, viewportHeight: CGFloat) -> CGFloat { loom_scroll_max(contentHeight, viewportHeight) }
    public static func clampedTarget(_ y: CGFloat, maxOffset: CGFloat) -> CGFloat { loom_scroll_clamped(y, maxOffset) }
    public static func shouldIgnoreUnanimatedOverscroll(animated: Bool, overscrollY: CGFloat, currentOffset: CGFloat, target: CGFloat, maxOffset: CGFloat) -> Bool {
        loom_scroll_ignore(animated, overscrollY, currentOffset, target, maxOffset)
    }
    public static func shouldIgnoreUnanimatedOverscroll(for scroll: Element, animated: Bool, target: CGFloat) -> Bool {
        shouldIgnoreUnanimatedOverscroll(animated: animated, overscrollY: scroll.overscrollY, currentOffset: scroll.scrollPosition, target: target, maxOffset: scroll.maxScrollOffset)
    }
    public static func plan(for scroll: Element, from oldOffset: CGFloat, presented: CGFloat, to target: CGFloat,
                            replacing: Bool = false, contentPositionY: CGFloat? = nil, duration: Double = LoomRevealMotion.duration, now: Double) -> LoomScrollNavigationPlan {
        plan(oldOffset: oldOffset, presentedOffset: presented, target: target, viewportHeight: scroll.frame.height, maxOffset: scroll.maxScrollOffset,
             replacing: replacing, contentPositionY: contentPositionY ?? -presented, duration: duration, now: now)
    }
    public static func isSettled(_ currentOffset: CGFloat, target: CGFloat) -> Bool { loom_scroll_settled(currentOffset, target) }
    public static func plan(oldOffset: CGFloat, presentedOffset: CGFloat, target: CGFloat, viewportHeight: CGFloat, maxOffset: CGFloat,
                            replacing: Bool, contentPositionY: CGFloat, duration: Double, now: Double) -> LoomScrollNavigationPlan {
        let p = loom_scroll_jump(oldOffset, presentedOffset, target, viewportHeight, maxOffset, replacing, contentPositionY, duration, now)
        return .init(origin: p.origin, far: p.far, settleMayNear: p.mayNear, resetsResiduals: p.reset, farFrom: p.farFrom, nearFromPosition: p.nearFrom, trailFrom: p.trailFrom, trailUntil: p.trailUntil, isBottomTarget: p.bottom)
    }
    private var jump: LoomJumpPlan { .init(origin: origin, farFrom: farFrom, nearFrom: nearFromPosition, trailFrom: trailFrom, trailUntil: trailUntil, far: far, mayNear: settleMayNear, reset: resetsResiduals, bottom: isBottomTarget) }
    public func resolvedAfterSettle(presentedOffset: CGFloat, settledOffset: CGFloat, viewportHeight: CGFloat) -> Bool {
        loom_scroll_far(jump, presentedOffset, settledOffset, viewportHeight)
    }
    public func startPosition(far resolvedFar: Bool) -> CGFloat { loom_scroll_start(jump, resolvedFar) }
    public static func displacement(from: CGFloat, to: CGFloat, contentsScale: CGFloat) -> CGFloat {
        loom_scroll_displacement(from, to, contentsScale)
    }
    public static func remainingDuration(deadline: Double?, now: Double, fallbackDuration: Double) -> Double {
        loom_scroll_remaining(deadline ?? 0, now, fallbackDuration, deadline != nil)
    }
    public static func flightRemaining(end: Double, now: Double) -> Double { loom_scroll_left(end, now) }
}
