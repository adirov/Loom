import CLoomBridge
import LoomBridge
import Foundation
import LoomGeometry

package let loomRustControls = loomRustGeometry

package struct LoomGlideFrames: Equatable {
    static let fallbackPeriod: TimeInterval = 1.0 / 60

    package let phase: TimeInterval, period: TimeInterval

    package init(phase: TimeInterval, period: TimeInterval) {
        (self.phase, self.period) = (phase, period.isFinite && period > 0 ? period : Self.fallbackPeriod)
    }

    func frame(_ index: Double) -> TimeInterval { phase + index * period }
    func nearestIndex(to t: TimeInterval) -> Double { ((t - phase) / period).rounded() }
}

package struct LoomGlidePlan {
    package static let hold: TimeInterval = 1.0 / 240
    package static let replayFramePeriod: TimeInterval = 1.0 / 120

    package let anchorTime: TimeInterval, frames: LoomGlideFrames, finish: TimeInterval, rest: CGFloat, bounceTime: TimeInterval?
    let maxY: CGFloat, clipHeight: CGFloat, scale: CGFloat, bounceTop: Bool, bounceBottom: Bool
    private let lower: Double?, upper: Double?, rust: LoomBridgeObject?, swiftMomentum: LoomScrollMomentum?
    private let origin: Double, velocity: Double
    var momentum: LoomScrollMomentum { swiftMomentum ?? Self.model(origin, velocity, maxY, clipHeight, bounceTop, bounceBottom, scale) }

    private static func model(_ anchor: Double, _ v: Double, _ maxY: CGFloat, _ clipHeight: CGFloat, _ bounceTop: Bool, _ bounceBottom: Bool, _ scale: CGFloat) -> LoomScrollMomentum {
        let geometry = LoomScrollStretch.Track(furthest: maxY, length: clipHeight, start: bounceTop, end: bounceBottom).geometry
        return LoomScrollMomentum(initialOrigin: anchor, velocity: v.isFinite ? v : 0, documentHeight: geometry.documentHeight,
                                  clipHeight: geometry.clipHeight, constrainedMinOrigin: geometry.constrainedClipOriginY,
                                  documentOrigin: geometry.documentOriginY, tolerance: Double(1 / scale), roundsToPoints: true)
    }

    package init(at time: TimeInterval, from anchor: CGFloat, velocity v: CGFloat, maxY: CGFloat, clipHeight: CGFloat, bounceTop: Bool, bounceBottom: Bool, scale: CGFloat, frames: LoomGlideFrames? = nil) {
        let frames = frames ?? LoomGlideFrames(phase: time, period: Self.replayFramePeriod), scale = max(1, scale)
        let result = loom_glide_new(time, anchor, v, .init(limit: maxY, length: clipHeight, top: bounceTop, bottom: bounceBottom), scale, frames.phase, frames.period)
        self.init(time, maxY, clipHeight, bounceTop, bounceBottom, scale, frames, result, Self.model(anchor, v, maxY, clipHeight, bounceTop, bounceBottom, scale))
    }

    init?(_ snapshot: LoomStretchPlan) {
        let e = snapshot.edges, p = snapshot.glide
        guard p.plan.state == LOOM_BRIDGE_DONE else { return nil }
        self.init(snapshot.time, e.limit, e.length, e.top, e.bottom, snapshot.scale, .init(phase: snapshot.time, period: Self.replayFramePeriod), p,
                  Self.model(p.anchor, p.velocity, e.limit, e.length, e.top, e.bottom, snapshot.scale))
    }

    private init(_ time: Double, _ maxY: CGFloat, _ clipHeight: CGFloat, _ bounceTop: Bool, _ bounceBottom: Bool, _ scale: CGFloat, _ frames: LoomGlideFrames, _ result: LoomGlideResult?, _ model: @autoclosure () -> LoomScrollMomentum) {
        (anchorTime, self.frames, self.maxY, self.clipHeight, self.scale) = (time, frames, maxY, clipHeight, scale)
        (self.bounceTop, self.bounceBottom) = (bounceTop, bounceBottom)
        if let result, let handle = try? LoomBridgeObject(result.plan) {
            (rust, swiftMomentum, lower, upper) = (handle, nil, nil, nil)
            (origin, velocity, finish, rest) = (result.anchor, result.velocity, result.finish, result.rest)
            bounceTime = result.bounce.isNaN ? nil : result.bounce
            return
        }
        let momentum = model()
        (rust, swiftMomentum, origin, velocity) = (nil, momentum, momentum.initialOrigin, momentum.initialVelocity)
        let high = Double(max(0, maxY))
        lower = bounceTop ? nil : 0
        upper = bounceBottom ? nil : high
        var duration = momentum.durationUntilStop
        if let hit = Self.stiffEdgeHit(momentum, lower: lower, upper: upper) { duration = min(duration, hit) }
        finish = time + (duration.isFinite ? duration : 0)
        let edge = min(max(momentum.destinationOrigin, lower ?? -.infinity), upper ?? .infinity)
        rest = min(max(CGFloat(edge), 0), CGFloat(high))
        bounceTime = momentum.durationUntilRubberBand >= 0 ? time + momentum.durationUntilRubberBand : nil
    }

    private static func stiffEdgeHit(_ momentum: LoomScrollMomentum, lower: Double?, upper: Double?) -> Double? {
        let origin = momentum.initialOrigin
        let destination = momentum.destinationOrigin
        let edge: Double
        if let upper, destination > upper {
            edge = upper
        } else if let lower, destination < lower {
            edge = lower
        } else {
            return nil
        }
        let direction: Double = destination >= origin ? 1 : -1
        let distance = (edge - origin) * direction
        guard distance > 0 else { return 0 }
        let displacement = momentum.freeFlightDisplacement
        guard displacement > distance else { return momentum.freeFlightDuration }
        let remaining = (displacement - max(distance - 0.5, 0)) / momentum.momentumConstant
        return momentum.freeFlightDuration - pow(remaining, 0.25)
    }

    package var anchor: CGFloat { CGFloat(origin) }

    package func time(reaching offset: CGFloat) -> TimeInterval {
        if let rust { return rust.use { loom_glide_arrival($0, offset) } }
        let direction: CGFloat = rest >= anchor ? 1 : -1
        let distance = Double((offset - anchor) * direction)
        guard distance > 0 else { return anchorTime }
        guard (rest - offset) * direction > 0, distance < momentum.freeFlightDisplacement else { return .infinity }
        return anchorTime + momentum.freeFlightDuration - pow((momentum.freeFlightDisplacement - distance) / momentum.momentumConstant, 0.25)
    }

    package func translated(by moved: CGFloat, maxY newMaxY: CGFloat) -> LoomGlidePlan {
        let result = rust?.use { loom_glide_translate($0, moved, newMaxY) }
        return LoomGlidePlan(anchorTime, newMaxY, clipHeight, bounceTop, bounceBottom, scale, frames, result,
                             Self.model(origin + Double(moved), velocity, newMaxY, clipHeight, bounceTop, bounceBottom, scale))
    }

    package func isBouncing(at t: TimeInterval) -> Bool {
        if let rust { return rust.use { loom_glide_bouncing($0, t) } }
        guard let bounceTime else { return false }
        return t >= bounceTime
    }

    package func momentumEndSampleTime(at time: TimeInterval) -> TimeInterval {
        if let rust { return rust.use { loom_glide_momentum_end($0, time) } }
        let index = frames.nearestIndex(to: time)
        let nearest = frames.frame(index)
        let target = nearest < time ? frames.frame(index + 1) : nearest
        return isBouncing(at: target) ? time : target
    }

    package func speed(at t: TimeInterval) -> CGFloat {
        if let rust { return rust.use { loom_glide_speed($0, t) } }
        guard t < finish else { return 0 }
        return CGFloat(abs(momentum.speed(at: max(0, t - anchorTime))))
    }

    package func tick(at t: Double, current: CGFloat, limit: CGFloat, prepare: Bool) -> LoomGlideTick? {
        rust?.use { loom_glide_tick($0, t, current, limit, prepare) }
    }

    package func offset(at t: TimeInterval) -> CGFloat {
        if let rust { return rust.use { loom_glide_offset($0, t) } }
        if t >= finish { return rest }
        var position = momentum.position(at: max(0, t - anchorTime))
        if let lower, position < lower { position = lower }
        if let upper, position > upper { position = upper }
        return CGFloat(position)
    }

    package func stay(_ top: CGFloat, _ bottom: CGFloat, _ height: CGFloat, _ now: Double) -> Double? {
        rust?.use { loom_course_time($0, 0, 0, top, bottom, height, now) }
    }
    static func read(_ answer: LoomBridgeAnswer) -> (times: [TimeInterval], offsets: [CGFloat]) {
        guard let samples = try? LoomBridgeObject(answer) else { return ([], []) }
        var times = [Double](repeating: 0, count: answer.length), offsets = times
        guard samples.use({ loom_glide_read($0, &times, &offsets, answer.length) }) else { return ([], []) }
        return (times, offsets.map { CGFloat($0) })
    }
    package func samples(from start: TimeInterval, until limit: TimeInterval? = nil) -> (times: [TimeInterval], offsets: [CGFloat]) {
        if let rust { return Self.read(rust.use { loom_glide_samples($0, start, limit ?? finish) }) }
        let done = max(min(finish, limit ?? finish), start), last = done == .infinity ? start : done
        let half = frames.period / 2
        var index = frames.nearestIndex(to: start), value = offset(at: frames.frame(index))
        var times: [TimeInterval] = [start], offsets: [CGFloat] = [value]
        while true {
            index += 1
            let frame = frames.frame(index), key = frame - half
            guard key < last else { break }
            let y = offset(at: frame)
            guard y != value else { continue }
            value = y
            if key <= start { offsets[0] = y; continue }
            times.append(key)
            offsets.append(y)
        }
        times.append(done)
        offsets.append(done >= finish ? rest : offset(at: frames.frame(frames.nearestIndex(to: done))))
        return (times, offsets)
    }
}
