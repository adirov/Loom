import CLoomBridge
import Foundation

public enum LoomStepSliderMotion {
    public enum Lens: Int8, Equatable {
        case unchanged
        case remove
        case update
    }

    public static let applyDelay: TimeInterval = 0.42
    package static let commitHold: TimeInterval = 1
    public static let fade = LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0)
}

public struct LoomStepSliderSettle: Equatable {
    package let from: CGFloat
    package let to: CGFloat
    package let begin: TimeInterval

    package func position(at time: TimeInterval) -> CGFloat { loom_step_settled(from, to, begin, time) }
}

public struct LoomStepSliderState {
    public struct Release: Equatable {
        public let from: CGFloat
        public let index: Int
        public let changes: Bool
    }

    private var state = LoomStepState()

    public init() {}

    public var current: Int { state.current }
    public var tracking: Bool { state.pressed }
    public var lifted: Bool { state.lifted }
    package var dragPosition: CGFloat? { state.pressed ? state.position : nil }
    public var target: CGFloat { loom_step_target(state) }
    public var heldUntil: TimeInterval? { state.commits ? state.until : nil }

    public func lens(installed: Bool, reduceMotion: Bool, enabled: @autoclosure () -> Bool) -> LoomStepSliderMotion.Lens {
        let lens = LoomStepSliderMotion.Lens(rawValue: loom_step_lens(state, installed, reduceMotion, true))
        guard lens == .update else { return lens ?? .unchanged }
        return .init(rawValue: loom_step_lens(state, installed, reduceMotion, enabled())) ?? .unchanged
    }

    public func lensPose(in geometry: LoomStepSliderGeometry, from previous: CGRect?) -> LoomThumbLensPose {
        let pose = loom_step_pose(state, geometry.track, LoomControlRect(previous ?? .zero), previous != nil)
        return LoomThumbLensPose(start: LoomStepSliderGeometry.rect(pose.start), frame: LoomStepSliderGeometry.rect(pose.frame), isLifted: pose.lifted)
    }

    public func position(at time: TimeInterval) -> CGFloat { loom_step_place(state, time) }

    public func settle(at time: TimeInterval) -> LoomStepSliderSettle? {
        loom_step_settles(state, time) ? LoomStepSliderSettle(from: state.from, to: state.to, begin: state.begin) : nil
    }

    private mutating func apply(_ change: LoomStepChange) -> LoomStepChange {
        state = change.state
        return change
    }

    public mutating func show(_ value: Double, count: Int, changed: Bool, at time: TimeInterval) -> Bool {
        apply(loom_step_show(state, value, count, changed, time)).accepted
    }

    public mutating func press(at point: CGPoint, in geometry: LoomStepSliderGeometry, lifts: Bool, reduceMotion: Bool, time: TimeInterval) -> CGFloat? {
        let change = apply(loom_step_press(state, geometry.track, LoomVectorPoint(x: point.x, y: point.y), lifts, reduceMotion, time))
        return change.accepted ? change.from : nil
    }

    public mutating func drag(toX x: CGFloat, in geometry: LoomStepSliderGeometry) -> Bool {
        apply(loom_step_drag(state, geometry.track, x)).accepted
    }

    public mutating func release(reduceMotion: Bool, time: TimeInterval) -> Release? {
        let change = apply(loom_step_release(state, reduceMotion, time))
        return change.accepted ? Release(from: change.from, index: change.index, changes: change.changes) : nil
    }

    package mutating func cancelPress() -> Bool { apply(loom_step_cancel(state)).accepted }

    package mutating func dropCommit() { state = loom_step_drop(state).state }

    public mutating func report(_ index: Int) { state = loom_step_report(state, index).state }

    public mutating func step(_ delta: Int) -> Int? {
        let change = apply(loom_step_nudge(state, delta))
        return change.accepted ? change.index : nil
    }
}
