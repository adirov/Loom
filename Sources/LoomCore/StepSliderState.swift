import Foundation

public enum LoomStepSliderMotion {
    public enum Lens: Equatable {
        case unchanged
        case remove
        case update
    }

    package static let settle = LoomCurve(kind: .bezier(0.5, 1 + 0.4 / 3, 1, 1), duration: 0.35, delay: 0)
    public static let applyDelay: TimeInterval = 0.42
    package static let commitHold: TimeInterval = 1
    public static let fade = LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0)
}

public struct LoomStepSliderSettle: Equatable {
    package let from: CGFloat
    package let to: CGFloat
    package let begin: TimeInterval

    package func position(at time: TimeInterval) -> CGFloat {
        from + (to - from) * CGFloat(LoomStepSliderMotion.settle.progress(at: time - begin))
    }
}

public struct LoomStepSliderState {
    public struct Release: Equatable {
        public let from: CGFloat
        public let index: Int
        public let changes: Bool
    }

    private struct Press {
        var position: CGFloat
        let lifted: Bool
    }

    public private(set) var current = 0
    private var settle: LoomStepSliderSettle?
    private var press: Press?
    private var committed: (value: Int, until: TimeInterval)?
    private var reported: Int?
    private var hostCurrent = 0
    private var count = 0
    private var shown = false

    public init() {}

    public var tracking: Bool { press != nil }
    public var lifted: Bool { press?.lifted == true }
    package var dragPosition: CGFloat? { press?.position }
    public var target: CGFloat { press?.position ?? CGFloat(current) }
    public var heldUntil: TimeInterval? { committed?.until }

    public func lens(installed: Bool, reduceMotion: Bool, enabled: @autoclosure () -> Bool) -> LoomStepSliderMotion.Lens {
        guard !reduceMotion else { return .remove }
        guard lifted || installed else { return .unchanged }
        guard count > 0, enabled() else { return .remove }
        return .update
    }

    public func lensPose(in geometry: LoomStepSliderGeometry, from previous: CGRect?) -> LoomThumbLensPose {
        let rest = geometry.thumbRect(at: target)
        return LoomThumbLensPose(start: previous ?? rest, frame: lifted ? geometry.liftedRect(around: rest) : rest, isLifted: lifted)
    }

    public func position(at time: TimeInterval) -> CGFloat { settle?.position(at: time) ?? target }

    public func settle(at time: TimeInterval) -> LoomStepSliderSettle? {
        settle.flatMap { time < $0.begin + LoomStepSliderMotion.settle.duration ? $0 : nil }
    }

    public mutating func show(_ value: Double, count: Int, changed: Bool, at time: TimeInterval) -> Bool {
        self.count = count
        hostCurrent = LoomStepSliderGeometry.index(of: value, count: count)
        var next = hostCurrent
        if let held = committed {
            if hostCurrent == held.value || time > held.until || held.value >= count { committed = nil } else { next = held.value }
        }
        if committed == nil, !tracking { reported = nil }
        guard changed || next != current || !shown else { return false }
        shown = true
        current = next
        if !tracking { settle = nil }
        return true
    }

    public mutating func press(at point: CGPoint, in geometry: LoomStepSliderGeometry, lifts: Bool, reduceMotion: Bool, time: TimeInterval) -> CGFloat? {
        guard geometry.count > 0, geometry.pressArea.contains(point) else { return nil }
        let from = position(at: time)
        committed = nil
        press = Press(position: geometry.position(atX: point.x), lifted: lifts && !reduceMotion)
        current = LoomStepSliderGeometry.index(of: Double(target), count: count)
        move(from: from, reduceMotion: reduceMotion, time: time)
        return from
    }

    public mutating func drag(toX x: CGFloat, in geometry: LoomStepSliderGeometry) -> Bool {
        guard tracking, geometry.count > 0 else { return false }
        settle = nil
        press?.position = geometry.position(atX: x)
        current = LoomStepSliderGeometry.index(of: Double(target), count: count)
        return true
    }

    public mutating func release(reduceMotion: Bool, time: TimeInterval) -> Release? {
        guard tracking else { return nil }
        guard count > 0 else {
            _ = cancelPress()
            return nil
        }
        let from = position(at: time)
        current = LoomStepSliderGeometry.index(of: Double(target), count: count)
        press = nil
        move(from: from, reduceMotion: reduceMotion, time: time)
        let changes = hostCurrent != current || (reported ?? current) != current
        committed = changes ? (current, time + LoomStepSliderMotion.applyDelay + LoomStepSliderMotion.commitHold) : nil
        return Release(from: from, index: current, changes: changes)
    }

    package mutating func cancelPress() -> Bool {
        guard tracking else { return false }
        press = nil
        current = hostCurrent
        settle = nil
        return true
    }

    package mutating func dropCommit() { committed = nil }

    public mutating func report(_ index: Int) { reported = index }

    public mutating func step(_ delta: Int) -> Int? {
        guard count > 0 else { return nil }
        let next = min(count - 1, max(0, current + delta))
        guard next != current else { return nil }
        committed = nil
        current = next
        settle = nil
        return next
    }

    private mutating func move(from position: CGFloat, reduceMotion: Bool, time: TimeInterval) {
        settle = abs(position - target) > 0.001 && !reduceMotion ? LoomStepSliderSettle(from: position, to: target, begin: time) : nil
    }
}
