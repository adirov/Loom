#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

enum LoomRunValue: LoomAnimatable {
    case plain(LoomAnimatedValue)
    case image(LoomPixelImage)
    case path(LoomShapePath)
    case fade(LoomLayerFade)
    case arrival(LoomContentsFade)

    init?(_ value: Any) {
        if let path = value as? LoomShapePath {
            self = .path(path)
        } else {
            guard let value = LoomAnimatedValue(value) else { return nil }
            self = .plain(value)
        }
    }

    static func number(_ value: CGFloat) -> LoomRunValue { .plain(.number(value)) }

    var plain: LoomAnimatedValue? {
        if case let .plain(value) = self { return value }
        return nil
    }

    var isFinite: Bool { plain?.isFinite ?? true }

    func mixed(to other: LoomRunValue, by fraction: Double) -> LoomRunValue {
        switch (self, other) {
        case let (.plain(a), .plain(b)): return .plain(a.mixed(to: b, by: fraction))
        case let (.path(a), .path(b)): return .path(a.moved(to: b, by: CGFloat(fraction)) ?? (fraction < 1 ? a : b))
        case let (.fade(a), .fade(b)): return .fade(LoomLayerFade(image: a.image, frame: a.frame, part: a.part + (b.part - a.part) * CGFloat(fraction)))
        case let (.arrival(a), .arrival(b)): return .arrival(LoomContentsFade(start: a.start, progress: a.progress + (b.progress - a.progress) * fraction))
        default: return fraction < 1 ? self : other
        }
    }

    func applied(to shown: LoomRunValue, at part: LoomLayerKeyPath.Part, additive: Bool) -> LoomRunValue {
        guard case let (.plain(own), .plain(under)) = (self, shown) else { return self }
        return .plain(own.applied(to: under, at: part, additive: additive))
    }
}

enum LoomRunProperty {
    static let transition = "loom.transition"
    static let arrival = "loom.arrival"
    static let expiry = "loom.expiry"
    static let moving: Set<String> = ["position", "bounds", "transform"]
}

typealias LoomLayerRun = LoomLayerAnimation<LoomRunValue>
typealias LoomRunPose = LoomLayerPose<LoomRunValue>

extension LoomLayerPose where Value == LoomRunValue {
    func plain(_ property: String, over model: LoomAnimatedValue) -> LoomAnimatedValue? { value(of: property, over: .plain(model))?.plain }

    func number(_ property: String, over model: CGFloat, in range: ClosedRange<CGFloat> = 0 ... .greatestFiniteMagnitude, uncovered: Bool = false) -> CGFloat? {
        guard case let .plain(.number(value))? = value(of: property, over: .number(model), uncovered: uncovered) else { return nil }
        return min(range.upperBound, max(range.lowerBound, value))
    }

    func color(_ property: String, over model: LoomColor?) -> LoomColor? {
        guard case let .color(value)? = plain(property, over: .color(model ?? .clear)) else { return nil }
        return value
    }

    var contents: LoomPixelImage? {
        guard case let .image(value)? = value(of: "contents") else { return nil }
        return value
    }

    var path: LoomShapePath? {
        guard case let .path(value)? = value(of: "path") else { return nil }
        return value
    }

    var transition: LoomLayerFade? {
        guard case let .fade(value)? = value(of: LoomRunProperty.transition) else { return nil }
        return value
    }

    var arrival: LoomContentsFade? {
        guard case let .arrival(value)? = value(of: LoomRunProperty.arrival) else { return nil }
        return value
    }

}

struct LoomLayerStill {
    let image: LoomPixelImage
    let frame: CGRect
}

struct LoomLayerFade: Equatable {
    let image: LoomPixelImage?
    let frame: CGRect
    let part: CGFloat
}

public struct LoomContentsFade: Equatable {
    public let start: Double
    public let progress: Double
}

enum LoomRunCurves {
    typealias Sample = LoomLayerRun.Sample

