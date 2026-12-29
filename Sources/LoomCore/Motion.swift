import CLoomBridge
import Foundation
import LoomCoreAnimation

public enum LoomTiming: Hashable, Sendable {
    case named(String)
    case bezier(Double, Double, Double, Double)

    public static func parse(_ v: Value?) -> LoomTiming? {
        switch v {
        case let .string(name)?:
            return loom_curve_name(name, name.utf8.count, true).timing
        case let .list(values)?:
            guard values.count == 4, let a = values[0].asDouble, let b = values[1].asDouble,
                  let c = values[2].asDouble, let d = values[3].asDouble else { return nil }
            return loom_curve_bezier(a, b, c, d).timing
        default: return nil
        }
    }
}

private extension LoomParsedCurve {
    var timing: LoomTiming? {
        switch kind {
        case 1: return .named("linear")
        case 2: return .named("easeIn")
        case 3: return .named("easeOut")
        case 4: return .named("easeInOut")
        case 5: return .named("default")
        case 6: return .bezier(a, b, c, d)
        default: return nil
        }
    }

    var curve: LoomCurve? {
        if kind == 7 {
            return LoomCurve(kind: .spring(mass: a, stiffness: b, damping: c, springDuration: d), duration: duration, delay: delay)
        }
        return timing.map { .timed($0, duration: duration, delay: delay) }
    }
}

public typealias LoomCurve = LoomAnimationTiming

extension LoomCurve {
    public static func timed(_ timing: LoomTiming, duration: Double, delay: Double) -> LoomCurve {
        switch timing {
        case let .named(n): return LoomCurve(kind: .timing(n), duration: duration, delay: delay)
        case let .bezier(a, b, c, d): return LoomCurve(kind: .bezier(a, b, c, d), duration: duration, delay: delay)
        }
    }

    public static func parse(_ v: Value) -> (Double, LoomCurve?) {
        let parsed: LoomParsedCurve
        if case let .string(name) = v {
            parsed = loom_curve_name(name, name.utf8.count, false)
        } else {
            let input = LoomRustPacket(v).bytes
            parsed = loom_curve_value(input, input.count)
        }
        return (parsed.duration, parsed.curve)
    }
}

public struct LoomKeyframeEvent: Hashable {
    public var at: Double
    public var name: String
    public var arguments: [Value] = []
}

public struct LoomKeyframeTimeline: Hashable {
    public var since: Double
    public var from: Double
    public var to: Double
    public var duration: Double
    public var curve: LoomTiming

    static func parse(_ v: Value?) -> LoomKeyframeTimeline? {
        guard case let .record(r)? = v, let since = r["since"]?.asDouble, since.isFinite, since > 0,
              let duration = r["duration"]?.asDouble, duration.isFinite, duration > 0 else { return nil }
        let from = r["from"]?.asDouble ?? 0, to = r["to"]?.asDouble ?? duration
        guard from.isFinite, to.isFinite, to > from else { return nil }
        return LoomKeyframeTimeline(since: since, from: from, to: to, duration: min(duration, 3600), curve: LoomTiming.parse(r["curve"]) ?? .named("linear"))
    }
}

enum LoomKeyframeFall {
    static func number(_ r: LoomRecord, _ name: String, _ fallback: Double) -> Double {
        guard let v = r[name]?.asDouble, v.isFinite else { return fallback }
        return v
    }

    static func grid(_ from: Double, _ to: Double, _ step: Double, limit: Int = LoomKeyframes.maxFrames) -> [Double] {
        guard from.isFinite, to.isFinite, step.isFinite, step > 0, limit > 0 else { return [] }
        let first = (from / step).rounded(.down)
        let last = (to / step).rounded(.up)
        let raw = last - first - 1
        let cap = Double(limit)
        let count = first.isFinite && last.isFinite && raw > 0 ? (raw >= cap ? limit : Int(raw)) : 0
        var out = [from]
        if out.count < limit {
            let interior = min(count, limit - out.count)
            for i in 0 ..< interior { out.append((first + 1 + Double(i)) * step) }
        }
        if out.count < limit { out.append(to) }
        return out
    }

