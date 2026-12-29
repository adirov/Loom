import CLoomBridge
import LoomBridge
import Foundation
import LoomCoreAnimation

public enum LoomTiming: Hashable, Sendable {
    fileprivate static let names = ["", "linear", "easeIn", "easeOut", "easeInOut", "default"]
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
        case 1...5: return .named(LoomTiming.names[Int(kind)])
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
}

enum LoomKeyframeFall {
    static func grid(_ from: Double, _ to: Double, _ step: Double, limit: Int = LoomKeyframes.maxFrames) -> [Double] {
        guard limit > 0 else { return [] }
        var grid = [Double](repeating: 0, count: limit)
        let n = loom_frame_grid(from, to, step, limit, &grid)
        grid.removeLast(limit - n)
        return grid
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
        guard let v, var reader = LoomRustReader.frames(v, copies: true), reader.byte() == 1 else { return nil }
        return reader.copies()
    }
}

private extension LoomRustReader {
    static func frames(_ value: Value, copies: Bool) -> Self? {
        let bytes = LoomRustPacket.compactRecord(value)
        var buffer = [UInt8](repeating: 0, count: 512)
        let reply = loom_host_keyframes(bytes, bytes.count, copies, &buffer, buffer.count)
        guard reply.state == LOOM_BRIDGE_DONE else { return nil }
        if reply.id == 0 { return Self(buffer, count: reply.length) }
        return (try? reply.bytes()).map { Self($0) }
    }

    mutating func frameTracks<T>(_ read: (inout Self) -> T?) -> [String: T]? {
        guard let count = count() else { return nil }
        var result = Dictionary<String, T>(minimumCapacity: min(32, count))
        for _ in 0..<count {
            guard let name = utf8(), let track = read(&self) else { return nil }
            result[name] = track
        }
        return result
    }

    mutating func frameTiming() -> LoomTiming? {
        guard let kind = count() else { return nil }
        var curve = LoomParsedCurve()
        curve.kind = UInt32(kind)
        if kind == 6 {
            guard let a = double(), let b = double(), let c = double(), let d = double() else { return nil }
            (curve.a, curve.b, curve.c, curve.d) = (a, b, c, d)
        }
        return curve.timing
    }

    mutating func frameNumbers() -> [Double]? { items(minimum: 8) { $0.double() } }

    mutating func copies() -> LoomKeyframeCopies? {
        guard let count = count(), let spacing = frameNumbers(), let counts = frameNumbers(), let alpha = frameNumbers(),
              let weights = items({ $0.frameNumbers() }), let color = value() else { return nil }
        return LoomKeyframeCopies(count: count, spacing: spacing, counts: counts, alpha: alpha, weights: weights, color: color)
    }
}

public struct LoomKeyframes: Hashable {
    public static let maskTracks: Set<String> = ["maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"]
    public static let shapeTracks: Set<String> = ["strokeStart", "strokeEnd", "lineDashPhase", "lineWidth"]
    public static let maxFrames = 512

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
        if let hit = memoLock.withLock({ memo?.0 == v ? memo : nil }) { return hit.1 }
        let parsed = parseRecord(v)
        memoLock.withLock { memo = (v, parsed) }
        return parsed
    }

    private static func parseRecord(_ v: Value) -> LoomKeyframes? {
        guard var reader = LoomRustReader.frames(v, copies: false), let hasCopies = reader.byte() else { return nil }
        if hasCopies == 2 {
            guard let duration = reader.double(), let delay = reader.double(), let reverse = reader.byte(),
                  let curve = reader.frameTiming(), let times = reader.frameNumbers(),
                  let values = reader.frameTracks({ $0.frameNumbers() }), reader.isAtEnd else { return nil }
            return LoomKeyframes(values: values, times: times.isEmpty ? nil : times, duration: duration, autoreverse: reverse != 0, delay: delay, timing: curve)
        }
        let copies = hasCopies == 0 ? nil : reader.copies()
        guard let values = reader.frameTracks({ $0.frameNumbers() }), let params = reader.frameTracks({ $0.frameNumbers() }),
              let colors = reader.frameTracks({ $0.values() }), var lists = reader.frameTracks({ $0.values() }),
              let texts = reader.items({ $0.utf8().map(Value.string) }),
              let events: [LoomKeyframeEvent] = reader.items({ r in
                  guard let at = r.double(), let name = r.text(), let args = r.values() else { return nil }
                  return LoomKeyframeEvent(at: at, name: name, arguments: args)
              }), let restart = reader.value(), let hasTimeline = reader.byte() else { return nil }
        if !texts.isEmpty { lists["text"] = texts }
        var timeline: LoomKeyframeTimeline?
        if hasTimeline != 0 {
            guard let since = reader.double(), let from = reader.double(), let to = reader.double(),
                  let duration = reader.double(), let curve = reader.frameTiming() else { return nil }
            timeline = LoomKeyframeTimeline(since: since, from: from, to: to, duration: duration, curve: curve)
        }
        guard let duration = reader.double(), let repeats = reader.double(), let delay = reader.double(),
              let since = reader.double(), let offset = reader.double(), let settle = reader.double(),
              let reverse = reader.byte(), let global = reader.byte(), let continuous = reader.byte(),
              let circular = reader.byte(), let inverted = reader.byte(), let sampled = reader.byte(), let timed = reader.byte() else { return nil }
        let times = timed == 0 ? nil : reader.frameNumbers()
        guard let curve = reader.frameTiming(), let curves = reader.items({ $0.frameTiming() }),
              let tracks = reader.frameTracks({ $0.frameTiming() }), reader.isAtEnd else { return nil }
        var k = LoomKeyframes(values: values, times: times, duration: duration, repeatCount: Float(repeats), autoreverse: reverse != 0,
                              delay: delay, timing: curve, curves: curves.isEmpty ? nil : curves)
        (k.colors, k.lists, k.params, k.events, k.restart) = (colors, lists, params, events, restart)
        (k.trackCurves, k.timeline, k.copies) = (tracks, timeline, copies)
        (k.since, k.globalPhase, k.offset, k.settle) = (since == 0 ? nil : since, global != 0, offset, settle)
        (k.maskContinuous, k.maskCircular, k.maskInverted, k.sampled) = (continuous != 0, circular != 0, inverted != 0, sampled != 0)
        return k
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
    private static let points = LoomTiming.names.map { loom_host_timing($0, $0.utf8.count).points }
    @usableFromInline let x1: Double, y1: Double, x2: Double, y2: Double

    public init(_ timing: LoomTiming) {
        switch timing {
        case let .bezier(a, b, c, d): (x1, y1, x2, y2) = (a, b, c, d)
        case let .named(name): (x1, y1, x2, y2) = Self.points[LoomTiming.names.firstIndex(of: name) ?? 0]
        }
    }

    @inlinable public func value(at progress: Double) -> Double { loom_timing_value(x1, y1, x2, y2, progress) }
}

