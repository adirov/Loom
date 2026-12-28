import Foundation
import LoomCoreAnimation

public struct InfiniteProgressRing: Equatable {
    public let center: CGPoint
    public let radius: CGFloat
    public let lineWidth: CGFloat

    public init(size: CGSize, style: InfiniteProgressMotion.Style) {
        lineWidth = style.lineWidth ?? max(1.6, 2.25 * (size.width / 50))
        let margin: CGFloat = style.lineWidth == nil ? 5 : 0
        center = CGPoint(x: size.width / 2, y: size.height / 2)
        radius = max(0, (size.width - lineWidth - margin - style.inset) / 2)
    }
}

public struct InfiniteProgressTrack: Equatable {
    public enum Property: String { case strokeStart, strokeEnd, rotation = "transform.rotation.z" }
    public enum Rest { case none, before, after }

    public let property: Property
    public let from: CGFloat
    public let to: CGFloat
    public private(set) var begin = 0.0
    public let duration: Double
    public private(set) var rest = Rest.none

    public static let turn = Self(property: .rotation, from: .pi + 0.58, to: 3 * .pi + 0.58, duration: 1.5)
    public static let grow = Self(property: .strokeEnd, from: 0, to: 1, duration: 1.25, rest: .after)
    public static let shrink = Self(property: .strokeStart, from: 0, to: 1, begin: grow.duration, duration: 1.25, rest: .before)
    public static let cycle = shrink.begin + shrink.duration

    func value(at time: Double) -> CGFloat {
        from + (to - from) * CGFloat(min(1, max(0, (time - begin) / duration)))
    }
}

public struct InfiniteProgressArc: Equatable {
    public let start: CGFloat
    public let end: CGFloat
    public let turn: CGFloat
}

public struct InfiniteProgressMotion {
    public struct Style: Equatable {
        public private(set) var progress: CGFloat?
        public private(set) var lineWidth: CGFloat?
        public private(set) var inset: CGFloat = 0

        public init() {}

        public init(progress: Double?, lineWidth: CGFloat?, inset: CGFloat) {
            self.progress = progress.map { CGFloat(max(0, min(1, $0))) }
            self.lineWidth = lineWidth
            self.inset = inset
        }
    }

    public struct Sweep: Equatable {
        public let from: CGFloat
        public let to: CGFloat
        public let begin: Double
        public let duration: Double

        init(from: CGFloat, to: CGFloat, begin: Double) {
            self.from = from
            self.to = to
            self.begin = begin
            let growth = max(0, to - from)
            duration = 0.2 + (growth > 0.25 ? Double(min(0.45, 0.45 * ((growth - 0.25) * 5))) : 0)
        }

        public func value(at time: Double) -> CGFloat {
            from + (to - from) * CGFloat(InfiniteProgressMotion.ease(min(1, max(0, (time - begin) / duration))))
        }
    }

    public enum Change: Equatable { case none, started, updated }

    public private(set) var style = Style()
    public private(set) var isStarted = false
    public private(set) var sweep: Sweep?
    package static let pausedPhase = 0.708
    private var turning: Double?
    private var cycling: Double?

    public init() {}

    public mutating func apply(_ next: Style) -> Change {
        guard !isStarted || next != style else { return .none }
        defer { isStarted = true }
        style = next
        return isStarted ? .updated : .started
    }

    public mutating func sweep(at time: Double, moving: Bool) -> Sweep? {
        let shown = sweep.map { moving ? $0.value(at: time) : $0.to } ?? 0
        sweep = style.progress.map { Sweep(from: shown, to: $0, begin: time) }
        let begin = moving || sweep != nil ? time : time - Self.pausedPhase
        turning = turning ?? begin
        cycling = sweep == nil ? cycling ?? begin : nil
        return sweep
    }

    public mutating func land() { sweep = sweep.map { Sweep(from: $0.to, to: $0.to, begin: $0.begin) } }

    public func arc(at time: Double) -> InfiniteProgressArc {
        func passed(since begin: Double?, of duration: Double) -> Double {
            max(0, time - (begin ?? time)).truncatingRemainder(dividingBy: duration)
        }
        let turn = InfiniteProgressTrack.turn, angle = turn.value(at: passed(since: turning, of: turn.duration))
        if let sweep { return InfiniteProgressArc(start: 0, end: sweep.value(at: time), turn: angle) }
        let cycle = InfiniteProgressTrack.cycle, now = Self.ease(passed(since: cycling, of: cycle) / cycle) * cycle
        return InfiniteProgressArc(start: InfiniteProgressTrack.shrink.value(at: now), end: InfiniteProgressTrack.grow.value(at: now), turn: angle)
    }

    public func moves(at time: Double) -> Bool {
        guard let sweep else { return isStarted }
        return sweep.to > 0 && sweep.to < 1 || sweep.from != sweep.to && time < sweep.begin + sweep.duration
    }

    private static func ease(_ t: Double) -> Double { LoomAnimationTiming.bezier(0.42, 0, 0.58, 1, t) }
}