    static func expand(_ r: LoomRecord) -> LoomRecord {
        guard case let .record(f)? = r["fall"], let spans = f["spans"]?.asList, !spans.isEmpty else { return r }
        let step = max(0.0001, number(f, "step", 0.015))
        let start = number(f, "start", 0), fall = max(0.0001, number(f, "duration", 1))
        let travel = number(f, "travel", 0), limit = number(f, "limit", .infinity), line = number(f, "line", 0)
        let scale = number(f, "scale", 1), enter = max(0.0001, number(f, "enter", 1)), head = number(f, "head", 1), base = number(f, "base", 0)
        let path = (f["path"]?.asList ?? []).compactMap { $0.asDouble }, speed = (f["speed"]?.asList ?? []).compactMap { $0.asDouble }
        let c3 = path.count > 0 ? path[0] : 0, c2 = path.count > 1 ? path[1] : 0
        let s2 = speed.count > 0 ? speed[0] : 0, s1 = speed.count > 1 ? speed[1] : 0
        let above = number(f, "above", 1), firstCopy = number(f, "first", 2), per = max(0.0001, number(f, "per", 1)), most = number(f, "most", 14)
        let glyphs = (f["glyphs"]?.asList ?? []).map { $0.asString ?? "" }
        let tick = max(0.0001, number(f, "tick", 1)), firstTick = number(f, "firstTick", 0), length = max(0.0001, number(f, "length", 1))
        let maxTimes = LoomKeyframes.maxFrames - 3
        var times: [Double] = []
        for span in spans {
            guard times.count < maxTimes else { break }
            guard let pair = span.asList, pair.count == 2,
                  let from = pair[0].asDouble, from.isFinite,
                  let to = pair[1].asDouble, to.isFinite else { continue }
            times += grid(from, to, step, limit: maxTimes - times.count)
        }
        guard !times.isEmpty else { return r }
        var ys: [Double] = [], lengths: [Double] = [], counts: [Double] = [], alphas: [Double] = [], texts: [String] = []
        for t in times {
            let u = (t - start) / fall
            let p = 1 + c3 * (u - 1) * (u - 1) * (u - 1) + c2 * (u - 1) * (u - 1)
            let l = min(max(s2 * (u - 1) * (u - 1) + s1 * (u - 1), 0) * travel / fall * scale, limit)
            let e = line > 0 ? min(max(travel * p / line, 0), 1) : min(max(u, 0) / enter, 1)
            ys.append(travel * (p - 1))
            lengths.append(l)
            counts.append(l > above ? min(firstCopy + (l / per).rounded(.down), most) : 1)
            alphas.append(line > 0 ? e * e : e)
            let rawIndex = (t / tick + 0.0001).rounded(.down) - firstTick
            texts.append(rawIndex >= 0 && rawIndex < Double(glyphs.count) ? glyphs[Int(rawIndex)] : "")
        }
        let moments = times.map { min(1, max(0, $0 / length)) }
        var d: [String: Value] = [:]
        for (key, value) in r where key != "fall" { d[key] = value }
        d["text"] = .list([.string("")] + texts.map { .string($0) } + [.string(""), .string("")])
        d["y"] = .list(([ys[0] + base] + ys.map { $0 + base } + [base, base]).map { .double($0) })
        d["opacity"] = .list(([0] + alphas.map { $0 * head } + [0, 0]).map { .double($0) })
        d["times"] = .list(([0] + moments + [moments[moments.count - 1], 1]).map { .double($0) })
        if case let .record(c)? = r["copies"] {
            var copies: [String: Value] = [:]
            for (key, value) in c { copies[key] = value }
            copies["count"] = .double(max(1, (counts.max() ?? 1) - 1))
            copies["spacing"] = .list(([lengths[0]] + lengths + [0, 0]).map { .double($0) })
            copies["counts"] = .list(([counts[0]] + counts + [0, 0]).map { .double($0) })
            copies["alpha"] = .list(([0] + alphas + [0, 0]).map { .double($0) })
            d["copies"] = .record(LoomRecord(copies))
        }
        return LoomRecord(d)
    }
}

