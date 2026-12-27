import CLoomBridge
import Foundation
import LoomCore

public struct LoomSwipeTracker: Equatable {
    public enum Direction: Equatable { case back, forward }
    public enum Phase: Equatable { case began, changed, committed, cancelled }

    struct Scroll {
        let phase: LoomEventPhase, deltaX: CGFloat, deltaY: CGFloat, time: TimeInterval
    }

    public static let commitFraction: CGFloat = 0.25
    public static let flingWindow: TimeInterval = 0.08
    public static let flingMinimumDistance: CGFloat = 36
    public static let flingMinimumVelocity: CGFloat = 600
    public static let flingProjection: CGFloat = 0.10

    public let direction: Direction
    public private(set) var distance: CGFloat = 0
    public private(set) var phase = Phase.began
    public var moved: Bool { phase != .began }
    public private(set) var velocity: CGFloat = 0
    private var lastTime: TimeInterval

    public static func fingerDelta(scrollingDeltaX: CGFloat, inverted: Bool, rightToLeft: Bool) -> CGFloat {
        if loomRustControls { return loom_swipe_delta(scrollingDeltaX, inverted, rightToLeft) }
        let delta = inverted ? scrollingDeltaX : -scrollingDeltaX
        return rightToLeft ? -delta : delta
    }

    public static func isConsumed<Node: AnyObject>(at point: CGPoint, startingAt hit: Node?, parent: KeyPath<Node, Node?>) -> Bool {
        guard let hit else { return false }
        return sequence(first: hit, next: { $0[keyPath: parent] }).contains {
            ($0 as? LoomHorizontalScrollConsumer)?.consumesHorizontalScroll(atWindowPoint: point) == true
        }
    }

    public static func begins(scrollingDeltaX: CGFloat, scrollingDeltaY: CGFloat) -> Bool {
        loomRustControls ? loom_swipe_begins(scrollingDeltaX, scrollingDeltaY) : scrollingDeltaY == 0 && scrollingDeltaX != 0
    }

    public init(fingerDelta: CGFloat, at time: TimeInterval) {
        direction = fingerDelta > 0 ? .back : .forward
        lastTime = time
    }

    init?(_ scroll: Scroll, inverted: Bool, rightToLeft: Bool) {
        guard scroll.phase == .began, Self.begins(scrollingDeltaX: scroll.deltaX, scrollingDeltaY: scroll.deltaY) else { return nil }
        self.init(fingerDelta: Self.fingerDelta(scrollingDeltaX: scroll.deltaX, inverted: inverted, rightToLeft: rightToLeft), at: scroll.time)
    }

    func advanced(by scroll: Scroll?, inverted: Bool, rightToLeft: Bool, width: CGFloat, flings: Bool) -> Self? {
        guard let scroll else { return aborted }
        switch scroll.phase {
        case .ended, .cancelled:
            return ending(width: width, at: scroll.time, cancelled: scroll.phase == .cancelled, flings: flings)
        case .changed:
            var result = self
            result.track(fingerDelta: Self.fingerDelta(scrollingDeltaX: scroll.deltaX, inverted: inverted, rightToLeft: rightToLeft), at: scroll.time)
            return result
        default:
            return nil
        }
    }

    private var sample: LoomSwipeSample { .init(distance: distance, velocity: velocity, time: lastTime, back: direction == .back, moved: moved) }

    public mutating func track(fingerDelta: CGFloat, at time: TimeInterval) {
        guard phase == .began || phase == .changed else { return }
        if loomRustControls {
            let step = loom_swipe_track(sample, fingerDelta, time)
            (distance, velocity, lastTime, phase) = (step.distance, step.velocity, step.time, .changed)
            return
        }
        if moved {
            distance += direction == .back ? fingerDelta : -fingerDelta
        } else {
            phase = .changed
            distance = 0
        }
        if time > lastTime {
            let elapsed = time - lastTime
            let sample = fingerDelta / max(1.0 / 120, elapsed)
            velocity = elapsed < 0.1 ? (velocity + sample) / 2 : 0
        }
        lastTime = time
    }

    public mutating func settle(at available: CGFloat) {
        if phase == .began || phase == .changed { distance = available }
    }

    public func ending(width: CGFloat, at time: TimeInterval, cancelled: Bool, flings: Bool) -> Self {
        guard phase == .began || phase == .changed else { return self }
        var result = self
        result.phase = shouldCommit(width: width, at: time, cancelled: cancelled, flings: flings) ? .committed : .cancelled
        return result
    }

    public var aborted: Self {
        var result = self
        result.phase = .cancelled
        return result
    }

    public func shouldCommit(width: CGFloat, at time: TimeInterval, cancelled: Bool, flings: Bool) -> Bool {
        if loomRustControls { return loom_swipe_commit(sample, width, time, cancelled, flings) }
        guard width.isFinite, width > 0, distance.isFinite else { return false }
        let threshold = width * Self.commitFraction
        guard flings else { return abs(distance) > threshold }
        guard !cancelled, distance > 0 else { return false }
        if distance > threshold { return true }
        guard time - lastTime < Self.flingWindow, distance >= Self.flingMinimumDistance else { return false }
        let speed = direction == .back ? velocity : -velocity
        return speed > Self.flingMinimumVelocity && distance + speed * Self.flingProjection > threshold
    }
}
