import Foundation

public struct LoomKeyframeSegments: Equatable {
    public let keys: [Double]
    private let curves: [LoomKeyframeCurve?]

    public init(count: Int, in k: LoomKeyframes, named name: String? = nil) {
        keys = k.times(for: count) ?? (0 ..< max(0, count)).map { Double($0) / Double(max(1, count - 1)) }
        curves = LoomSegmentCurves(k).selected(for: name).map(LoomKeyframeCurve.init)
    }

    public func sample(at progress: Double) -> (from: Int, to: Int, fraction: Double)? {
        sample(at: progress, shown: progress) { $0 }
    }

    fileprivate func sample(at progress: Double, shown: Double, key: (Double) -> Double) -> (from: Int, to: Int, fraction: Double)? {
        guard let first = keys.first, let last = keys.last else { return nil }
        guard progress >= first else { return (0, 0, 0) }
        guard progress < last else { return (keys.count - 1, keys.count - 1, 0) }
        var index = 0
        while index < keys.count - 2, progress >= keys[index + 1] { index += 1 }
        let start = key(keys[index]), end = key(keys[index + 1])
        var fraction = end > start ? (shown - start) / (end - start) : 1
        if let curve = curves[min(index, curves.count - 1)] { fraction = curve.value(at: fraction) }
        return (index, index + 1, fraction)
    }
}

public struct LoomKeyframeTrack {
    public var keys: [Double] { segments.keys }
    public let values: [Double]
    private let segments: LoomKeyframeSegments

    public init(_ values: [Double], in k: LoomKeyframes, named name: String? = nil) {
        self.values = values
        segments = LoomKeyframeSegments(count: values.count, in: k, named: name)
    }

    public init(_ values: [Double], alongside track: LoomKeyframeTrack) {
        self.values = values
        segments = track.segments
    }

    public func value(at progress: Double) -> Double {
        value(segments.sample(at: progress))
    }

    public func rest(from progress: Double) -> Double? {
        guard values.count == keys.count, !keys.isEmpty else { return nil }
        let held = keys.lastIndex { $0 <= progress } ?? 0
        guard let change = values[held...].dropFirst().firstIndex(where: { $0 != values[held] }) else { return 1 }
        return keys[change - 1] > progress ? keys[change - 1] : nil
    }

    public func value(at warp: LoomKeyframeWarp) -> Double {
        value(segments.sample(at: warp.progress, shown: warp.shown, key: warp.map))
    }

    private func value(_ segment: (from: Int, to: Int, fraction: Double)?) -> Double {
        guard let segment, values.indices.contains(segment.to) else { return values.last ?? 0 }
        let start = values[segment.from]
        return segment.from == segment.to ? start : start + (values[segment.to] - start) * segment.fraction
    }
}

extension LoomKeyframes {
    public func times(for count: Int) -> [Double]? { times?.count == count ? times : nil }

    public func played(_ name: String, maximumBlur: Double = 200) -> [Double]? {
        guard let values = values[name], !values.isEmpty, !LoomKeyframeGeometryMath.foldsOffset(self, name) else { return nil }
        if Self.shapeTracks.contains(name) { return values.map { StrokeTrim.keyframe(name, $0) } }
        return name == "blur" ? values.map { min(maximumBlur, max(0, $0)) } : values
    }

    public func track(_ name: String, maximumBlur: Double = 200) -> LoomKeyframeTrack? {
        played(name, maximumBlur: maximumBlur).map { LoomKeyframeTrack($0, in: self, named: name) }
    }
}

public struct LoomKeyframeClock {
    private var start: Double
    public let duration: Double
    private let offset: Double
    private let cycle: Double
    private let total: Double

    public init(_ k: LoomKeyframes, start: Double) {
        self.start = start
        duration = max(0.001, k.duration)
        offset = k.offset
        cycle = duration * (k.autoreverse ? 2 : 1)
        total = k.repeatCount == .infinity ? .infinity : cycle * Double(max(1, k.repeatCount))
    }

    public init(_ k: LoomKeyframes, from now: Double, mediaOffset: Double = 0, on local: (Double) -> Double = { $0 }) {
        self.init(k, start: local(k.since.map { $0 - mediaOffset } ?? now) + k.delay)
        if k.globalPhase, k.since == nil { start = local(now + k.delay) - (now + k.delay).truncatingRemainder(dividingBy: cycle) }
    }