public struct LoomKeyframeCopies: Hashable {
    public var count: Int
    public var spacing: [Double]
    public var counts: [Double]
    public var alpha: [Double]
    public var weights: [[Double]]
    public var color: Value

    static func parse(_ v: Value?) -> LoomKeyframeCopies? {
        guard case let .record(r)? = v, let count = r["count"]?.asDouble, count.isFinite, count >= 2 else { return nil }
        func numbers(_ name: String) -> [Double]? {
            guard let list = r[name]?.asList else { return nil }
            let values = list.prefix(LoomKeyframes.maxFrames).compactMap { $0.asDouble }.filter { $0.isFinite }
            return values.count == list.count ? values : nil
        }
        guard let spacing = numbers("spacing"), let counts = numbers("counts"), let alpha = numbers("alpha"),
              spacing.count == counts.count, counts.count == alpha.count, spacing.count >= 2 else { return nil }
        let weights = (r["weights"]?.asList ?? []).prefix(64).map { ($0.asList ?? []).prefix(64).map { $0.asDouble ?? 0 } }
        return LoomKeyframeCopies(count: Int(min(64, count)), spacing: spacing, counts: counts, alpha: alpha, weights: weights, color: r["color"] ?? .string("secondary"))
    }
}

public struct LoomKeyframes: Hashable {
    public static let tracks = ["opacity", "scale", "rotation", "x", "y", "width", "height", "scaleX", "scaleY", "shadowOpacity", "blur", "strokeStart", "strokeEnd", "lineDashPhase", "reveal", "lineWidth", "startAngle", "cornerRadius", "maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"]
    public static let maskTracks: Set<String> = ["maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"]
    public static let shapeTracks: Set<String> = ["strokeStart", "strokeEnd", "lineDashPhase", "lineWidth"]
    public static let colorTracks = ["background", "foreground"]
    public static let listTracks = ["path", "gradientColors", "gradientStops", "text", "matrix", "maskRect"]
    public static let maxFrames = 512
    public static let options: Set<String> = {
        let named = tracks + colorTracks + listTracks + ["dashPhase", "color"]
        return Set(named + named.map { $0 + "Curve" } + ["maskCurve", "params", "events", "fall", "copies", "timeline", "times", "duration", "delay", "curve", "curves", "repeat", "autoreverse",
                                                       "restart", "since", "phase", "offset", "settle", "sampled", "maskInvert"])
    }()

    public var values: [String: [Double]]
    public var colors: [String: [Value]] = [:]
    public var lists: [String: [Value]] = [:]
    public var params: [String: [Double]] = [:]
    public var events: [LoomKeyframeEvent] = []
    public var restart: Value = .null
    public var since: Double?
    public var globalPhase = false
    public var offset: Double = 0
    public var settle: Double = 0
    public var times: [Double]?
    public var duration: Double
    public var repeatCount: Float
    public var autoreverse: Bool
    public var delay: Double
    public var timing: LoomTiming
    public var curves: [LoomTiming]?
    public var trackCurves: [String: LoomTiming] = [:]
    public var maskContinuous = false
    public var sampled = false
    public var timeline: LoomKeyframeTimeline?
    public var copies: LoomKeyframeCopies?
    public var maskCircular = false
    public var maskInverted = false

    var onlyMovesLayer: Bool {
        colors.isEmpty && lists.isEmpty && params.isEmpty && events.isEmpty && copies == nil && values.keys.allSatisfy { ["opacity", "scale", "scaleX", "scaleY", "rotation", "x", "y"].contains($0) }
    }

