import XCTest
@testable import LoomCompiler
@testable import LoomCore

private final class ReferenceWave {
    struct Motion { let minRandomness, maxRandomness, minSpeed, maxSpeed, minOffset, maxOffset: CGFloat }
    static let motions = [
        Motion(minRandomness: 1.2, maxRandomness: 1.7, minSpeed: 1.0, maxSpeed: 5.8, minOffset: 0.1, maxOffset: 1.0),
        Motion(minRandomness: 1.2, maxRandomness: 1.5, minSpeed: 1.0, maxSpeed: 4.4, minOffset: 0.1, maxOffset: 0.55),
        Motion(minRandomness: 1.0, maxRandomness: 1.3, minSpeed: 0.9, maxSpeed: 3.2, minOffset: 0.0, maxOffset: 0.0),
    ]
    let motion: Motion
    let random: () -> CGFloat
    var from: [CGPoint] = [], to: [CGPoint] = []
    var elapsed: CGFloat = 0, duration: CGFloat = 1, speedLevel: CGFloat = 0

    init(_ motion: Motion, random: @escaping () -> CGFloat) {
        self.motion = motion
        self.random = random
        from = generate()
        next()
    }

    func next() {
        to = generate()
        let speed = (motion.minSpeed + (motion.maxSpeed - motion.minSpeed) * speedLevel) * 0.85
        duration = 1.0 / max(speed, 0.05)
        speedLevel = 0
    }

    func advance(_ dt: CGFloat) {
        elapsed += dt
        while elapsed >= duration {
            elapsed -= duration
            from = to
            next()
        }
    }

    func generate() -> [CGPoint] {
        let randomness = motion.minRandomness + (motion.maxRandomness - motion.minRandomness) * speedLevel
        let segment: CGFloat = 1.0 / 5.0
        let rangeStart: CGFloat = 1.0 / (1.0 + randomness / 10.0)
        return (0 ..< 6).map { i in
            if i == 0 { return CGPoint(x: 0, y: 0) }
            if i == 5 { return CGPoint(x: 1, y: 0) }
            let offset = (rangeStart + random() * (1.0 - rangeStart)) / 2.0
            return CGPoint(x: segment * CGFloat(i) + segment - segment * offset, y: (randomness * random() - randomness * 0.5) * offset)
        }
    }

    func floats(level: CGFloat, inset: CGFloat, travel: CGFloat, amplitude: CGFloat) -> [Float] {
        let offset = motion.minOffset > 0 ? (motion.minOffset + (motion.maxOffset - motion.minOffset) * level) * travel : 0
        let lift = offset / amplitude
        var out: [Float] = []
        for points in [from, to] {
            for i in 0 ..< 6 {
                out.append(Float(inset + points[i].x * (1.0 - inset * 2.0)))
                out.append(Float(i == 0 || i == 5 ? points[i].y : points[i].y + lift))
            }
        }
        return out + [Float(LoomGlassWaveModel.ease(max(0, min(1, elapsed / duration)))), 0]
    }
}

final class GlassWaveModelTests: XCTestCase {
    func testTheSameDrawsGiveTheShapesOfTheReferenceWaves() {
        var source = LoomGlassWaveRandom(seed: 42)
        let waves = ReferenceWave.motions.map { ReferenceWave($0) { CGFloat(source.next()) } }
        var model = LoomGlassWaveModel(seed: 42)
        let spec = LoomGlassWaveSpec()
        var level: CGFloat = 0, target: CGFloat = 0
        for frame in 0 ..< 900 {
            if frame % 37 == 0 {
                target = CGFloat(frame % 111) / 111
                model.setLevel(target)
                for w in waves { w.speedLevel = max(w.speedLevel, target) }
            }
            let dt: CGFloat = frame % 5 == 0 ? 0.05 : 1.0 / 120
            let k = pow(0.93, dt * 60)
            level = level * k + target * (1 - k)
            for w in waves { w.advance(dt) }
            model.advance(by: dt)
            let inset = min(35.0 / 2 / 300, 0.25)
            let shapes: [Float] = waves.flatMap { $0.floats(level: level, inset: inset, travel: 16, amplitude: 20) }
            let expected: [Float] = shapes + [300, 35, 20, 0.5]
            let actual = model.parameters(width: 300, spec: spec)
            XCTAssertEqual(actual.count, expected.count)
            let worst = zip(actual, expected).map { abs($0 - $1) }.max() ?? 1
            guard worst < Float(0.00001) else { return XCTFail("frame \(frame) differs by \(worst)") }
        }
    }

