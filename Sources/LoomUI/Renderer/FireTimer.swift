import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

final class FireTimer {
    private(set) var state = FireTimerState()
    private(set) var inks: [Ink] = []
    private(set) var overlay: LoomFireTimerSparksSimulation?
    private var blend = FireTimerBlend([])
    private var key: (UInt64, Int) = (.max, 0)
    private var startupSparkTime: Double?
    private var shotRandom = LoomParticleRandom(0)

    static func of(_ e: Element) -> FireTimer {
        e.drawn(by: FireTimer())
    }

    func update(_ e: Element, _ palette: Palette, _ generation: Int, wall: Double) {
        let key = (UInt64(e.styleStamp), generation)
        guard key != self.key else { return }
        self.key = key
        let s = e.style, listed = (s.steps.asList ?? []).compactMap { ColorRef($0).flatMap { palette.ink($0) } }
        inks = listed.isEmpty ? [palette.ink(s.foreground ?? s.tint, "accent")] : Array(listed.prefix(16))
        blend = FireTimerBlend(inks.map { SIMD4($0.r, $0.g, $0.b, $0.a) })
        _ = state.set(deadline: s.value, timeout: s.maxValue, paused: s.hold, at: wall)
    }

    func ink(at wall: Double) -> Ink {
        guard let progress = FireTimerBlend.progress(deadline: state.deadline, timeout: state.timeout, wall: wall) else { return inks[0] }
        let (index, color) = blend.at(progress)
        return color.map { Ink($0.x, $0.y, $0.z, $0.w) } ?? inks[index]
    }

    func delay(_ geometry: FireTimerGeometry, scale: Double, wall: Double) -> Double? {
        guard state.counting, !state.paused else { return nil }
        return FireTimerPace.delay(remaining: state.remaining(at: wall), timeout: state.timeout, radius: Double(geometry.radius), scale: scale, wall: wall, colorCount: inks.count, perSecondStep: blend.redrawStep)
    }

    func advance(_ geometry: FireTimerGeometry, share: CGFloat, at time: Double) -> [(LoomPoint, Double)] {
        let time = share == 0.99 ? startupSparkTime ?? time : time
        if startupSparkTime != time {
            let angle = FireTimerTiming.angle(share), head = geometry.head(angle)
            var sparks = overlay ?? LoomFireTimerSparksSimulation()
            sparks.advance(time: time, head: LoomPoint(x: Double(head.x), y: Double(head.y)), angle: Double(angle), random: { UInt32(random() * Double($0)) }, speedRandom: { UInt32(random() * 4_294_967_296) })
            (overlay, startupSparkTime) = (sparks, share == 0.99 ? time : nil)
        }
        return overlay?.particles.map { ($0.position, $0.opacity(at: time)) } ?? []
    }

    private func random() -> Double { GlassHost.capturing ? shotRandom.unit() : .random(in: 0..<1) }

    func stopOverlay() { (overlay, startupSparkTime) = (nil, nil) }

    func events(at wall: Double) -> [FireTimerEvent] { state.events(at: wall, hasEvents: true) }
}

extension Painter {
    func fireTimer(_ e: Element, _ c: Canvas, _ bounds: CGRect, _ visible: Area, sendsEvents: Bool) {
        let timer = FireTimer.of(e), s = e.style, wall = wall, now = wall(), start = time
        timer.update(e, palette, type.generation, wall: now)
        let action = sendsEvents ? s.onChange : nil
        if let action { fireTimerEvents += timer.events(at: now).map { (e, action, $0) } }
        let disc = FireTimerRingLayout.normalizeDisc(s.inset), lineWidth = FireTimerRingLayout.normalizeLineWidth(s.lineWidth), diameter = Double(FireTimerEmitter.diameter(lineWidth: lineWidth))
        let density = Double(scale) * c.t.magnitude, keepsSparks = s.markers.isTruthy && trusted, isSeen = !c.t.area(bounds).shared(visible).isEmpty && !RenderWindows.current.isOccluded
        let geometry = FireTimerRingBox(size: bounds.size, lineWidth: lineWidth, stateTimed: timer.state.timed)?.geometry
        if geometry == nil { timer.stopOverlay() }
        play { elapsed in
            let now = wall(), ink = timer.ink(at: now), left = timer.state.remaining(at: now)
            if disc > 0 { c.fill(FireTimerRingLayout.discFrame(in: bounds.size, disc: disc), Radii(disc / 2), ink) }
            guard let geometry else { return nil }
            let share = FireTimerTiming.share(left, timeout: timer.state.timeout), ring = c.moved(Double(geometry.origin.x), Double(geometry.origin.y), opacity: 1)
            if share > 0 { ring.arc(geometry.center, Double(geometry.radius), Double(FireTimerTiming.angle(share)), 1.5 * .pi, width: Double(lineWidth), ink) }
            let isKept = keepsSparks && timer.state.counting && left > 0
            if !isKept { timer.stopOverlay() }
            let sparks = isKept ? timer.advance(geometry, share: share, at: start + elapsed)
                : timer.state.counting ? FireTimerEmitter.sparks(geometry, timeout: timer.state.timeout, remaining: left).map { (LoomPoint(x: $0.position.x, y: $0.position.y), $0.opacity) } : []
            for (place, opacity) in sparks { ring.fill(CGRect(x: place.x - diameter / 2, y: place.y - diameter / 2, width: diameter, height: diameter), Radii(diameter / 2), ink.faded(opacity)) }
            let isFlying = isKept ? share < 0.99 : !timer.state.paused && !sparks.isEmpty
            let waits = [isFlying ? 1.0 / 60 : nil, timer.delay(geometry, scale: density, wall: now)].compactMap { $0 }
            return isSeen ? waits.min() : nil
        }
        if let due = timer.state.due(at: now, hasEvents: action != nil) { again(max(0, due - now)) }
    }
}
