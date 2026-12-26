#if DEBUG || LOOM_BENCH || LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

struct GPUIParticle: Equatable {
    var rect: CGRect
    var tint: UInt32
    var opacity: Float
    var cell: Int
}

struct GPUIParticleCurve {
    enum Channel: Int { case red, green, blue, alpha }

    static let most = LoomParticles.mostKeyframes

    let channel: Channel
    let values: [CGFloat]
    let locations: [CGFloat]
    let additive: Bool

    init?(keyPath: String, values: [CGFloat], locations: [CGFloat], additive: Bool) {
        let channels: [String: Channel] = ["color.red": .red, "color.green": .green, "color.blue": .blue, "color.alpha": .alpha]
        guard let channel = channels[keyPath], !values.isEmpty, values.count <= Self.most else { return nil }
        self.channel = channel
        self.values = values
        self.locations = locations.count == values.count ? locations : LoomParticles.evenTimes(count: values.count).map { CGFloat($0) }
        self.additive = additive
    }

    func value(at progress: CGFloat) -> CGFloat {
        guard let part = LoomParticles.sampleSegment(count: locations.count, at: progress, time: { locations[$0] }) else { return values[0] }
        return part.from == part.to ? values[part.from] : values[part.from] + (values[part.to] - values[part.from]) * part.fraction
    }
}

struct GPUIParticleCell {
    var size = CGSize(width: 1, height: 1)
    var birthRate: CGFloat = 0
    var lifetime: CGFloat = 0
    var lifetimeRange: CGFloat = 0
    var velocity: CGFloat = 0
    var velocityRange: CGFloat = 0
    var longitude: CGFloat = 0
    var range: CGFloat = 0
    var acceleration = CGPoint.zero
    var scale: CGFloat = 1
    var scaleRange: CGFloat = 0
    var scaleSpeed: CGFloat = 0
    var color = SIMD4<Double>(repeating: 1)
    var colorRange = SIMD4<Double>.zero
    var colorSpeed = SIMD4<Double>.zero
    var curves: [GPUIParticleCurve] = []

    var isEmitting: Bool { birthRate > 0 && lifetime > 0 }
    var longestLife: CGFloat { lifetime + abs(lifetimeRange) }
}

struct GPUIParticleSource {
    typealias Shape = LoomParticles.Shape

    var cells: [GPUIParticleCell] = []
    var position = CGPoint.zero
    var size = CGSize.zero
    var shape = Shape.point
    var outline = false
    var rects: [CGRect] = []
    var seed: UInt64 = 0

    static let most = 2_000

    var isEmitting: Bool { cells.contains(where: \.isEmitting) }

    private var thinning: CGFloat {
        LoomParticles.rateScale(live: cells.reduce(CGFloat(0)) { $0 + $1.birthRate * $1.longestLife }, limit: CGFloat(Self.most))
    }

    private func births(of cell: GPUIParticleCell, rate: CGFloat, from start: CGFloat, until end: CGFloat?, at now: CGFloat) -> ClosedRange<Int>? {
        let last = min(now, end ?? now)
        let first = max(start, now - cell.longestLife)
        guard cell.isEmitting, last >= first else { return nil }
        let lower = Int((first * rate).rounded(.up)), upper = Int((last * rate).rounded(.down))
        return upper >= lower ? max(lower, upper - Self.most) ... upper : nil
    }

    func hasParticles(from start: CGFloat, until end: CGFloat?, at now: CGFloat) -> Bool {
        let thinning = thinning
        return cells.contains { births(of: $0, rate: $0.birthRate * thinning, from: start, until: end, at: now) != nil }
    }

    func particles(from start: CGFloat, until end: CGFloat?, at now: CGFloat) -> [GPUIParticle] {
        var out: [GPUIParticle] = []
        let thinning = thinning
        for (index, cell) in cells.enumerated() {
            let rate = cell.birthRate * thinning
            guard let births = births(of: cell, rate: rate, from: start, until: end, at: now) else { continue }
            for k in births {
                if let particle = particle(cell, index: index, number: k, born: CGFloat(k) / rate, now: now) { out.append(particle) }
            }
        }
        return out
    }

