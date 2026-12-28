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
    package let anchor: CGFloat
    let initialVelocity: Double
    private let rust: LoomBridgeObject?

    package init(at time: TimeInterval, from anchor: CGFloat, velocity v: CGFloat, maxY: CGFloat, clipHeight: CGFloat, bounceTop: Bool, bounceBottom: Bool, scale: CGFloat, frames: LoomGlideFrames? = nil) {
        let frames = frames ?? LoomGlideFrames(phase: time, period: Self.replayFramePeriod), scale = max(1, scale)
        let result = loom_glide_new(time, anchor, v, .init(limit: maxY, length: clipHeight, top: bounceTop, bottom: bounceBottom), scale, frames.phase, frames.period)
        self.init(time, frames, result)
    }

    init?(_ snapshot: LoomStretchPlan) {
        guard snapshot.glide.plan.state == LOOM_BRIDGE_DONE else { return nil }
        self.init(snapshot.time, .init(phase: snapshot.time, period: Self.replayFramePeriod), snapshot.glide)
    }

    private init(_ time: Double, _ frames: LoomGlideFrames, _ result: LoomGlideResult) {
        (anchorTime, self.frames) = (time, frames)
        rust = try? LoomBridgeObject(result.plan)
        (anchor, initialVelocity, finish, rest) = (result.anchor, result.velocity, result.finish, result.rest)
        bounceTime = result.bounce.isNaN ? nil : result.bounce
    }

    package func time(reaching offset: CGFloat) -> TimeInterval {
        rust?.use { loom_glide_arrival($0, offset) } ?? .infinity
    }

    package func translated(by moved: CGFloat, maxY newMaxY: CGFloat) -> LoomGlidePlan {
        guard let result = rust?.use({ loom_glide_translate($0, moved, newMaxY) }), result.plan.state == LOOM_BRIDGE_DONE else { return self }
        return LoomGlidePlan(anchorTime, frames, result)
    }

    package func isBouncing(at t: TimeInterval) -> Bool {
        rust?.use { loom_glide_bouncing($0, t) } ?? false
    }

    package func momentumEndSampleTime(at time: TimeInterval) -> TimeInterval {
        rust?.use { loom_glide_momentum_end($0, time) } ?? time
    }

    package func speed(at t: TimeInterval) -> CGFloat {
        rust?.use { loom_glide_speed($0, t) } ?? 0
    }

    package func tick(at t: Double, current: CGFloat, limit: CGFloat, prepare: Bool) -> LoomGlideTick? {
        rust?.use { loom_glide_tick($0, t, current, limit, prepare) }
    }

    package func offset(at t: TimeInterval) -> CGFloat {
        rust?.use { loom_glide_offset($0, t) } ?? rest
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
        rust?.use { Self.read(loom_glide_samples($0, start, limit ?? finish)) } ?? ([], [])
    }
}
