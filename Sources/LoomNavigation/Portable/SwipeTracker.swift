import CLoomBridge
import Foundation
import LoomCore

public struct LoomSwipeTracker: Equatable {
    public enum Direction: Equatable { case back, forward }
    public enum Phase: UInt8, Equatable { case began = 1, changed, committed, cancelled }

    struct Scroll { let phase: LoomEventPhase, deltaX: CGFloat, deltaY: CGFloat, time: TimeInterval }

    public static let commitFraction: CGFloat = 0.25, flingWindow: TimeInterval = 0.08
    public static let flingMinimumDistance: CGFloat = 36, flingMinimumVelocity: CGFloat = 600, flingProjection: CGFloat = 0.10

    public let direction: Direction
    public private(set) var distance: CGFloat = 0, phase = Phase.began, velocity: CGFloat = 0
    public var moved: Bool { loom_nav_moved(phase.rawValue) }
    private var lastTime: TimeInterval

    public static func fingerDelta(scrollingDeltaX: CGFloat, inverted: Bool, rightToLeft: Bool) -> CGFloat {
        loom_swipe_delta(scrollingDeltaX, inverted, rightToLeft)
    }

    public static func isConsumed<Node: AnyObject>(at point: CGPoint, startingAt hit: Node?, parent: KeyPath<Node, Node?>) -> Bool {
        guard let hit else { return false }
        return sequence(first: hit, next: { $0[keyPath: parent] }).contains {
            ($0 as? LoomHorizontalScrollConsumer)?.consumesHorizontalScroll(atWindowPoint: point) == true
        }
    }

    public static func begins(scrollingDeltaX: CGFloat, scrollingDeltaY: CGFloat) -> Bool {
        loom_swipe_begins(scrollingDeltaX, scrollingDeltaY)
    }

    public init(fingerDelta: CGFloat, at time: TimeInterval) {
        direction = loom_nav_backward(fingerDelta, time) ? .back : .forward
        lastTime = time
    }

    init?(_ scroll: Scroll, inverted: Bool, rightToLeft: Bool) {
        let result = loom_nav_advance(.init(), 0, UInt64(scroll.phase.rawValue), scroll.deltaX, scroll.deltaY, scroll.time, inverted, rightToLeft, 0, false)
        guard result.phase != 0 else { return nil }
        (direction, lastTime) = (result.back ? .back : .forward, result.time)
    }

    func advanced(by scroll: Scroll?, inverted: Bool, rightToLeft: Bool, width: CGFloat, flings: Bool) -> Self? {
        let next = loom_nav_advance(sample, phase.rawValue, UInt64(scroll?.phase.rawValue ?? .max), Double(scroll?.deltaX ?? 0), Double(scroll?.deltaY ?? 0), scroll?.time ?? 0, inverted, rightToLeft, width, flings)
        guard let phase = Phase(rawValue: next.phase) else { return nil }
        var result = self
        (result.distance, result.velocity, result.lastTime, result.phase) = (CGFloat(next.distance), CGFloat(next.velocity), next.time, phase)
        return result
    }

    private var sample: LoomSwipeSample { .init(distance: distance, velocity: velocity, time: lastTime, back: direction == .back, moved: moved) }

    public mutating func track(fingerDelta: CGFloat, at time: TimeInterval) {
        guard phase == .began || phase == .changed else { return }
        let step = loom_swipe_track(sample, fingerDelta, time)
        (distance, velocity, lastTime, phase) = (step.distance, step.velocity, step.time, .changed)
    }

    public mutating func settle(at available: CGFloat) {
        guard available.bitPattern != distance.bitPattern else { return }
        distance = loom_nav_settle(sample, phase.rawValue, available)
    }

    public func ending(width: CGFloat, at time: TimeInterval, cancelled: Bool, flings: Bool) -> Self {
        var result = self
        result.phase = Phase(rawValue: loom_nav_end(sample, phase.rawValue, width, time, cancelled, flings)) ?? .cancelled
        return result
    }

    public var aborted: Self { var result = self; result.phase = .cancelled; return result }

    public func shouldCommit(width: CGFloat, at time: TimeInterval, cancelled: Bool, flings: Bool) -> Bool {
        loom_swipe_commit(sample, width, time, cancelled, flings)
    }
}
