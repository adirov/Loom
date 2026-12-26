#if LOOM_PORTABLE
import Foundation
import LoomCore

public final class LoomSpriteSimulation {
    public struct Sample {
        public let position: CGPoint
        public let scale: Double
        public let rotation: Double
        public let alpha: Double
        public let progress: Double
    }

    private typealias Vector = SIMD2<Double>

    private struct Particle {
        let number: Int
        let born: Double
        let lifetime: Double
        var position: Vector
        var velocity: Vector
        let rotation: Double
        let scale: Double
        let alpha: Double
        var steps = 0
        var partial = 0.0

        init(_ emission: LoomParticleCell, spread: CGSize, seed: UInt64, number: Int, at born: Double, center: Vector, maxDuration: Double) {
            var random = LoomParticleRandom(seed, number: number)
            func offset(_ range: Double) -> Double { (random.unit() - 0.5) * range }
            self.number = number
            self.born = born
            lifetime = min(maxDuration, emission.lifetime + offset(emission.lifetimeRange))
            position = center + Vector(offset(spread.width), offset(spread.height))
            let angle = -emission.direction + offset(emission.emissionRange)
            velocity = Vector(cos(angle), -sin(angle)) * (emission.velocity + offset(emission.velocityRange))
            rotation = -offset(emission.spinRange)
            scale = emission.scale + offset(emission.scaleRange)
            alpha = min(1, max(0, 1 + offset(emission.alphaRange)))
        }

        mutating func point(at age: Double, acceleration: Vector, center: Vector, moved: Bool, field: LoomSpriteFieldPlan?) -> Vector {
            guard let field, field.strength.isFinite, field.strength != 0 else {
                return position + velocity * age + acceleration * (age * age / 2)
            }
            let strength = Double(field.strength)
            switch field.kind {
            case .gravity:
                let gravity = acceleration + Vector(0, 9.8 * strength)
                return position + velocity * age + gravity * (age * age / 2)
            case .drag:
                if abs(strength * age) < 1e-8 { return position + velocity * age + acceleration * (age * age / 2) }
                let travel = -expm1(min(40, -strength * age)) / strength
                return position + velocity * travel + acceleration * ((age - travel) / strength)
            default:
                let dt = max(1.0 / 60, lifetime / 240)
                let target = min(240, Int(age / dt))
                while steps < target {
                    let force = acceleration + field.force(position - center, at: born + Double(steps) * dt + partial)
                    let duration = max(0, dt - partial)
                    position += velocity * duration + force * (duration * duration / 2)
                    velocity += force * duration
                    partial = 0
                    steps += 1
                }
                let elapsed = Double(steps) * dt
                let remaining = max(0, age - elapsed - partial)
                guard remaining > 0 else { return position }
                let force = acceleration + field.force(position - center, at: born + elapsed + partial)
                let point = position + velocity * remaining + force * (remaining * remaining / 2)
                if moved {
                    position = point
                    velocity += force * remaining
                    partial = age - elapsed
                }
                return point
            }
        }
    }

    public let texture: String
    public let size: Double
    public let isAdditive: Bool
    public let colors: [ColorRef?]
    public let times: [Double]
    public let limit: Int
    private let scales: SpriteTrack?
    private let alphas: SpriteTrack?
    private let seed: UInt64
    private let emission: LoomParticleCell
    private let spread: CGSize
    private let field: LoomSpriteFieldPlan?
    private let count: Int
    private let rate: Double
    private let maxDuration: Double
    private var live: [Particle] = []
    private var center: Vector?
    private var emitted = 0
    private var playback = LoomSpritePlayback()
    private var stopped: Double?
    private var offset = 0.0

    public init(_ element: Element, seed: UInt64, limit: Int, maxDuration: Double = LoomMotionLimits.trusted.duration) {
        var options = element.style.particles
        if case var .record(fields) = options {
            for key in ["scales", "alphas", "colors", "times"] {
                if case let .list(items)? = fields[key], items.count > LoomParticles.mostKeyframes { fields[key] = nil }
            }
            options = .record(fields)
        }
        let particles = SpriteParticles(options, image: element.style.image, foreground: element.style.foreground)
        self.seed = seed
        texture = particles.texture
        size = min(2048, max(0, particles.textureSize))
        isAdditive = particles.isAdditive
        colors = particles.shownColors
        times = LoomParticles.normalizedTimes(particles.times(colors.count))
        scales = particles.scales?.bounded
        alphas = particles.alphas?.bounded
        emission = particles.emission
        spread = particles.spread
        field = LoomSpriteFieldPlan(options)
        self.limit = max(1, min(limit, 5000))
        self.maxDuration = max(0.01, maxDuration)
        let budget = SpriteLimit(particles: Float(self.limit))
        count = budget.count(particles.count)
        let longest = min(self.maxDuration, emission.lifetime + abs(emission.lifetimeRange) / 2)
        rate = budget.birthRate(emission.birthRate, lifetime: longest)
        playback.birthRate = rate
    }