    package var end: Double { start - offset + total }

    public func elapsed(at now: Double) -> Double { now - start + offset }

    public func progress(at now: Double) -> Double? {
        let elapsed = elapsed(at: now)
        if elapsed >= total { return nil }
        if elapsed <= 0 { return 0 }
        let phase = elapsed.truncatingRemainder(dividingBy: cycle) / duration
        return phase > 1 ? 2 - phase : phase
    }

    public func wait(for progress: Double, at now: Double) -> Double? {
        guard cycle == duration else { return nil }
        let elapsed = elapsed(at: now), passed = elapsed <= 0 ? elapsed : elapsed.truncatingRemainder(dividingBy: cycle)
        return min(progress * duration - passed, total - elapsed)
    }
}

public struct LoomKeyframeWarp {
    public let progress: Double
    let shown: Double
    private let timeline: LoomKeyframeTimeline
    private let duration: Double

    public init?(_ timeline: LoomKeyframeTimeline, since: Double, duration: Double, at now: Double) {
        let shown = (now - since) / timeline.duration
        if shown >= 1 { return nil }
        self.shown = max(0, shown)
        self.timeline = timeline
        self.duration = duration
        progress = shown < 0 ? -.infinity : (timeline.from + (timeline.to - timeline.from) * LoomKeyframeWarp.forward(timeline.curve, shown)) / duration
    }

    func map(_ key: Double) -> Double {
        let span = timeline.to - timeline.from
        return LoomKeyframeWarp.inverse(timeline.curve, min(1, max(0, (key * duration - timeline.from) / span)))
    }

    private static func controls(_ timing: LoomTiming) -> (Double, Double, Double, Double)? {
        switch timing {
        case let .bezier(a, b, c, d): return (a, b, c, d)
        case .named: return LoomKeyframeCurve(timing).map { ($0.x1, $0.y1, $0.x2, $0.y2) }
        }
    }

    private static func smoothstep(_ p: (Double, Double, Double, Double)) -> Bool {
        abs(p.0 - 1.0 / 3) < 1e-5 && abs(p.1) < 1e-9 && abs(p.2 - 2.0 / 3) < 1e-5 && abs(p.3 - 1) < 1e-9
    }

    private static func cubic(_ a: Double, _ b: Double, _ s: Double) -> Double {
        3 * (1 - s) * (1 - s) * s * a + 3 * (1 - s) * s * s * b + s * s * s
    }

    private static func solve(_ target: Double, _ a: Double, _ b: Double) -> Double {
        var lo = 0.0, hi = 1.0
        for _ in 0 ..< 52 {
            let mid = (lo + hi) / 2
            if cubic(a, b, mid) < target { lo = mid } else { hi = mid }
        }
        return (lo + hi) / 2
    }

    private static func forward(_ timing: LoomTiming, _ x: Double) -> Double {
        let x = min(1, max(0, x))
        guard let p = controls(timing) else { return x }
        if smoothstep(p) { return x * x * (3 - 2 * x) }
        return cubic(p.1, p.3, solve(x, p.0, p.2))
    }

    private static func inverse(_ timing: LoomTiming, _ y: Double) -> Double {
        if y <= 0 { return 0 }
        if y >= 1 { return 1 }
        guard let p = controls(timing) else { return y }
        if smoothstep(p) {
            let k = 1 - 2 * y
            return 0.5 - sin(atan2(k, (max(0, 1 - k * k)).squareRoot()) / 3)
        }
        return cubic(p.0, p.2, solve(y, p.1, p.3))
    }
}

struct LoomKeyframeCurve: Equatable {
    let x1: Double, y1: Double, x2: Double, y2: Double

    init?(_ timing: LoomTiming) {
        func single(_ v: Double) -> Double { Double(Float(v)) }
        let c = LoomTimingCurve(timing)
        (x1, y1, x2, y2) = (single(c.x1), single(c.y1), single(c.x2), single(c.y2))
        if (x1, y1, x2, y2) == (0, 0, 1, 1) { return nil }
    }

    func value(at x: Double) -> Double { LoomCurve.bezier(x1, y1, x2, y2, x) }
}