    private func particle(_ cell: GPUIParticleCell, index: Int, number: Int, born: CGFloat, now: CGFloat) -> GPUIParticle? {
        var random = LoomParticleRandom(seed &* 0x1000_0000_01B3 ^ UInt64(index) << 48 ^ UInt64(bitPattern: Int64(number)))
        let life = cell.lifetime + cell.lifetimeRange * random.spread()
        let age = now - born
        guard life > 0, age >= 0, age < life else { return nil }
        let origin = place(&random)
        let angle = cell.longitude + cell.range * (random.unit() - 0.5)
        let speed = cell.velocity + cell.velocityRange * random.spread()
        let center = CGPoint(x: origin.x + cos(angle) * speed * age + cell.acceleration.x * age * age / 2,
                             y: origin.y + sin(angle) * speed * age + cell.acceleration.y * age * age / 2)
        let scale = cell.scale + cell.scaleRange * random.spread() + cell.scaleSpeed * age
        guard scale > 0 else { return nil }
        let spread = SIMD4(random.spread(), random.spread(), random.spread(), random.spread())
        var color = cell.color + cell.colorRange * spread + cell.colorSpeed * Double(age)
        let progress = age / life
        for index in cell.curves.indices {
            let value = Double(cell.curves[index].value(at: progress)), channel = cell.curves[index].channel.rawValue
            color[channel] = cell.curves[index].additive ? color[channel] + value : value
        }
        let opacity = min(max(color.w, 0), 1)
        guard opacity > 0.004 else { return nil }
        let width = cell.size.width * scale, height = cell.size.height * scale
        let tint = Self.byte(color.x) << 24 | Self.byte(color.y) << 16 | Self.byte(color.z) << 8 | 0xFF
        return GPUIParticle(rect: CGRect(x: center.x - width / 2, y: center.y - height / 2, width: width, height: height),
                            tint: tint, opacity: Float(opacity), cell: index)
    }

    private static func byte(_ channel: Double) -> UInt32 {
        channel > 0 ? UInt32((min(channel, 1) * 255).rounded()) : 0
    }

    private func place(_ random: inout LoomParticleRandom) -> CGPoint {
        switch shape {
        case .point:
            return position
        case .line:
            return CGPoint(x: position.x + size.width * (random.unit() - 0.5), y: position.y)
        case .rectangle:
            let rect = CGRect(x: position.x - size.width / 2, y: position.y - size.height / 2, width: size.width, height: size.height)
            return outline ? Self.edge(of: rect, &random) : CGPoint(x: rect.minX + rect.width * random.unit(), y: rect.minY + rect.height * random.unit())
        case .circle:
            let fraction = outline ? 1 : random.unit().squareRoot(), turn = random.unit() * 2 * .pi
            return LoomParticles.Area(center: position, size: size).circle(angle: turn, fraction: fraction)
        case .rectangles:
            guard !rects.isEmpty else { return position }
            let total = rects.reduce(CGFloat(0)) { $0 + $1.width * $1.height }
            var pick = random.unit() * total
            var chosen = rects[rects.count - 1]
            for rect in rects {
                pick -= rect.width * rect.height
                if pick <= 0 { chosen = rect; break }
            }
            return CGPoint(x: position.x + chosen.minX + chosen.width * random.unit(), y: position.y + chosen.minY + chosen.height * random.unit())
        }
    }

    private static func edge(of rect: CGRect, _ random: inout LoomParticleRandom) -> CGPoint {
        let perimeter = 2 * (rect.width + rect.height)
        var along = random.unit() * perimeter
        if along < rect.width { return CGPoint(x: rect.minX + along, y: rect.minY) }
        along -= rect.width
        if along < rect.height { return CGPoint(x: rect.maxX, y: rect.minY + along) }
        along -= rect.height
        if along < rect.width { return CGPoint(x: rect.maxX - along, y: rect.maxY) }
        return CGPoint(x: rect.minX, y: rect.maxY - (along - rect.width))
    }
}

struct GPUIParticleRun {
    private(set) var source: GPUIParticleSource?
    private(set) var start: CGFloat
    private(set) var end: CGFloat?

    init(at now: CGFloat) { start = now }

    mutating func advance(_ current: GPUIParticleSource, to now: CGFloat) {
        if now < start { self = GPUIParticleRun(at: now) }
        if current.isEmitting {
            if end != nil { self = GPUIParticleRun(at: now) }
            source = current
        } else if end == nil {
            end = now
        }
    }

    func isLive(at now: CGFloat) -> Bool {
        guard let source, let end else { return source != nil }
        return now < end || source.hasParticles(from: start, until: end, at: now)
    }

    func particles(at now: CGFloat) -> [GPUIParticle] {
        source?.particles(from: start, until: end, at: now) ?? []
    }
}
#endif