    func testSeedsRepeatAndUnseededModelsDiffer() {
        let spec = LoomGlassWaveSpec()
        func shape(_ seed: Int?) -> [Float] { LoomGlassWaveModel(seed: seed).parameters(width: 200, spec: spec) }
        XCTAssertEqual(shape(7), shape(7))
        XCTAssertNotEqual(shape(7), shape(8))
        XCTAssertNotEqual(shape(nil), shape(nil))
        var random = LoomGlassWaveRandom(seed: 0)
        for _ in 0 ..< 1000 { XCTAssertTrue((0 ..< 1).contains(random.next())) }
    }

    func testCopiedModelsAdvanceIndependentlyFromTheSameRandomState() {
        var source = LoomGlassWaveRandom(seed: .min)
        _ = source.next()
        var copy = source
        XCTAssertEqual(source.next(), copy.next())
        let spec = LoomGlassWaveSpec()
        var bar = LoomGlassWaveModel(seed: .max)
        bar.advance(by: 0.6)
        var another = bar
        another.setLevel(1)
        another.advance(by: 2)
        XCTAssertEqual(bar.target, 0)
        XCTAssertNotEqual(bar.parameters(width: 180, spec: spec), another.parameters(width: 180, spec: spec))
        bar.setLevel(1)
        bar.advance(by: 2)
        XCTAssertEqual(bar.parameters(width: 180, spec: spec), another.parameters(width: 180, spec: spec))
        var disc = LoomGlassDiscModel(seed: 0)
        var lifted = disc
        lifted.setActive(true)
        lifted.advance(by: 1.5)
        XCTAssertTrue(disc.settled)
        XCTAssertFalse(disc.active)
        XCTAssertNotEqual(disc.presence, lifted.presence)
        disc.setActive(true)
        disc.advance(by: 1.5)
        XCTAssertEqual(disc.parameters(disc: 60, flat: false), lifted.parameters(disc: 60, flat: false))
    }

    func testTheSpecReadsItsArgumentsAndTheNaturalHeight() throws {
        XCTAssertEqual(LoomGlassWaveSpec().overflow, ceil(20 * 1.7 * 0.25 * 1.3 + 16 + 2 + 18 + 0.5))
        let runtime = try loomRuntime("state l = 0.5\nGlassWave(level: l, max: 2, crests: 2, rest: 40, travel: 0, colors: [\"red\", \"#0000ff\"], seed: 3)", encoded: true)
        let style = try XCTUnwrap(([runtime.root] + runtime.root.children).first { $0.kind == .glassWave }).style
        XCTAssertEqual(style.value, 0.5)
        let spec = LoomGlassWaveSpec(style.glassWave)
        XCTAssertEqual([spec.rest, spec.maxLevel, spec.travel, spec.amplitude], [40, 2, 0, 20])
        XCTAssertEqual([spec.crests, spec.seed], [2, 3])
        XCTAssertEqual(spec.colors.count, 2)
        XCTAssertFalse(spec.flat)
        XCTAssertTrue(spec.animated)
        XCTAssertFalse(PropKey.value.affectsLayout, "a level change lays nothing out")
        for bad in ["GlassWave(0.5)", "GlassWave(level: 1, level: 2)", "GlassWave(speed: 1)"] { XCTAssertThrowsError(try LoomCompiler.compile(bad), bad) }
        let flat = LoomGlassWaveModel(seed: 1).parameters(width: 100, spec: LoomGlassWaveSpec(["flat": true]))
        XCTAssertTrue(stride(from: 1, to: 24, by: 2).allSatisfy { flat[$0] == 0 })
    }
}