    public func update(_ options: Value, at now: Double, in size: CGSize, draw: (Sample) -> Void) -> Bool {
        guard now.isFinite, now >= 0, rate > 0, emission.lifetime > 0, self.size > 0 else { return false }
        let place = SpriteParticles(options, image: "", foreground: nil).place
        let origin = Vector(place.x * size.width, place.y * size.height)
        let previous = center ?? origin
        center = origin
        advance(options, at: now, previous: previous, center: origin)
        let acceleration = SIMD2<Double>(emission.xAcceleration, emission.yAcceleration)
        for i in live.indices {
            let age = max(0, now - live[i].born)
            let p = live[i].point(at: age, acceleration: acceleration, center: previous, moved: previous != origin, field: field)
            let progress = age / live[i].lifetime
            let scale = scales?.sample(progress) ?? (live[i].scale + emission.scaleSpeed * age)
            let alpha = alphas?.sample(progress) ?? (live[i].alpha + emission.alphaSpeed * age)
            guard scale > 0, alpha > 0.001, abs(p.x) <= LoomRuntimeLimits.coordinate, abs(p.y) <= LoomRuntimeLimits.coordinate else { continue }
            draw(Sample(position: CGPoint(x: p.x, y: p.y), scale: min(scale, 4096 / self.size),
                        rotation: live[i].rotation - emission.spin * age, alpha: min(1, alpha), progress: progress))
        }
        return !live.isEmpty || stopped == nil && (count == 0 || emitted < count)
    }

    private func advance(_ options: Value, at now: Double, previous: Vector, center: Vector) {
        if let change = playback.update(options, particleCount: count, archived: false) {
            if change.birthRate == 0 {
                stopped = now
            } else if change.reset {
                live.removeAll(keepingCapacity: true)
                emitted = 0
                offset = now
                stopped = nil
            } else if let paused = stopped {
                offset += now - paused
                stopped = nil
            }
        }
        let births = max(0, (stopped ?? now) - offset) * rate
        let total = stopped == nil ? births.rounded(.down) + 1 : births.rounded(.up)
        guard let end = Int(exactly: count > 0 ? min(total, Double(count)) : total) else {
            live.removeAll()
            return
        }
        let first = max(0, end - limit)
        live.removeAll { $0.number < first || now >= $0.born + $0.lifetime }
        emitted = max(emitted, first)
        while emitted < end {
            let born = offset + Double(emitted) / rate
            let origin = born < now ? previous : center
            let particle = Particle(emission, spread: spread, seed: seed, number: emitted, at: born, center: origin, maxDuration: maxDuration)
            emitted += 1
            if live.count < limit, particle.lifetime > 0, now < particle.born + particle.lifetime { live.append(particle) }
        }
    }
}

private extension SpriteTrack {
    var bounded: SpriteTrack {
        SpriteTrack(values: values.map { $0.isFinite ? max(-LoomRuntimeLimits.coordinate, min(LoomRuntimeLimits.coordinate, $0)) : 0 }, times: LoomParticles.normalizedTimes(times))
    }

    func sample(_ progress: Double) -> Double {
        LoomKeyframeMirrorSampling.sample(values, times: times, at: progress)
    }
}

private extension LoomSpriteFieldPlan {
    func force(_ offset: SIMD2<Double>, at time: Double) -> SIMD2<Double> {
        let force = 9.8 * Double(strength)
        switch kind {
        case .radialGravity:
            let radius = max(1, hypot(offset.x, offset.y))
            return offset * (-force / (radius * (1 + radius * radius / 400)))
        case .vortex:
            let radius = max(1, hypot(offset.x, offset.y))
            return SIMD2(offset.y, -offset.x) * (force / radius)
        case .noise, .turbulence:
            let x = offset.x / 32, y = offset.y / 32
            let flow = SIMD2(sin(y + time) + cos(x - 1.7 * time), cos(x + time) - sin(y - 1.3 * time))
            let eddy = SIMD2(cos(3 * y - 2.1 * time), sin(3 * x + 2.7 * time))
            return (kind == .noise ? flow : flow + eddy) * force
        case .gravity, .drag:
            return .zero
        }
    }
}
#endif