    public var curve: String {
        if case let .named(n) = timing { return n }
        return "bezier"
    }

    public var trackCount: Int { values.count + colors.count + lists.count + params.count }

    private static let memoLock = NSLock()
    private static var memo: (Value, LoomKeyframes?)?

    public static func parse(_ v: Value) -> LoomKeyframes? {
        guard case .record = v else { return nil }
        memoLock.lock()
        if let memo, memo.0 == v {
            memoLock.unlock()
            return memo.1
        }
        memoLock.unlock()
        let parsed = parseRecord(v)
        memoLock.lock()
        memo = (v, parsed)
        memoLock.unlock()
        return parsed
    }

    private static func parseRecord(_ v: Value) -> LoomKeyframes? {
        guard case let .record(given) = v else { return nil }
        let r = LoomKeyframeFall.expand(given)
        var values: [String: [Double]] = [:]
        var count = 0
        for track in tracks {
            guard let list = (r[track] ?? (track == "lineDashPhase" ? r["dashPhase"] : nil))?.asList else { continue }
            let numbers = list.prefix(maxFrames).compactMap { $0.asDouble }
            if numbers.count >= 2 {
                values[track] = numbers
                if numbers.count > count { count = numbers.count }
            }
        }
        var colors: [String: [Value]] = [:]
        for track in colorTracks {
            guard let list = (r[track] ?? (track == "foreground" ? r["color"] : nil))?.asList else { continue }
            let items = list.prefix(maxFrames).filter { $0.asString != nil }
            if items.count >= 2 {
                colors[track] = items
                if items.count > count { count = items.count }
            }
        }
        var lists: [String: [Value]] = [:]
        for track in listTracks {
            guard let list = r[track]?.asList else { continue }
            let items = list.prefix(maxFrames).filter { LoomKeyframes.isFrame($0, of: track) }
            if items.count >= 2 {
                lists[track] = items
                if items.count > count { count = items.count }
            }
        }
        var params: [String: [Double]] = [:]
        if case let .record(fields)? = r["params"] {
            for (name, value) in fields {
                let numbers = (value.asList ?? []).prefix(maxFrames).compactMap { $0.asDouble }.filter { $0.isFinite }
                if numbers.count >= 2 {
                    params[name] = numbers
                    if numbers.count > count { count = numbers.count }
                }
            }
        }
        let events: [LoomKeyframeEvent] = (r["events"]?.asList ?? []).prefix(maxFrames).compactMap { item in
            guard case let .record(e) = item, let name = e["name"]?.asString else { return nil }
            return LoomKeyframeEvent(at: min(1, max(0, e["at"]?.asDouble ?? 0)), name: name, arguments: e["args"]?.asList ?? e["arguments"]?.asList ?? [])
        }.sorted { $0.at < $1.at }
        let timeline = LoomKeyframeTimeline.parse(r["timeline"])
        guard count > 0 || !events.isEmpty || timeline != nil else { return nil }
        var times: [Double]?
        if let t = r["times"]?.asList?.compactMap({ $0.asDouble }), t.count == count {
            times = t.map { min(1, max(0, $0)) }
        }
        var repeatCount: Float = 0
        switch r["repeat"] {
        case let .bool(b)?: repeatCount = b ? .infinity : 0
        case let x?: repeatCount = Float(max(0, min(1_000_000, x.asDouble ?? 0)))
        case nil: break
        }
        var curves: [LoomTiming]?
        if let list = r["curves"]?.asList, !list.isEmpty {
            curves = list.prefix(maxFrames).map { LoomTiming.parse($0) ?? .named("linear") }
        }
        var k = LoomKeyframes(values: values, times: times, duration: max(0.01, min(60, r["duration"]?.asDouble ?? 1)), repeatCount: repeatCount, autoreverse: r["autoreverse"]?.isTruthy ?? false, delay: max(0, r["delay"]?.asDouble ?? 0), timing: LoomTiming.parse(r["curve"]) ?? .named("linear"), curves: curves)
        k.colors = colors
        k.lists = lists
        k.params = params
        k.events = events
        func addTrackCurve(_ track: String) {
            let named = track == "lineDashPhase" && r["lineDashPhaseCurve"] == nil ? "dashPhaseCurve" : (track == "foreground" && r["foregroundCurve"] == nil ? "colorCurve" : track + "Curve")
            if let raw = r[named], let timing = LoomTiming.parse(raw) { k.trackCurves[track] = timing }
        }
        for track in values.keys { addTrackCurve(track) }
        for track in colors.keys { addTrackCurve(track) }
        for track in lists.keys { addTrackCurve(track) }
        k.restart = r["restart"] ?? .null
        k.maskContinuous = r["maskCurve"]?.asString == "continuous"
        k.sampled = r["sampled"]?.isTruthy ?? false
        k.timeline = timeline
        k.copies = LoomKeyframeCopies.parse(r["copies"])
        k.maskCircular = r["maskCurve"]?.asString == "circular"
        k.maskInverted = r["maskInvert"]?.isTruthy ?? false
        if let since = r["since"]?.asDouble, since.isFinite, since > 0 { k.since = since }
        k.globalPhase = k.since == nil && r["phase"]?.asString == "global"
        if let offset = r["offset"]?.asDouble, offset.isFinite, offset > 0 { k.offset = min(offset, 3600) }
        if let settle = r["settle"]?.asDouble, settle.isFinite, settle > 0 { k.settle = min(settle, 60) }
        return k
    }

