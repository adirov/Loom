import CLoomBridge
import Foundation

public enum LoomScrollGlideTimingPlan {
    public static func advancedFrameTarget(target: Double, now: Double, period: Double) -> Double {
        loom_glide_frame(target, now, period)
    }

    public static func shouldBlendPacedStep(glideOwned: Bool, rateDivisor: Int, framePeriod: Double, hasGlideTrack: Bool, overscrollY: CGFloat) -> Bool {
        loom_glide_blends(glideOwned, rateDivisor, framePeriod, hasGlideTrack, overscrollY)
    }

    public static func matchesPacedDelta(moved: CGFloat, requested: CGFloat?) -> Bool {
        loom_glide_matches(moved, Double(requested ?? 0), requested != nil)
    }

    public static func pacedBlendStart(target: Double, framePeriod: Double, rateDivisor: Int, now: Double) -> Double {
        loom_glide_blend_start(target, framePeriod, rateDivisor, now)
    }

    public static func shouldRefreshLookahead(now: Double, projectionInterval: Double, reachFraction: Double, projectedUntil: Double) -> Bool {
        loom_glide_refresh(now, projectionInterval, reachFraction, projectedUntil)
    }

    public static func lookaheadReach(travel: CGFloat, speed: CGFloat, interval: Double, remainingDistance: CGFloat, forward: Bool) -> CGFloat {
        loom_glide_reach(travel, speed, interval, remainingDistance, forward)
    }

    public static func needsRebase(delta: CGFloat, maxY: CGFloat, lastMaxY: CGFloat) -> Bool {
        loom_glide_shifted(delta, maxY, lastMaxY)
    }

    public enum RebaseAction: UInt8, Equatable {
        case none, releaseAfterImpact, reissueAtEdge, invalidateEdge, invalidateRebase
    }

    public static func rebaseAction(oldBounceTime: Double?, newBounceTime: Double?, oldRest: CGFloat, newRest: CGFloat, moved: CGFloat,
                                    isBouncing: @autoclosure () -> Bool, projectsLazyRows: Bool) -> RebaseAction {
        let r = loom_glide_rebase(oldBounceTime ?? .nan, newBounceTime ?? .nan, oldRest, newRest, moved, projectsLazyRows)
        return RebaseAction(rawValue: r.steady != r.bouncing && isBouncing() ? r.bouncing : r.steady) ?? .none
    }
}