public struct LoomSpringCurve: Hashable {
    private let raw: LoomHostSpring
    public var omega: Double { raw.omega }
    public var damping: Double { raw.damping }

    public static func == (a: Self, b: Self) -> Bool { a.omega == b.omega && a.damping == b.damping }
    public func hash(into hasher: inout Hasher) { hasher.combine(omega); hasher.combine(damping) }

    public init(omega: Double, damping: Double) { raw = loom_host_spring(omega, damping) }
    public init(mass: Double, stiffness: Double, damping: Double, settlingIn duration: Double) {
        raw = loom_host_settling_spring(mass, stiffness, damping, duration)
    }

    static func settling(mass: Double, stiffness: Double, damping: Double) -> Double { loom_host_spring_duration(mass, stiffness, damping) }
    public func remaining(at time: Double) -> Double { loom_host_spring_remaining(raw, time) }
    public func impulse(at time: Double) -> Double { loom_host_spring_impulse(raw, time) }
    public func settlingTime(distance: Double, tolerance: Double, rate: Double = 120, limit: Double = 2) -> Double {
        loom_host_spring_settle(raw, distance, tolerance, rate, limit)
    }
}

extension LoomCurve {
    @inlinable public static func matched(styleCurve: LoomCurve?, styleDuration: Double, limit: Double = .infinity, updateCurve: LoomCurve?, updateDuration: Double) -> LoomCurve {
        let timing = loom_match_timing(styleCurve != nil, styleDuration, limit, updateCurve != nil, updateDuration)
        if timing.source == 1, let styleCurve { return styleCurve }
        if timing.source == 2, let updateCurve { return updateCurve }
        return LoomCurve(kind: .timing(timing.source == 3 ? "default" : "easeOut"), duration: timing.seconds, delay: 0)
    }
}

public struct LoomMatchedViews<Place> {
    @usableFromInline internal typealias Noted = (link: ElementLink, place: Place)
    @usableFromInline internal weak var root: Element?
    @usableFromInline internal var shown: [Noted] = [], before: [Noted] = []
    @usableFromInline internal var taken: [ElementLink] = []
    @usableFromInline internal var indexed = false
    @usableFromInline internal var state: LoomBridgeObject?

    public init() {}
    public var isEmpty: Bool { before.isEmpty }

    @inlinable internal mutating func writable() -> UInt64 {
        if !isKnownUniquelyReferenced(&state) { state = try? LoomBridgeObject(loom_match_copy(state?.id ?? 0)) }
        return state?.id ?? 0
    }

    @inlinable public mutating func begin(_ root: Element, leaving: Bool) {
        if state != nil { loom_match_begin(writable(), leaving) }
        if !leaving { taken.removeAll(keepingCapacity: true) }
        self.root = root
        swap(&shown, &before)
        shown.removeAll(keepingCapacity: true)
        indexed = false
    }

    @inlinable public mutating func note(_ e: Element, _ place: Place) { add(e, place, false) }
    @inlinable public mutating func addLeft(_ e: Element, _ place: Place) { add(e, place, true) }

    @inlinable internal mutating func add(_ e: Element, _ place: Place, _ left: Bool) {
        let id = e.style.matchedGeometry, link = e.link
        guard loom_match_add(writable(), left, id, id.utf8.count, UInt64(UInt(bitPattern: ObjectIdentifier(link))), left ? before.count : shown.count) else { return }
        if left { before.append((link, place)) } else { shown.append((link, place)) }
    }

    @inlinable public mutating func take(_ id: String) -> Place? {
        guard !id.isEmpty, !before.isEmpty else { return nil }
        let attached: [UInt8] = indexed ? [] : before.map { [root] in
            guard var top = $0.link.element else { return 0 }
            while let parent = top.parent { top = parent }
            return top === root ? 1 : 0
        }
        indexed = true
        let result = loom_match_take(writable(), id, id.utf8.count, attached, attached.count)
        let i = result.index - 1
        guard before.indices.contains(i) else { return nil }
        if result.retain { taken.append(before[i].link) }
        return before[i].place
    }

    @inlinable public func isTaken(_ e: Element) -> Bool {
        withExtendedLifetime(state) { loom_match_taken(state?.id ?? 0, UInt64(UInt(bitPattern: ObjectIdentifier(e.link)))) }
    }

    @inlinable public mutating func clear() { self = Self() }
}