    static func samples(_ frames: LoomKeyframes, count: Int, track: String, timeline: LoomTiming?) -> (Double) -> Sample? {
        guard let timeline else {
            let segments = LoomKeyframeSegments(count: count, in: frames, named: track)
            return { segments.sample(at: $0) }
        }
        var eased = frames
        (eased.times, eased.curves, eased.trackCurves, eased.timing) = (nil, nil, [:], timeline)
        var straight = frames
        (straight.curves, straight.trackCurves, straight.timing) = (nil, [:], .named("linear"))
        let warp = LoomKeyframeTrack([0, 1], in: eased), segments = LoomKeyframeSegments(count: count, in: straight)
        return { segments.sample(at: warp.value(at: $0)) }
    }
}

final class LoomLayerRuns: LoomHostMotionPlayer {
    private weak var layer: SimpleLayer?
    private var runs = LoomLayerAnimations<LoomRunValue>()
    private(set) var pose = LoomRunPose()
    private var attached = false
    private var alarm: Double?
    private var moment = 0.0
    private static let longestSleep = 3600.0

    init(_ layer: SimpleLayer) { self.layer = layer }

    static func of(_ layer: SimpleLayer) -> LoomLayerRuns {
        if let runs = layer.runs { return runs }
        let runs = LoomLayerRuns(layer)
        layer.runs = runs
        return runs
    }

    var keys: [String] { runs.keys.filter { $0 != LoomRunProperty.expiry } }
    var transitionEnd: Double? { runs.transitionEnd }
    var unattendedKeys: [String] { runs.unattendedKeys }
    var moves: Bool { runs.isRunning(at: LoomHostMotion.now()) { LoomRunProperty.moving.contains($0.keyPath.property) } }

    var isWaiting: Bool {
        let inside = layer?.isAttached == true
        return !runs.isRunning(at: moment) { inside || !$0.repeats }
    }

    func add(_ run: LoomLayerRun, forKey key: String) {
        let now = LoomHostMotion.now(), endings = runs.add(run, forKey: key, at: now)
        attached = attached || layer?.isAttached == true
        settle(endings, at: now)
        if !runs.isEmpty { LoomHostMotion.play(self) }
    }

    func remove(_ key: String) { settle(runs.remove(key), at: LoomHostMotion.now()) }

    func removeAll() { settle(runs.removeAll(), at: LoomHostMotion.now()) }

    func cover() {
        runs.cover()
        settle([], at: LoomHostMotion.now())
    }

    var movesIn: LoomHostWindow? { layer?.movesIn }

    func advance(to time: TimeInterval) -> Bool {
        let now = LoomHostMotion.now(), inside = layer?.isAttached == true
        let lost = layer == nil || (attached && !inside)
        attached = inside
        settle(lost ? runs.removeAll() : [], at: now)
        return !isWaiting || runs.nextEvent(after: moment) != nil
    }

    private func setAlarm() {
        guard let next = runs.nextEvent(after: moment), next < alarm ?? .infinity else { return }
        alarm = next
        LoomHostMotion.later(min(Self.longestSleep, max(0.001, next - LoomHostMotion.now()))) { [weak self] in
            guard let self, self.alarm == next else { return }
            self.alarm = nil
            guard let window = self.layer?.shownWindow, let system = window.system else { return self.wake() }
            system.perform(in: window, self.wake)
        }
    }

    private func wake() {
        if advance(to: LoomHostMotion.now()) { LoomHostMotion.play(self) } else { LoomHostMotion.stop(self) }
    }

    private func settle(_ removed: [LoomLayerAnimations<LoomRunValue>.Ending], at now: Double) {
        let endings = removed + runs.advance(to: now)
        moment = now
        show(runs.pose(at: now))
        if runs.isEmpty {
            LoomHostMotion.stop(self)
            if layer?.runs === self { layer?.runs = nil }
        }
        setAlarm()
        for ending in endings { ending.report() }
    }

    private func show(_ next: LoomRunPose) {
        guard next != pose else { return }
        let changes = next.differs(from: pose, ignoring: LoomRunProperty.arrival)
        pose = next
        if changes { layer?.changed() } else { layer?.redraw() }
    }
}
#endif
