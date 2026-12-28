import Foundation

struct Rng {
    var state: UInt64
    mutating func next() -> UInt64 {
        state ^= state >> 12
        state ^= state << 25
        state ^= state >> 27
        return state &* 0x2545F4914F6CDD1D
    }
    mutating func unit() -> Double { Double(next() >> 11) / 9007199254740992.0 }
    mutating func below(_ n: Int) -> Int { Int(next() % UInt64(n)) }
}

func peakMegabytes() -> Double {
    let text = (try? String(contentsOfFile: "/proc/self/status", encoding: .utf8)) ?? ""
    for line in text.split(separator: "\n") where line.hasPrefix("VmHWM:") {
        return (Double(line.split(separator: " ")[1]) ?? 0) / 1024
    }
    return 0
}

func report(_ name: String, _ frames: [Double], _ extra: String = "") {
    let sorted = frames.sorted()
    let median = sorted[sorted.count / 2], p99 = sorted[min(sorted.count - 1, sorted.count * 99 / 100)], worst = sorted.last ?? 0
    print(String(format: "%@ | frames %d | median %.6f ms | p99 %.6f ms | worst %.6f ms | peak %.1f MB%@", name, frames.count, median * 1000, p99 * 1000, worst * 1000, peakMegabytes(), extra))
}

func seconds(_ body: () -> Void) -> Double {
    let clock = ContinuousClock()
    let d = clock.measure(body)
    return Double(d.components.seconds) + Double(d.components.attoseconds) / 1e18
}

func timeline(_ name: String, animations: Int, keyed: Int, fps: Double, late: Bool, churn: Int, shared: Int = 0) {
    var rng = Rng(state: 0x9E3779B97F4A7C15)
    var updates = 0, completions = 0
    let timeline = LoomAnimationTimeline(render: { updates += $0.count })
    let layerCount = max(1, animations / 3)
    let layers = (0..<layerCount).map { _ in timeline.makeLayer() }
    let properties: [LoomAnimationProperty] = [.positionX, .positionY, .opacity]
    var group: LoomAnimationTiming?
    func makeChange(_ transaction: inout LoomAnimationTimeline.Transaction, _ index: Int) {
        let layer = layers[index % layerCount], property = properties[(index / layerCount) % 3]
        let duration = 4 + rng.unit() * 8, delay = rng.unit() * 0.5
        let kind = rng.below(10)
        var timing: LoomAnimationTiming
        switch kind {
        case 0, 1, 2, 3: timing = LoomAnimationTiming(kind: .timing(["easeInOut", "easeIn", "easeOut", "default", "linear"][kind]), duration: duration, delay: delay)
        case 4, 5: timing = LoomAnimationTiming(kind: .bezier(rng.unit(), rng.unit() * 2 - 0.5, rng.unit(), rng.unit() * 2 - 0.5), duration: duration, delay: delay)
        case 6, 7: timing = .spring(response: 1 + rng.unit() * 3, bounce: rng.unit() * 0.6, delay: delay)
        default: timing = LoomAnimationTiming(kind: .spring(mass: 1, stiffness: 80 + rng.unit() * 200, damping: 5 + rng.unit() * 20, springDuration: duration), duration: duration, delay: delay)
        }
        if shared > 0, index % shared != 0, let first = group { timing = first } else { group = timing }
        var frames: [LoomAnimationKeyframe] = []
        var segments: [StrokeKeyframes.Segment]?
        if index < keyed {
            let count = 200
            frames = (1...count).map { LoomAnimationKeyframe(time: Double($0) / Double(count + 1), value: rng.unit() * 100) }
            segments = (0...count).map { _ in [StrokeKeyframes.Segment.linear, .hold, .eased(.easeInOut)][rng.below(3)] }
        }
        transaction.set(layer, property, to: property == .opacity ? rng.unit() : rng.unit() * 500, timing: timing, keyframes: frames, segments: segments, completion: { _ in completions += 1 })
    }
    var now = 0.0
    timeline.commit(at: now) { transaction in for index in 0..<animations { makeChange(&transaction, index) } }
    var costs: [Double] = []
    let base = 1 / fps
    let total = Int(14 * fps)
    for frame in 0..<total {
        var step = base
        if late { let r = rng.below(100); if r < 5 { step *= 3 } else if r == 5 { step *= 12 } }
        now += step
        let spent = seconds {
            if churn > 0 && frame % 4 == 0 {
                timeline.commit(at: now) { transaction in for _ in 0..<churn { makeChange(&transaction, rng.below(animations)) } }
            } else {
                timeline.advance(to: now)
            }
        }
        costs.append(spent)
    }
    report(name, costs, " | updates \(updates) completions \(completions) running \(timeline.hasAnimations)")
}

