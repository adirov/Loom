import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

public enum LoomScrollGlideTimingPlan {
    public static let defaultFramePeriod: Double = 1.0 / 60
    public static let rebaseEpsilon: CGFloat = 0.000001
    public static let bounceEpsilon: Double = 1e-9
    public static let restEpsilon: CGFloat = 0.001
    public static let paceStepThreshold: CGFloat = 0.5
    public static let lookaheadThreshold: CGFloat = 1

    public static func advancedFrameTarget(target: Double, now: Double, period: Double) -> Double {
        if loomRustControls { return loom_glide_frame(target, now, period) }
        let step = period > 0 ? period : defaultFramePeriod
        var t = target
        if t < now { t += ceil((now - t) / step) * step }
        return t
    }

    public static func shouldBlendPacedStep(glideOwned: Bool, rateDivisor: Int, framePeriod: Double, hasGlideTrack: Bool, overscrollY: CGFloat) -> Bool {
        if loomRustControls { return loom_glide_blends(glideOwned, rateDivisor, framePeriod, hasGlideTrack, overscrollY) }
        return !glideOwned && rateDivisor > 1 && framePeriod > 0 && !hasGlideTrack && overscrollY == 0
    }

    public static func matchesPacedDelta(moved: CGFloat, requested: CGFloat?) -> Bool {
        if loomRustControls { return loom_glide_matches(moved, Double(requested ?? 0), requested != nil) }
        guard abs(moved) > paceStepThreshold else { return false }
        return requested.map { abs(moved - $0) < paceStepThreshold } ?? true
    }

    public static func pacedBlendStart(target: Double, framePeriod: Double, rateDivisor: Int, now: Double) -> Double {
        if loomRustControls { return loom_glide_blend_start(target, framePeriod, rateDivisor, now) }
        let native = framePeriod / Double(rateDivisor)
        return max(target - native, now)
    }

    public static func shouldRefreshLookahead(now: Double, projectionInterval: Double, reachFraction: Double, projectedUntil: Double) -> Bool {
        loomRustControls ? loom_glide_refresh(now, projectionInterval, reachFraction, projectedUntil) : now + projectionInterval * reachFraction / 2 >= projectedUntil
    }

    public static func lookaheadReach(travel: CGFloat, speed: CGFloat, interval: Double, remainingDistance: CGFloat, forward: Bool) -> CGFloat {
        if loomRustControls { return loom_glide_reach(travel, speed, interval, remainingDistance, forward) }
        let reach = min(max(travel, speed * CGFloat(interval)), remainingDistance)
        return reach > lookaheadThreshold ? reach * (forward ? 1 : -1) : 0
    }

    public static func needsRebase(delta: CGFloat, maxY: CGFloat, lastMaxY: CGFloat) -> Bool {
        loomRustControls ? loom_glide_shifted(delta, maxY, lastMaxY) : abs(delta) > rebaseEpsilon || maxY != lastMaxY
    }

    public enum RebaseAction: UInt8, Equatable {
        case none, releaseAfterImpact, reissueAtEdge, invalidateEdge, invalidateRebase
    }

    public static func rebaseAction(oldBounceTime: Double?, newBounceTime: Double?, oldRest: CGFloat, newRest: CGFloat, moved: CGFloat,
                                    isBouncing: @autoclosure () -> Bool, projectsLazyRows: Bool) -> RebaseAction {
        if loomRustControls {
            let r = loom_glide_rebase(oldBounceTime ?? .nan, newBounceTime ?? .nan, oldRest, newRest, moved, projectsLazyRows)
            return RebaseAction(rawValue: r.steady != r.bouncing && isBouncing() ? r.bouncing : r.steady) ?? .none
        }
        let bounceMoved = (newBounceTime == nil) != (oldBounceTime == nil) || abs((newBounceTime ?? 0) - (oldBounceTime ?? 0)) > bounceEpsilon
        if bounceMoved || abs(newRest - (oldRest + moved)) > restEpsilon {
            if isBouncing() { return .releaseAfterImpact }
            if let hit = newBounceTime, hit < (oldBounceTime ?? .infinity) { return .reissueAtEdge }
            return .invalidateEdge
        }
        if !projectsLazyRows, moved != moved.rounded(), !isBouncing() {
            return .invalidateRebase
        }
        return .none
    }
}