    static func isFrame(_ v: Value, of track: String) -> Bool {
        switch track {
        case "path", "text": return v.asString != nil
        case "matrix":
            guard let numbers = v.asList, numbers.count == 6 || numbers.count == 16 else { return false }
            return numbers.allSatisfy { $0.asDouble?.isFinite == true }
        case "maskRect":
            guard let numbers = v.asList, numbers.count == 4 else { return false }
            return numbers.allSatisfy { $0.asDouble?.isFinite == true }
        default: return v.asList != nil
        }
    }

    public init(values: [String: [Double]], times: [Double]? = nil, duration: Double, repeatCount: Float = 0, autoreverse: Bool = false, delay: Double = 0, timing: LoomTiming = .named("linear"), curves: [LoomTiming]? = nil) {
        self.values = values
        self.times = times
        self.duration = duration
        self.repeatCount = repeatCount
        self.autoreverse = autoreverse
        self.delay = delay
        self.timing = timing
        self.curves = curves
    }
}

public struct LoomTimingCurve {
    let x1: Double, y1: Double, x2: Double, y2: Double

    public init(_ timing: LoomTiming) {
        switch timing {
        case let .bezier(a, b, c, d): (x1, y1, x2, y2) = (a, b, c, d)
        case let .named(name): (x1, y1, x2, y2) = (LoomCurve.Preset(rawValue: name) ?? .linear).controlPoints
        }
    }

    public func value(at progress: Double) -> Double {
        let x = min(1, max(0, progress))
        if x == 0 || x == 1 || (x1 == y1 && x2 == y2) { return x }
        return LoomCurve.bezier(x1, y1, x2, y2, x)
    }
}

public struct LoomSpringCurve: Hashable {
    public let omega: Double
    public let damping: Double

    public init(omega: Double, damping: Double) {
        self.omega = omega.isFinite ? max(0, omega) : 0
        self.damping = damping.isFinite ? max(0, damping) : 1
    }

    public init(mass: Double, stiffness: Double, damping: Double, settlingIn duration: Double) {
        self.init(omega: (stiffness / mass).squareRoot() * Self.settling(mass: mass, stiffness: stiffness, damping: damping) / duration,
                  damping: damping / (2 * (mass * stiffness).squareRoot()))
    }

    static func settling(mass: Double, stiffness: Double, damping: Double) -> Double {
        let ratio = damping / (2 * (mass * stiffness).squareRoot())
        return log(1000 * (1 + ratio / (1 - ratio * ratio).squareRoot())) * 2 * mass / damping
    }