func idleAdd() {
    let clocks = (0..<64).map { _ in
        let timeline = LoomAnimationTimeline()
        return (timeline, timeline.makeLayer())
    }
    let timing = LoomAnimationTiming(kind: .timing("linear"), duration: 1, delay: 0)
    var samples: [Double] = []
    for step in 0..<4096 {
        let now = Double(step)
        let destination = step % 2 == 0 ? 0.25 : 0.75
        let spent = seconds {
            for (timeline, layer) in clocks {
                timeline.commit(at: now) { $0.set(layer, .opacity, to: destination, timing: timing) }
            }
        }
        samples.append(spent * 1e9 / Double(clocks.count))
        for (timeline, layer) in clocks {
            precondition(timeline.hasAnimations)
            timeline.advance(to: now + 1)
            precondition(!timeline.hasAnimations && layer.presentation.opacity == destination)
        }
    }
    samples.sort()
    print(String(format: "add one animation while idle | %.1f ns each", samples[samples.count / 2]))
}

let mode = CommandLine.arguments.dropFirst().first ?? "bench"
if mode == "bench" {
    idleAdd()
    timeline("timeline 6000 anims 60fps", animations: 6000, keyed: 0, fps: 60, late: false, churn: 0)
    timeline("timeline 6000 anims 120fps", animations: 6000, keyed: 0, fps: 120, late: false, churn: 0)
    timeline("timeline 6000 anims 120fps late frames", animations: 6000, keyed: 0, fps: 120, late: true, churn: 0)
    timeline("timeline 3000 anims, 300 with 200 keyframes, 120fps late", animations: 3000, keyed: 300, fps: 120, late: true, churn: 0)
    timeline("timeline 6000 anims, in groups of 100 sharing a timing, 120fps", animations: 6000, keyed: 0, fps: 120, late: false, churn: 0, shared: 100)
    timeline("timeline 6000 anims, 400 replaced every 4th frame, 120fps", animations: 6000, keyed: 0, fps: 120, late: false, churn: 400)
    do {
        var rng = Rng(state: 77)
        var pacer = LoomFramePacer()
        var costs: [Double] = []
        var time = 1.0, flips = 0
        for _ in 0..<200_000 {
            let period = 1.0 / 120, work = period * (0.2 + rng.unit() * 1.2)
            time += period * (rng.below(50) == 0 ? 3 : 1)
            let spent = seconds { if pacer.frame(timestamp: time, period: period, end: time + work, work: work, nativePeriod: period) { flips += 1 } }
            costs.append(spent)
        }
        report("pacer 200000 frames", costs, " | transitions \(flips)")
    }
    do {
        var rng = Rng(state: 78)
        let registry = LoomFrameClockRegistry()
        var ticks = 0
        for _ in 0..<1000 { _ = registry.add(maxFps: 30 + rng.unit() * 90, fast: rng.below(10) == 0, tick: { _ in ticks += 1 }) }
        var costs: [Double] = []
        var now = 10.0
        for _ in 0..<20_000 {
            now += 1.0 / 120
            costs.append(seconds { _ = registry.nextTick(after: now); registry.deliver(at: now, ordered: true) })
        }
        report("registry 1000 subscribers 20000 deliveries", costs, " | ticks \(ticks)")
    }
    do {
        var rng = Rng(state: 79)
        let track = LoomScalarTrack(.opacity, .keyframes((0...1000).map { .init(Double($0) / 1000, rng.unit()) }), duration: 2, curve: .easeInOut, repeats: true)
        var sum = 0.0
        let spent = seconds { for i in 0..<2_000_000 { sum += track.sample(elapsed: Double(i) * 0.00137) ?? 0 } }
        print(String(format: "scalar track 2000000 samples (1001 keys) | %.1f ns each | sum %.3f", spent / 2e6 * 1e9, sum))
        let keys = (0...1000).map { Double($0) / 1000 }
        let stroke = StrokeKeyframes(keyTimes: keys, values: keys.map { _ in rng.unit() }, segments: (0..<1000).map { _ in .eased(.easeInOut) })!
        var total = 0.0
        let spent2 = seconds { for i in 0..<2_000_000 { total += stroke.value(at: Double(i % 100_000) / 100_000) ?? 0 } }
        print(String(format: "stroke keyframes 2000000 samples (1001 keys eased) | %.1f ns each | sum %.3f", spent2 / 2e6 * 1e9, total))
        let timing = LoomAnimationTiming(kind: .spring(mass: 1, stiffness: 200, damping: 12, springDuration: 0), duration: 2, delay: 0)
        var s3 = 0.0
        let spent3 = seconds { for i in 0..<2_000_000 { s3 += timing.progress(at: Double(i % 4000) / 2000) } }
        print(String(format: "spring progress 2000000 calls | %.1f ns each | sum %.3f", spent3 / 2e6 * 1e9, s3))
        let curve = LoomAnimationTiming(kind: .bezier(0.2, 0.9, 0.3, 1.2), duration: 2, delay: 0)
        var s4 = 0.0
        let spent4 = seconds { for i in 0..<2_000_000 { s4 += curve.progress(at: Double(i % 4000) / 2000) } }
        print(String(format: "bezier progress 2000000 calls | %.1f ns each | sum %.3f", spent4 / 2e6 * 1e9, s4))
    }
}