    public func remaining(at time: Double) -> Double {
        guard time.isFinite else { return 0 }
        return omega > 0 ? LoomResidualCurve.remaining(omega: omega, damping: damping, at: time) : 1
    }

    public func impulse(at time: Double) -> Double {
        guard damping < 1, time.isFinite else { return 0 }
        let dampedOmega = omega * (1 - damping * damping).squareRoot()
        guard dampedOmega > 0 else { return 0 }
        let peak = atan(dampedOmega / (damping * omega)) / dampedOmega
        let scale = sin(dampedOmega * peak)
        guard scale != 0 else { return 0 }
        return exp(-damping * omega * (time - peak)) * sin(dampedOmega * time) / scale
    }

    public func settlingTime(distance: Double, tolerance: Double, rate: Double = 120, limit: Double = 2) -> Double {
        guard distance.isFinite, tolerance.isFinite, rate.isFinite, limit.isFinite, rate > 0, limit > 0 else { return 0 }
        let distance = abs(distance)
        guard distance > tolerance else { return 0 }
        let step = 1 / max(1, min(1000, rate))
        let limit = min(limit, 60)
        var time = limit
        while time > 0, distance * abs(remaining(at: time)) <= tolerance {
            time -= step
        }
        return min(limit, max(0, time + step))
    }
}

extension LoomCurve {
    public static func matched(styleCurve: LoomCurve?, styleDuration: Double, limit: Double = .infinity, updateCurve: LoomCurve?, updateDuration: Double) -> LoomCurve {
        if let styleCurve { return styleCurve }
        if styleDuration > 0 { return LoomCurve(kind: .timing("default"), duration: min(styleDuration, limit), delay: 0) }
        return updateCurve ?? LoomCurve(kind: .timing("easeOut"), duration: updateDuration, delay: 0)
    }
}

public struct LoomMatchedViews<Place> {
    private typealias Noted = (id: String, link: ElementLink, place: Place)

    private weak var root: Element?
    private var shown: [Noted] = []
    private var before: [Noted] = []
    private var left: [String: Noted] = [:]
    private var hasLeft = false
    private var taken: [ObjectIdentifier: ElementLink] = [:]

    public init() {}

    public var isEmpty: Bool { before.isEmpty }

    public mutating func begin(_ root: Element, leaving: Bool) {
        if !leaving { taken.removeAll(keepingCapacity: true) }
        self.root = root
        swap(&shown, &before)
        shown.removeAll(keepingCapacity: true)
        left.removeAll(keepingCapacity: true); hasLeft = false
    }

    public mutating func note(_ e: Element, _ place: Place) { shown.append((id: e.style.matchedGeometry, link: e.link, place: place)) }

    public mutating func addLeft(_ e: Element, _ place: Place) { if !e.style.matchedGeometry.isEmpty { before.append((id: e.style.matchedGeometry, link: e.link, place: place)) } }

    public mutating func take(_ id: String) -> Place? {
        guard !id.isEmpty, !before.isEmpty else { return nil }
        if !hasLeft {
            hasLeft = true
            for noted in before where !isInside(noted.link.element) { left[noted.id] = noted }
        }
        guard let noted = left.removeValue(forKey: id) else { return nil }
        taken[ObjectIdentifier(noted.link)] = noted.link
        return noted.place
    }

    public func isTaken(_ e: Element) -> Bool { taken[ObjectIdentifier(e.link)] != nil }

    public mutating func clear() {
        root = nil
        shown.removeAll(keepingCapacity: true); before.removeAll(keepingCapacity: true)
        left.removeAll(keepingCapacity: true); taken.removeAll(keepingCapacity: true); hasLeft = false
    }

    private func isInside(_ e: Element?) -> Bool {
        guard var top = e else { return false }
        while let parent = top.parent { top = parent }
        return top === root
    }
}
